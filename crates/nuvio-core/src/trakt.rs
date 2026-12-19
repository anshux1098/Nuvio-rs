//! Trakt Device Code OAuth, token refresh, and scrobbling client (`docs/SPEC_NOTES.md` Section 4).

use std::time::Duration;

use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{CoreError, CoreResult};
use crate::http::{
    build_hardened_client, read_limited_bytes, ADDON_MAX_RESPONSE_BYTES,
    METADATA_API_MAX_RESPONSE_BYTES,
};

pub const DEFAULT_TRAKT_API_BASE: &str = "https://api.trakt.tv";
pub const TRAKT_API_VERSION: &str = "2";
pub const TRAKT_HTTP_TIMEOUT: Duration = Duration::from_secs(15);
pub const SCROBBLE_DEDUP_WINDOW_MS: i64 = 8_000;
pub const SCROBBLE_DEDUP_PROGRESS_DELTA: f64 = 1.5;

/// Response from `POST /oauth/device/code`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraktDeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    pub expires_in: u64,
    pub interval: u64,
}

/// OAuth access and refresh tokens returned by Trakt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TraktTokens {
    pub access_token: String,
    pub token_type: String,
    pub expires_in: i64,
    pub refresh_token: String,
    pub scope: String,
    pub created_at: i64,
}

impl Default for TraktTokens {
    fn default() -> Self {
        Self {
            access_token: String::new(),
            token_type: "bearer".to_string(),
            expires_in: 0,
            refresh_token: String::new(),
            scope: "public".to_string(),
            created_at: 0,
        }
    }
}

