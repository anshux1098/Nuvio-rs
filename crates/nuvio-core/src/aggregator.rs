//! Multi-addon orchestration for catalog search, meta resolution, stream scoring, and subtitles.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

const ADDON_CIRCUIT_FAIL_THRESHOLD: u32 = 2;
const ADDON_CIRCUIT_COOLDOWN_SECS: u64 = 60;

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

use crate::addon::{
    AddonClient, Manifest, MetaPreview, MetaResponse, StreamItem, SubtitleItem,
};
use crate::error::{CoreError, CoreResult};
use crate::stream_cache::{
    next_episode_video_id, PersistentStreamCache, StreamCache, StreamCacheLookup,
};
use crate::stream_scorer::{
    canonical_stream_key, is_cam_or_ts_release, is_low_bitrate_fake, score_stream, StreamScore,
};

/// Enabled addon target paired with its parsed manifest and user priority order.
#[derive(Debug, Clone)]
pub struct AddonTarget {
    pub manifest_url: String,
    pub manifest: Manifest,
    pub sort_order: i32,
}

/// Catalog search results grouped by addon catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchAddonGroup {
    pub addon_id: String,
    pub addon_name: String,
    pub manifest_url: String,
    pub catalog_id: String,
    pub catalog_name: String,
    pub media_type: String,
    pub metas: Vec<MetaPreview>,
}

/// Stream entry enriched with quality score and normalized badges.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoredStreamItem {
    #[serde(flatten)]
    pub stream: StreamItem,
    pub score: StreamScore,
}

/// Streams returned from a single addon, ordered highest-score first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AddonStreamGroup {
    pub addon_id: String,
    pub addon_name: String,
    pub manifest_url: String,
    pub streams: Vec<ScoredStreamItem>,
}

/// Subtitles returned from a single addon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AddonSubtitleGroup {
    pub addon_id: String,
    pub addon_name: String,
    pub manifest_url: String,
    pub subtitles: Vec<SubtitleItem>,
}

/// Multi-addon orchestrator with two-tier SWR stream caching, singleflight coalescing, and prewarming.
#[derive(Debug, Clone)]
pub struct AddonAggregator {
    client: AddonClient,
    stream_cache: Arc<StreamCache>,
    /// Per-addon circuit breaker: `manifest_url -> (consecutive_failures, cooldown_until_unix)`.
    addon_circuit: Arc<DashMap<String, (u32, u64)>>,
}

impl Default for AddonAggregator {
    fn default() -> Self {
        Self::new(AddonClient::new())
    }
}

impl AddonAggregator {
    pub fn new(client: AddonClient) -> Self {
        Self {
            client,
            stream_cache: Arc::new(StreamCache::new()),
            addon_circuit: Arc::new(DashMap::new()),
        }
    }

    pub fn with_persistent_stream_cache(
        client: AddonClient,
        persistent: Arc<dyn PersistentStreamCache>,
    ) -> Self {
        Self {
            client,
            stream_cache: Arc::new(StreamCache::with_persistent(persistent)),
            addon_circuit: Arc::new(DashMap::new()),
        }
    }

    fn is_addon_cooling_down(&self, manifest_url: &str) -> bool {
        let now = now_unix_secs();
        if let Some(entry) = self.addon_circuit.get(manifest_url) {
            if entry.1 > now {
                return true;
            }
        }
        false
    }

    fn record_addon_success(&self, manifest_url: &str) {
        self.addon_circuit.remove(manifest_url);
    }

    fn record_addon_failure(&self, manifest_url: &str) {
        let now = now_unix_secs();
        let mut entry = self
            .addon_circuit
            .entry(manifest_url.to_string())
            .or_insert((0, 0));
        entry.0 = entry.0.saturating_add(1);
        if entry.0 >= ADDON_CIRCUIT_FAIL_THRESHOLD {
            entry.1 = now.saturating_add(ADDON_CIRCUIT_COOLDOWN_SECS);
        }
    }

    pub fn stream_cache(&self) -> &Arc<StreamCache> {
        &self.stream_cache
    }

    pub fn client(&self) -> &AddonClient {
        &self.client
    }

