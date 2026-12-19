//! Keyless AniSkip skip-segment client with ARM anime ID bridge (`https://arm.haglund.dev/api/v2`).
//!
//! Resolves `mal:`, `kitsu:`, `anilist:`, and `tt...` IMDb identifiers without API keys,
//! caches mappings in memory, and returns normalized `SkipSegment` intervals.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::RwLock;

use crate::http::{build_hardened_client, read_limited_bytes, METADATA_API_MAX_RESPONSE_BYTES};
use crate::introdb::{SkipSegment, SkipSegmentKind};

pub const DEFAULT_ANISKIP_BASE_URL: &str = "https://api.aniskip.com/v2";
pub const DEFAULT_ARM_BASE_URL: &str = "https://arm.haglund.dev/api/v2";
pub const ANISKIP_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnimeSourceId {
    Mal { id: String, episode: Option<i32> },
    Kitsu { id: String, episode: Option<i32> },
    AniList { id: String, episode: Option<i32> },
    Imdb { id: String },
}

fn parse_prefixed_id(raw: &str) -> Option<AnimeSourceId> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut parts = trimmed.split(':');
    let head = parts.next()?.trim();
    let lower_head = head.to_ascii_lowercase();

    if matches!(lower_head.as_str(), "mal" | "kitsu" | "anilist") {
        let id_part = parts.next()?.trim();
        if id_part.is_empty() || !id_part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        // Support both `kitsu:<id>:<ep>` and 4-part `kitsu:<id>:<season>:<ep>`
        let parsed_ep = parts
            .filter_map(|s| s.trim().parse::<i32>().ok())
            .rfind(|&e| e > 0);
        return Some(match lower_head.as_str() {
            "mal" => AnimeSourceId::Mal {
                id: id_part.to_string(),
                episode: parsed_ep,
            },
            "kitsu" => AnimeSourceId::Kitsu {
                id: id_part.to_string(),
                episode: parsed_ep,
            },
            _ => AnimeSourceId::AniList {
                id: id_part.to_string(),
                episode: parsed_ep,
            },
        });
    }

    if head.starts_with("tt") && head.len() > 2 && head[2..].chars().all(|c| c.is_ascii_digit()) {
        return Some(AnimeSourceId::Imdb {
            id: head.to_string(),
        });
    }

    None
}

fn extract_episode_from_raw(raw: &str) -> Option<i32> {
    let parts: Vec<&str> = raw.trim().split(':').collect();
    if parts.len() >= 3 {
        return parts
            .last()
            .and_then(|s| s.trim().parse::<i32>().ok())
            .filter(|&e| e > 0);
    }
    None
}

