//! Platform-agnostic async JSON-RPC service core backing Nuvio Android TV (and testable on Windows).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use nuvio_core::addon::normalize_manifest_url;
use nuvio_core::{
    build_mood_rows, build_top_ten_picks, merge_skip_segments, pick_surprise_me,
    select_best_stream_index, AddonAggregator, AddonClient, AddonStreamGroup, AddonTarget,
    AniSkipClient, AutoSelectRules, CatalogResponse, HomeCatalogSummary, IntroDbClient, Manifest,
    MetaPreview, MetaResponse, SearchAddonGroup, SkipSegment, StreamItem, TraktClient,
    TraktHistoryPush, TraktScrobbleAction, TraktScrobbleService, TraktSessionTokens,
    TraktSyncEpisodeTarget, TraktSyncReport, TraktSyncShowTarget, TraktTokenPollResult,
    TraktWatchlistPush,
};
use nuvio_engine::{
    send_handoff_payload, DownloadEngine, DownloadTransferEvent, DownloadTransferRequest,
    EngineError, EngineResult, HandoffManager, HandoffPayload, ImageCacheResolver,
    LocalFileRangeSource, LocalHttpBridge, P2pStartRequest, TorrentEngine, WatchPartyManager,
    WatchPartySyncPayload, WatchPartyUiEvent,
};
use nuvio_storage::{
    export_backup, import_backup, AddonRepository, CachedStreamLink, ContentTrackPref,
    CreateOfflineDownloadInput, DownloadsRepository, ImageCacheEntryInput, ImageCacheRepository,
    InstalledAddon, InstalledAddonInput, LibraryItem, LibraryItemInput, LibraryRepository,
    LocalSearchEntry, LocalSearchRepository, MarkWatchedInput, NuvioBackupPayload,
    OfflineDownloadRecord, PlayerSettings, ProfileRecord, ProfileRepository, SettingsRepository,
    StorageDatabase, StreamLinkCacheRepository, TrackPreference, TraktAccountState,
    UpsertCachedStreamLink, UpsertContentTrackPref, UpsertWatchProgress, WatchProgressRepository,
    DOWNLOAD_STATUS_COMPLETED, DOWNLOAD_STATUS_DOWNLOADING, DOWNLOAD_STATUS_FAILED,
    DOWNLOAD_STATUS_PAUSED, DOWNLOAD_STATUS_QUEUED, PRIMARY_PROFILE_INDEX,
    STREAM_LINK_CACHE_TTL_MS,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::{mpsc, Mutex, RwLock};
use tokio::task::JoinSet;
use url::Url;

use crate::pair_server::{PairInputPayload, PairServerController};

const DEFAULT_CINEMETA_URL: &str = "https://v3-cinemeta.strem.io/manifest.json";
const MANIFEST_STALE_AFTER_MS: i64 = 6 * 60 * 60 * 1000;
const META_CATALOG_CACHE_TTL: Duration = Duration::from_secs(600);
const MAX_CACHE_ENTRIES: usize = 200;
const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
const DEFAULT_IMAGE_CACHE_MAX_BYTES: i64 = 200 * 1024 * 1024;
const LOCAL_MEDIA_VIDEO_EXTENSIONS: &[&str] =
    &[".mkv", ".mp4", ".webm", ".avi", ".mov", ".m4v", ".ts", ".m2ts"];

fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                // CGNAT 100.64.0.0/10
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0xC0) == 64)
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.to_ipv4_mapped().is_some_and(|v4| is_disallowed_ip(IpAddr::V4(v4)))
        }
    }
}

fn is_disallowed_host_literal(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return true;
    };
    let lower = host.trim().to_ascii_lowercase();
    if lower == "localhost"
        || lower.ends_with(".localhost")
        || lower == "metadata.google.internal"
        || lower.ends_with(".local")
    {
        return true;
    }
    let bare = lower
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(&lower);
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return is_disallowed_ip(ip);
    }
    false
}

async fn validate_public_image_url(parsed: &Url) -> EngineResult<()> {
    if (parsed.scheme() != "https" && parsed.scheme() != "http") || !parsed.has_host() {
        return Err(EngineError::Resolution(
            "image proxy only permits http(s) URLs".to_string(),
        ));
    }
    if is_disallowed_host_literal(parsed) {
        return Err(EngineError::Resolution(
            "image proxy rejected private or local host".to_string(),
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| EngineError::Resolution("image URL missing host".to_string()))?;
    let port = parsed.port_or_known_default().unwrap_or(80);
    let bare = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    if bare.parse::<IpAddr>().is_err() {
        let addrs = tokio::net::lookup_host((bare, port))
            .await
            .map_err(|e| EngineError::Resolution(format!("image host DNS lookup failed: {e}")))?;
        for addr in addrs {
            if is_disallowed_ip(addr.ip()) {
                return Err(EngineError::Resolution(
                    "image proxy rejected host resolving to private or local IP".to_string(),
                ));
            }
        }
    }
    Ok(())
}

fn insert_bounded_ttl_cache<V>(
    map: &mut HashMap<String, (Instant, V)>,
    key: String,
    value: V,
    ttl: Duration,
    max_entries: usize,
) {
    let now = Instant::now();
    if map.len() >= max_entries {
        map.retain(|_, (inserted_at, _)| inserted_at.elapsed() < ttl);
    }
    while map.len() >= max_entries {
        let oldest_key = map
            .iter()
            .min_by_key(|(_, (inserted_at, _))| *inserted_at)
            .map(|(k, _)| k.clone());
        let Some(k) = oldest_key else {
            break;
        };
        map.remove(&k);
    }
    map.insert(key, (now, value));
}

fn is_path_within_dir(path: &Path, base_dir: &Path) -> bool {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return false;
    }
    if let (Ok(canon_base), Ok(canon_path)) =
        (std::fs::canonicalize(base_dir), std::fs::canonicalize(path))
    {
        return canon_path.starts_with(&canon_base);
    }
    path.starts_with(base_dir)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileEventEnvelope {
    pub event: String,
    pub payload: Value,
}

fn hash_url_hex(url: &str) -> String {
    let mut h1: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x9e3779b97f4a7c15;
    for b in url.as_bytes() {
        h1 ^= *b as u64;
        h1 = h1.wrapping_mul(0x100000001b3);
        h2 ^= (*b as u64).wrapping_add(0x517cc1b727220a95);
        h2 = h2.wrapping_mul(0xbf58476d1ce4e5b9);
    }
    format!("{h1:016x}{h2:016x}")
}

fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn has_known_image_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47])
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
        || bytes.starts_with(b"GIF8")
}

fn infer_image_mime(bytes: &[u8], url: &str) -> String {
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        return "image/png".to_string();
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "image/jpeg".to_string();
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "image/webp".to_string();
    }
    if bytes.starts_with(b"GIF8") {
        return "image/gif".to_string();
    }
    let lower = url.to_ascii_lowercase();
    if lower.ends_with(".png") {
        "image/png".to_string()
    } else if lower.ends_with(".webp") {
        "image/webp".to_string()
    } else {
        "image/jpeg".to_string()
    }
}

struct DiskImageCacheResolver {
    repo: ImageCacheRepository,
    cache_dir: PathBuf,
    max_bytes: i64,
    http: reqwest::Client,
    in_flight: Mutex<HashMap<String, std::sync::Weak<Mutex<()>>>>,
}

impl DiskImageCacheResolver {
    fn new(db: StorageDatabase, cache_dir: PathBuf, max_bytes: i64) -> Self {
        let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("too many image redirects");
            }
            let next_url = attempt.url();
            if (next_url.scheme() != "http" && next_url.scheme() != "https")
                || is_disallowed_host_literal(next_url)
            {
                return attempt.error("image redirect blocked");
            }
            attempt.follow()
        });
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(15))
            .redirect(redirect_policy)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            repo: ImageCacheRepository::new(db),
            cache_dir,
            max_bytes: max_bytes.max(32 * 1024 * 1024),
            http,
            in_flight: Mutex::new(HashMap::new()),
        }
    }
}

#[async_trait]
impl ImageCacheResolver for DiskImageCacheResolver {
    async fn fetch_or_get_image(&self, url: &str) -> EngineResult<(Vec<u8>, String)> {
        let trimmed = url.trim();
        let parsed = Url::parse(trimmed)
            .map_err(|e| EngineError::Resolution(format!("invalid image URL: {e}")))?;
        validate_public_image_url(&parsed).await?;

        let key_lock = {
            let mut map = self.in_flight.lock().await;
            if map.len() > 256 {
                map.retain(|_, v| v.strong_count() > 0);
            }
            if let Some(existing) = map.get(trimmed).and_then(|w| w.upgrade()) {
                existing
            } else {
                let lock = Arc::new(Mutex::new(()));
                map.insert(trimmed.to_string(), Arc::downgrade(&lock));
                lock
            }
        };
        let _fetch_guard = key_lock.lock().await;

        if let Ok(Some(entry)) = self.repo.get_entry(trimmed).await {
            if let Ok(bytes) = tokio::fs::read(&entry.file_path).await {
                if !bytes.is_empty() {
                    let _ = self.repo.touch(trimmed, None).await;
                    let mime = infer_image_mime(&bytes, trimmed);
                    return Ok((bytes, mime));
                }
            }
        }

        let mut resp = self
            .http
            .get(parsed)
            .send()
            .await
            .map_err(|e| EngineError::Resolution(format!("image fetch failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(EngineError::Resolution(format!(
                "image upstream returned HTTP {}",
                resp.status().as_u16()
            )));
        }
        // Re-check final URL after any redirects.
        if is_disallowed_host_literal(resp.url()) {
            return Err(EngineError::Resolution(
                "image redirect target rejected".to_string(),
            ));
        }
        if let Some(len) = resp.content_length() {
            if len > MAX_IMAGE_BYTES as u64 {
                return Err(EngineError::Resolution(
                    "image exceeds 10 MiB cap".to_string(),
                ));
            }
        }
        let mime_hint = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.split(';').next().unwrap_or("").trim().to_string());
        if let Some(ref ct) = mime_hint {
            let lower = ct.to_ascii_lowercase();
            let is_image_ct = lower.starts_with("image/");
            let is_octet =
                lower == "application/octet-stream" || lower == "binary/octet-stream";
            if !is_image_ct && !is_octet {
                return Err(EngineError::Resolution(format!(
                    "unexpected non-image content-type: {ct}"
                )));
            }
        }
        let initial_cap = resp
            .content_length()
            .and_then(|n| usize::try_from(n).ok())
            .map(|n| n.min(MAX_IMAGE_BYTES))
            .unwrap_or(0);
        let mut vec_bytes = Vec::with_capacity(initial_cap);
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| EngineError::Resolution(format!("image body read failed: {e}")))?
        {
            if vec_bytes.len().saturating_add(chunk.len()) > MAX_IMAGE_BYTES {
                return Err(EngineError::Resolution(
                    "image payload exceeds 10 MiB cap".to_string(),
                ));
            }
            vec_bytes.extend_from_slice(&chunk);
        }
        if vec_bytes.is_empty() {
            return Err(EngineError::Resolution("invalid image payload size".to_string()));
        }
        let lower_hint = mime_hint.as_deref().map(str::to_ascii_lowercase);
        if !matches!(lower_hint.as_deref(), Some(s) if s.starts_with("image/"))
            && !has_known_image_magic(&vec_bytes)
        {
            return Err(EngineError::Resolution(
                "response body is not a recognized image format".to_string(),
            ));
        }
        let mime = mime_hint
            .filter(|s| s.to_ascii_lowercase().starts_with("image/"))
            .unwrap_or_else(|| infer_image_mime(&vec_bytes, trimmed));

        let file_path = self.cache_dir.join(format!("{}.img", hash_url_hex(trimmed)));
        if tokio::fs::create_dir_all(&self.cache_dir).await.is_ok()
            && tokio::fs::write(&file_path, &vec_bytes).await.is_ok()
        {
            if let Ok(evicted) = self
                .repo
                .record_access(
                    ImageCacheEntryInput {
                        url: trimmed.to_string(),
                        file_path: file_path.to_string_lossy().into_owned(),
                        size_bytes: vec_bytes.len() as i64,
                        last_accessed_epoch_ms: None,
                    },
                    self.max_bytes,
                )
                .await
            {
                for stale_url in evicted {
                    if stale_url == trimmed {
                        continue;
                    }
                    let stale_path = self
                        .cache_dir
                        .join(format!("{}.img", hash_url_hex(&stale_url)));
                    let _ = tokio::fs::remove_file(stale_path).await;
                }
            }
        }
        Ok((vec_bytes, mime))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddonWithManifest {
    pub addon: InstalledAddon,
    pub manifest: Option<Manifest>,
    #[serde(default)]
    pub home_catalogs: Vec<HomeCatalogSummary>,
    pub error: Option<String>,
}