    /// Queries all search-capable addon catalogs concurrently, isolating per-addon errors.
    pub async fn search(&self, targets: &[AddonTarget], query: &str) -> Vec<SearchAddonGroup> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }

        let mut join_set = JoinSet::new();
        let mut seq = 0usize;
        for target in targets {
            for cat in target
                .manifest
                .catalogs
                .iter()
                .filter(|c| c.is_search_catalog())
            {
                let client = self.client.clone();
                let manifest_url = target.manifest_url.clone();
                let addon_id = target.manifest.id.clone();
                let addon_name = target.manifest.name.clone();
                let sort_order = target.sort_order;
                let catalog_id = cat.id.clone();
                let catalog_name = cat.display_name().to_string();
                let media_type = cat.media_type.clone();
                let q = trimmed.to_string();
                let current_seq = seq;
                seq += 1;

                join_set.spawn(async move {
                    let res = client
                        .fetch_catalog(
                            &manifest_url,
                            &media_type,
                            &catalog_id,
                            Some(&q),
                            None,
                            None,
                            false,
                            false,
                        )
                        .await;
                    (
                        sort_order,
                        current_seq,
                        addon_id,
                        addon_name,
                        manifest_url,
                        catalog_id,
                        catalog_name,
                        media_type,
                        res,
                    )
                });
            }
        }

        let mut results = Vec::new();
        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok((
                    sort_order,
                    idx,
                    addon_id,
                    addon_name,
                    manifest_url,
                    catalog_id,
                    catalog_name,
                    media_type,
                    Ok(cat_res),
                )) => {
                    if !cat_res.metas.is_empty() {
                        results.push((
                            sort_order,
                            idx,
                            SearchAddonGroup {
                                addon_id,
                                addon_name,
                                manifest_url,
                                catalog_id,
                                catalog_name,
                                media_type,
                                metas: cat_res.metas,
                            },
                        ));
                    }
                }
                Ok((_, _, addon_id, addon_name, manifest_url, catalog_id, _, _, Err(err))) => {
                    tracing::warn!(
                        addon_id = %addon_id,
                        addon_name = %addon_name,
                        manifest_url = %manifest_url,
                        catalog_id = %catalog_id,
                        error = %err,
                        "Addon search catalog request failed"
                    );
                }
                Err(join_err) => {
                    tracing::warn!(error = %join_err, "Addon search task panicked or was cancelled");
                }
            }
        }

        results.sort_by_key(|(order, idx, _)| (*order, *idx));
        results.into_iter().map(|(_, _, group)| group).collect()
    }

    /// Resolves metadata concurrently across matching addons, returning the first valid
    /// response so slow or dead addons never stall Detail page loading.
    pub async fn fetch_meta(
        &self,
        targets: &[AddonTarget],
        media_type: &str,
        id: &str,
    ) -> CoreResult<MetaResponse> {
        let mut ordered: Vec<(usize, &AddonTarget)> = targets.iter().enumerate().collect();
        ordered.sort_by_key(|(idx, t)| (t.sort_order, *idx));

        let matching: Vec<&AddonTarget> = ordered
            .into_iter()
            .map(|(_, t)| t)
            .filter(|t| t.manifest.supports_resource("meta", media_type, id))
            .collect();

        if matching.is_empty() {
            return Err(CoreError::Protocol(format!(
                "No enabled meta addon supports '{media_type}:{id}'"
            )));
        }

        if matching.len() == 1 {
            return self
                .client
                .fetch_meta(&matching[0].manifest_url, media_type, id, false)
                .await;
        }

        let mut join_set = JoinSet::new();
        for target in matching {
            let client = self.client.clone();
            let manifest_url = target.manifest_url.clone();
            let addon_name = target.manifest.name.clone();
            let mt = media_type.to_string();
            let item_id = id.to_string();
            join_set.spawn(async move {
                let res = client.fetch_meta(&manifest_url, &mt, &item_id, false).await;
                (addon_name, res)
            });
        }

        let mut last_error: Option<String> = None;
        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok((_, Ok(meta))) => {
                    join_set.abort_all();
                    return Ok(meta);
                }
                Ok((addon_name, Err(err))) => {
                    last_error = Some(format!("{addon_name}: {err}"));
                }
                Err(join_err) => {
                    last_error = Some(format!("meta task failed: {join_err}"));
                }
            }
        }

        Err(CoreError::Protocol(last_error.unwrap_or_else(|| {
            format!("No enabled meta addon supports '{media_type}:{id}'")
        })))
    }

    /// Fetches and scores streams concurrently across matching addons, isolating failing addons.
    pub async fn fetch_streams(
        &self,
        targets: &[AddonTarget],
        media_type: &str,
        video_id: &str,
    ) -> Vec<AddonStreamGroup> {
        self.fetch_streams_with_callback(targets, media_type, video_id, |_| {})
            .await
    }

    /// Builds a deterministic cache key for `(targets, media_type, video_id)`.
    fn stream_cache_key(targets: &[AddonTarget], media_type: &str, video_id: &str) -> String {
        let mut urls: Vec<&str> = targets
            .iter()
            .filter(|t| t.manifest.supports_resource("stream", media_type, video_id))
            .map(|t| t.manifest_url.as_str())
            .collect();
        urls.sort_unstable();
        format!(
            "{}:{}:{}",
            media_type.trim().to_ascii_lowercase(),
            video_id.trim(),
            urls.join("|")
        )
    }

    /// Fires a non-blocking background prewarm for episode `N + 1` when watching an episodic title.
    pub fn prewarm_next_episode(
        &self,
        targets: Vec<AddonTarget>,
        media_type: String,
        current_video_id: &str,
    ) {
        let Some(next_vid) = next_episode_video_id(current_video_id) else {
            return;
        };
        let key = Self::stream_cache_key(&targets, &media_type, &next_vid);
        if !self.stream_cache.try_begin_prewarm(&key) {
            return;
        }
        let agg = self.clone();
        tokio::spawn(async move {
            let _ = agg
                .fetch_streams_with_callback(&targets, &media_type, &next_vid, |_| {})
                .await;
            agg.stream_cache.end_prewarm(&key);
        });
    }

    /// Streams scored, cross-addon deduplicated addon groups to `on_group` as soon as each addon
    /// finishes, backed by the two-tier SWR cache and singleflight request coalescing.
    pub async fn fetch_streams_with_callback<F>(
        &self,
        targets: &[AddonTarget],
        media_type: &str,
        video_id: &str,
        mut on_group: F,
    ) -> Vec<AddonStreamGroup>
    where
        F: FnMut(AddonStreamGroup),
    {
        let cache_key = Self::stream_cache_key(targets, media_type, video_id);
        match self.stream_cache.lookup(&cache_key).await {
            StreamCacheLookup::Fresh(cached) => {
                for g in cached.iter() {
                    on_group(g.clone());
                }
                return (*cached).clone();
            }
            StreamCacheLookup::Stale(stale) => {
                for g in stale.iter() {
                    on_group(g.clone());
                }
                // Background SWR refresh coalesced via singleflight.
                let agg = self.clone();
                let targets_owned = targets.to_vec();
                let mt_owned = media_type.to_string();
                let vid_owned = video_id.to_string();
                let key_owned = cache_key.clone();
                tokio::spawn(async move {
                    if let Ok(guard) = agg.stream_cache.acquire_singleflight(&key_owned) {
                        let (fresh, no_store, incomplete) = agg
                            .fetch_streams_live(&targets_owned, &mt_owned, &vid_owned, |_| {})
                            .await;
                        let stored = if no_store || incomplete {
                            Arc::new(fresh)
                        } else {
                            agg.stream_cache.store(&key_owned, fresh).await
                        };
                        guard.finish(Ok(stored));
                    }
                });
                return (*stale).clone();
            }
            StreamCacheLookup::Miss => {}
        }

        let guard = match self.stream_cache.acquire_singleflight(&cache_key) {
            Ok(g) => g,
            Err(mut rx) => {
                let _ = rx.wait_for(|v| v.is_some()).await;
                if let Some(Ok(shared)) = rx.borrow().clone() {
                    for g in shared.iter() {
                        on_group(g.clone());
                    }
                    return (*shared).clone();
                }
                return Vec::new();
            }
        };

        let (result, no_store, incomplete) = self
            .fetch_streams_live(targets, media_type, video_id, on_group)
            .await;
        let stored = if no_store || incomplete {
            Arc::new(result.clone())
        } else {
            self.stream_cache.store(&cache_key, result.clone()).await
        };
        guard.finish(Ok(stored));
        result
    }

    async fn fetch_streams_live<F>(
        &self,
        targets: &[AddonTarget],
        media_type: &str,
        video_id: &str,
        mut on_group: F,
    ) -> (Vec<AddonStreamGroup>, bool, bool)
    where
        F: FnMut(AddonStreamGroup),
    {
        let is_movie = media_type.eq_ignore_ascii_case("movie");
        let mut join_set = JoinSet::new();
        let mut any_incomplete = false;
        for (idx, target) in targets.iter().enumerate() {
            if !target
                .manifest
                .supports_resource("stream", media_type, video_id)
            {
                continue;
            }
            if self.is_addon_cooling_down(&target.manifest_url) {
                any_incomplete = true;
                tracing::debug!(
                    addon_id = %target.manifest.id,
                    manifest_url = %target.manifest_url,
                    "[nuvio-aggregator] skipping cooling-down addon"
                );
                continue;
            }
            let client = self.client.clone();
            let mt = media_type.to_string();
            let vid = video_id.to_string();
            let addon_id = target.manifest.id.clone();
            let addon_name = target.manifest.name.clone();
            let manifest_url = target.manifest_url.clone();
            let sort_order = target.sort_order;

            join_set.spawn(async move {
                let res = client
                    .fetch_streams_with_cache_hint(&manifest_url, &mt, &vid, false)
                    .await;
                (sort_order, idx, addon_id, addon_name, manifest_url, res)
            });
        }

        let mut buffered: Vec<(i32, usize, AddonStreamGroup)> = Vec::new();
        let mut raw_fallback: Vec<(i32, usize, AddonStreamGroup)> = Vec::new();
        let mut any_no_store = false;

        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok((order, idx, addon_id, addon_name, manifest_url, Ok((stream_res, no_store)))) => {
                    self.record_addon_success(&manifest_url);
                    if no_store {
                        any_no_store = true;
                    }
                    if !stream_res.streams.is_empty() {
                        // Deduplicate within each addon only so one addon responding faster
                        // never wipes overlapping streams from another addon's pill/group
                        // (e.g. veloce-4k + Torrentio both installed).
                        let mut addon_seen: HashSet<String> = HashSet::new();
                        let mut strict: Vec<ScoredStreamItem> = Vec::new();
                        let mut all_scored: Vec<ScoredStreamItem> = Vec::new();
                        for stream in stream_res.streams {
                            let score = score_stream(&stream);
                            if let Some(key) = canonical_stream_key(&stream) {
                                if !addon_seen.insert(key) {
                                    continue;
                                }
                            }
                            let keep_strict = !is_cam_or_ts_release(&stream)
                                && !is_low_bitrate_fake(&score, is_movie);
                            let item = ScoredStreamItem { stream, score };
                            if keep_strict {
                                strict.push(item.clone());
                            }
                            all_scored.push(item);
                        }
                        if !all_scored.is_empty() {
                            all_scored.sort_by_key(|s| Reverse(s.score.score));
                            raw_fallback.push((
                                order,
                                idx,
                                AddonStreamGroup {
                                    addon_id: addon_id.clone(),
                                    addon_name: addon_name.clone(),
                                    manifest_url: manifest_url.clone(),
                                    streams: all_scored,
                                },
                            ));
                        }
                        if !strict.is_empty() {
                            strict.sort_by_key(|s| Reverse(s.score.score));
                            let group = AddonStreamGroup {
                                addon_id,
                                addon_name,
                                manifest_url,
                                streams: strict,
                            };
                            on_group(group.clone());
                            buffered.push((order, idx, group));
                        }
                    }
                }
                Ok((_, _, addon_id, addon_name, manifest_url, Err(err))) => {
                    any_incomplete = true;
                    let is_transient = match &err {
                        CoreError::Http(_) => true,
                        CoreError::HttpStatus { status, .. } => {
                            *status == 429 || *status >= 500
                        }
                        _ => false,
                    };
                    if is_transient {
                        self.record_addon_failure(&manifest_url);
                    }
                    tracing::warn!(
                        addon_id = %addon_id,
                        addon_name = %addon_name,
                        manifest_url = %manifest_url,
                        transient = is_transient,
                        error = %err,
                        "Addon stream request failed"
                    );
                }
                Err(join_err) => {
                    any_incomplete = true;
                    tracing::warn!(error = %join_err, "Addon stream task panicked or was cancelled");
                }
            }
        }
        // Rare-title fallback: if strict CAM/fake filtering dropped everything, return unfiltered deduped results.
        let mut final_groups = if buffered.is_empty() {
            for (_, _, g) in &raw_fallback {
                on_group(g.clone());
            }
            raw_fallback
        } else {
            buffered
        };
        final_groups.sort_by_key(|(order, idx, _)| (*order, *idx));
        (
            final_groups.into_iter().map(|(_, _, group)| group).collect(),
            any_no_store,
            any_incomplete,
        )
    }

    /// Fetches subtitles concurrently across matching addons, isolating failing addons.
    pub async fn fetch_subtitles(
        &self,
        targets: &[AddonTarget],
        media_type: &str,
        video_id: &str,
        video_hash: Option<&str>,
        video_size: Option<u64>,
        filename: Option<&str>,
    ) -> Vec<AddonSubtitleGroup> {
        let mut join_set = JoinSet::new();
        for (idx, target) in targets.iter().enumerate() {
            if !target
                .manifest
                .supports_resource("subtitles", media_type, video_id)
            {
                continue;
            }
            let client = self.client.clone();
            let mt = media_type.to_string();
            let vid = video_id.to_string();
            let vh = video_hash.map(ToOwned::to_owned);
            let fn_owned = filename.map(ToOwned::to_owned);
            let addon_id = target.manifest.id.clone();
            let addon_name = target.manifest.name.clone();
            let manifest_url = target.manifest_url.clone();
            let sort_order = target.sort_order;

            join_set.spawn(async move {
                let res = client
                    .fetch_subtitles(
                        &manifest_url,
                        &mt,
                        &vid,
                        vh.as_deref(),
                        video_size,
                        fn_owned.as_deref(),
                        Some(&addon_id),
                        false,
                    )
                    .await;
                (sort_order, idx, addon_id, addon_name, manifest_url, res)
            });
        }

        let mut groups = Vec::new();
        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok((order, idx, addon_id, addon_name, manifest_url, Ok(sub_res))) => {
                    if !sub_res.subtitles.is_empty() {
                        groups.push((
                            order,
                            idx,
                            AddonSubtitleGroup {
                                addon_id,
                                addon_name,
                                manifest_url,
                                subtitles: sub_res.subtitles,
                            },
                        ));
                    }
                }
                Ok((_, _, addon_id, addon_name, manifest_url, Err(err))) => {
                    tracing::warn!(
                        addon_id = %addon_id,
                        addon_name = %addon_name,
                        manifest_url = %manifest_url,
                        error = %err,
                        "Addon subtitle request failed"
                    );
                }
                Err(join_err) => {
                    tracing::warn!(error = %join_err, "Addon subtitle task panicked or was cancelled");
                }
            }
        }

        groups.sort_by_key(|(order, idx, _)| (*order, *idx));
        groups.into_iter().map(|(_, _, group)| group).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use axum::http::StatusCode;
    use axum::routing::get;
    use axum::{Json, Router};
    use serde_json::json;
    use tokio::net::TcpListener;

    use super::{AddonAggregator, AddonTarget};
    use crate::addon::{AddonClient, Manifest};

    async fn spawn_router(app: Router) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr: SocketAddr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}")
    }

    fn test_manifest(id: &str, name: &str, base_url: &str, extra_json: serde_json::Value) -> Manifest {
        let manifest_url = format!("{base_url}/manifest.json");
        Manifest::from_json_value(&extra_json, Some(&manifest_url))
            .unwrap_or_else(|e| panic!("manifest {id} ({name}) failed: {e}"))
    }

    #[tokio::test]
    async fn fan_out_isolates_failing_addons_and_respects_sort_order() {
        let healthy_low_priority = spawn_router(
            Router::new()
                .route(
                    "/stream/movie/tt0133093.json",
                    get(|| async {
                        Json(json!({
                            "streams": [
                                {
                                    "name": "720p Stream",
                                    "title": "Movie.720p.x264",
                                    "url": "https://cdn.example/720.mp4"
                                },
                                {
                                    "name": "4K DV",
                                    "title": "Movie.2160p.DV.Atmos.Remux",
                                    "url": "https://cdn.example/4k.mkv"
                                }
                            ]
                        }))
                    }),
                )
                .route(
                    "/catalog/movie/search_cat/search=matrix.json",
                    get(|| async {
                        Json(json!({
                            "metas": [
                                { "id": "tt0133093", "type": "movie", "name": "The Matrix" }
                            ]
                        }))
                    }),
                )
                .route(
                    "/subtitles/movie/tt0133093.json",
                    get(|| async {
                        Json(json!({
                            "subtitles": [
                                { "id": "sub1", "url": "https://subs.example/en.srt", "lang": "eng", "label": "English" }
                            ]
                        }))
                    }),
                ),
        )
        .await;

        let failing_addon = spawn_router(
            Router::new()
                .route(
                    "/stream/movie/tt0133093.json",
                    get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
                )
                .route(
                    "/catalog/movie/broken_search/search=matrix.json",
                    get(|| async { StatusCode::BAD_GATEWAY }),
                )
                .route(
                    "/subtitles/movie/tt0133093.json",
                    get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
                ),
        )
        .await;

        let healthy_high_priority = spawn_router(
            Router::new().route(
                "/stream/movie/tt0133093.json",
                get(|| async {
                    Json(json!({
                        "streams": [
                            { "name": "Backup 1080p", "title": "1080p WEB", "url": "https://backup.example/1080.mp4" }
                        ]
                    }))
                }),
            ),
        )
        .await;

        let targets = vec![
            AddonTarget {
                manifest_url: format!("{failing_addon}/manifest.json"),
                sort_order: 0,
                manifest: test_manifest(
                    "broken.addon",
                    "Broken Addon",
                    &failing_addon,
                    json!({
                        "id": "broken.addon",
                        "version": "1.0.0",
                        "name": "Broken Addon",
                        "resources": ["catalog", "stream", "subtitles"],
                        "types": ["movie"],
                        "idPrefixes": ["tt"],
                        "catalogs": [
                            { "type": "movie", "id": "broken_search", "name": "Search", "extra": [{ "name": "search", "isRequired": true }] }
                        ]
                    }),
                ),
            },
            AddonTarget {
                manifest_url: format!("{healthy_low_priority}/manifest.json"),
                sort_order: 2,
                manifest: test_manifest(
                    "healthy.low",
                    "Healthy Low",
                    &healthy_low_priority,
                    json!({
                        "id": "healthy.low",
                        "version": "1.0.0",
                        "name": "Healthy Low",
                        "resources": ["catalog", "stream", "subtitles"],
                        "types": ["movie"],
                        "idPrefixes": ["tt"],
                        "catalogs": [
                            { "type": "movie", "id": "search_cat", "name": "Movies", "extra": [{ "name": "search", "isRequired": true }] }
                        ]
                    }),
                ),
            },
            AddonTarget {
                manifest_url: format!("{healthy_high_priority}/manifest.json"),
                sort_order: 1,
                manifest: test_manifest(
                    "healthy.high",
                    "Healthy High",
                    &healthy_high_priority,
                    json!({
                        "id": "healthy.high",
                        "version": "1.0.0",
                        "name": "Healthy High",
                        "resources": ["stream"],
                        "types": ["movie"],
                        "idPrefixes": ["tt"],
                        "catalogs": []
                    }),
                ),
            },
        ];

        let agg = AddonAggregator::new(AddonClient::new());

        let stream_groups = agg.fetch_streams(&targets, "movie", "tt0133093").await;
        assert_eq!(stream_groups.len(), 2);
        // Priority order sort_order=1 comes before sort_order=2, failing addon isolated
        assert_eq!(stream_groups[0].addon_id, "healthy.high");
        assert_eq!(stream_groups[1].addon_id, "healthy.low");
        // Highest-scored stream in healthy.low (4K DV) sorted first
        assert_eq!(stream_groups[1].streams[0].stream.name.as_deref(), Some("4K DV"));

        let search_groups = agg.search(&targets, "matrix").await;
        assert_eq!(search_groups.len(), 1);
        assert_eq!(search_groups[0].addon_id, "healthy.low");
        assert_eq!(search_groups[0].metas[0].name, "The Matrix");

        let sub_groups = agg
            .fetch_subtitles(&targets, "movie", "tt0133093", None, None, None)
            .await;
        assert_eq!(sub_groups.len(), 1);
        assert_eq!(sub_groups[0].subtitles[0].lang, "eng");
    }
}
