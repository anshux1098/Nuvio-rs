//! Async Stremio addon HTTP client with per-resource timeouts and headers.

use std::time::Duration;

use reqwest::header::{ACCEPT, CACHE_CONTROL};
use reqwest::Client;
use serde_json::Value;
use url::Url;

use crate::addon::models::{
    CatalogResponse, Manifest, MetaResponse, StreamResponse, SubtitleResponse,
};
use crate::addon::url::{
    addon_transport_base, build_addon_resource_url, build_catalog_url, build_episode_video_id,
    build_subtitles_url, normalize_manifest_url,
};
use crate::error::{CoreError, CoreResult};
use crate::http::{build_hardened_client, read_limited_bytes, ADDON_MAX_RESPONSE_BYTES};

pub const MANIFEST_TIMEOUT: Duration = Duration::from_secs(60);
pub const CATALOG_TIMEOUT: Duration = Duration::from_secs(60);
pub const META_TIMEOUT: Duration = Duration::from_secs(12);
pub const STREAM_TIMEOUT: Duration = Duration::from_secs(15);
pub const SUBTITLE_TIMEOUT: Duration = Duration::from_secs(10);

fn is_loopback_addon_host(url: &Url) -> bool {
    match url.host_str() {
        Some(h) => {
            let bare = h.trim_start_matches('[').trim_end_matches(']');
            bare.eq_ignore_ascii_case("localhost") || bare == "127.0.0.1" || bare == "::1"
        }
        None => false,
    }
}

/// Rewrites `localhost` -> `127.0.0.1` at request time to avoid Windows IPv6 `::1` fallback delays.
fn canonicalize_loopback_request_url(mut url: Url) -> Url {
    if url.host_str().is_some_and(|h| h.eq_ignore_ascii_case("localhost")) {
        let _ = url.set_host(Some("127.0.0.1"));
    }
    url
}

/// Async HTTP client for querying Stremio-compatible addon endpoints.
#[derive(Debug, Clone)]
pub struct AddonClient {
    http: Client,
}

impl AddonClient {
    /// Creates a new addon client with redirect-limited, bounded-body HTTP settings.
    pub fn new() -> Self {
        Self {
            http: build_hardened_client(),
        }
    }

    /// Normalizes a base addon URL (stripping trailing `/manifest.json` or `/`).
    pub fn normalize_base_url(raw: &str) -> CoreResult<Url> {
        let (base, query_suffix) = addon_transport_base(raw)?;
        let combined = format!("{base}{query_suffix}");
        Ok(Url::parse(&combined)?)
    }

    /// Fetches the raw JSON manifest from an addon base or manifest URL.
    pub async fn fetch_manifest_json(&self, base_url: &str) -> CoreResult<Value> {
        let url = normalize_manifest_url(base_url)?;
        self.get_json(url, MANIFEST_TIMEOUT, false).await
    }

    /// Fetches and parses `manifest.json` (60s timeout).
    pub async fn fetch_manifest(
        &self,
        manifest_url: &str,
        force_refresh: bool,
    ) -> CoreResult<Manifest> {
        let url = normalize_manifest_url(manifest_url)?;
        let url_str = url.to_string();
        let value = self.get_json(url, MANIFEST_TIMEOUT, force_refresh).await?;
        Manifest::from_json_value(&value, Some(&url_str))
    }

    /// Fetches and parses a Stremio catalog page (60s timeout), deduplicating items by `type:id`.
    #[allow(clippy::too_many_arguments)]
    pub async fn fetch_catalog(
        &self,
        manifest_url: &str,
        media_type: &str,
        catalog_id: &str,
        search: Option<&str>,
        genre: Option<&str>,
        skip: Option<usize>,
        supports_skip: bool,
        force_refresh: bool,
    ) -> CoreResult<CatalogResponse> {
        let url = build_catalog_url(manifest_url, media_type, catalog_id, search, genre, skip)?;
        let value = self.get_json(url, CATALOG_TIMEOUT, force_refresh).await?;
        CatalogResponse::from_json_value(&value, skip, supports_skip)
    }

    /// Fetches and parses a Stremio meta detail response (5s timeout).
    pub async fn fetch_meta(
        &self,
        manifest_url: &str,
        media_type: &str,
        id: &str,
        force_refresh: bool,
    ) -> CoreResult<MetaResponse> {
        let url = build_addon_resource_url(manifest_url, "meta", media_type, id, None)?;
        let value = self.get_json(url, META_TIMEOUT, force_refresh).await?;
        MetaResponse::from_json_value(&value)
    }