impl AddonWithManifest {
    fn from_manifest(addon: InstalledAddon, manifest: Manifest) -> Self {
        let home_catalogs = manifest.home_catalogs();
        Self {
            addon,
            manifest: Some(manifest),
            home_catalogs,
            error: None,
        }
    }

    fn from_error(addon: InstalledAddon, error: String) -> Self {
        Self {
            addon,
            manifest: None,
            home_catalogs: Vec::new(),
            error: Some(error),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BootstrapPayload {
    pub active_profile: ProfileRecord,
    pub profiles: Vec<ProfileRecord>,
    pub addons: Vec<AddonWithManifest>,
    pub continue_watching: Vec<nuvio_storage::WatchProgressEntry>,
    pub watched_keys: Vec<String>,
    pub library_items: Vec<LibraryItem>,
    pub settings: PlayerSettings,
    pub trakt_connected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct P2pStartResponse {
    pub session_id: String,
    pub stream_url: String,
    pub info_hash: String,
    pub file_name: String,
    pub file_len: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalMediaPlayResult {
    pub session_id: String,
    pub stream_url: String,
    pub file_name: String,
    pub parsed_title: String,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarEpisodeItem {
    pub content_id: String,
    pub content_type: String,
    pub series_title: String,
    pub series_poster: Option<String>,
    pub video_id: String,
    pub episode_title: String,
    pub season_number: i32,
    pub episode_number: i32,
    pub thumbnail: Option<String>,
    pub released_iso: String,
    pub released_epoch_ms: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadsSnapshotDto {
    pub items: Vec<OfflineDownloadRecord>,
    pub total_disk_bytes: u64,
    pub downloads_dir: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartDownloadInput {
    pub content_id: String,
    pub content_type: String,
    pub video_id: String,
    pub title: String,
    pub episode_title: Option<String>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub url: Option<String>,
    pub headers: Option<HashMap<String, String>>,
    pub info_hash: Option<String>,
    pub file_idx: Option<i32>,
    pub file_must_include: Option<String>,
    pub sources: Option<Vec<String>>,
    pub suggested_file_name: Option<String>,
    pub total_bytes: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraktStatusResponse {
    pub connected: bool,
    pub client_id: String,
    pub has_client_secret: bool,
    pub expires_at_epoch_sec: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraktDevicePollResponse {
    pub status: String,
    pub expires_at_epoch_sec: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AutoSelectRequest {
    streams: Vec<StreamItem>,
    #[serde(default)]
    rules: AutoSelectRules,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibraryToggleResult {
    pub saved: bool,
    pub item: Option<LibraryItem>,
}

pub struct MobileCoreState {
    pub db: StorageDatabase,
    pub addon_client: AddonClient,
    pub addon_aggregator: AddonAggregator,
    pub introdb_client: IntroDbClient,
    pub aniskip_client: AniSkipClient,
    pub trakt_service: Arc<TraktScrobbleService>,
    pub manifest_cache: Arc<RwLock<HashMap<String, Manifest>>>,
    pub meta_cache: RwLock<HashMap<String, (Instant, MetaResponse)>>,
    pub catalog_cache: RwLock<HashMap<String, (Instant, CatalogResponse)>>,
    pub bootstrap_lock: Mutex<()>,
    pub torrent_cache_dir: RwLock<PathBuf>,
    pub downloads_dir: RwLock<PathBuf>,
    pub bridge: Arc<LocalHttpBridge>,
    pub p2p_engine: Mutex<Option<Arc<TorrentEngine>>>,
    pub download_engine: DownloadEngine,
    pub watch_party: WatchPartyManager,
    pub handoff: HandoffManager,
    pub handoff_tx: mpsc::UnboundedSender<HandoffPayload>,
    pub pair_server: PairServerController,
    pub pair_tx: mpsc::UnboundedSender<PairInputPayload>,
    pub event_tx: mpsc::UnboundedSender<MobileEventEnvelope>,
}

impl MobileCoreState {
    pub async fn initialize(
        db_path: impl AsRef<Path>,
        cache_dir: impl AsRef<Path>,
        downloads_dir: impl AsRef<Path>,
        image_cache_max_bytes: Option<i64>,
        event_tx: mpsc::UnboundedSender<MobileEventEnvelope>,
    ) -> Result<Arc<Self>, String> {
        let db = StorageDatabase::open(db_path.as_ref())
            .await
            .map_err(|e| format!("failed to open SQLite database: {e}"))?;
        let _ = DownloadsRepository::new(db.clone())
            .mark_interrupted_as_paused()
            .await;

        let cache_root = cache_dir.as_ref();
        let image_cache_dir = cache_root.join("images");
        let torrent_cache_dir = cache_root.join("torrents");
        let resolver = Arc::new(DiskImageCacheResolver::new(
            db.clone(),
            image_cache_dir,
            image_cache_max_bytes.unwrap_or(DEFAULT_IMAGE_CACHE_MAX_BYTES),
        ));
        let bridge = Arc::new(
            LocalHttpBridge::start_with_resolver(None, Some(resolver))
                .await
                .map_err(|e| format!("failed to start local HTTP bridge: {e}"))?,
        );

        let (download_engine, mut dl_rx) = DownloadEngine::new();
        let (watch_party, mut wp_rx) = WatchPartyManager::new();
        let (handoff_tx, mut handoff_rx) = mpsc::unbounded_channel();
        let (pair_tx, mut pair_rx) = mpsc::unbounded_channel();
        let addon_client = AddonClient::new();

        let state = Arc::new(Self {
            db: db.clone(),
            addon_aggregator: AddonAggregator::new(addon_client.clone()),
            addon_client,
            introdb_client: IntroDbClient::new(),
            aniskip_client: AniSkipClient::new(),
            trakt_service: Arc::new(TraktScrobbleService::new(TraktClient::new())),
            manifest_cache: Arc::new(RwLock::new(HashMap::new())),
            meta_cache: RwLock::new(HashMap::new()),
            catalog_cache: RwLock::new(HashMap::new()),
            bootstrap_lock: Mutex::new(()),
            torrent_cache_dir: RwLock::new(torrent_cache_dir),
            downloads_dir: RwLock::new(downloads_dir.as_ref().to_path_buf()),
            bridge,
            p2p_engine: Mutex::new(None),
            download_engine,
            watch_party,
            handoff: HandoffManager::default(),
            handoff_tx,
            pair_server: PairServerController::default(),
            pair_tx,
            event_tx: event_tx.clone(),
        });

        let ho_ev_tx = event_tx.clone();
        tokio::spawn(async move {
            while let Some(payload) = handoff_rx.recv().await {
                if let Ok(val) = serde_json::to_value(&payload) {
                    let _ = ho_ev_tx.send(MobileEventEnvelope {
                        event: "nuvio://handoff-received".to_string(),
                        payload: val,
                    });
                }
            }
        });

        let dl_tx = event_tx.clone();
        let dl_db = db.clone();
        tokio::spawn(async move {
            let repo = DownloadsRepository::new(dl_db);
            while let Some(ev) = dl_rx.recv().await {
                let updated = match ev {
                    DownloadTransferEvent::Started {
                        id,
                        total_bytes,
                        file_name,
                    } => repo
                        .update_state(
                            id,
                            DOWNLOAD_STATUS_DOWNLOADING,
                            None,
                            total_bytes.map(|v| v as i64),
                            None,
                            file_name,
                            None,
                        )
                        .await
                        .ok()
                        .flatten(),
                    DownloadTransferEvent::Progress {
                        id,
                        bytes_downloaded,
                        total_bytes,
                    } => repo
                        .update_progress(
                            id,
                            bytes_downloaded as i64,
                            total_bytes.map(|v| v as i64),
                        )
                        .await
                        .ok()
                        .flatten(),
                    DownloadTransferEvent::Paused {
                        id,
                        bytes_downloaded,
                        total_bytes,
                    } => repo
                        .update_state(
                            id,
                            DOWNLOAD_STATUS_PAUSED,
                            Some(bytes_downloaded as i64),
                            total_bytes.map(|v| v as i64),
                            None,
                            None,
                            None,
                        )
                        .await
                        .ok()
                        .flatten(),
                    DownloadTransferEvent::Completed {
                        id,
                        bytes_downloaded,
                        total_bytes,
                    } => repo
                        .update_state(
                            id,
                            DOWNLOAD_STATUS_COMPLETED,
                            Some(bytes_downloaded as i64),
                            total_bytes.map(|v| v as i64),
                            None,
                            None,
                            None,
                        )
                        .await
                        .ok()
                        .flatten(),
                    DownloadTransferEvent::Failed {
                        id,
                        bytes_downloaded,
                        total_bytes,
                        error,
                    } => repo
                        .update_state(
                            id,
                            DOWNLOAD_STATUS_FAILED,
                            Some(bytes_downloaded as i64),
                            total_bytes.map(|v| v as i64),
                            None,
                            None,
                            Some(error),
                        )
                        .await
                        .ok()
                        .flatten(),
                };
                if let Some(rec) = updated {
                    if let Ok(payload) = serde_json::to_value(&rec) {
                        let _ = dl_tx.send(MobileEventEnvelope {
                            event: "nuvio://downloads-updated".to_string(),
                            payload,
                        });
                    }
                }
            }
        });

        let wp_tx = event_tx.clone();
        tokio::spawn(async move {
            while let Some(ev) = wp_rx.recv().await {
                if let Ok(payload) = serde_json::to_value::<WatchPartyUiEvent>(ev) {
                    let _ = wp_tx.send(MobileEventEnvelope {
                        event: "nuvio://watch-party".to_string(),
                        payload,
                    });
                }
            }
        });

        let pr_tx = event_tx;
        tokio::spawn(async move {
            while let Some(ev) = pair_rx.recv().await {
                if let Ok(payload) = serde_json::to_value(&ev) {
                    let _ = pr_tx.send(MobileEventEnvelope {
                        event: "nuvio://pair-input".to_string(),
                        payload,
                    });
                }
            }
        });

        Ok(state)
    }

    pub async fn shutdown(&self) {
        self.pair_server.stop().await;
        self.handoff.stop_receiver().await;
        self.download_engine.cancel_all().await;
        self.watch_party.leave().await;
        if let Some(engine) = self.p2p_engine.lock().await.as_ref() {
            let _ = engine.stop_all().await;
        }
    }

    async fn active_profile_index(&self) -> Result<i32, String> {
        ProfileRepository::new(self.db.clone())
            .get_active_profile()
            .await
            .map(|p| p.profile_index)
            .map_err(|e| e.to_string())
    }

    async fn effective_addon_profile_index(&self) -> Result<i32, String> {
        let p = ProfileRepository::new(self.db.clone())
            .get_active_profile()
            .await
            .map_err(|e| e.to_string())?;
        Ok(if p.uses_primary_addons {
            PRIMARY_PROFILE_INDEX
        } else {
            p.profile_index
        })
    }

    async fn get_or_fetch_manifest(&self, manifest_url: &str) -> Result<Manifest, String> {
        if let Some(cached) = self.manifest_cache.read().await.get(manifest_url).cloned() {
            return Ok(cached);
        }
        let addon_repo = AddonRepository::new(self.db.clone());
        if let Ok(Some(row)) = addon_repo.get_cached_manifest(manifest_url).await {
            if let Ok(manifest) = serde_json::from_str::<Manifest>(&row.manifest_json) {
                self.manifest_cache
                    .write()
                    .await
                    .insert(manifest_url.to_string(), manifest.clone());
                return Ok(manifest);
            }
        }
        let manifest = self
            .addon_client
            .fetch_manifest(manifest_url, false)
            .await
            .map_err(|e| e.to_string())?;
        if let Ok(manifest_json) = serde_json::to_string(&manifest) {
            let _ = addon_repo
                .upsert_cached_manifest(manifest_url, &manifest_json, now_epoch_ms())
                .await;
        }
        self.manifest_cache
            .write()
            .await
            .insert(manifest_url.to_string(), manifest.clone());
        Ok(manifest)
    }

    async fn resolve_addon_targets(&self, profile_index: i32) -> Result<Vec<AddonTarget>, String> {
        let addon_repo = AddonRepository::new(self.db.clone());
        let installed = addon_repo
            .list_addons(profile_index)
            .await
            .map_err(|e| e.to_string())?;
        let enabled: Vec<_> = installed.into_iter().filter(|a| a.enabled).collect();
        let cached_snapshot: HashMap<String, Manifest> = self.manifest_cache.read().await.clone();
        let mut join_set = JoinSet::new();
        for addon in enabled {
            let url = addon.manifest_url;
            let sort_order = addon.sort_order;
            let cached = cached_snapshot.get(&url).cloned();
            let client = self.addon_client.clone();
            let repo = addon_repo.clone();
            join_set.spawn(async move {
                let (manifest, fetched_fresh) = if let Some(m) = cached {
                    (Some(m), false)
                } else if let Some(m) = repo
                    .get_cached_manifest(&url)
                    .await
                    .ok()
                    .flatten()
                    .and_then(|row| serde_json::from_str::<Manifest>(&row.manifest_json).ok())
                {
                    (Some(m), false)
                } else {
                    (client.fetch_manifest(&url, false).await.ok(), true)
                };
                if fetched_fresh {
                    if let Some(ref m) = manifest {
                        if let Ok(manifest_json) = serde_json::to_string(m) {
                            let _ = repo
                                .upsert_cached_manifest(&url, &manifest_json, now_epoch_ms())
                                .await;
                        }
                    }
                }
                (sort_order, url, manifest)
            });
        }
        let mut resolved: Vec<(i32, String, Manifest)> = Vec::new();
        while let Some(res) = join_set.join_next().await {
            if let Ok((sort_order, url, Some(manifest))) = res {
                resolved.push((sort_order, url, manifest));
            }
        }
        resolved.sort_by_key(|(sort_order, _, _)| *sort_order);
        let mut out = Vec::with_capacity(resolved.len());
        let mut write_cache = self.manifest_cache.write().await;
        for (sort_order, url, manifest) in resolved {
            write_cache.insert(url.clone(), manifest.clone());
            out.push(AddonTarget {
                manifest_url: url,
                manifest,
                sort_order,
            });
        }
        Ok(out)
    }

    async fn ensure_p2p_engine(&self) -> Result<Arc<TorrentEngine>, String> {
        let mut guard = self.p2p_engine.lock().await;
        if let Some(ref existing) = *guard {
            return Ok(Arc::clone(existing));
        }
        let cache_dir = self.torrent_cache_dir.read().await.clone();
        let engine = Arc::new(TorrentEngine::new(&cache_dir).await.map_err(|e| e.to_string())?);
        self.bridge.attach_torrent_engine(Arc::clone(&engine)).await;
        *guard = Some(Arc::clone(&engine));
        Ok(engine)
    }

    async fn build_bootstrap_payload(&self, force_refresh: bool) -> Result<BootstrapPayload, String> {
        let _guard = self.bootstrap_lock.lock().await;
        let profile_repo = ProfileRepository::new(self.db.clone());
        let addon_repo = AddonRepository::new(self.db.clone());
        let wp_repo = WatchProgressRepository::new(self.db.clone());
        let lib_repo = LibraryRepository::new(self.db.clone());
        let settings_repo = SettingsRepository::new(self.db.clone());

        let active_profile = profile_repo
            .get_active_profile()
            .await
            .map_err(|e| e.to_string())?;
        let profiles = profile_repo
            .list_profiles()
            .await
            .map_err(|e| e.to_string())?;

        let addon_profile_id = if active_profile.uses_primary_addons {
            PRIMARY_PROFILE_INDEX
        } else {
            active_profile.profile_index
        };
        let mut installed = addon_repo
            .list_addons(addon_profile_id)
            .await
            .map_err(|e| e.to_string())?;
        if installed.is_empty() && addon_profile_id == PRIMARY_PROFILE_INDEX {
            let seeded = addon_repo
                .upsert_addon(
                    PRIMARY_PROFILE_INDEX,
                    InstalledAddonInput {
                        manifest_url: DEFAULT_CINEMETA_URL.to_string(),
                        enabled: true,
                        sort_order: 0,
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
            installed.push(seeded);
        }

        let now_ms = now_epoch_ms();
        let cached_manifests = if force_refresh {
            HashMap::new()
        } else {
            self.manifest_cache.read().await.clone()
        };
        let mut manifest_tasks = JoinSet::new();
        for (idx, entry) in installed.iter().cloned().enumerate() {
            let mem_cached = cached_manifests.get(&entry.manifest_url).cloned();
            let client = self.addon_client.clone();
            let repo = addon_repo.clone();
            manifest_tasks.spawn(async move {
                if !force_refresh {
                    let sqlite_row = repo
                        .get_cached_manifest(&entry.manifest_url)
                        .await
                        .ok()
                        .flatten();
                    let is_stale = sqlite_row.as_ref().is_some_and(|row| {
                        now_ms.saturating_sub(row.updated_at_epoch_ms) > MANIFEST_STALE_AFTER_MS
                    });

                    if let Some(manifest) = mem_cached {
                        return (idx, entry, Ok(manifest), is_stale, false);
                    }
                    if let Some(row) = sqlite_row {
                        if let Ok(manifest) = serde_json::from_str::<Manifest>(&row.manifest_json) {
                            return (idx, entry, Ok(manifest), is_stale, false);
                        }
                    }
                }
                let res = client
                    .fetch_manifest(&entry.manifest_url, force_refresh)
                    .await
                    .map_err(|e| e.to_string());
                (idx, entry, res, false, true)
            });
        }
        let mut ordered: Vec<Option<AddonWithManifest>> = vec![None; installed.len()];
        let mut stale_urls: Vec<String> = Vec::new();
        while let Some(joined) = manifest_tasks.join_next().await {
            if let Ok((idx, addon, res, is_stale, fetched_fresh)) = joined {
                let item = match res {
                    Ok(manifest) => {
                        if fetched_fresh {
                            if let Ok(manifest_json) = serde_json::to_string(&manifest) {
                                let _ = addon_repo
                                    .upsert_cached_manifest(
                                        &addon.manifest_url,
                                        &manifest_json,
                                        now_epoch_ms(),
                                    )
                                    .await;
                            }
                        } else if is_stale {
                            stale_urls.push(addon.manifest_url.clone());
                        }
                        self.manifest_cache
                            .write()
                            .await
                            .insert(addon.manifest_url.clone(), manifest.clone());
                        AddonWithManifest::from_manifest(addon, manifest)
                    }
                    Err(err) => AddonWithManifest::from_error(addon, err),
                };
                if idx < ordered.len() {
                    ordered[idx] = Some(item);
                }
            }
        }
        if !stale_urls.is_empty() {
            let client = self.addon_client.clone();
            let db = self.db.clone();
            let mem_cache = Arc::clone(&self.manifest_cache);
            tokio::spawn(async move {
                let repo = AddonRepository::new(db);
                for url in stale_urls {
                    if let Ok(manifest) = client.fetch_manifest(&url, true).await {
                        if let Ok(manifest_json) = serde_json::to_string(&manifest) {
                            let _ = repo
                                .upsert_cached_manifest(&url, &manifest_json, now_epoch_ms())
                                .await;
                        }
                        mem_cache.write().await.insert(url, manifest);
                    }
                }
            });
        }

        let continue_watching = wp_repo
            .list_continue_watching(active_profile.profile_index)
            .await
            .map_err(|e| e.to_string())?;
        let watched_keys = wp_repo
            .list_watched_keys(active_profile.profile_index)
            .await
            .map_err(|e| e.to_string())?;
        let library_items = lib_repo
            .list_items(active_profile.profile_index)
            .await
            .map_err(|e| e.to_string())?;
        let settings = settings_repo
            .get_typed_player_settings(active_profile.profile_index)
            .await
            .map_err(|e| e.to_string())?;
        let trakt_account = settings_repo
            .get_trakt_account(active_profile.profile_index)
            .await
            .map_err(|e| e.to_string())?;

        let mut entries_to_index: Vec<LocalSearchEntry> = Vec::with_capacity(
            library_items.len().saturating_add(continue_watching.len()),
        );
        for item in &library_items {
            entries_to_index.push(LocalSearchEntry {
                media_type: item.content_type.clone(),
                content_id: item.content_id.clone(),
                name: item.name.clone(),
                poster: item.poster.clone(),
                release_info: item.release_info.clone(),
                source_kind: "library".to_string(),
            });
        }
        for cw in &continue_watching {
            entries_to_index.push(LocalSearchEntry {
                media_type: cw.content_type.clone(),
                content_id: cw.content_id.clone(),
                name: cw.title.clone(),
                poster: cw.poster.clone(),
                release_info: None,
                source_kind: "history".to_string(),
            });
        }
        if !entries_to_index.is_empty() {
            let db_idx = self.db.clone();
            let pid = active_profile.profile_index;
            tokio::spawn(async move {
                let _ = LocalSearchRepository::new(db_idx)
                    .upsert_batch(pid, entries_to_index)
                    .await;
            });
        }

        Ok(BootstrapPayload {
            active_profile,
            profiles,
            addons: ordered.into_iter().flatten().collect(),
            continue_watching,
            watched_keys,
            library_items,
            settings,
            trakt_connected: trakt_account.connected && !trakt_account.access_token.trim().is_empty(),
        })
    }

    pub async fn dispatch(&self, command: &str, args: Value) -> Result<Value, String> {
        match command {
            "bootstrap_app" => {
                let force_refresh = arg_bool(&args, "forceRefresh").unwrap_or(false);
                to_json(self.build_bootstrap_payload(force_refresh).await?)
            }
            "profile_switch" => {
                let profile_index = arg_i32(&args, "profileIndex")?;
                ProfileRepository::new(self.db.clone())
                    .set_active_profile(profile_index)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(self.build_bootstrap_payload(false).await?)
            }
            "profile_create" => {
                let name = arg_str(&args, "name")?;
                let uses_primary_addons = arg_bool(&args, "usesPrimaryAddons").unwrap_or(true);
                ProfileRepository::new(self.db.clone())
                    .create_profile(nuvio_storage::CreateProfileInput {
                        profile_index: None,
                        name,
                        avatar_color_hex: None,
                        avatar_id: None,
                        avatar_url: None,
                        uses_primary_addons,
                        pin_enabled: false,
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(self.build_bootstrap_payload(false).await?)
            }
            "profile_delete" => {
                let profile_index = arg_i32(&args, "profileIndex")?;
                ProfileRepository::new(self.db.clone())
                    .delete_profile(profile_index)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(self.build_bootstrap_payload(false).await?)
            }
            "addon_install" => {
                let url = arg_str(&args, "url")?;
                let manifest_url = normalize_manifest_url(&url)
                    .map_err(|e| e.to_string())?
                    .to_string();
                let manifest = self
                    .addon_client
                    .fetch_manifest(&manifest_url, true)
                    .await
                    .map_err(|e| e.to_string())?;
                let profile_index = self.effective_addon_profile_index().await?;
                let repo = AddonRepository::new(self.db.clone());
                let existing = repo.list_addons(profile_index).await.map_err(|e| e.to_string())?;
                let next_order = existing
                    .iter()
                    .find(|a| a.manifest_url == manifest_url)
                    .map(|a| a.sort_order)
                    .unwrap_or_else(|| existing.iter().map(|a| a.sort_order).max().map(|m| m + 1).unwrap_or(0));
                let addon = repo
                    .upsert_addon(
                        profile_index,
                        InstalledAddonInput {
                            manifest_url: manifest_url.clone(),
                            enabled: true,
                            sort_order: next_order,
                        },
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                if let Ok(manifest_json) = serde_json::to_string(&manifest) {
                    let _ = repo
                        .upsert_cached_manifest(&manifest_url, &manifest_json, now_epoch_ms())
                        .await;
                }
                self.manifest_cache
                    .write()
                    .await
                    .insert(manifest_url, manifest.clone());
                to_json(AddonWithManifest::from_manifest(addon, manifest))
            }
            "addon_toggle" => {
                let url = arg_str(&args, "url")?;
                let enabled = arg_bool(&args, "enabled").unwrap_or(true);
                let profile_index = self.effective_addon_profile_index().await?;
                let ok = AddonRepository::new(self.db.clone())
                    .set_addon_enabled(profile_index, &url, enabled)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(ok)
            }
            "addon_remove" => {
                let url = arg_str(&args, "url")?;
                let profile_index = self.effective_addon_profile_index().await?;
                let ok = AddonRepository::new(self.db.clone())
                    .remove_addon(profile_index, &url)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(ok)
            }
            "addon_reorder" => {
                let ordered_urls: Vec<String> = parse_field(&args, "orderedUrls")?;
                let profile_index = self.effective_addon_profile_index().await?;
                let repo = AddonRepository::new(self.db.clone());
                repo.reorder_addons(profile_index, &ordered_urls)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(repo.list_addons(profile_index).await.map_err(|e| e.to_string())?)
            }
            "catalog_fetch" => {
                let manifest_url = arg_str(&args, "manifestUrl")?;
                let media_type = arg_str(&args, "mediaType")?;
                let catalog_id = arg_str(&args, "catalogId")?;
                let search = arg_opt_str(&args, "search");
                let genre = arg_opt_str(&args, "genre");
                let skip = args.get("skip").and_then(Value::as_u64).map(|v| v as usize);
                let cache_key = format!(
                    "{}|{}|{}|{}|{}|{}",
                    manifest_url,
                    media_type,
                    catalog_id,
                    search.as_deref().unwrap_or(""),
                    genre.as_deref().unwrap_or(""),
                    skip.unwrap_or(0)
                );
                if let Some((at, cached)) = self.catalog_cache.read().await.get(&cache_key) {
                    if at.elapsed() < META_CATALOG_CACHE_TTL {
                        return to_json(cached.clone());
                    }
                }
                let manifest = self.get_or_fetch_manifest(&manifest_url).await?;
                let cat = manifest
                    .catalogs
                    .iter()
                    .find(|c| c.media_type.eq_ignore_ascii_case(&media_type) && c.id == catalog_id);
                let supports_skip = cat
                    .map(|c| c.extra.iter().any(|e| e.name.eq_ignore_ascii_case("skip")))
                    .unwrap_or(false);
                let _supports_genre = cat
                    .map(|c| c.extra.iter().any(|e| e.name.eq_ignore_ascii_case("genre")))
                    .unwrap_or(false);
                let resp = self
                    .addon_client
                    .fetch_catalog(
                        &manifest_url,
                        &media_type,
                        &catalog_id,
                        search.as_deref(),
                        genre.as_deref(),
                        skip,
                        supports_skip,
                        false,
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                {
                    let mut cache = self.catalog_cache.write().await;
                    insert_bounded_ttl_cache(
                        &mut cache,
                        cache_key,
                        resp.clone(),
                        META_CATALOG_CACHE_TTL,
                        MAX_CACHE_ENTRIES,
                    );
                }
                to_json(resp)
            }
            "calendar_upcoming" => to_json(self.handle_calendar_upcoming().await?),
            "search_addons" => {
                let query = arg_str(&args, "query")?;
                let profile_index = self.active_profile_index().await?;
                let targets = self.resolve_addon_targets(profile_index).await?;
                let groups: Vec<SearchAddonGroup> =
                    self.addon_aggregator.search(&targets, &query).await;
                to_json(groups)
            }
            "local_search_query" => {
                let query = arg_str(&args, "query")?;
                let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
                let profile_index = self.active_profile_index().await?;
                let hits = LocalSearchRepository::new(self.db.clone())
                    .search_prefix(profile_index, &query, limit)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(hits)
            }
            "image_bridge_url" => to_json(self.bridge.base_url()),
            "meta_fetch" => {
                let media_type = arg_str(&args, "mediaType")?;
                let id = arg_str(&args, "id")?;
                let key = format!("{}:{}", media_type, id);
                if let Some((at, cached)) = self.meta_cache.read().await.get(&key) {
                    if at.elapsed() < META_CATALOG_CACHE_TTL {
                        return to_json(cached.clone());
                    }
                }
                let profile_index = self.active_profile_index().await?;
                let targets = self.resolve_addon_targets(profile_index).await?;
                let meta = self
                    .addon_aggregator
                    .fetch_meta(&targets, &media_type, &id)
                    .await
                    .map_err(|e| e.to_string())?;
                {
                    let mut cache = self.meta_cache.write().await;
                    insert_bounded_ttl_cache(
                        &mut cache,
                        key,
                        meta.clone(),
                        META_CATALOG_CACHE_TTL,
                        MAX_CACHE_ENTRIES,
                    );
                }
                to_json(meta)
            }
            "meta_related" => {
                let media_type = arg_str(&args, "mediaType")?;
                let id = arg_str(&args, "id")?;
                let title = arg_opt_str(&args, "title");
                let genres: Option<Vec<String>> = args
                    .get("genres")
                    .and_then(|v| serde_json::from_value(v.clone()).ok());
                to_json(self.handle_meta_related(&media_type, &id, title, genres).await?)
            }
            "streams_fetch" => {
                let media_type = arg_str(&args, "mediaType")?;
                let video_id = arg_str(&args, "videoId")?;
                let profile_index = self.active_profile_index().await?;
                let targets = self.resolve_addon_targets(profile_index).await?;
                let groups: Vec<AddonStreamGroup> = self
                    .addon_aggregator
                    .fetch_streams(&targets, &media_type, &video_id)
                    .await;
                to_json(groups)
            }
            "streams_fetch_progressive" => {
                let request_id = arg_str(&args, "requestId")?;
                let media_type = arg_str(&args, "mediaType")?;
                let video_id = arg_str(&args, "videoId")?;
                let profile_index = self.active_profile_index().await?;
                let targets = self.resolve_addon_targets(profile_index).await?;
                let groups = self
                    .addon_aggregator
                    .fetch_streams_with_callback(&targets, &media_type, &video_id, |group| {
                        let _ = self.event_tx.send(MobileEventEnvelope {
                            event: "nuvio://streams-chunk".to_string(),
                            payload: json!({ "request_id": request_id, "group": group }),
                        });
                    })
                    .await;
                to_json(groups)
            }
            "stream_auto_select" => {
                let req: AutoSelectRequest = serde_json::from_value(args)
                    .map_err(|e| format!("invalid stream_auto_select payload: {e}"))?;
                let idx = select_best_stream_index(&req.streams, &req.rules);
                to_json(idx)
            }
            "stream_link_cache_get" => {
                let cache_key = arg_str(&args, "cacheKey")?;
                let profile_index = self.active_profile_index().await?;
                let cached: Option<CachedStreamLink> = StreamLinkCacheRepository::new(self.db.clone())
                    .get_valid(profile_index, &cache_key, STREAM_LINK_CACHE_TTL_MS, None)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(cached)
            }
            "stream_link_cache_set" => {
                let entry: UpsertCachedStreamLink = parse_field(&args, "entry")?;
                let profile_index = self.active_profile_index().await?;
                let stored = StreamLinkCacheRepository::new(self.db.clone())
                    .upsert(profile_index, entry, None)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(stored)
            }
            "stream_link_cache_invalidate" => {
                let cache_key = arg_str(&args, "cacheKey")?;
                let profile_index = self.active_profile_index().await?;
                let removed = StreamLinkCacheRepository::new(self.db.clone())
                    .invalidate(profile_index, &cache_key)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(removed)
            }
            "subtitles_fetch" => {
                let media_type = arg_str(&args, "mediaType")?;
                let video_id = arg_str(&args, "videoId")?;
                let video_hash = arg_opt_str(&args, "videoHash");
                let video_size = args.get("videoSize").and_then(Value::as_u64);
                let filename = arg_opt_str(&args, "filename");
                let profile_index = self.active_profile_index().await?;
                let targets = self.resolve_addon_targets(profile_index).await?;
                let groups = self
                    .addon_aggregator
                    .fetch_subtitles(
                        &targets,
                        &media_type,
                        &video_id,
                        video_hash.as_deref(),
                        video_size,
                        filename.as_deref(),
                    )
                    .await;
                to_json(groups)
            }
            "introdb_segments" => {
                let imdb_id = arg_opt_str(&args, "imdbId").unwrap_or_default();
                let content_id = arg_opt_str(&args, "contentId");
                let video_id = arg_opt_str(&args, "videoId");
                let season = args.get("season").and_then(Value::as_i64).map(|v| v as i32);
                let episode = args.get("episode").and_then(Value::as_i64).map(|v| v as i32);
                let is_movie = arg_bool(&args, "isMovie").unwrap_or(false);
                let imdb_opt = (!imdb_id.trim().is_empty()).then_some(imdb_id.as_str());
                let (introdb, aniskip) = tokio::join!(
                    self.introdb_client
                        .fetch_skip_segments(&imdb_id, season, episode, is_movie),
                    self.aniskip_client.fetch_skip_segments(
                        imdb_opt,
                        content_id.as_deref(),
                        video_id.as_deref(),
                        season,
                        episode,
                        is_movie
                    )
                );
                let segments: Vec<SkipSegment> = merge_skip_segments(introdb, aniskip);
                to_json(segments)
            }
            "library_toggle" => {
                let item: LibraryItemInput = parse_field(&args, "item")?;
                let profile_index = self.active_profile_index().await?;
                let repo = LibraryRepository::new(self.db.clone());
                let existing = repo
                    .get_item(profile_index, &item.content_type, &item.content_id)
                    .await
                    .map_err(|e| e.to_string())?;
                if existing.is_some() {
                    repo.remove_item(profile_index, &item.content_type, &item.content_id)
                        .await
                        .map_err(|e| e.to_string())?;
                    let cid = item.content_id.trim().to_string();
                    let ct = item.content_type.trim().to_ascii_lowercase();
                    if cid.starts_with("tt") && (ct == "movie" || ct == "series") {
                        let db = self.db.clone();
                        let service = Arc::clone(&self.trakt_service);
                        tokio::spawn(async move {
                            let settings_repo = SettingsRepository::new(db);
                            let Ok(mut account) = settings_repo.get_trakt_account(profile_index).await else {
                                return;
                            };
                            if !account.connected || account.access_token.trim().is_empty() {
                                return;
                            }
                            let Ok((client_id, client_secret)) =
                                resolve_trakt_credentials(Some(&account), None, None)
                            else {
                                return;
                            };
                            let tokens = TraktSessionTokens {
                                access_token: account.access_token.clone(),
                                refresh_token: account.refresh_token.clone(),
                                expires_at_epoch_sec: account.expires_at_epoch_sec,
                            };
                            let payload = if ct == "movie" {
                                TraktWatchlistPush {
                                    movies: vec![cid],
                                    shows: Vec::new(),
                                }
                            } else {
                                TraktWatchlistPush {
                                    movies: Vec::new(),
                                    shows: vec![cid],
                                }
                            };
                            if let Ok((_, Some(new_tokens))) = service
                                .remove_watchlist_with_refresh(
                                    &client_id,
                                    &client_secret,
                                    &tokens,
                                    &payload,
                                    now_epoch_secs(),
                                )
                                .await
                            {
                                account.access_token = new_tokens.access_token;
                                account.refresh_token = new_tokens.refresh_token;
                                account.expires_at_epoch_sec = new_tokens.expires_at_epoch_sec;
                                if let Err(err) = settings_repo
                                    .save_trakt_account(profile_index, &account)
                                    .await
                                {
                                    tracing::warn!(
                                        profile_index,
                                        error = %err,
                                        "[nuvio-mobile-ffi] failed to persist refreshed Trakt token after watchlist remove"
                                    );
                                }
                            }
                        });
                    }
                    to_json(LibraryToggleResult {
                        saved: false,
                        item: None,
                    })
                } else {
                    let saved = repo
                        .upsert_item(profile_index, item)
                        .await
                        .map_err(|e| e.to_string())?;
                    let cid = saved.content_id.trim().to_string();
                    let ct = saved.content_type.trim().to_ascii_lowercase();
                    if cid.starts_with("tt") && (ct == "movie" || ct == "series") {
                        let db = self.db.clone();
                        let service = Arc::clone(&self.trakt_service);
                        tokio::spawn(async move {
                            let settings_repo = SettingsRepository::new(db);
                            let Ok(mut account) = settings_repo.get_trakt_account(profile_index).await else {
                                return;
                            };
                            if !account.connected || account.access_token.trim().is_empty() {
                                return;
                            }
                            let Ok((client_id, client_secret)) =
                                resolve_trakt_credentials(Some(&account), None, None)
                            else {
                                return;
                            };
                            let tokens = TraktSessionTokens {
                                access_token: account.access_token.clone(),
                                refresh_token: account.refresh_token.clone(),
                                expires_at_epoch_sec: account.expires_at_epoch_sec,
                            };
                            let Ok((active_access, refreshed)) = service
                                .ensure_valid_access_token(
                                    &client_id,
                                    &client_secret,
                                    &tokens,
                                    now_epoch_secs(),
                                )
                                .await
                            else {
                                return;
                            };
                            if let Some(new_tokens) = refreshed {
                                account.access_token = new_tokens.access_token;
                                account.refresh_token = new_tokens.refresh_token;
                                account.expires_at_epoch_sec = new_tokens.expires_at_epoch_sec;
                                let _ = settings_repo.save_trakt_account(profile_index, &account).await;
                            }
                            let payload = if ct == "movie" {
                                TraktWatchlistPush {
                                    movies: vec![cid],
                                    shows: Vec::new(),
                                }
                            } else {
                                TraktWatchlistPush {
                                    movies: Vec::new(),
                                    shows: vec![cid],
                                }
                            };
                            let _ = service
                                .client()
                                .push_watchlist(&client_id, &active_access, &payload)
                                .await;
                        });
                    }
                    to_json(LibraryToggleResult {
                        saved: true,
                        item: Some(saved),
                    })
                }
            }
            "watch_progress_upsert" => {
                let entry: UpsertWatchProgress = parse_field(&args, "entry")?;
                let profile_index = self.active_profile_index().await?;
                let saved = WatchProgressRepository::new(self.db.clone())
                    .upsert_progress(profile_index, entry)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(saved)
            }
            "watch_progress_remove" => {
                let progress_key = arg_str(&args, "progressKey")?;
                let profile_index = self.active_profile_index().await?;
                let removed = WatchProgressRepository::new(self.db.clone())
                    .remove_progress(profile_index, &progress_key)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(removed)
            }
            "watch_progress_mark_watched" => {
                let entry: MarkWatchedInput = parse_field(&args, "entry")?;
                let profile_index = self.active_profile_index().await?;
                let saved = WatchProgressRepository::new(self.db.clone())
                    .mark_watched(profile_index, entry)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(saved)
            }
            "backup_export" => to_json(export_backup(&self.db).await.map_err(|e| e.to_string())?),
            "backup_import" => {
                let payload_json = arg_str(&args, "payloadJson")?;
                let payload: NuvioBackupPayload = serde_json::from_str(&payload_json)
                    .map_err(|e| format!("Invalid Nuvio backup JSON: {e}"))?;
                import_backup(&self.db, &payload)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(self.build_bootstrap_payload(false).await?)
            }
            "engine_start_p2p" => {
                let info_hash = arg_opt_str(&args, "infoHash");
                let file_idx = args
                    .get("fileIdx")
                    .and_then(Value::as_u64)
                    .map(|v| v as usize);
                let magnet_uri = arg_opt_str(&args, "magnetUri");
                let sources: Option<Vec<String>> = args
                    .get("sources")
                    .and_then(|v| serde_json::from_value(v.clone()).ok());
                let file_must_include = arg_opt_str(&args, "fileMustInclude");
                let engine = self.ensure_p2p_engine().await?;
                let handle = engine
                    .start_stream(P2pStartRequest {
                        magnet_uri,
                        info_hash,
                        file_idx,
                        file_must_include,
                        sources: sources.unwrap_or_default(),
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                let stream_url = self.bridge.stream_url(&handle.session_id);
                to_json(P2pStartResponse {
                    session_id: handle.session_id,
                    stream_url,
                    info_hash: handle.info_hash,
                    file_name: handle.file_name,
                    file_len: handle.file_len,
                })
            }
            "engine_stop_session" => {
                let session_id = arg_str(&args, "sessionId")?;
                let guard = self.p2p_engine.lock().await;
                if let Some(ref engine) = *guard {
                    return to_json(
                        engine
                            .stop_session(&session_id)
                            .await
                            .map_err(|e| e.to_string())?,
                    );
                }
                to_json(false)
            }
            "engine_session_stats" => {
                let session_id = arg_str(&args, "sessionId")?;
                let guard = self.p2p_engine.lock().await;
                if let Some(ref engine) = *guard {
                    return to_json(engine.stats(&session_id).await);
                }
                to_json(Option::<nuvio_engine::TorrentStats>::None)
            }
            "engine_cache_stats" => {
                let dir = self.torrent_cache_dir.read().await.clone();
                let bytes = DownloadEngine::directory_size_bytes(&dir)
                    .await
                    .unwrap_or(0);
                to_json(bytes)
            }
            "engine_clear_cache" => {
                let guard = self.p2p_engine.lock().await;
                if let Some(ref engine) = *guard {
                    return to_json(engine.clear_cache().await.map_err(|e| e.to_string())?);
                }
                let dir = self.torrent_cache_dir.read().await.clone();
                let reclaimed = nuvio_engine::sweep_orphan_cache(&dir)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(reclaimed)
            }
            "local_media_register_file" => {
                let path_str = arg_str(&args, "path")?;
                let trimmed = path_str.trim();
                if trimmed.is_empty() {
                    return Err("Empty local file path".to_string());
                }
                let path_buf = PathBuf::from(trimmed);
                let file_name = path_buf
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(str::to_string)
                    .ok_or_else(|| "Invalid local file path".to_string())?;
                let lower_name = file_name.to_ascii_lowercase();
                if !LOCAL_MEDIA_VIDEO_EXTENSIONS
                    .iter()
                    .any(|ext| lower_name.ends_with(ext))
                {
                    return Err(format!(
                        "Unsupported media extension for '{file_name}'. Drop a .mkv, .mp4, .webm, .mov, .m4v, .ts, or .avi file."
                    ));
                }
                let source = LocalFileRangeSource::from_path(&path_buf)
                    .await
                    .map_err(|e| e.to_string())?;
                static LOCAL_SEQ: AtomicU64 = AtomicU64::new(1);
                let seq = LOCAL_SEQ.fetch_add(1, Ordering::Relaxed);
                let session_id = format!("local-{seq:x}");
                self.bridge
                    .register_source(session_id.clone(), Arc::new(source))
                    .await;
                let stream_url = self.bridge.stream_url(&session_id);
                let (parsed_title, season_number, episode_number) =
                    parse_local_media_filename(&file_name);
                to_json(LocalMediaPlayResult {
                    session_id,
                    stream_url,
                    file_name,
                    parsed_title,
                    season_number,
                    episode_number,
                })
            }
            "local_media_unregister" => {
                let session_id = arg_str(&args, "sessionId")?;
                to_json(self.bridge.unregister_source(session_id.trim()).await)
            }
            "settings_get" => {
                let profile_index = self.active_profile_index().await?;
                let settings = SettingsRepository::new(self.db.clone())
                    .get_typed_player_settings(profile_index)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(settings)
            }
            "settings_save" => {
                let settings: PlayerSettings = parse_field(&args, "settings")?;
                let profile_index = self.active_profile_index().await?;
                let repo = SettingsRepository::new(self.db.clone());
                repo.save_typed_player_settings(profile_index, &settings)
                    .await
                    .map_err(|e| e.to_string())?;
                let saved: PlayerSettings = repo
                    .get_typed_player_settings(profile_index)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(saved)
            }
            "track_pref_get" => {
                let content_id = arg_str(&args, "contentId")?;
                let profile_index = self.active_profile_index().await?;
                let pref: Option<TrackPreference> = SettingsRepository::new(self.db.clone())
                    .get_typed_track_preference(profile_index, &content_id)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(pref)
            }
            "track_pref_save" => {
                let pref: TrackPreference = parse_field(&args, "pref")?;
                let profile_index = self.active_profile_index().await?;
                SettingsRepository::new(self.db.clone())
                    .save_typed_track_preference(profile_index, &pref)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(pref)
            }
            "content_track_pref_get" => {
                let content_id = arg_str(&args, "contentId")?;
                let profile_index = self.active_profile_index().await?;
                let pref: Option<ContentTrackPref> = SettingsRepository::new(self.db.clone())
                    .get_content_track_pref(profile_index, &content_id)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(pref)
            }
            "content_track_pref_set" => {
                let pref: UpsertContentTrackPref = parse_field(&args, "pref")?;
                let profile_index = self.active_profile_index().await?;
                let saved = SettingsRepository::new(self.db.clone())
                    .set_content_track_pref(profile_index, &pref)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(saved)
            }
            "trakt_status" => to_json(self.handle_trakt_status().await?),
            "trakt_device_start" => {
                let cid = arg_opt_str(&args, "clientId");
                let csec = arg_opt_str(&args, "clientSecret");
                to_json(self.handle_trakt_device_start(cid, csec).await?)
            }
            "trakt_device_poll" => {
                let device_code = arg_str(&args, "deviceCode")?;
                to_json(self.handle_trakt_device_poll(&device_code).await?)
            }
            "trakt_disconnect" => {
                self.handle_trakt_disconnect().await?;
                to_json(true)
            }
            "trakt_scrobble" => {
                let action: TraktScrobbleAction = parse_field(&args, "action")?;
                let media_type = arg_str(&args, "mediaType")?;
                let imdb_id = arg_str(&args, "imdbId")?;
                let season = args.get("season").and_then(Value::as_i64).map(|v| v as i32);
                let episode = args.get("episode").and_then(Value::as_i64).map(|v| v as i32);
                let progress = args.get("progress").and_then(Value::as_f64).unwrap_or(0.0);
                to_json(
                    self.handle_trakt_scrobble(action, &media_type, &imdb_id, season, episode, progress)
                        .await?,
                )
            }
            "trakt_sync_now" => to_json(self.handle_trakt_sync_now().await?),
            "downloads_list" => {
                let profile_index = self.active_profile_index().await?;
                let dir = self.downloads_dir.read().await.clone();
                let items = DownloadsRepository::new(self.db.clone())
                    .list(profile_index)
                    .await
                    .map_err(|e| e.to_string())?;
                let total_disk_bytes = DownloadEngine::directory_size_bytes(&dir)
                    .await
                    .unwrap_or(0);
                to_json(DownloadsSnapshotDto {
                    items,
                    total_disk_bytes,
                    downloads_dir: dir.to_string_lossy().into_owned(),
                })
            }
            "downloads_start" => {
                let input: StartDownloadInput = parse_field(&args, "input")?;
                to_json(self.handle_downloads_start(input).await?)
            }
            "downloads_pause" => {
                let id = arg_str(&args, "id")?;
                let profile_index = self.active_profile_index().await?;
                let repo = DownloadsRepository::new(self.db.clone());
                let Some(existing) = repo.get(&id).await.map_err(|e| e.to_string())? else {
                    return to_json(Option::<OfflineDownloadRecord>::None);
                };
                if existing.profile_id != profile_index {
                    return Err(format!("Download '{id}' does not belong to active profile"));
                }
                let was_active = self.download_engine.pause(&id).await;
                if !was_active {
                    let updated = repo
                        .update_state(id, DOWNLOAD_STATUS_PAUSED, None, None, None, None, None)
                        .await
                        .map_err(|e| e.to_string())?;
                    if let Some(ref rec) = updated {
                        let _ = self.event_tx.send(MobileEventEnvelope {
                            event: "nuvio://downloads-updated".to_string(),
                            payload: serde_json::to_value(rec).unwrap_or(Value::Null),
                        });
                    }
                    return to_json(updated);
                }
                to_json(repo.get(id).await.map_err(|e| e.to_string())?)
            }
            "downloads_resume" => {
                let id = arg_str(&args, "id")?;
                to_json(self.handle_downloads_resume(&id).await?)
            }
            "downloads_remove" => {
                let id = arg_str(&args, "id")?;
                let profile_index = self.active_profile_index().await?;
                let repo = DownloadsRepository::new(self.db.clone());
                let Some(existing) = repo.get(&id).await.map_err(|e| e.to_string())? else {
                    return to_json(false);
                };
                if existing.profile_id != profile_index {
                    return Err(format!("Download '{id}' does not belong to active profile"));
                }
                let _ = self
                    .download_engine
                    .pause_and_wait(&id, Duration::from_secs(2))
                    .await;
                let removed = repo
                    .delete(&id)
                    .await
                    .map_err(|e| e.to_string())?;
                let Some(rec) = removed else {
                    return to_json(false);
                };
                let dl_dir = self.downloads_dir.read().await.clone();
                let path = PathBuf::from(rec.file_path);
                if is_path_within_dir(&path, &dl_dir) {
                    let part_path = nuvio_engine::downloads::part_file_path(&path);
                    for candidate in [&path, &part_path] {
                        for _ in 0..8 {
                            match tokio::fs::remove_file(candidate).await {
                                Ok(()) => break,
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                                Err(_) => tokio::time::sleep(Duration::from_millis(120)).await,
                            }
                        }
                    }
                } else {
                    tracing::warn!(
                        id = %id,
                        path = %path.display(),
                        downloads_dir = %dl_dir.display(),
                        "Skipped deleting download file outside downloads directory"
                    );
                }
                to_json(true)
            }
            "downloads_play" => {
                let id = arg_str(&args, "id")?;
                let profile_index = self.active_profile_index().await?;
                let rec = DownloadsRepository::new(self.db.clone())
                    .get(&id)
                    .await
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("Download '{id}' not found"))?;
                if rec.profile_id != profile_index {
                    return Err(format!("Download '{id}' does not belong to active profile"));
                }
                if rec.status != DOWNLOAD_STATUS_COMPLETED {
                    return Err("Download is not finished yet".to_string());
                }
                let source = LocalFileRangeSource::from_path(&rec.file_path)
                    .await
                    .map_err(|e| format!("Offline media file missing or unreadable: {e}"))?;
                static OFFLINE_SEQ: AtomicU64 = AtomicU64::new(1);
                let seq = OFFLINE_SEQ.fetch_add(1, Ordering::Relaxed);
                let session_id = format!("offline-{seq:x}");
                self.bridge
                    .register_source(session_id.clone(), Arc::new(source))
                    .await;
                let stream_url = self.bridge.stream_url(&session_id);
                to_json(LocalMediaPlayResult {
                    session_id,
                    stream_url,
                    file_name: rec.file_name,
                    parsed_title: rec.title,
                    season_number: rec.season_number,
                    episode_number: rec.episode_number,
                })
            }
            "watch_party_status" => to_json(self.watch_party.status().await),
            "watch_party_host" => {
                let room_code = arg_opt_str(&args, "roomCode");
                let nickname = arg_opt_str(&args, "nickname").unwrap_or_else(|| "TV Host".to_string());
                let port = args.get("port").and_then(Value::as_u64).map(|v| v as u16);
                let status = self
                    .watch_party
                    .host_room(room_code, nickname, port)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(status)
            }
            "watch_party_join" => {
                let server_url = arg_str(&args, "serverUrl")?;
                let room_code = arg_str(&args, "roomCode")?;
                let nickname = arg_opt_str(&args, "nickname").unwrap_or_else(|| "TV Guest".to_string());
                let status = self
                    .watch_party
                    .join_room(server_url, room_code, nickname)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(status)
            }
            "watch_party_sync" => {
                let payload: WatchPartySyncPayload = parse_field(&args, "payload")?;
                self.watch_party
                    .send_sync(payload)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(true)
            }
            "watch_party_chat" => {
                let text = arg_str(&args, "text")?;
                self.watch_party
                    .send_chat(text)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(true)
            }
            "watch_party_leave" => {
                self.watch_party.leave().await;
                to_json(true)
            }
            "pair_server_start" => {
                let info = self.pair_server.start(self.pair_tx.clone()).await?;
                to_json(info)
            }
            "pair_server_stop" => {
                self.pair_server.stop().await;
                to_json(true)
            }
            "home_discovery_feed" => {
                let items: Vec<MetaPreview> = parse_field(&args, "items")?;
                let watched_keys: Vec<String> = args
                    .get("watchedKeys")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let preferred_genres: Vec<String> = args
                    .get("preferredGenres")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let seed = args.get("seed").and_then(Value::as_u64).unwrap_or(0) as usize;
                let watched_set: HashSet<String> = watched_keys.into_iter().collect();
                to_json(json!({
                    "topTen": build_top_ten_picks(&items),
                    "moodRows": build_mood_rows(&items),
                    "surprisePick": pick_surprise_me(&items, &watched_set, &preferred_genres, seed),
                }))
            }
            "handoff_start_receiver" => {
                let info = self
                    .handoff
                    .start_receiver(self.handoff_tx.clone())
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(info)
            }
            "handoff_stop_receiver" => {
                self.handoff.stop_receiver().await;
                to_json(true)
            }
            "handoff_status" => to_json(self.handoff.status().await),
            "handoff_send" => {
                let target_url = arg_str(&args, "targetUrl")?;
                let payload: HandoffPayload = parse_field(&args, "payload")?;
                send_handoff_payload(&target_url, payload)
                    .await
                    .map_err(|e| e.to_string())?;
                to_json(true)
            }
            "storage_update_paths" => {
                if let Some(dl) = arg_opt_str(&args, "downloadsDir") {
                    *self.downloads_dir.write().await = PathBuf::from(dl);
                }
                to_json(true)
            }
            other => Err(format!("Unknown RPC command: {other}")),
        }
    }

    async fn handle_downloads_start(
        &self,
        input: StartDownloadInput,
    ) -> Result<OfflineDownloadRecord, String> {
        let profile_id = self.active_profile_index().await?;
        let source_url = input
            .url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let info_hash = input
            .info_hash
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let is_p2p = info_hash.is_some()
            || matches!(source_url.as_deref(), Some(u) if u.to_ascii_lowercase().starts_with("magnet:"));
        if !is_p2p {
            let url = source_url
                .as_deref()
                .ok_or_else(|| "Download requires a valid HTTP(S) URL or P2P info_hash".to_string())?;
            let parsed = Url::parse(url).map_err(|e| format!("Invalid download URL: {e}"))?;
            if parsed.scheme() != "http" && parsed.scheme() != "https" {
                return Err("Only HTTP/HTTPS or P2P streams can be downloaded offline".to_string());
            }
        }
        static DL_SEQ: AtomicU64 = AtomicU64::new(1);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let seq = DL_SEQ.fetch_add(1, Ordering::Relaxed);
        let id = format!("dl-{ts:x}-{seq:x}");
        let fallback_name = if let (Some(s), Some(e)) = (input.season_number, input.episode_number) {
            format!("{} S{:02}E{:02}", input.title, s, e)
        } else {
            input.title.clone()
        };
        let safe_name = sanitize_download_filename(
            input.suggested_file_name.as_deref().unwrap_or(&fallback_name),
            &fallback_name,
        );
        let dir = self.downloads_dir.read().await.clone();
        let target_path = dir.join(format!("{id}-{safe_name}"));
        let headers = input.headers.unwrap_or_default();
        let sources = input.sources.unwrap_or_default();
        let headers_json = serde_json::to_string(&headers).unwrap_or_else(|_| "{}".to_string());
        let sources_json = serde_json::to_string(&sources).unwrap_or_else(|_| "[]".to_string());
        let source_kind = if is_p2p { "p2p" } else { "http" }.to_string();

        let rec = DownloadsRepository::new(self.db.clone())
            .insert(
                profile_id,
                CreateOfflineDownloadInput {
                    id: id.clone(),
                    content_id: input.content_id,
                    content_type: input.content_type,
                    video_id: input.video_id,
                    title: input.title,
                    episode_title: input.episode_title,
                    season_number: input.season_number,
                    episode_number: input.episode_number,
                    poster: input.poster,
                    backdrop: input.backdrop,
                    file_path: target_path.to_string_lossy().into_owned(),
                    file_name: safe_name,
                    source_kind: source_kind.clone(),
                    source_url: source_url.clone(),
                    info_hash: info_hash.clone(),
                    file_idx: input.file_idx,
                    file_must_include: input.file_must_include.clone(),
                    sources_json,
                    headers_json,
                    total_bytes: input.total_bytes,
                },
            )
            .await
            .map_err(|e| e.to_string())?;

        self.download_engine
            .enqueue(DownloadTransferRequest {
                id,
                target_path,
                source_kind,
                source_url,
                headers,
                info_hash,
                file_idx: input.file_idx.and_then(|v| usize::try_from(v).ok()),
                file_must_include: input.file_must_include,
                sources,
                p2p_temp_dir: dir.join(".p2p_tmp"),
            })
            .await
            .map_err(|e| e.to_string())?;

        Ok(rec)
    }

    async fn handle_downloads_resume(&self, id: &str) -> Result<OfflineDownloadRecord, String> {
        let profile_index = self.active_profile_index().await?;
        let repo = DownloadsRepository::new(self.db.clone());
        let rec = repo
            .get(id)
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Download '{id}' not found"))?;
        if rec.profile_id != profile_index {
            return Err(format!("Download '{id}' does not belong to active profile"));
        }
        if rec.status == DOWNLOAD_STATUS_COMPLETED {
            return Ok(rec);
        }
        let headers: HashMap<String, String> =
            serde_json::from_str(&rec.headers_json).unwrap_or_default();
        let sources: Vec<String> = serde_json::from_str(&rec.sources_json).unwrap_or_default();
        let updated = repo
            .update_state(id, DOWNLOAD_STATUS_QUEUED, None, None, None, None, None)
            .await
            .map_err(|e| e.to_string())?
            .unwrap_or_else(|| rec.clone());
        let dir = self.downloads_dir.read().await.clone();
        self.download_engine
            .enqueue(DownloadTransferRequest {
                id: id.to_string(),
                target_path: PathBuf::from(&rec.file_path),
                source_kind: rec.source_kind,
                source_url: rec.source_url,
                headers,
                info_hash: rec.info_hash,
                file_idx: rec.file_idx.and_then(|v| usize::try_from(v).ok()),
                file_must_include: rec.file_must_include,
                sources,
                p2p_temp_dir: dir.join(".p2p_tmp"),
            })
            .await
            .map_err(|e| e.to_string())?;
        Ok(updated)
    }

    async fn handle_meta_related(
        &self,
        media_type: &str,
        id: &str,
        title: Option<String>,
        genres: Option<Vec<String>>,
    ) -> Result<Vec<MetaPreview>, String> {
        let clean_type = media_type.trim().to_ascii_lowercase();
        let clean_id = id.trim().to_string();
        let profile_index = self.active_profile_index().await?;
        if clean_id.starts_with("tt") {
            let acc = SettingsRepository::new(self.db.clone())
                .get_trakt_account(profile_index)
                .await
                .ok();
            if let Ok((cid, _)) = resolve_trakt_credentials(acc.as_ref(), None, None) {
                if let Ok(related) = self
                    .trakt_service
                    .client()
                    .get_related(&cid, &clean_type, &clean_id, 18)
                    .await
                {
                    let mapped: Vec<MetaPreview> = related
                        .into_iter()
                        .filter_map(|item| {
                            let imdb = item.ids.imdb.as_deref()?.trim();
                            if !imdb.starts_with("tt") || imdb == clean_id {
                                return None;
                            }
                            Some(MetaPreview {
                                id: imdb.to_string(),
                                media_type: clean_type.clone(),
                                name: if item.title.trim().is_empty() {
                                    imdb.to_string()
                                } else {
                                    item.title
                                },
                                poster: Some(format!(
                                    "https://images.metahub.space/poster/medium/{imdb}/img"
                                )),
                                release_info: item.year.map(|y| y.to_string()),
                                ..Default::default()
                            })
                        })
                        .collect();
                    if !mapped.is_empty() {
                        return Ok(mapped);
                    }
                }
            }
        }

        let targets = self.resolve_addon_targets(profile_index).await?;
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        seen.insert(clean_id);
        if let Some(raw_title) = title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let query = raw_title.split([':', '-']).next().unwrap_or(raw_title).trim();
            if query.len() >= 2 {
                for group in self.addon_aggregator.search(&targets, query).await {
                    for m in group.metas {
                        if m.media_type.eq_ignore_ascii_case(&clean_type) && seen.insert(m.id.clone())
                        {
                            out.push(m);
                        }
                        if out.len() >= 18 {
                            return Ok(out);
                        }
                    }
                }
            }
        }
        if let Some(primary_genre) = genres
            .as_ref()
            .and_then(|g| g.first())
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            for target in &targets {
                let Ok(manifest) = self.get_or_fetch_manifest(&target.manifest_url).await else {
                    continue;
                };
                if let Some(cat) = manifest.catalogs.iter().find(|c| {
                    c.media_type.eq_ignore_ascii_case(&clean_type)
                        && c.extra.iter().any(|e| e.name.eq_ignore_ascii_case("genre"))
                }) {
                    if let Ok(res) = self
                        .addon_client
                        .fetch_catalog(
                            &target.manifest_url,
                            &cat.media_type,
                            &cat.id,
                            None,
                            Some(primary_genre),
                            None,
                            false,
                            false,
                        )
                        .await
                    {
                        for m in res.metas {
                            if seen.insert(m.id.clone()) {
                                out.push(m);
                            }
                            if out.len() >= 18 {
                                return Ok(out);
                            }
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    async fn handle_calendar_upcoming(&self) -> Result<Vec<CalendarEpisodeItem>, String> {
        let profile_index = self.active_profile_index().await?;
        let lib_items = LibraryRepository::new(self.db.clone())
            .list_items(profile_index)
            .await
            .map_err(|e| e.to_string())?;
        let cw_items = WatchProgressRepository::new(self.db.clone())
            .list_continue_watching(profile_index)
            .await
            .map_err(|e| e.to_string())?;
        let targets = self.resolve_addon_targets(profile_index).await?;
        let mut tracked: Vec<(String, String, String, Option<String>)> = Vec::new();
        let mut seen = HashSet::new();
        for item in lib_items {
            let ct = item.content_type.trim().to_ascii_lowercase();
            if matches!(ct.as_str(), "series" | "tv" | "anime") && seen.insert(item.content_id.clone())
            {
                tracked.push((ct, item.content_id, item.name, item.poster));
            }
        }
        for cw in cw_items {
            let ct = cw.content_type.trim().to_ascii_lowercase();
            if matches!(ct.as_str(), "series" | "tv" | "anime") && seen.insert(cw.content_id.clone())
            {
                tracked.push((ct, cw.content_id, cw.title, cw.poster));
            }
        }
        tracked.truncate(24);
        if tracked.is_empty() || targets.is_empty() {
            return Ok(Vec::new());
        }
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let min_ms = now_ms - 14 * 86_400_000;
        let max_ms = now_ms + 45 * 86_400_000;
        let mut join_set = JoinSet::new();
        for (ct, cid, fallback_title, fallback_poster) in tracked {
            let key = format!("{ct}:{cid}");
            let cached = self
                .meta_cache
                .read()
                .await
                .get(&key)
                .filter(|(t, _)| t.elapsed() < META_CATALOG_CACHE_TTL)
                .map(|(_, m)| m.clone());
            let agg = self.addon_aggregator.clone();
            let tgs = targets.clone();
            join_set.spawn(async move {
                let meta = if let Some(m) = cached {
                    Some(m)
                } else {
                    agg.fetch_meta(&tgs, &ct, &cid).await.ok()
                };
                (ct, cid, fallback_title, fallback_poster, meta)
            });
        }
        let mut events = Vec::new();
        while let Some(joined) = join_set.join_next().await {
            let Ok((ct, cid, fallback_title, fallback_poster, Some(meta_res))) = joined else {
                continue;
            };
            let series_title = if meta_res.meta.name.trim().is_empty() {
                fallback_title
            } else {
                meta_res.meta.name
            };
            let series_poster = meta_res.meta.poster.or(fallback_poster);
            for ep in meta_res.meta.videos {
                let Some(ref rel) = ep.released else {
                    continue;
                };
                let Some(rel_ms) = parse_iso_date_epoch_ms(rel) else {
                    continue;
                };
                if rel_ms < min_ms || rel_ms > max_ms {
                    continue;
                }
                events.push(CalendarEpisodeItem {
                    content_id: cid.clone(),
                    content_type: ct.clone(),
                    series_title: series_title.clone(),
                    series_poster: series_poster.clone(),
                    video_id: ep.id,
                    episode_title: ep.title,
                    season_number: ep.season.unwrap_or(1),
                    episode_number: ep.episode.unwrap_or(1),
                    thumbnail: ep.thumbnail,
                    released_iso: rel.clone(),
                    released_epoch_ms: rel_ms,
                });
            }
        }
        events.sort_by_key(|e| (e.released_epoch_ms, e.series_title.clone(), e.episode_number));
        Ok(events)
    }

    async fn handle_trakt_status(&self) -> Result<TraktStatusResponse, String> {
        let profile_index = self.active_profile_index().await?;
        let acc = SettingsRepository::new(self.db.clone())
            .get_trakt_account(profile_index)
            .await
            .map_err(|e| e.to_string())?;
        let connected = acc.connected && !acc.access_token.trim().is_empty();
        Ok(TraktStatusResponse {
            connected,
            client_id: acc.client_id.trim().to_string(),
            has_client_secret: !acc.client_secret.trim().is_empty(),
            expires_at_epoch_sec: (connected && acc.expires_at_epoch_sec > 0)
                .then_some(acc.expires_at_epoch_sec),
        })
    }

    async fn handle_trakt_device_start(
        &self,
        client_id: Option<String>,
        client_secret: Option<String>,
    ) -> Result<nuvio_core::TraktDeviceCode, String> {
        let profile_index = self.active_profile_index().await?;
        let repo = SettingsRepository::new(self.db.clone());
        let mut existing = repo
            .get_trakt_account(profile_index)
            .await
            .map_err(|e| e.to_string())?;
        let (resolved_id, resolved_secret) =
            resolve_trakt_credentials(Some(&existing), client_id, client_secret)?;
        let device = self
            .trakt_service
            .client()
            .request_device_code(&resolved_id)
            .await
            .map_err(|e| e.to_string())?;
        existing.client_id = resolved_id;
        existing.client_secret = resolved_secret;
        repo.save_trakt_account(profile_index, &existing)
            .await
            .map_err(|e| e.to_string())?;
        Ok(device)
    }

    async fn handle_trakt_device_poll(
        &self,
        device_code: &str,
    ) -> Result<TraktDevicePollResponse, String> {
        let profile_index = self.active_profile_index().await?;
        let repo = SettingsRepository::new(self.db.clone());
        let existing = repo
            .get_trakt_account(profile_index)
            .await
            .map_err(|e| e.to_string())?;
        let (resolved_id, resolved_secret) = resolve_trakt_credentials(Some(&existing), None, None)?;
        let poll = self
            .trakt_service
            .client()
            .poll_device_token(&resolved_id, &resolved_secret, device_code)
            .await
            .map_err(|e| e.to_string())?;
        match poll {
            TraktTokenPollResult::Authorized(tokens) => {
                let base_created = if tokens.created_at > 0 {
                    tokens.created_at
                } else {
                    now_epoch_secs()
                };
                let expires_at = base_created.saturating_add(tokens.expires_in);
                repo.save_trakt_account(
                    profile_index,
                    &TraktAccountState {
                        client_id: resolved_id,
                        client_secret: resolved_secret,
                        access_token: tokens.access_token,
                        refresh_token: tokens.refresh_token,
                        expires_at_epoch_sec: expires_at,
                        connected: true,
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
                Ok(TraktDevicePollResponse {
                    status: "authorized".to_string(),
                    expires_at_epoch_sec: Some(expires_at),
                })
            }
            TraktTokenPollResult::Pending => Ok(TraktDevicePollResponse {
                status: "pending".to_string(),
                expires_at_epoch_sec: None,
            }),
            TraktTokenPollResult::SlowDown => Ok(TraktDevicePollResponse {
                status: "slow_down".to_string(),
                expires_at_epoch_sec: None,
            }),
            TraktTokenPollResult::Expired => Ok(TraktDevicePollResponse {
                status: "expired".to_string(),
                expires_at_epoch_sec: None,
            }),
            TraktTokenPollResult::Denied => Ok(TraktDevicePollResponse {
                status: "denied".to_string(),
                expires_at_epoch_sec: None,
            }),
        }
    }

    async fn handle_trakt_disconnect(&self) -> Result<(), String> {
        let profile_index = self.active_profile_index().await?;
        let repo = SettingsRepository::new(self.db.clone());
        let existing = repo
            .get_trakt_account(profile_index)
            .await
            .map_err(|e| e.to_string())?;
        repo
            .save_trakt_account(
                profile_index,
                &TraktAccountState {
                    client_id: existing.client_id,
                    client_secret: existing.client_secret,
                    access_token: String::new(),
                    refresh_token: String::new(),
                    expires_at_epoch_sec: 0,
                    connected: false,
                },
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    async fn prepare_authed_trakt(&self, profile_index: i32) -> Result<(String, String), String> {
        let repo = SettingsRepository::new(self.db.clone());
        let mut account = repo
            .get_trakt_account(profile_index)
            .await
            .map_err(|e| e.to_string())?;
        if !account.connected || account.access_token.trim().is_empty() {
            return Err("Trakt account is not connected".to_string());
        }
        let (client_id, client_secret) = resolve_trakt_credentials(Some(&account), None, None)?;
        let tokens = TraktSessionTokens {
            access_token: account.access_token.clone(),
            refresh_token: account.refresh_token.clone(),
            expires_at_epoch_sec: account.expires_at_epoch_sec,
        };
        let (active_access, refreshed) = self
            .trakt_service
            .ensure_valid_access_token(&client_id, &client_secret, &tokens, now_epoch_secs())
            .await
            .map_err(|e| e.to_string())?;
        if let Some(new_tokens) = refreshed {
            account.access_token = new_tokens.access_token;
            account.refresh_token = new_tokens.refresh_token;
            account.expires_at_epoch_sec = new_tokens.expires_at_epoch_sec;
            repo.save_trakt_account(profile_index, &account)
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok((client_id, active_access))
    }

    async fn handle_trakt_scrobble(
        &self,
        action: TraktScrobbleAction,
        media_type: &str,
        imdb_id: &str,
        season: Option<i32>,
        episode: Option<i32>,
        progress: f64,
    ) -> Result<bool, String> {
        let Some(item) =
            TraktScrobbleService::build_scrobble_item(media_type, imdb_id, season, episode)
        else {
            return Ok(false);
        };
        let profile_index = self.active_profile_index().await?;
        let repo = SettingsRepository::new(self.db.clone());
        let mut account = repo
            .get_trakt_account(profile_index)
            .await
            .map_err(|e| e.to_string())?;
        if !account.connected || account.access_token.trim().is_empty() {
            return Ok(false);
        }
        let Ok((client_id, client_secret)) = resolve_trakt_credentials(Some(&account), None, None)
        else {
            return Ok(false);
        };
        let tokens = TraktSessionTokens {
            access_token: account.access_token.clone(),
            refresh_token: account.refresh_token.clone(),
            expires_at_epoch_sec: account.expires_at_epoch_sec,
        };
        let outcome = self
            .trakt_service
            .scrobble_with_refresh(
                &client_id,
                &client_secret,
                &tokens,
                action,
                &item,
                progress,
                now_epoch_secs(),
            )
            .await
            .map_err(|e| e.to_string())?;
        if let Some(refreshed) = outcome.refreshed_tokens {
            account.access_token = refreshed.access_token;
            account.refresh_token = refreshed.refresh_token;
            account.expires_at_epoch_sec = refreshed.expires_at_epoch_sec;
            if let Err(err) = repo.save_trakt_account(profile_index, &account).await {
                tracing::error!(
                    profile_index,
                    error = %err,
                    "Failed to persist refreshed Trakt OAuth tokens after scrobble"
                );
                return Err(format!("Failed to persist refreshed Trakt tokens: {err}"));
            }
        }
        Ok(outcome.sent)
    }

    async fn handle_trakt_sync_now(&self) -> Result<TraktSyncReport, String> {
        let profile_index = self.active_profile_index().await?;
        let (client_id, access_token) = self.prepare_authed_trakt(profile_index).await?;
        let client = self.trakt_service.client();
        let (remote_movies, remote_shows, remote_wl_movies, remote_wl_shows) = tokio::try_join!(
            client.get_watched_movies(&client_id, &access_token),
            client.get_watched_shows(&client_id, &access_token),
            client.get_watchlist_movies(&client_id, &access_token),
            client.get_watchlist_shows(&client_id, &access_token),
        )
        .map_err(|e| e.to_string())?;

        let wp_repo = WatchProgressRepository::new(self.db.clone());
        let lib_repo = LibraryRepository::new(self.db.clone());
        let local_progress = wp_repo
            .list_all_progress(profile_index)
            .await
            .map_err(|e| e.to_string())?;
        let local_library = lib_repo
            .list_items(profile_index)
            .await
            .map_err(|e| e.to_string())?;
        let mut local_watched: HashSet<String> = local_progress
            .iter()
            .filter(|e| e.is_completed)
            .map(|e| e.progress_key.clone())
            .collect();
        let local_lib_keys: HashSet<String> =
            local_library.iter().map(|i| i.item_key.clone()).collect();

        let mut remote_movies_set = HashSet::new();
        let mut remote_eps_set = HashSet::new();
        let mut watched_batch: Vec<MarkWatchedInput> = Vec::new();
        let mut pending_watched_movies = 0usize;
        let mut pending_watched_episodes = 0usize;

        for wm in &remote_movies {
            let Some(imdb) = wm.movie.ids.imdb.as_deref().map(str::trim).filter(|s| !s.is_empty())
            else {
                continue;
            };
            remote_movies_set.insert(imdb.to_string());
            if local_watched.insert(imdb.to_string()) {
                watched_batch.push(MarkWatchedInput {
                    content_id: imdb.to_string(),
                    content_type: "movie".to_string(),
                    video_id: imdb.to_string(),
                    title: if wm.movie.title.trim().is_empty() {
                        imdb.to_string()
                    } else {
                        wm.movie.title.clone()
                    },
                    poster: None,
                    backdrop: None,
                    season_number: None,
                    episode_number: None,
                    episode_title: None,
                    duration_ms: None,
                });
                pending_watched_movies += 1;
            }
        }
        for ws in &remote_shows {
            let Some(imdb) = ws.show.ids.imdb.as_deref().map(str::trim).filter(|s| !s.is_empty())
            else {
                continue;
            };
            let title = if ws.show.title.trim().is_empty() {
                imdb.to_string()
            } else {
                ws.show.title.clone()
            };
            for s in &ws.seasons {
                for ep in &s.episodes {
                    let key = format!("{imdb}_s{}e{}", s.number, ep.number);
                    remote_eps_set.insert(key.clone());
                    if local_watched.insert(key) {
                        watched_batch.push(MarkWatchedInput {
                            content_id: imdb.to_string(),
                            content_type: "series".to_string(),
                            video_id: format!("{imdb}:{}:{}", s.number, ep.number),
                            title: title.clone(),
                            poster: None,
                            backdrop: None,
                            season_number: Some(s.number),
                            episode_number: Some(ep.number),
                            episode_title: None,
                            duration_ms: None,
                        });
                        pending_watched_episodes += 1;
                    }
                }
            }
        }

        let (pulled_watched_movies, pulled_watched_episodes) = if watched_batch.is_empty() {
            (0usize, 0usize)
        } else {
            wp_repo
                .mark_watched_batch(profile_index, watched_batch)
                .await
                .map_err(|e| e.to_string())?;
            (pending_watched_movies, pending_watched_episodes)
        };

        let mut push_movies = Vec::new();
        let mut push_shows: BTreeMap<String, Vec<TraktSyncEpisodeTarget>> = BTreeMap::new();
        for entry in local_progress.iter().filter(|e| e.is_completed) {
            let cid = entry.content_id.trim();
            if !cid.starts_with("tt") {
                continue;
            }
            if entry.content_type.eq_ignore_ascii_case("movie") {
                if !remote_movies_set.contains(cid) && !push_movies.contains(&cid.to_string()) {
                    push_movies.push(cid.to_string());
                }
            } else if let (Some(s), Some(e)) = (entry.season_number, entry.episode_number) {
                let k = format!("{cid}_s{s}e{e}");
                if !remote_eps_set.contains(&k) {
                    push_shows
                        .entry(cid.to_string())
                        .or_default()
                        .push(TraktSyncEpisodeTarget {
                            season: s,
                            episode: e,
                        });
                }
            }
        }
        let pushed_watched_movies = push_movies.len();
        let pushed_watched_episodes: usize = push_shows.values().map(Vec::len).sum();
        if pushed_watched_movies > 0 || pushed_watched_episodes > 0 {
            let shows = push_shows
                .into_iter()
                .map(|(imdb_id, episodes)| TraktSyncShowTarget { imdb_id, episodes })
                .collect();
            client
                .push_history(
                    &client_id,
                    &access_token,
                    &TraktHistoryPush {
                        movies: push_movies,
                        shows,
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
        }

        let mut remote_wl_keys = HashSet::new();
        let mut watchlist_batch: Vec<LibraryItemInput> = Vec::new();
        for (ct, items) in [
            ("movie", remote_wl_movies.iter().filter_map(|i| i.movie.as_ref()).collect::<Vec<_>>()),
            ("series", remote_wl_shows.iter().filter_map(|i| i.show.as_ref()).collect::<Vec<_>>()),
        ] {
            for m in items {
                let Some(imdb) = m.ids.imdb.as_deref().map(str::trim).filter(|s| !s.is_empty())
                else {
                    continue;
                };
                let key = format!("{ct}:{imdb}");
                remote_wl_keys.insert(key.clone());
                if !local_lib_keys.contains(&key) {
                    watchlist_batch.push(LibraryItemInput {
                        content_id: imdb.to_string(),
                        content_type: ct.to_string(),
                        name: if m.title.trim().is_empty() {
                            imdb.to_string()
                        } else {
                            m.title.clone()
                        },
                        poster: None,
                        banner: None,
                        logo: None,
                        description: None,
                        release_info: m.year.map(|y| y.to_string()),
                        imdb_rating: None,
                        genres: Vec::new(),
                        addon_base_url: None,
                        saved_at_epoch_ms: None,
                    });
                }
            }
        }
        let pulled_watchlist = if watchlist_batch.is_empty() {
            0usize
        } else {
            lib_repo
                .upsert_items_batch(profile_index, watchlist_batch)
                .await
                .map_err(|e| e.to_string())?
        };
        let mut wl_movies = Vec::new();
        let mut wl_shows = Vec::new();
        for item in &local_library {
            let cid = item.content_id.trim();
            if !cid.starts_with("tt") {
                continue;
            }
            let ct = item.content_type.trim().to_ascii_lowercase();
            let k = format!("{ct}:{cid}");
            if remote_wl_keys.contains(&k) {
                continue;
            }
            if ct == "movie" {
                wl_movies.push(cid.to_string());
            } else if ct == "series" {
                wl_shows.push(cid.to_string());
            }
        }
        let pushed_watchlist = wl_movies.len() + wl_shows.len();
        if pushed_watchlist > 0 {
            client
                .push_watchlist(
                    &client_id,
                    &access_token,
                    &TraktWatchlistPush {
                        movies: wl_movies,
                        shows: wl_shows,
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
        }

        Ok(TraktSyncReport {
            pulled_watched_movies,
            pulled_watched_episodes,
            pushed_watched_movies,
            pushed_watched_episodes,
            pulled_watchlist,
            pushed_watchlist,
            synced_at_epoch_sec: now_epoch_secs(),
        })
    }
}

fn to_json<T: Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| format!("serialization failed: {e}"))
}

fn arg_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| format!("missing string argument '{key}'"))
}

fn arg_opt_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn arg_bool(args: &Value, key: &str) -> Option<bool> {
    args.get(key).and_then(Value::as_bool)
}

fn arg_i32(args: &Value, key: &str) -> Result<i32, String> {
    args.get(key)
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok())
        .ok_or_else(|| format!("missing integer argument '{key}'"))
}

fn parse_field<T: serde::de::DeserializeOwned>(args: &Value, key: &str) -> Result<T, String> {
    let val = args
        .get(key)
        .cloned()
        .ok_or_else(|| format!("missing object argument '{key}'"))?;
    serde_json::from_value(val).map_err(|e| format!("invalid argument '{key}': {e}"))
}

fn sanitize_download_filename(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    let truncated: String = trimmed.chars().take(120).collect();
    let base = if truncated.is_empty() {
        fallback.to_string()
    } else {
        truncated
    };
    let lower = base.to_ascii_lowercase();
    if [".mkv", ".mp4", ".webm", ".avi", ".mov", ".m4v", ".ts", ".m2ts"]
        .iter()
        .any(|ext| lower.ends_with(ext))
    {
        base
    } else {
        format!("{base}.mkv")
    }
}

fn parse_local_media_filename(name: &str) -> (String, Option<i32>, Option<i32>) {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name);
    let cleaned = stem.replace(['.', '_'], " ");
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    for (idx, word) in words.iter().enumerate() {
        let up = word.to_ascii_uppercase();
        if let Some(rest) = up.strip_prefix('S') {
            if let Some((s_str, e_str)) = rest.split_once('E') {
                if let (Ok(s), Ok(e)) = (s_str.parse::<i32>(), e_str.parse::<i32>()) {
                    let title = if idx > 0 {
                        words[..idx].join(" ")
                    } else {
                        cleaned.trim().to_string()
                    };
                    return (title, Some(s), Some(e));
                }
            }
        }
    }
    (cleaned.trim().to_string(), None, None)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn parse_iso_date_epoch_ms(raw: &str) -> Option<i64> {
    let date_part = raw.trim().get(..10)?;
    let mut parts = date_part.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400_000)
}

fn resolve_trakt_credentials(
    stored: Option<&TraktAccountState>,
    client_id: Option<String>,
    client_secret: Option<String>,
) -> Result<(String, String), String> {
    let non_empty = |v: Option<String>| v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let resolved_id = non_empty(client_id)
        .or_else(|| stored.and_then(|s| non_empty(Some(s.client_id.clone()))))
        .ok_or_else(|| "Trakt Client ID is required in Settings -> Integrations".to_string())?;
    let resolved_secret = non_empty(client_secret)
        .or_else(|| stored.and_then(|s| non_empty(Some(s.client_secret.clone()))))
        .ok_or_else(|| {
            "Trakt Client Secret is required in Settings -> Integrations".to_string()
        })?;
    Ok((resolved_id, resolved_secret))
}