/// Resolves the preferred anime/IMDb source ID and episode number from metadata/player fields.
pub fn resolve_anime_source(
    imdb_id: Option<&str>,
    content_id: Option<&str>,
    video_id: Option<&str>,
    episode: Option<i32>,
) -> Option<(AnimeSourceId, i32)> {
    // Prefer explicit anime-native identifiers (`mal:`, `kitsu:`, `anilist:`) over IMDb.
    let candidates = [video_id, content_id, imdb_id];
    let mut best: Option<AnimeSourceId> = None;
    let mut fallback_ep = episode.filter(|&e| e > 0);

    for raw in candidates.into_iter().flatten() {
        if fallback_ep.is_none() {
            fallback_ep = extract_episode_from_raw(raw);
        }
        if let Some(parsed) = parse_prefixed_id(raw) {
            match parsed {
                AnimeSourceId::Mal { .. } => {
                    if best
                        .as_ref()
                        .is_none_or(|b| !matches!(b, AnimeSourceId::Mal { .. }))
                    {
                        best = Some(parsed);
                    }
                }
                AnimeSourceId::Kitsu { .. } | AnimeSourceId::AniList { .. } => {
                    if best.is_none() || matches!(best, Some(AnimeSourceId::Imdb { .. })) {
                        best = Some(parsed);
                    }
                }
                AnimeSourceId::Imdb { .. } => {
                    if best.is_none() {
                        best = Some(parsed);
                    }
                }
            }
        }
    }

    let source = best?;
    let inferred_ep = match &source {
        AnimeSourceId::Mal { episode: e, .. }
        | AnimeSourceId::Kitsu { episode: e, .. }
        | AnimeSourceId::AniList { episode: e, .. } => *e,
        AnimeSourceId::Imdb { .. } => None,
    };

    let ep = episode.or(inferred_ep).or(fallback_ep).filter(|&e| e > 0)?;
    Some((source, ep))
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct AniSkipResponseDto {
    found: bool,
    results: Vec<AniSkipResultDto>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct AniSkipResultDto {
    skip_type: String,
    interval: Option<AniSkipIntervalDto>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct AniSkipIntervalDto {
    start_time: f64,
    end_time: f64,
}

fn map_aniskip_kind(raw: &str) -> Option<SkipSegmentKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "op" | "mixed-op" => Some(SkipSegmentKind::Intro),
        "ed" | "mixed-ed" => Some(SkipSegmentKind::Outro),
        "recap" => Some(SkipSegmentKind::Recap),
        _ => None,
    }
}

/// Parses an AniSkip `/v2/skip-times` JSON response into deduplicated `SkipSegment` entries.
pub fn parse_aniskip_response_json(raw_json: &str) -> Vec<SkipSegment> {
    let Ok(dto) = serde_json::from_str::<AniSkipResponseDto>(raw_json) else {
        return Vec::new();
    };
    if !dto.found {
        return Vec::new();
    }

    let mut segments = Vec::new();
    let mut seen_kinds = Vec::new();

    for result in dto.results {
        let Some(kind) = map_aniskip_kind(&result.skip_type) else {
            continue;
        };
        let Some(interval) = result.interval else {
            continue;
        };
        if !interval.start_time.is_finite()
            || !interval.end_time.is_finite()
            || interval.start_time < 0.0
            || interval.end_time <= interval.start_time
        {
            continue;
        }
        if seen_kinds.contains(&kind) {
            continue;
        }
        seen_kinds.push(kind);
        segments.push(SkipSegment {
            kind,
            start_sec: interval.start_time,
            end_sec: interval.end_time,
        });
    }

    segments
}

fn extract_mal_id_from_arm_value(val: &Value, season: Option<i32>) -> Option<String> {
    if let Some(arr) = val.as_array() {
        // When ARM returns multiple entries for an IMDb show (typically one per TV cour/season),
        // prefer matching season index (`1` -> `[0]`, `2` -> `[1]`) before falling back to first.
        if let Some(s) = season.filter(|&n| n >= 1) {
            let idx = (s - 1) as usize;
            if let Some(picked) = arr.get(idx).and_then(|v| extract_mal_id_from_arm_value(v, None)) {
                return Some(picked);
            }
        }
        return arr
            .iter()
            .find_map(|v| extract_mal_id_from_arm_value(v, None));
    }
    let obj = val.as_object()?;
    let mal_val = obj.get("myanimelist")?;
    if let Some(num) = mal_val.as_i64().filter(|&n| n > 0) {
        return Some(num.to_string());
    }
    mal_val
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        .map(ToOwned::to_owned)
}

/// Merges skip intervals from primary (IntroDB) and secondary (AniSkip), keeping the first interval per `SkipSegmentKind`.
pub fn merge_skip_segments(primary: Vec<SkipSegment>, secondary: Vec<SkipSegment>) -> Vec<SkipSegment> {
    let mut merged = Vec::new();
    let mut seen = Vec::new();

    for seg in primary.into_iter().chain(secondary) {
        if !seen.contains(&seg.kind) {
            seen.push(seg.kind);
            merged.push(seg);
        }
    }
    merged
}

fn evict_half_if_full<K: Clone + Eq + std::hash::Hash, V>(
    map: &mut HashMap<K, V>,
    max_entries: usize,
) {
    if map.len() < max_entries {
        return;
    }
    let to_remove = (map.len() / 2).max(1);
    let keys: Vec<K> = map.keys().take(to_remove).cloned().collect();
    for key in keys {
        map.remove(&key);
    }
}

/// Keyless AniSkip + ARM ID mapping client with bounded in-memory caching.
#[derive(Debug, Clone)]
pub struct AniSkipClient {
    http: Client,
    aniskip_base_url: String,
    arm_base_url: String,
    mal_cache: Arc<RwLock<HashMap<String, Option<String>>>>,
    segments_cache: Arc<RwLock<HashMap<String, Vec<SkipSegment>>>>,
}

impl Default for AniSkipClient {
    fn default() -> Self {
        Self::new()
    }
}

impl AniSkipClient {
    pub fn new() -> Self {
        let aniskip_base = std::env::var("NUVIO_ANISKIP_URL")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_ANISKIP_BASE_URL.to_string());
        let arm_base = std::env::var("NUVIO_ARM_URL")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_ARM_BASE_URL.to_string());
        Self::with_base_urls(aniskip_base, arm_base)
    }

    pub fn with_base_urls(
        aniskip_base_url: impl Into<String>,
        arm_base_url: impl Into<String>,
    ) -> Self {
        Self {
            http: build_hardened_client(),
            aniskip_base_url: aniskip_base_url.into().trim_end_matches('/').to_string(),
            arm_base_url: arm_base_url.into().trim_end_matches('/').to_string(),
            mal_cache: Arc::new(RwLock::new(HashMap::new())),
            segments_cache: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    async fn resolve_mal_id(&self, source: &AnimeSourceId, season: Option<i32>) -> Option<String> {
        let (cache_key, arm_url) = match source {
            AnimeSourceId::Mal { id, .. } => return Some(id.clone()),
            AnimeSourceId::Kitsu { id, .. } => (
                format!("kitsu:{id}"),
                format!("{}/ids?source=kitsu&id={id}", self.arm_base_url),
            ),
            AnimeSourceId::AniList { id, .. } => (
                format!("anilist:{id}"),
                format!("{}/ids?source=anilist&id={id}", self.arm_base_url),
            ),
            AnimeSourceId::Imdb { id } => (
                format!("imdb:{id}:s{}", season.unwrap_or(1)),
                format!("{}/imdb?id={id}", self.arm_base_url),
            ),
        };

        {
            let guard = self.mal_cache.read().await;
            if let Some(cached) = guard.get(&cache_key) {
                return cached.clone();
            }
        }

        let fetched = if !self.arm_base_url.is_empty() {
            match self.http.get(&arm_url).timeout(ANISKIP_TIMEOUT).send().await {
                Ok(resp) if resp.status().is_success() => {
                    match read_limited_bytes(resp, METADATA_API_MAX_RESPONSE_BYTES, &arm_url).await {
                        Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
                            .ok()
                            .map(|v| extract_mal_id_from_arm_value(&v, season)),
                        Err(_) => None,
                    }
                }
                _ => None,
            }
        } else {
            None
        };

        // Only cache definitive HTTP 2xx JSON outcomes; do not cache transient network/timeout errors.
        if let Some(resolved) = fetched {
            let mut guard = self.mal_cache.write().await;
            evict_half_if_full(&mut guard, 512);
            guard.insert(cache_key, resolved.clone());
            return resolved;
        }
        None
    }

    /// Fetches anime skip segments from AniSkip (converting `kitsu`/`anilist`/`imdb` to MAL ID via ARM when needed).
    pub async fn fetch_skip_segments(
        &self,
        imdb_id: Option<&str>,
        content_id: Option<&str>,
        video_id: Option<&str>,
        season: Option<i32>,
        episode: Option<i32>,
        is_movie: bool,
    ) -> Vec<SkipSegment> {
        let effective_episode = if is_movie { Some(1) } else { episode };
        let Some((source, ep_num)) =
            resolve_anime_source(imdb_id, content_id, video_id, effective_episode)
        else {
            return Vec::new();
        };

        let Some(mal_id) = self.resolve_mal_id(&source, season).await else {
            return Vec::new();
        };
        if self.aniskip_base_url.is_empty() {
            return Vec::new();
        }

        let seg_key = format!("{mal_id}:{ep_num}");
        {
            let guard = self.segments_cache.read().await;
            if let Some(cached) = guard.get(&seg_key) {
                return cached.clone();
            }
        }

        let url = format!(
            "{}/skip-times/{mal_id}/{ep_num}?types=op&types=ed&types=recap&types=mixed-op&types=mixed-ed&episodeLength=0",
            self.aniskip_base_url
        );

        let fetched = match self.http.get(&url).timeout(ANISKIP_TIMEOUT).send().await {
            Ok(resp) if resp.status().is_success() => {
                match read_limited_bytes(resp, METADATA_API_MAX_RESPONSE_BYTES, &url).await {
                    Ok(bytes) => std::str::from_utf8(&bytes)
                        .ok()
                        .map(parse_aniskip_response_json),
                    Err(_) => None,
                }
            }
            Ok(resp) if resp.status().as_u16() == 404 => Some(Vec::new()),
            _ => None,
        };

        if let Some(segments) = fetched {
            let mut guard = self.segments_cache.write().await;
            evict_half_if_full(&mut guard, 512);
            guard.insert(seg_key, segments.clone());
            return segments;
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use axum::extract::Query;
    use axum::routing::get;
    use axum::{Json, Router};
    use serde_json::json;
    use tokio::net::TcpListener;

    use super::{
        merge_skip_segments, parse_aniskip_response_json, resolve_anime_source, AniSkipClient,
        AnimeSourceId,
    };
    use crate::introdb::{SkipSegment, SkipSegmentKind};

    #[test]
    fn resolves_anime_identifiers_and_episode_numbers() {
        assert_eq!(
            resolve_anime_source(None, Some("kitsu:43806"), Some("kitsu:43806:12"), None),
            Some((
                AnimeSourceId::Kitsu {
                    id: "43806".to_string(),
                    episode: Some(12)
                },
                12
            ))
        );
        assert_eq!(
            resolve_anime_source(Some("tt2560140"), Some("mal:16498"), None, Some(5)),
            Some((
                AnimeSourceId::Mal {
                    id: "16498".to_string(),
                    episode: None
                },
                5
            ))
        );
        assert_eq!(
            resolve_anime_source(Some("tt2560140"), None, Some("tt2560140:1:3"), Some(3)),
            Some((
                AnimeSourceId::Imdb {
                    id: "tt2560140".to_string()
                },
                3
            ))
        );
    }

    #[test]
    fn parses_aniskip_payload_and_merges_with_introdb() {
        let raw = r#"{
            "found": true,
            "results": [
                { "skipType": "op", "interval": { "startTime": 85.2, "endTime": 175.2 } },
                { "skipType": "recap", "interval": { "startTime": 0.0, "endTime": 40.0 } },
                { "skipType": "ed", "interval": { "startTime": 1320.0, "endTime": 1410.0 } }
            ]
        }"#;
        let aniskip = parse_aniskip_response_json(raw);
        assert_eq!(aniskip.len(), 3);
        assert_eq!(aniskip[0].kind, SkipSegmentKind::Intro);
        assert_eq!(aniskip[1].kind, SkipSegmentKind::Recap);
        assert_eq!(aniskip[2].kind, SkipSegmentKind::Outro);

        let introdb = vec![SkipSegment {
            kind: SkipSegmentKind::Intro,
            start_sec: 90.0,
            end_sec: 180.0,
        }];
        let merged = merge_skip_segments(introdb, aniskip);
        assert_eq!(merged.len(), 3);
        // Primary IntroDB intro takes precedence while missing Recap/Outro come from AniSkip
        assert_eq!(merged[0].start_sec, 90.0);
        assert_eq!(merged[1].kind, SkipSegmentKind::Recap);
        assert_eq!(merged[2].kind, SkipSegmentKind::Outro);
    }

    #[tokio::test]
    async fn resolves_kitsu_via_arm_and_fetches_aniskip_with_caching() {
        let arm_hits = Arc::new(AtomicUsize::new(0));
        let aniskip_hits = Arc::new(AtomicUsize::new(0));
        let arm_hits_clone = Arc::clone(&arm_hits);
        let aniskip_hits_clone = Arc::clone(&aniskip_hits);

        let app = Router::new()
            .route(
                "/api/v2/ids",
                get(move |Query(params): Query<std::collections::HashMap<String, String>>| {
                    let arm_hits = Arc::clone(&arm_hits_clone);
                    async move {
                        arm_hits.fetch_add(1, Ordering::SeqCst);
                        if params.get("source").map(String::as_str) == Some("kitsu")
                            && params.get("id").map(String::as_str) == Some("10941")
                        {
                            Json(json!({ "myanimelist": 30831, "kitsu": 10941 }))
                        } else {
                            Json(json!({}))
                        }
                    }
                }),
            )
            .route(
                "/v2/skip-times/{mal_id}/{episode}",
                get(
                    move |axum::extract::Path((mal_id, ep)): axum::extract::Path<(String, i32)>| {
                        let aniskip_hits = Arc::clone(&aniskip_hits_clone);
                        async move {
                            aniskip_hits.fetch_add(1, Ordering::SeqCst);
                            if mal_id == "30831" && ep == 4 {
                                Json(json!({
                                    "found": true,
                                    "results": [
                                        {
                                            "skipType": "mixed-op",
                                            "interval": { "startTime": 64.0, "endTime": 154.0 }
                                        }
                                    ]
                                }))
                            } else {
                                Json(json!({ "found": false, "results": [] }))
                            }
                        }
                    },
                ),
            );

        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve");
        });

        let client = AniSkipClient::with_base_urls(
            format!("http://{addr}/v2"),
            format!("http://{addr}/api/v2"),
        );

        let first = client
            .fetch_skip_segments(None, Some("kitsu:10941"), Some("kitsu:10941:4"), None, None, false)
            .await;
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].kind, SkipSegmentKind::Intro);
        assert_eq!(first[0].start_sec, 64.0);

        // Second lookup hits in-memory cache without additional network requests
        let second = client
            .fetch_skip_segments(None, Some("kitsu:10941"), Some("kitsu:10941:4"), None, None, false)
            .await;
        assert_eq!(second, first);
        assert_eq!(arm_hits.load(Ordering::SeqCst), 1);
        assert_eq!(aniskip_hits.load(Ordering::SeqCst), 1);
    }
}