    /// Fetches and parses streams for a content or episode `video_id` (6s timeout).
    pub async fn fetch_streams(
        &self,
        manifest_url: &str,
        media_type: &str,
        video_id: &str,
        force_refresh: bool,
    ) -> CoreResult<StreamResponse> {
        let (res, _) = self
            .fetch_streams_with_cache_hint(manifest_url, media_type, video_id, force_refresh)
            .await?;
        Ok(res)
    }

    /// Fetches streams and reports whether the upstream sent `Cache-Control: no-store`.
    pub async fn fetch_streams_with_cache_hint(
        &self,
        manifest_url: &str,
        media_type: &str,
        video_id: &str,
        force_refresh: bool,
    ) -> CoreResult<(StreamResponse, bool)> {
        let url = build_addon_resource_url(manifest_url, "stream", media_type, video_id, None)?;
        let (value, no_store) = self
            .get_json_with_cache_hint(url, STREAM_TIMEOUT, force_refresh)
            .await?;
        Ok((StreamResponse::from_json_value(&value)?, no_store))
    }

    /// Convenience helper building `<content_id>:<season>:<episode>` when season and episode exist.
    pub async fn fetch_episode_streams(
        &self,
        manifest_url: &str,
        media_type: &str,
        content_id: &str,
        season: Option<u32>,
        episode: Option<u32>,
        force_refresh: bool,
    ) -> CoreResult<StreamResponse> {
        let video_id = build_episode_video_id(content_id, season, episode);
        self.fetch_streams(manifest_url, media_type, &video_id, force_refresh)
            .await
    }

    /// Fetches and parses external subtitles (10s timeout), mapping `"tv"` -> `"series"`.
    #[allow(clippy::too_many_arguments)]
    pub async fn fetch_subtitles(
        &self,
        manifest_url: &str,
        media_type: &str,
        video_id: &str,
        video_hash: Option<&str>,
        video_size: Option<u64>,
        filename: Option<&str>,
        addon_id: Option<&str>,
        force_refresh: bool,
    ) -> CoreResult<SubtitleResponse> {
        let url = build_subtitles_url(
            manifest_url,
            media_type,
            video_id,
            video_hash,
            video_size,
            filename,
        )?;
        let value = self.get_json(url, SUBTITLE_TIMEOUT, force_refresh).await?;
        SubtitleResponse::from_json_value(&value, addon_id)
    }

    async fn get_json(
        &self,
        url: Url,
        timeout: Duration,
        force_refresh: bool,
    ) -> CoreResult<Value> {
        let (val, _) = self
            .get_json_with_cache_hint(url, timeout, force_refresh)
            .await?;
        Ok(val)
    }

    async fn get_json_with_cache_hint(
        &self,
        url: Url,
        timeout: Duration,
        force_refresh: bool,
    ) -> CoreResult<(Value, bool)> {
        let url = canonicalize_loopback_request_url(url);
        let mut req = self
            .http
            .get(url.clone())
            .timeout(timeout)
            .header(ACCEPT, "application/json");
        if is_loopback_addon_host(&url) {
            req = req.header("X-Veloce-Client", "nuvio-rs");
        }
        if force_refresh {
            req = req.header(CACHE_CONTROL, "no-cache");
        }
        let resp = req.send().await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(CoreError::HttpStatus {
                status: status.as_u16(),
                url: url.to_string(),
                body: None,
            });
        }
        let no_store = resp
            .headers()
            .get(CACHE_CONTROL)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| s.to_ascii_lowercase().contains("no-store"));
        let url_str = url.to_string();
        let bytes = read_limited_bytes(resp, ADDON_MAX_RESPONSE_BYTES, &url_str).await?;
        let body = std::str::from_utf8(&bytes)
            .map_err(|e| CoreError::Protocol(format!("invalid UTF-8 JSON from {url_str}: {e}")))?;
        if body.trim().is_empty() {
            return Err(CoreError::Protocol(format!(
                "empty JSON response body from {url_str}"
            )));
        }
        Ok((serde_json::from_str(body)?, no_store))
    }
}

impl Default for AddonClient {
    fn default() -> Self {
        Self::new()
    }
}