/// Result of polling `POST /oauth/device/token`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "tokens", rename_all = "snake_case")]
pub enum TraktTokenPollResult {
    Authorized(TraktTokens),
    Pending,
    SlowDown,
    Expired,
    Denied,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TraktIds {
    pub imdb: Option<String>,
    pub trakt: Option<i64>,
    pub tmdb: Option<i64>,
}

fn deserialize_string_null_default<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TraktMediaRef {
    #[serde(deserialize_with = "deserialize_string_null_default")]
    pub title: String,
    pub year: Option<i32>,
    pub ids: TraktIds,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TraktWatchedEpisode {
    pub number: i32,
    pub last_watched_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TraktWatchedSeason {
    pub number: i32,
    pub episodes: Vec<TraktWatchedEpisode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TraktWatchedMovie {
    pub last_watched_at: Option<String>,
    pub movie: TraktMediaRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TraktWatchedShow {
    pub last_watched_at: Option<String>,
    pub show: TraktMediaRef,
    pub seasons: Vec<TraktWatchedSeason>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TraktWatchlistItem {
    pub listed_at: Option<String>,
    pub movie: Option<TraktMediaRef>,
    pub show: Option<TraktMediaRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraktSyncEpisodeTarget {
    pub season: i32,
    pub episode: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraktSyncShowTarget {
    pub imdb_id: String,
    pub episodes: Vec<TraktSyncEpisodeTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TraktHistoryPush {
    pub movies: Vec<String>,
    pub shows: Vec<TraktSyncShowTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TraktWatchlistPush {
    pub movies: Vec<String>,
    pub shows: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TraktSyncReport {
    pub pulled_watched_movies: usize,
    pub pulled_watched_episodes: usize,
    pub pushed_watched_movies: usize,
    pub pushed_watched_episodes: usize,
    pub pulled_watchlist: usize,
    pub pushed_watchlist: usize,
    pub synced_at_epoch_sec: i64,
}

/// Scrobble lifecycle action (`start`, `pause`, `stop`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraktScrobbleAction {
    Start,
    Pause,
    Stop,
}

impl TraktScrobbleAction {
    pub const fn as_path_segment(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Pause => "pause",
            Self::Stop => "stop",
        }
    }
}

/// Target movie or episode identified by IMDb ID for Trakt scrobbling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TraktScrobbleItem {
    Movie {
        imdb_id: String,
    },
    Episode {
        show_imdb_id: String,
        season: i32,
        episode: i32,
    },
}

impl TraktScrobbleItem {
    /// Returns a canonical deduplication key for this movie or episode.
    pub fn dedup_key(&self) -> String {
        match self {
            Self::Movie { imdb_id } => format!("movie:{imdb_id}"),
            Self::Episode {
                show_imdb_id,
                season,
                episode,
            } => format!("episode:{show_imdb_id}:s{season}e{episode}"),
        }
    }
}

#[derive(Debug, Clone)]
struct LastScrobble {
    action: TraktScrobbleAction,
    item_key: String,
    progress: f64,
    sent_at_ms: i64,
}

/// Suppresses duplicate scrobble requests for the same action/item within `8s` and `1.5%` progress.
#[derive(Debug, Clone, Default)]
pub struct ScrobbleDeduplicator {
    last: Option<LastScrobble>,
}

impl ScrobbleDeduplicator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if `action` / `item` / `progress` differs enough from the last sent scrobble.
    pub fn can_send(
        &self,
        action: TraktScrobbleAction,
        item: &TraktScrobbleItem,
        progress: f64,
        now_epoch_ms: i64,
    ) -> bool {
        let clamped_progress = if progress.is_finite() {
            progress.clamp(0.0, 100.0)
        } else {
            0.0
        };
        let item_key = item.dedup_key();

        if let Some(ref prev) = self.last {
            let within_time = (now_epoch_ms - prev.sent_at_ms).abs() < SCROBBLE_DEDUP_WINDOW_MS;
            let within_progress =
                (clamped_progress - prev.progress).abs() < SCROBBLE_DEDUP_PROGRESS_DELTA;
            if prev.action == action && prev.item_key == item_key && within_time && within_progress
            {
                return false;
            }
        }
        true
    }

    /// Records a successfully dispatched scrobble.
    pub fn record_sent(
        &mut self,
        action: TraktScrobbleAction,
        item: &TraktScrobbleItem,
        progress: f64,
        now_epoch_ms: i64,
    ) {
        let clamped_progress = if progress.is_finite() {
            progress.clamp(0.0, 100.0)
        } else {
            0.0
        };
        self.last = Some(LastScrobble {
            action,
            item_key: item.dedup_key(),
            progress: clamped_progress,
            sent_at_ms: now_epoch_ms,
        });
    }

    /// Returns `true` if the scrobble should be sent and records it; `false` if suppressed.
    pub fn should_send(
        &mut self,
        action: TraktScrobbleAction,
        item: &TraktScrobbleItem,
        progress: f64,
        now_epoch_ms: i64,
    ) -> bool {
        if !self.can_send(action, item, progress, now_epoch_ms) {
            return false;
        }
        self.record_sent(action, item, progress, now_epoch_ms);
        true
    }
}

/// Async Trakt API v2 client supporting Device Code OAuth and scrobbling.
#[derive(Debug, Clone)]
pub struct TraktClient {
    http: Client,
    base_url: String,
    app_version: String,
}

impl Default for TraktClient {
    fn default() -> Self {
        Self::new()
    }
}

async fn http_status_error(resp: reqwest::Response, url: String) -> CoreError {
    let status = resp.status().as_u16();
    let body = read_limited_bytes(resp, 4096, &url)
        .await
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map(|s| {
            let trimmed = s.trim();
            let truncated: String = trimmed.chars().take(512).collect();
            truncated
        })
        .filter(|s| !s.is_empty());
    CoreError::HttpStatus { status, url, body }
}

impl TraktClient {
    pub fn new() -> Self {
        Self::with_base_url(DEFAULT_TRAKT_API_BASE)
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            http: build_hardened_client(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }

    /// Starts the Trakt Device Code OAuth flow (`POST /oauth/device/code`).
    pub async fn request_device_code(&self, client_id: &str) -> CoreResult<TraktDeviceCode> {
        let clean_id = client_id.trim();
        if clean_id.is_empty() {
            return Err(CoreError::Protocol("Trakt client_id cannot be empty".into()));
        }

        let url = format!("{}/oauth/device/code", self.base_url);
        let resp = self
            .http
            .post(&url)
            .timeout(TRAKT_HTTP_TIMEOUT)
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .header("trakt-api-version", TRAKT_API_VERSION)
            .header("trakt-api-key", clean_id)
            .json(&json!({ "client_id": clean_id }))
            .send()
            .await?;

        let status = resp.status();
        if !status.is_success() {
            return Err(http_status_error(resp, url).await);
        }
        let bytes = read_limited_bytes(resp, METADATA_API_MAX_RESPONSE_BYTES, &url).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    /// Polls `POST /oauth/device/token`, distinguishing `400` pending and `429` slow-down.
    pub async fn poll_device_token(
        &self,
        client_id: &str,
        client_secret: &str,
        device_code: &str,
    ) -> CoreResult<TraktTokenPollResult> {
        let clean_id = client_id.trim();
        let clean_secret = client_secret.trim();
        let clean_code = device_code.trim();
        if clean_id.is_empty() || clean_secret.is_empty() || clean_code.is_empty() {
            return Err(CoreError::Protocol(
                "Trakt client_id, client_secret, and device_code are required".into(),
            ));
        }

        let url = format!("{}/oauth/device/token", self.base_url);
        let resp = self
            .http
            .post(&url)
            .timeout(TRAKT_HTTP_TIMEOUT)
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .header("trakt-api-version", TRAKT_API_VERSION)
            .header("trakt-api-key", clean_id)
            .json(&json!({
                "code": clean_code,
                "client_id": clean_id,
                "client_secret": clean_secret
            }))
            .send()
            .await?;

        match resp.status().as_u16() {
            200..=299 => {
                let bytes =
                    read_limited_bytes(resp, METADATA_API_MAX_RESPONSE_BYTES, &url).await?;
                Ok(TraktTokenPollResult::Authorized(serde_json::from_slice(
                    &bytes,
                )?))
            }
            400 => Ok(TraktTokenPollResult::Pending),
            404 | 410 => Ok(TraktTokenPollResult::Expired),
            418 => Ok(TraktTokenPollResult::Denied),
            429 => Ok(TraktTokenPollResult::SlowDown),
            _ => Err(http_status_error(resp, url).await),
        }
    }

    /// Refreshes an expired Trakt access token (`POST /oauth/token`).
    pub async fn refresh_token(
        &self,
        client_id: &str,
        client_secret: &str,
        refresh_token: &str,
    ) -> CoreResult<TraktTokens> {
        let clean_id = client_id.trim();
        let clean_secret = client_secret.trim();
        let clean_refresh = refresh_token.trim();
        if clean_id.is_empty() || clean_secret.is_empty() || clean_refresh.is_empty() {
            return Err(CoreError::Protocol(
                "Trakt client_id, client_secret, and refresh_token are required".into(),
            ));
        }

        let url = format!("{}/oauth/token", self.base_url);
        let resp = self
            .http
            .post(&url)
            .timeout(TRAKT_HTTP_TIMEOUT)
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .header("trakt-api-version", TRAKT_API_VERSION)
            .header("trakt-api-key", clean_id)
            .json(&json!({
                "refresh_token": clean_refresh,
                "client_id": clean_id,
                "client_secret": clean_secret,
                "redirect_uri": "urn:ietf:wg:oauth:2.0:oob",
                "grant_type": "refresh_token"
            }))
            .send()
            .await?;

        let status = resp.status();
        if !status.is_success() {
            return Err(http_status_error(resp, url).await);
        }
        let bytes = read_limited_bytes(resp, METADATA_API_MAX_RESPONSE_BYTES, &url).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    /// Sends a playback scrobble event (`POST /scrobble/{start|pause|stop}`).
    pub async fn scrobble(
        &self,
        client_id: &str,
        access_token: &str,
        action: TraktScrobbleAction,
        item: &TraktScrobbleItem,
        progress: f64,
    ) -> CoreResult<Value> {
        let clean_id = client_id.trim();
        let clean_token = access_token.trim();
        if clean_id.is_empty() || clean_token.is_empty() {
            return Err(CoreError::Protocol(
                "Trakt client_id and access_token are required to scrobble".into(),
            ));
        }

        let pct = if progress.is_finite() {
            progress.clamp(0.0, 100.0)
        } else {
            0.0
        };

        let body = match item {
            TraktScrobbleItem::Movie { imdb_id } => json!({
                "movie": { "ids": { "imdb": imdb_id.trim() } },
                "progress": pct,
                "app_version": self.app_version,
            }),
            TraktScrobbleItem::Episode {
                show_imdb_id,
                season,
                episode,
            } => json!({
                "show": { "ids": { "imdb": show_imdb_id.trim() } },
                "episode": { "season": season, "number": episode },
                "progress": pct,
                "app_version": self.app_version,
            }),
        };

        let url = format!("{}/scrobble/{}", self.base_url, action.as_path_segment());
        self.authed_post_json(&url, clean_id, clean_token, &body).await
    }

    async fn authed_get_json<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        client_id: &str,
        access_token: &str,
        max_bytes: usize,
    ) -> CoreResult<T> {
        let clean_id = client_id.trim();
        let clean_token = access_token.trim();
        if clean_id.is_empty() || clean_token.is_empty() {
            return Err(CoreError::Protocol(
                "Trakt client_id and access_token are required".into(),
            ));
        }

        let resp = self
            .http
            .get(url)
            .timeout(TRAKT_HTTP_TIMEOUT)
            .header(ACCEPT, "application/json")
            .header("trakt-api-version", TRAKT_API_VERSION)
            .header("trakt-api-key", clean_id)
            .header(AUTHORIZATION, format!("Bearer {clean_token}"))
            .send()
            .await?;

        let status = resp.status();
        if !status.is_success() {
            return Err(http_status_error(resp, url.to_string()).await);
        }
        let bytes = read_limited_bytes(resp, max_bytes, url).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    async fn authed_post_json(
        &self,
        url: &str,
        client_id: &str,
        access_token: &str,
        body: &Value,
    ) -> CoreResult<Value> {
        let clean_id = client_id.trim();
        let clean_token = access_token.trim();
        if clean_id.is_empty() || clean_token.is_empty() {
            return Err(CoreError::Protocol(
                "Trakt client_id and access_token are required".into(),
            ));
        }

        let resp = self
            .http
            .post(url)
            .timeout(TRAKT_HTTP_TIMEOUT)
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .header("trakt-api-version", TRAKT_API_VERSION)
            .header("trakt-api-key", clean_id)
            .header(AUTHORIZATION, format!("Bearer {clean_token}"))
            .json(body)
            .send()
            .await?;

        let status = resp.status();
        if !status.is_success() {
            return Err(http_status_error(resp, url.to_string()).await);
        }
        if status == reqwest::StatusCode::NO_CONTENT {
            return Ok(json!({}));
        }
        let bytes = read_limited_bytes(resp, METADATA_API_MAX_RESPONSE_BYTES, url).await?;
        if bytes.iter().all(|b| b.is_ascii_whitespace()) {
            return Ok(json!({}));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub async fn get_watched_movies(
        &self,
        client_id: &str,
        access_token: &str,
    ) -> CoreResult<Vec<TraktWatchedMovie>> {
        let url = format!("{}/sync/watched/movies", self.base_url);
        self.authed_get_json(&url, client_id, access_token, ADDON_MAX_RESPONSE_BYTES)
            .await
    }

    pub async fn get_watched_shows(
        &self,
        client_id: &str,
        access_token: &str,
    ) -> CoreResult<Vec<TraktWatchedShow>> {
        let url = format!("{}/sync/watched/shows", self.base_url);
        self.authed_get_json(&url, client_id, access_token, ADDON_MAX_RESPONSE_BYTES)
            .await
    }

    pub async fn get_watchlist_movies(
        &self,
        client_id: &str,
        access_token: &str,
    ) -> CoreResult<Vec<TraktWatchlistItem>> {
        let url = format!("{}/sync/watchlist/movies", self.base_url);
        self.authed_get_json(&url, client_id, access_token, ADDON_MAX_RESPONSE_BYTES)
            .await
    }

    pub async fn get_watchlist_shows(
        &self,
        client_id: &str,
        access_token: &str,
    ) -> CoreResult<Vec<TraktWatchlistItem>> {
        let url = format!("{}/sync/watchlist/shows", self.base_url);
        self.authed_get_json(&url, client_id, access_token, ADDON_MAX_RESPONSE_BYTES)
            .await
    }

    /// Fetches related movies or shows from Trakt (`/movies/{id}/related` or `/shows/{id}/related`).
    pub async fn get_related(
        &self,
        client_id: &str,
        media_type: &str,
        imdb_id: &str,
        limit: usize,
    ) -> CoreResult<Vec<TraktMediaRef>> {
        let clean_id = client_id.trim();
        let clean_imdb = imdb_id.trim();
        if clean_id.is_empty()
            || !clean_imdb.starts_with("tt")
            || clean_imdb.len() <= 2
            || !clean_imdb[2..].chars().all(|c| c.is_ascii_digit())
        {
            return Ok(Vec::new());
        }
        let segment = if media_type.trim().eq_ignore_ascii_case("movie") {
            "movies"
        } else {
            "shows"
        };
        let clamped_limit = limit.clamp(1, 30);
        let url = format!("{}/{segment}/{clean_imdb}/related?limit={clamped_limit}", self.base_url);
        let resp = self
            .http
            .get(&url)
            .timeout(TRAKT_HTTP_TIMEOUT)
            .header(ACCEPT, "application/json")
            .header("trakt-api-version", TRAKT_API_VERSION)
            .header("trakt-api-key", clean_id)
            .send()
            .await?;

        let status = resp.status();
        if !status.is_success() {
            return Err(http_status_error(resp, url).await);
        }
        let bytes = read_limited_bytes(resp, ADDON_MAX_RESPONSE_BYTES, &url).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub async fn push_history(
        &self,
        client_id: &str,
        access_token: &str,
        payload: &TraktHistoryPush,
    ) -> CoreResult<Value> {
        let movies: Vec<Value> = payload
            .movies
            .iter()
            .map(|id| id.trim())
            .filter(|id| !id.is_empty())
            .map(|id| json!({ "ids": { "imdb": id } }))
            .collect();

        let shows: Vec<Value> = payload
            .shows
            .iter()
            .filter(|s| !s.imdb_id.trim().is_empty() && !s.episodes.is_empty())
            .map(|show| {
                let mut by_season: std::collections::BTreeMap<i32, Vec<Value>> =
                    std::collections::BTreeMap::new();
                for ep in &show.episodes {
                    by_season
                        .entry(ep.season)
                        .or_default()
                        .push(json!({ "number": ep.episode }));
                }
                let seasons: Vec<Value> = by_season
                    .into_iter()
                    .map(|(num, eps)| json!({ "number": num, "episodes": eps }))
                    .collect();
                json!({
                    "ids": { "imdb": show.imdb_id.trim() },
                    "seasons": seasons
                })
            })
            .collect();

        if movies.is_empty() && shows.is_empty() {
            return Ok(json!({ "added": { "movies": 0, "episodes": 0 } }));
        }

        let url = format!("{}/sync/history", self.base_url);
        self.authed_post_json(
            &url,
            client_id,
            access_token,
            &json!({ "movies": movies, "shows": shows }),
        )
        .await
    }

    pub async fn push_watchlist(
        &self,
        client_id: &str,
        access_token: &str,
        payload: &TraktWatchlistPush,
    ) -> CoreResult<Value> {
        let (body, is_empty) = build_watchlist_payload_json(payload);
        if is_empty {
            return Ok(json!({ "added": { "movies": 0, "shows": 0 } }));
        }

        let url = format!("{}/sync/watchlist", self.base_url);
        self.authed_post_json(&url, client_id, access_token, &body)
            .await
    }

    /// Removes movies and/or shows from the user's Trakt watchlist (`POST /sync/watchlist/remove`).
    pub async fn remove_watchlist(
        &self,
        client_id: &str,
        access_token: &str,
        payload: &TraktWatchlistPush,
    ) -> CoreResult<Value> {
        let (body, is_empty) = build_watchlist_payload_json(payload);
        if is_empty {
            return Ok(json!({ "deleted": { "movies": 0, "shows": 0 } }));
        }

        let url = format!("{}/sync/watchlist/remove", self.base_url);
        self.authed_post_json(&url, client_id, access_token, &body)
            .await
    }
}

fn build_watchlist_payload_json(payload: &TraktWatchlistPush) -> (Value, bool) {
    let movies: Vec<Value> = payload
        .movies
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
        .map(|id| json!({ "ids": { "imdb": id } }))
        .collect();
    let shows: Vec<Value> = payload
        .shows
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
        .map(|id| json!({ "ids": { "imdb": id } }))
        .collect();
    let is_empty = movies.is_empty() && shows.is_empty();
    (json!({ "movies": movies, "shows": shows }), is_empty)
}

/// Token bundle passed into `TraktScrobbleService` for refresh + scrobble orchestration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraktSessionTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at_epoch_sec: i64,
}

/// Result of a coordinated Trakt scrobble attempt, including any refreshed OAuth tokens to persist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraktScrobbleOutcome {
    pub sent: bool,
    pub refreshed_tokens: Option<TraktSessionTokens>,
}

/// Stateful service coordinating serialized Trakt OAuth token refresh and duplicate scrobble suppression.
pub struct TraktScrobbleService {
    client: TraktClient,
    deduplicator: tokio::sync::Mutex<ScrobbleDeduplicator>,
    refresh_lock: tokio::sync::Mutex<()>,
}

impl Default for TraktScrobbleService {
    fn default() -> Self {
        Self::new(TraktClient::new())
    }
}

impl TraktScrobbleService {
    pub fn new(client: TraktClient) -> Self {
        Self {
            client,
            deduplicator: tokio::sync::Mutex::new(ScrobbleDeduplicator::new()),
            refresh_lock: tokio::sync::Mutex::new(()),
        }
    }

    pub fn client(&self) -> &TraktClient {
        &self.client
    }

    /// Maps media descriptor fields to a `TraktScrobbleItem` if valid.
    pub fn build_scrobble_item(
        media_type: &str,
        imdb_id: &str,
        season: Option<i32>,
        episode: Option<i32>,
    ) -> Option<TraktScrobbleItem> {
        let clean_imdb = imdb_id.trim();
        if !clean_imdb.starts_with("tt")
            || clean_imdb.len() <= 2
            || !clean_imdb[2..].chars().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        if media_type.trim().eq_ignore_ascii_case("series")
            || media_type.trim().eq_ignore_ascii_case("anime")
            || (season.is_some() && episode.is_some())
        {
            match (season, episode) {
                (Some(s), Some(e)) => Some(TraktScrobbleItem::Episode {
                    show_imdb_id: clean_imdb.to_string(),
                    season: s,
                    episode: e,
                }),
                _ => None,
            }
        } else {
            Some(TraktScrobbleItem::Movie {
                imdb_id: clean_imdb.to_string(),
            })
        }
    }

    /// Refreshes Trakt OAuth tokens when near expiry (serialized to protect single-use refresh tokens).
    pub async fn ensure_valid_access_token(
        &self,
        client_id: &str,
        client_secret: &str,
        tokens: &TraktSessionTokens,
        now_sec: i64,
    ) -> CoreResult<(String, Option<TraktSessionTokens>)> {
        let _guard = self.refresh_lock.lock().await;
        let mut active_access = tokens.access_token.clone();
        let mut refreshed_tokens = None;

        if tokens.expires_at_epoch_sec > 0
            && now_sec >= tokens.expires_at_epoch_sec.saturating_sub(60)
            && !tokens.refresh_token.trim().is_empty()
        {
            let refreshed = self
                .client
                .refresh_token(client_id, client_secret, &tokens.refresh_token)
                .await?;
            let base_created = if refreshed.created_at > 0 {
                refreshed.created_at
            } else {
                now_sec
            };
            let expires_at = base_created.saturating_add(refreshed.expires_in);
            active_access = refreshed.access_token.clone();
            refreshed_tokens = Some(TraktSessionTokens {
                access_token: refreshed.access_token,
                refresh_token: refreshed.refresh_token,
                expires_at_epoch_sec: expires_at,
            });
        }

        Ok((active_access, refreshed_tokens))
    }

    /// Forces an OAuth token refresh (e.g. after a `401 Unauthorized` response).
    pub async fn force_refresh_access_token(
        &self,
        client_id: &str,
        client_secret: &str,
        refresh_token: &str,
        now_sec: i64,
    ) -> CoreResult<TraktSessionTokens> {
        let _guard = self.refresh_lock.lock().await;
        let refreshed = self
            .client
            .refresh_token(client_id, client_secret, refresh_token)
            .await?;
        let base_created = if refreshed.created_at > 0 {
            refreshed.created_at
        } else {
            now_sec
        };
        let expires_at = base_created.saturating_add(refreshed.expires_in);
        Ok(TraktSessionTokens {
            access_token: refreshed.access_token,
            refresh_token: refreshed.refresh_token,
            expires_at_epoch_sec: expires_at,
        })
    }

    /// Checks scrobble deduplication and dispatches scrobble, retrying once on HTTP 401 when a refresh token exists.
    #[allow(clippy::too_many_arguments)]
    pub async fn scrobble_with_refresh(
        &self,
        client_id: &str,
        client_secret: &str,
        tokens: &TraktSessionTokens,
        action: TraktScrobbleAction,
        item: &TraktScrobbleItem,
        progress: f64,
        now_sec: i64,
    ) -> CoreResult<TraktScrobbleOutcome> {
        let (mut active_access, mut refreshed_tokens) = self
            .ensure_valid_access_token(client_id, client_secret, tokens, now_sec)
            .await?;

        let now_ms = now_sec.saturating_mul(1000);
        let allowed = {
            let dedup = self.deduplicator.lock().await;
            dedup.can_send(action, item, progress, now_ms)
        };
        if !allowed {
            return Ok(TraktScrobbleOutcome {
                sent: false,
                refreshed_tokens,
            });
        }

        let send_res = self
            .client
            .scrobble(client_id, &active_access, action, item, progress)
            .await;

        if let Err(CoreError::HttpStatus { status: 401, .. }) = send_res {
            if refreshed_tokens.is_none() && !tokens.refresh_token.trim().is_empty() {
                match self
                    .force_refresh_access_token(
                        client_id,
                        client_secret,
                        &tokens.refresh_token,
                        now_sec,
                    )
                    .await
                {
                    Ok(new_tokens) => {
                        active_access = new_tokens.access_token.clone();
                        refreshed_tokens = Some(new_tokens);
                        self.client
                            .scrobble(client_id, &active_access, action, item, progress)
                            .await?;
                        self.deduplicator
                            .lock()
                            .await
                            .record_sent(action, item, progress, now_ms);
                        return Ok(TraktScrobbleOutcome {
                            sent: true,
                            refreshed_tokens,
                        });
                    }
                    Err(refresh_err) => {
                        tracing::warn!(
                            error = %refresh_err,
                            "Trakt token refresh after HTTP 401 failed"
                        );
                    }
                }
            }
        }

        send_res?;
        self.deduplicator
            .lock()
            .await
            .record_sent(action, item, progress, now_ms);

        Ok(TraktScrobbleOutcome {
            sent: true,
            refreshed_tokens,
        })
    }

    /// Removes movies and/or shows from the user's Trakt watchlist, refreshing expired tokens
    /// or retrying once on HTTP 401 when a refresh token is available.
    pub async fn remove_watchlist_with_refresh(
        &self,
        client_id: &str,
        client_secret: &str,
        tokens: &TraktSessionTokens,
        payload: &TraktWatchlistPush,
        now_sec: i64,
    ) -> CoreResult<(Value, Option<TraktSessionTokens>)> {
        let (mut active_access, mut refreshed_tokens) = self
            .ensure_valid_access_token(client_id, client_secret, tokens, now_sec)
            .await?;

        let send_res = self
            .client
            .remove_watchlist(client_id, &active_access, payload)
            .await;

        if let Err(CoreError::HttpStatus { status: 401, .. }) = send_res {
            if refreshed_tokens.is_none() && !tokens.refresh_token.trim().is_empty() {
                match self
                    .force_refresh_access_token(
                        client_id,
                        client_secret,
                        &tokens.refresh_token,
                        now_sec,
                    )
                    .await
                {
                    Ok(new_tokens) => {
                        active_access = new_tokens.access_token.clone();
                        refreshed_tokens = Some(new_tokens);
                        let resp = self
                            .client
                            .remove_watchlist(client_id, &active_access, payload)
                            .await?;
                        return Ok((resp, refreshed_tokens));
                    }
                    Err(refresh_err) => {
                        tracing::warn!(
                            error = %refresh_err,
                            "Trakt token refresh after HTTP 401 failed during watchlist removal"
                        );
                    }
                }
            }
        }

        let resp = send_res?;
        Ok((resp, refreshed_tokens))
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use axum::extract::Path;
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use serde_json::{json, Value};
    use tokio::net::TcpListener;
    use tokio::sync::Mutex;

    use super::{
        ScrobbleDeduplicator, TraktClient, TraktHistoryPush, TraktScrobbleAction,
        TraktScrobbleItem, TraktScrobbleService, TraktSessionTokens, TraktSyncEpisodeTarget,
        TraktSyncShowTarget, TraktTokenPollResult, TraktWatchlistPush,
    };

    #[derive(Default)]
    struct MockTraktState {
        poll_count: AtomicUsize,
        last_scrobble_path: Mutex<Option<String>>,
        last_scrobble_body: Mutex<Option<Value>>,
        last_auth_header: Mutex<Option<String>>,
        last_api_key: Mutex<Option<String>>,
        last_api_version: Mutex<Option<String>>,
        last_history_push: Mutex<Option<Value>>,
        last_watchlist_push: Mutex<Option<Value>>,
        last_watchlist_remove: Mutex<Option<Value>>,
    }

    async fn spawn_mock_trakt() -> (String, Arc<MockTraktState>) {
        let state = Arc::new(MockTraktState::default());
        let s_poll = Arc::clone(&state);
        let s_scrobble = Arc::clone(&state);
        let s_history_push = Arc::clone(&state);
        let s_watchlist_push = Arc::clone(&state);
        let s_watchlist_remove = Arc::clone(&state);

        let app = Router::new()
            .route(
                "/oauth/device/code",
                post(|| async {
                    Json(json!({
                        "device_code": "dev_123",
                        "user_code": "ABCD-1234",
                        "verification_url": "https://trakt.tv/activate",
                        "expires_in": 600,
                        "interval": 5
                    }))
                }),
            )
            .route(
                "/oauth/device/token",
                post(move || {
                    let s = Arc::clone(&s_poll);
                    async move {
                        let n = s.poll_count.fetch_add(1, Ordering::SeqCst);
                        match n {
                            0 => (StatusCode::BAD_REQUEST, Json(json!({ "error": "pending" })))
                                .into_response(),
                            1 => (StatusCode::TOO_MANY_REQUESTS, Json(json!({ "error": "slow" })))
                                .into_response(),
                            _ => (
                                StatusCode::OK,
                                Json(json!({
                                    "access_token": "tok_abc",
                                    "token_type": "bearer",
                                    "expires_in": 7776000,
                                    "refresh_token": "ref_xyz",
                                    "scope": "public",
                                    "created_at": 1700000000
                                })),
                            )
                                .into_response(),
                        }
                    }
                }),
            )
            .route(
                "/oauth/token",
                post(|| async {
                    Json(json!({
                        "access_token": "tok_refreshed",
                        "token_type": "bearer",
                        "expires_in": 7776000,
                        "refresh_token": "ref_new",
                        "scope": "public",
                        "created_at": 1700001000
                    }))
                }),
            )
            .route(
                "/scrobble/{action}",
                post(
                    move |Path(action): Path<String>, headers: HeaderMap, Json(body): Json<Value>| {
                        let s = Arc::clone(&s_scrobble);
                        async move {
                            *s.last_scrobble_path.lock().await = Some(action);
                            *s.last_scrobble_body.lock().await = Some(body);
                            *s.last_auth_header.lock().await = headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .map(ToOwned::to_owned);
                            *s.last_api_key.lock().await = headers
                                .get("trakt-api-key")
                                .and_then(|v| v.to_str().ok())
                                .map(ToOwned::to_owned);
                            *s.last_api_version.lock().await = headers
                                .get("trakt-api-version")
                                .and_then(|v| v.to_str().ok())
                                .map(ToOwned::to_owned);
                            Json(json!({ "id": 42, "action": "scrobble" }))
                        }
                    },
                ),
            )
            .route(
                "/sync/watched/movies",
                get(|| async {
                    Json(json!([
                        {
                            "last_watched_at": "2026-01-01T00:00:00Z",
                            "movie": { "title": "The Matrix", "year": 1999, "ids": { "imdb": "tt0133093" } }
                        }
                    ]))
                }),
            )
            .route(
                "/sync/watched/shows",
                get(|| async {
                    Json(json!([
                        {
                            "last_watched_at": "2026-01-02T00:00:00Z",
                            "show": { "title": "Dark", "year": 2017, "ids": { "imdb": "tt5753856" } },
                            "seasons": [
                                { "number": 1, "episodes": [{ "number": 1 }, { "number": 2 }] }
                            ]
                        }
                    ]))
                }),
            )
            .route(
                "/sync/watchlist/movies",
                get(|| async {
                    Json(json!([
                        {
                            "listed_at": "2026-01-03T00:00:00Z",
                            "movie": { "title": "Inception", "year": 2010, "ids": { "imdb": "tt1375666" } }
                        }
                    ]))
                }),
            )
            .route(
                "/sync/watchlist/shows",
                get(|| async {
                    Json(json!([
                        {
                            "listed_at": "2026-01-04T00:00:00Z",
                            "show": { "title": "Severance", "year": 2022, "ids": { "imdb": "tt11280740" } }
                        }
                    ]))
                }),
            )
            .route(
                "/sync/history",
                post(move |Json(body): Json<Value>| {
                    let s = Arc::clone(&s_history_push);
                    async move {
                        *s.last_history_push.lock().await = Some(body);
                        Json(json!({ "added": { "movies": 1, "episodes": 1 } }))
                    }
                }),
            )
            .route(
                "/sync/watchlist",
                post(move |Json(body): Json<Value>| {
                    let s = Arc::clone(&s_watchlist_push);
                    async move {
                        *s.last_watchlist_push.lock().await = Some(body);
                        Json(json!({ "added": { "movies": 1, "shows": 1 } }))
                    }
                }),
            )
            .route(
                "/sync/watchlist/remove",
                post(move |headers: HeaderMap, Json(body): Json<Value>| {
                    let s = Arc::clone(&s_watchlist_remove);
                    async move {
                        *s.last_auth_header.lock().await = headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .map(ToOwned::to_owned);
                        *s.last_watchlist_remove.lock().await = Some(body);
                        Json(json!({ "deleted": { "movies": 1, "shows": 1 } }))
                    }
                }),
            );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr: SocketAddr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        (format!("http://{addr}"), state)
    }

    #[tokio::test]
    async fn device_oauth_polling_and_scrobble_work_against_mock_server() {
        let (base_url, state) = spawn_mock_trakt().await;
        let client = TraktClient::with_base_url(base_url);

        let code = client.request_device_code("cid_1").await.unwrap();
        assert_eq!(code.user_code, "ABCD-1234");
        assert_eq!(code.verification_url, "https://trakt.tv/activate");

        assert_eq!(
            client
                .poll_device_token("cid_1", "sec_1", &code.device_code)
                .await
                .unwrap(),
            TraktTokenPollResult::Pending
        );
        assert_eq!(
            client
                .poll_device_token("cid_1", "sec_1", &code.device_code)
                .await
                .unwrap(),
            TraktTokenPollResult::SlowDown
        );
        let auth = client
            .poll_device_token("cid_1", "sec_1", &code.device_code)
            .await
            .unwrap();
        let TraktTokenPollResult::Authorized(tokens) = auth else {
            panic!("expected Authorized");
        };
        assert_eq!(tokens.access_token, "tok_abc");

        let refreshed = client
            .refresh_token("cid_1", "sec_1", &tokens.refresh_token)
            .await
            .unwrap();
        assert_eq!(refreshed.access_token, "tok_refreshed");

        client
            .scrobble(
                "cid_1",
                &refreshed.access_token,
                TraktScrobbleAction::Start,
                &TraktScrobbleItem::Episode {
                    show_imdb_id: "tt0944947".into(),
                    season: 1,
                    episode: 2,
                },
                14.5,
            )
            .await
            .unwrap();

        assert_eq!(
            state.last_scrobble_path.lock().await.as_deref(),
            Some("start")
        );
        assert_eq!(
            state.last_auth_header.lock().await.as_deref(),
            Some("Bearer tok_refreshed")
        );
        assert_eq!(state.last_api_key.lock().await.as_deref(), Some("cid_1"));
        assert_eq!(state.last_api_version.lock().await.as_deref(), Some("2"));
        let body = state.last_scrobble_body.lock().await.clone().unwrap();
        assert_eq!(body["show"]["ids"]["imdb"], "tt0944947");
        assert_eq!(body["episode"]["season"], 1);
        assert_eq!(body["episode"]["number"], 2);
        assert_eq!(body["progress"], 14.5);
    }

    #[test]
    fn scrobble_deduplicator_enforces_8s_and_1_5_percent_window() {
        let mut dedup = ScrobbleDeduplicator::new();
        let movie = TraktScrobbleItem::Movie {
            imdb_id: "tt0133093".into(),
        };

        assert!(dedup.should_send(TraktScrobbleAction::Start, &movie, 10.0, 10_000));
        // Duplicate within 8s and < 1.5% delta -> suppressed
        assert!(!dedup.should_send(TraktScrobbleAction::Start, &movie, 11.0, 15_000));
        // Same window, >= 1.5% delta -> allowed
        assert!(dedup.should_send(TraktScrobbleAction::Start, &movie, 12.6, 15_500));
        // Within 1.5% delta, >= 8s elapsed -> allowed
        assert!(dedup.should_send(TraktScrobbleAction::Start, &movie, 12.8, 24_000));
        // Different action (Start -> Stop) within 8s and 1.5% -> allowed
        assert!(dedup.should_send(TraktScrobbleAction::Stop, &movie, 12.9, 25_000));
    }

    #[tokio::test]
    async fn watched_and_watchlist_sync_endpoints_roundtrip_against_mock_server() {
        let (base_url, state) = spawn_mock_trakt().await;
        let client = TraktClient::with_base_url(base_url);

        let watched_movies = client.get_watched_movies("cid", "tok").await.unwrap();
        assert_eq!(watched_movies.len(), 1);
        assert_eq!(watched_movies[0].movie.ids.imdb.as_deref(), Some("tt0133093"));

        let watched_shows = client.get_watched_shows("cid", "tok").await.unwrap();
        assert_eq!(watched_shows.len(), 1);
        assert_eq!(watched_shows[0].seasons[0].episodes.len(), 2);

        let wl_movies = client.get_watchlist_movies("cid", "tok").await.unwrap();
        assert_eq!(wl_movies.len(), 1);
        assert_eq!(
            wl_movies[0].movie.as_ref().and_then(|m| m.ids.imdb.as_deref()),
            Some("tt1375666")
        );

        let wl_shows = client.get_watchlist_shows("cid", "tok").await.unwrap();
        assert_eq!(wl_shows.len(), 1);
        assert_eq!(
            wl_shows[0].show.as_ref().and_then(|s| s.ids.imdb.as_deref()),
            Some("tt11280740")
        );

        client
            .push_history(
                "cid",
                "tok",
                &TraktHistoryPush {
                    movies: vec!["tt0816692".into()],
                    shows: vec![TraktSyncShowTarget {
                        imdb_id: "tt0944947".into(),
                        episodes: vec![TraktSyncEpisodeTarget {
                            season: 1,
                            episode: 1,
                        }],
                    }],
                },
            )
            .await
            .unwrap();

        let pushed_hist = state.last_history_push.lock().await.clone().unwrap();
        assert_eq!(pushed_hist["movies"][0]["ids"]["imdb"], "tt0816692");
        assert_eq!(pushed_hist["shows"][0]["seasons"][0]["number"], 1);
        assert_eq!(pushed_hist["shows"][0]["seasons"][0]["episodes"][0]["number"], 1);

        client
            .push_watchlist(
                "cid",
                "tok",
                &TraktWatchlistPush {
                    movies: vec!["tt1375666".into()],
                    shows: vec!["tt11280740".into()],
                },
            )
            .await
            .unwrap();
        let pushed_wl = state.last_watchlist_push.lock().await.clone().unwrap();
        assert_eq!(pushed_wl["movies"][0]["ids"]["imdb"], "tt1375666");
        assert_eq!(pushed_wl["shows"][0]["ids"]["imdb"], "tt11280740");

        let empty_remove = client
            .remove_watchlist("cid", "tok", &TraktWatchlistPush::default())
            .await
            .unwrap();
        assert_eq!(empty_remove["deleted"]["movies"], 0);
        assert_eq!(empty_remove["deleted"]["shows"], 0);
        assert!(state.last_watchlist_remove.lock().await.is_none());

        let remove_resp = client
            .remove_watchlist(
                "cid",
                "tok",
                &TraktWatchlistPush {
                    movies: vec!["tt1375666".into()],
                    shows: vec!["tt11280740".into()],
                },
            )
            .await
            .unwrap();
        assert_eq!(remove_resp["deleted"]["movies"], 1);
        assert_eq!(remove_resp["deleted"]["shows"], 1);
        let removed_wl = state.last_watchlist_remove.lock().await.clone().unwrap();
        assert_eq!(removed_wl["movies"][0]["ids"]["imdb"], "tt1375666");
        assert_eq!(removed_wl["shows"][0]["ids"]["imdb"], "tt11280740");

        let service = TraktScrobbleService::new(client);
        let (svc_resp, refreshed) = service
            .remove_watchlist_with_refresh(
                "cid",
                "sec",
                &TraktSessionTokens {
                    access_token: "expired_tok".into(),
                    refresh_token: "ref_xyz".into(),
                    expires_at_epoch_sec: 1_700_000_000,
                },
                &TraktWatchlistPush {
                    movies: vec!["tt0133093".into()],
                    shows: vec![],
                },
                1_700_000_000,
            )
            .await
            .unwrap();
        assert_eq!(svc_resp["deleted"]["movies"], 1);
        assert_eq!(
            refreshed.as_ref().map(|t| t.access_token.as_str()),
            Some("tok_refreshed")
        );
        assert_eq!(
            state.last_auth_header.lock().await.as_deref(),
            Some("Bearer tok_refreshed")
        );
    }
}
