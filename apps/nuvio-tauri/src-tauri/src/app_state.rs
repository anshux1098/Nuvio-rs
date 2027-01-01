//! Thin Tauri v2 IPC commands and managed application state for `nuvio-core` and `nuvio-storage`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use nuvio_core::addon::normalize_manifest_url;
use nuvio_core::{
    build_mood_rows, build_top_ten_picks, merge_skip_segments, pick_surprise_me, AddonAggregator,
    AddonClient, AddonStreamGroup, AddonSubtitleGroup, AddonTarget, AniSkipClient, CatalogResponse,
    DiscordActivityInput, HomeCatalogSummary, IntroDbClient, Manifest, MetaPreview, MetaResponse,
    MoodShelf, RankedPick, SearchAddonGroup, SkipSegment, SurprisePick, TraktClient,
    TraktDeviceCode, TraktHistoryPush, TraktScrobbleAction, TraktScrobbleService,
    TraktSessionTokens, TraktSyncEpisodeTarget, TraktSyncReport, TraktSyncShowTarget,
    TraktTokenPollResult, TraktWatchlistPush, DEFAULT_DISCORD_CLIENT_ID,
};
use nuvio_engine::{
    send_handoff_payload, should_use_range_proxy, DownloadEngine, DownloadTransferEvent,
    DownloadTransferRequest, EngineError, EngineResult, HandoffManager, HandoffPayload,
    HandoffReceiverInfo, ImageCacheResolver, LocalFileRangeSource, LocalHttpBridge,
    P2pStartRequest, TorrentEngine, TorrentStats, WatchPartyManager, WatchPartyStatus,
    WatchPartySyncPayload, WatchPartyUiEvent,
};
use nuvio_storage::{
    export_backup, import_backup, AddonRepository, CachedStreamLink, ContentTrackPref,
    CreateOfflineDownloadInput, DownloadsRepository, ImageCacheEntryInput, ImageCacheRepository,
    InstalledAddon, InstalledAddonInput, LibraryItem, LibraryItemInput, LibraryRepository,
    LocalSearchEntry, LocalSearchRepository, MarkWatchedInput, NuvioBackupPayload,
    OfflineDownloadRecord, PlayerSettings, ProfileRecord, ProfileRepository, SettingsRepository,
    StorageDatabase, StreamLinkCacheRepository, TrackPreference, TraktAccountState,
    UpsertCachedStreamLink, UpsertContentTrackPref, UpsertWatchProgress, WatchProgressEntry,
    WatchProgressRepository, DOWNLOAD_STATUS_COMPLETED, DOWNLOAD_STATUS_DOWNLOADING,
    DOWNLOAD_STATUS_FAILED, DOWNLOAD_STATUS_PAUSED, DOWNLOAD_STATUS_QUEUED,
    PRIMARY_PROFILE_INDEX, STREAM_LINK_CACHE_TTL_MS,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};
use tokio::sync::{Mutex, RwLock};
use tokio::task::JoinSet;
use tracing_appender::non_blocking::WorkerGuard;
use url::Url;

use crate::discord_rpc::DiscordRpcController;
use crate::logging::{open_directory, DiagnosticsSummary};
use crate::updater::{check_github_release_update, UpdateCheckResult};

pub const DEFAULT_CINEMETA_URL: &str = "https://v3-cinemeta.strem.io/manifest.json";
pub const META_CATALOG_CACHE_TTL: Duration = Duration::from_secs(600);
pub const MANIFEST_STALE_AFTER_MS: i64 = 6 * 60 * 60 * 1000;
pub const IMAGE_CACHE_MAX_BYTES: i64 = 500 * 1024 * 1024;

fn now_epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
pub const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
pub const STREAMS_CHUNK_EVENT: &str = "nuvio://streams-chunk";
pub const DOWNLOADS_UPDATED_EVENT: &str = "nuvio://downloads-updated";
pub const WATCH_PARTY_EVENT: &str = "nuvio://watch-party";
pub const HANDOFF_RECEIVED_EVENT: &str = "nuvio://handoff-received";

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
    if url.to_ascii_lowercase().ends_with(".png") {
        "image/png".to_string()
    } else if url.to_ascii_lowercase().ends_with(".webp") {
        "image/webp".to_string()
    } else {
        "image/jpeg".to_string()
    }
}

struct DiskImageCacheResolver {
    repo: ImageCacheRepository,
    cache_dir: PathBuf,
    http: reqwest::Client,
    in_flight: Mutex<HashMap<String, std::sync::Weak<Mutex<()>>>>,
}

impl DiskImageCacheResolver {
    fn new(db: StorageDatabase, cache_dir: PathBuf) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            repo: ImageCacheRepository::new(db),
            cache_dir,
            http,
            in_flight: Mutex::new(HashMap::new()),
        }
    }
}

fn is_disallowed_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_documentation()
                // CGNAT 100.64.0.0/10
                || (v4.octets()[0] == 100 && (64..=127).contains(&v4.octets()[1]))
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_disallowed_ip(std::net::IpAddr::V4(mapped));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // Unique local fc00::/7
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                // Link-local fe80::/10
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

async fn validate_public_image_url(raw_url: &str) -> EngineResult<Url> {
    let parsed = Url::parse(raw_url.trim())
        .map_err(|e| EngineError::Resolution(format!("invalid image url: {e}")))?;
    let scheme = parsed.scheme();
    if (scheme != "http" && scheme != "https") || !parsed.has_host() {
        return Err(EngineError::Resolution(
            "image url must be http or https".to_string(),
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| EngineError::Resolution("image url missing host".to_string()))?;
    let lower_host = host.trim_end_matches('.').to_ascii_lowercase();
    if lower_host == "localhost" || lower_host.ends_with(".localhost") {
        return Err(EngineError::Resolution(
            "blocked private or loopback image host".to_string(),
        ));
    }
    let unbracketed = lower_host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(&lower_host);
    if let Ok(ip) = unbracketed.parse::<std::net::IpAddr>() {
        if is_disallowed_ip(ip) {
            return Err(EngineError::Resolution(
                "blocked private or loopback image address".to_string(),
            ));
        }
        return Ok(parsed);
    }
    let port = parsed.port_or_known_default().unwrap_or(80);
    if let Ok(addrs) = tokio::net::lookup_host((unbracketed, port)).await {
        for addr in addrs {
            if is_disallowed_ip(addr.ip()) {
                return Err(EngineError::Resolution(
                    "blocked private or loopback image DNS target".to_string(),
                ));
            }
        }
    }
    Ok(parsed)
}

fn evict_oldest_half<V>(map: &mut HashMap<String, (Instant, V)>, max_entries: usize) {
    if map.len() <= max_entries {
        return;
    }
    let mut by_age: Vec<(String, Instant)> =
        map.iter().map(|(k, (t, _))| (k.clone(), *t)).collect();
    by_age.sort_by_key(|(_, t)| *t);
    let remove_count = map.len() / 2;
    for (k, _) in by_age.into_iter().take(remove_count) {
        map.remove(&k);
    }
}

fn is_path_within_dir(target: &Path, base_dir: &Path) -> bool {
    let Ok(canon_base) = std::fs::canonicalize(base_dir) else {
        return false;
    };
    if let Ok(canon_target) = std::fs::canonicalize(target) {
        return canon_target.starts_with(&canon_base);
    }
    // File may already be missing; verify parent directory stays inside downloads_dir.
    if let Some(parent) = target.parent() {
        if let Ok(canon_parent) = std::fs::canonicalize(parent) {
            return canon_parent.starts_with(&canon_base);
        }
    }
    false
}

fn has_known_image_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47])
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
        || bytes.starts_with(b"GIF8")
        || bytes.starts_with(b"BM")
}

fn dir_size_bytes_sync(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_file() {
            total = total.saturating_add(meta.len());
        } else if meta.is_dir() {
            total = total.saturating_add(dir_size_bytes_sync(&entry.path()));
        }
    }
    total
}

#[async_trait]
impl ImageCacheResolver for DiskImageCacheResolver {
    async fn fetch_or_get_image(&self, raw_url: &str) -> EngineResult<(Vec<u8>, String)> {
        let trimmed = raw_url.trim();
        let initial_url = validate_public_image_url(trimmed).await?;

        let url_lock = {
            let mut map = self.in_flight.lock().await;
            if map.len() > 1024 {
                map.retain(|_, v| v.strong_count() > 0);
            }
            if let Some(existing) = map.get(trimmed).and_then(|w| w.upgrade()) {
                existing
            } else {
                let created = Arc::new(Mutex::new(()));
                map.insert(trimmed.to_string(), Arc::downgrade(&created));
                created
            }
        };
        let _per_url_guard = url_lock.lock().await;

        if let Ok(Some(entry)) = self.repo.get_entry(trimmed).await {
            if let Ok(bytes) = tokio::fs::read(&entry.file_path).await {
                let _ = self.repo.touch(trimmed, None).await;
                let mime = infer_image_mime(&bytes, trimmed);
                return Ok((bytes, mime));
            }
        }

        let mut current_url = initial_url;
        let mut resp = None;
        for _ in 0..=5 {
            let r = self
                .http
                .get(current_url.clone())
                .send()
                .await
                .map_err(|e| EngineError::Resolution(format!("image fetch failed: {e}")))?;
            if r.status().is_redirection() {
                let location = r
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| {
                        EngineError::Resolution("image redirect missing Location".to_string())
                    })?;
                let next_url = current_url
                    .join(location)
                    .map_err(|e| EngineError::Resolution(format!("invalid redirect url: {e}")))?;
                current_url = validate_public_image_url(next_url.as_str()).await?;
                continue;
            }
            resp = Some(r);
            break;
        }
        let mut resp = resp.ok_or_else(|| {
            EngineError::Resolution("image fetch exceeded redirect limit".to_string())
        })?;
        if !resp.status().is_success() {
            return Err(EngineError::Resolution(format!(
                "image fetch HTTP {}",
                resp.status().as_u16()
            )));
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
            .map(|s| s.split(';').next().unwrap_or(s).trim().to_string());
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
        let mut vec_bytes = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| EngineError::Resolution(format!("image body read failed: {e}")))?
        {
            if vec_bytes.len().saturating_add(chunk.len()) > MAX_IMAGE_BYTES {
                return Err(EngineError::Resolution(
                    "image exceeds 10 MiB cap".to_string(),
                ));
            }
            vec_bytes.extend_from_slice(&chunk);
        }
        if vec_bytes.is_empty() {
            return Err(EngineError::Resolution("image body empty".to_string()));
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
                    IMAGE_CACHE_MAX_BYTES,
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

/// Extracts and normalizes a `stremio://` deep-link addon manifest URL.
pub fn normalize_deep_link_addon_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    let rest = lower.strip_prefix("stremio://")?;
    let host_part = rest.split(['/', '?', '#']).next().unwrap_or("").trim();
    if host_part.is_empty() {
        return None;
    }
    normalize_manifest_url(trimmed)
        .ok()
        .map(|u| u.to_string())
}

struct P2pRuntime {
    engine: Arc<TorrentEngine>,
    bridge: Arc<LocalHttpBridge>,
}

/// Managed application state shared across Tauri async commands.
pub struct AppState {
    pub addon_client: AddonClient,
    pub addon_aggregator: AddonAggregator,
    pub introdb_client: IntroDbClient,
    pub aniskip_client: AniSkipClient,
    pub trakt_service: Arc<TraktScrobbleService>,
    pub db: StorageDatabase,
    pub manifest_cache: RwLock<HashMap<String, Manifest>>,
    pub meta_cache: RwLock<HashMap<String, (Instant, MetaResponse)>>,
    pub catalog_cache: RwLock<HashMap<String, (Instant, CatalogResponse)>>,
    pub bootstrap_lock: Mutex<()>,
    pub pending_deep_links: Mutex<Vec<String>>,
    log_dir: PathBuf,
    _log_guard: Option<WorkerGuard>,
    torrent_cache_dir: PathBuf,
    downloads_dir: PathBuf,
    bridge: Arc<LocalHttpBridge>,
    p2p_runtime: Arc<Mutex<Option<P2pRuntime>>>,
    download_engine: DownloadEngine,
    download_events_rx: Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<DownloadTransferEvent>>>,
    watch_party: WatchPartyManager,
    watch_party_events_rx: Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<WatchPartyUiEvent>>>,
    handoff: HandoffManager,
    handoff_tx: tokio::sync::mpsc::UnboundedSender<HandoffPayload>,
    handoff_events_rx: Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<HandoffPayload>>>,
}

impl AppState {
    /// Opens SQLite at `db_path` (running migrations) and configures P2P cache and log directory.
    pub async fn initialize(
        db_path: impl AsRef<Path>,
        torrent_cache_dir: impl AsRef<Path>,
        log_dir: impl AsRef<Path>,
        log_guard: Option<WorkerGuard>,
    ) -> Result<Self, String> {
        let db_path = db_path.as_ref();
        let db = StorageDatabase::open(db_path)
            .await
            .map_err(|e| format!("failed to open storage database: {e}"))?;
        let _ = DownloadsRepository::new(db.clone())
            .mark_interrupted_as_paused()
            .await;
        let data_root = db_path
            .parent()
            .unwrap_or_else(|| torrent_cache_dir.as_ref());
        let downloads_dir = data_root.join("downloads");
        let image_cache_dir = torrent_cache_dir
            .as_ref()
            .parent()
            .unwrap_or_else(|| torrent_cache_dir.as_ref())
            .join("images");
        let resolver = Arc::new(DiskImageCacheResolver::new(db.clone(), image_cache_dir));
        let bridge = Arc::new(
            LocalHttpBridge::start_with_resolver(None, Some(resolver))
                .await
                .map_err(|e| format!("failed to start local HTTP bridge: {e}"))?,
        );
        let (download_engine, dl_rx) = DownloadEngine::new();
        let (watch_party, wp_rx) = WatchPartyManager::new();
        let (handoff_tx, handoff_rx) = tokio::sync::mpsc::unbounded_channel();
        let addon_client = AddonClient::new();
        Ok(Self {
            addon_aggregator: AddonAggregator::new(addon_client.clone()),
            addon_client,
            introdb_client: IntroDbClient::new(),
            aniskip_client: AniSkipClient::new(),
            trakt_service: Arc::new(TraktScrobbleService::new(TraktClient::new())),
            db,
            manifest_cache: RwLock::new(HashMap::new()),
            meta_cache: RwLock::new(HashMap::new()),
            catalog_cache: RwLock::new(HashMap::new()),
            bootstrap_lock: Mutex::new(()),
            pending_deep_links: Mutex::new(Vec::new()),
            log_dir: log_dir.as_ref().to_path_buf(),
            _log_guard: log_guard,
            torrent_cache_dir: torrent_cache_dir.as_ref().to_path_buf(),
            downloads_dir,
            bridge,
            p2p_runtime: Arc::new(Mutex::new(None)),
            download_engine,
            download_events_rx: Mutex::new(Some(dl_rx)),
            watch_party,
            watch_party_events_rx: Mutex::new(Some(wp_rx)),
            handoff: HandoffManager::default(),
            handoff_tx,
            handoff_events_rx: Mutex::new(Some(handoff_rx)),
        })
    }

    /// Starts async background forwarders emitting download & Watch Party updates to the WebView.
    pub fn spawn_event_bridges<R: Runtime>(&self, app_handle: AppHandle<R>) {
        tauri::async_runtime::spawn(async move {
            let Some(state) = app_handle.try_state::<AppState>() else {
                return;
            };
            let dl_rx_opt = state.download_events_rx.lock().await.take();
            if let Some(mut dl_rx) = dl_rx_opt {
                let db = state.db.clone();
                let dl_app = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let repo = DownloadsRepository::new(db);
                    while let Some(ev) = dl_rx.recv().await {
                        let updated_row = match ev {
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
                        if let Some(record) = updated_row {
                            let _ = dl_app.emit_to("main", DOWNLOADS_UPDATED_EVENT, &record);
                        }
                    }
                });
            }

            let wp_rx_opt = state.watch_party_events_rx.lock().await.take();
            if let Some(mut wp_rx) = wp_rx_opt {
                let wp_app = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    while let Some(ev) = wp_rx.recv().await {
                        let _ = wp_app.emit_to("main", WATCH_PARTY_EVENT, &ev);
                    }
                });
            }
            let ho_rx_opt = state.handoff_events_rx.lock().await.take();
            if let Some(mut ho_rx) = ho_rx_opt {
                let ho_app = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    while let Some(payload) = ho_rx.recv().await {
                        let _ = ho_app.emit_to("main", HANDOFF_RECEIVED_EVENT, &payload);
                    }
                });
            }
        });
    }

    pub async fn push_deep_link(&self, url: String) {
        let mut pending = self.pending_deep_links.lock().await;
        if !pending.contains(&url) {
            pending.push(url);
        }
    }

    /// Warms up `TorrentEngine` and DHT bootstrap in a background Tokio task without blocking UI launch.
    pub fn spawn_p2p_warmup(&self) {
        let runtime = Arc::clone(&self.p2p_runtime);
        let bridge = Arc::clone(&self.bridge);
        let cache_dir = self.torrent_cache_dir.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            if let Err(err) = init_or_get_p2p_runtime(&runtime, &bridge, &cache_dir).await {
                tracing::warn!("[nuvio-tauri] background P2P DHT warmup failed: {err}");
            } else {
                tracing::info!("[nuvio-tauri] background P2P DHT warmup complete");
            }
        });
    }

    async fn ensure_p2p_runtime(&self) -> Result<(Arc<TorrentEngine>, Arc<LocalHttpBridge>), String> {
        init_or_get_p2p_runtime(&self.p2p_runtime, &self.bridge, &self.torrent_cache_dir).await
    }

    /// Returns the largest active P2P session file length (used to auto-bump mpv buffers for 4K Remuxes).
    pub async fn active_p2p_file_len(&self) -> Option<u64> {
        let guard = self.p2p_runtime.lock().await;
        let rt = guard.as_ref()?;
        rt.engine.max_active_file_len().await
    }

    /// If `url` points at this app's own `LocalHttpBridge` `/stream/<session_id>` endpoint
    /// (excluding `/stream/local-*` and `/stream/offline-*`), returns `(true, exact_file_len)`.
    pub async fn p2p_file_len_for_bridge_url(&self, url: &str) -> (bool, Option<u64>) {
        let guard = self.p2p_runtime.lock().await;
        let Some(ref rt) = *guard else {
            return (false, None);
        };
        let prefix = format!("{}/stream/", rt.bridge.base_url());
        let Some(rest) = url.strip_prefix(&prefix) else {
            return (false, None);
        };
        let session_id = rest.split(['?', '#', '/']).next().unwrap_or("");
        if session_id.is_empty()
            || session_id.starts_with("local-")
            || session_id.starts_with("offline-")
        {
            return (false, None);
        }
        let len = rt.engine.file_len_for_session(session_id).await;
        (len.is_some(), len)
    }

    /// Stops active P2P torrent sessions, downloads, and Watch Party sockets on exit.
    pub async fn shutdown(&self) {
        self.download_engine.cancel_all().await;
        self.watch_party.leave().await;
        self.handoff.stop_receiver().await;
        let guard = self.p2p_runtime.lock().await;
        if let Some(ref rt) = *guard {
            let _ = rt.engine.stop_all().await;
        }
    }

    async fn get_or_fetch_manifest(&self, manifest_url: &str) -> Result<Manifest, String> {
        {
            let cache = self.manifest_cache.read().await;
            if let Some(m) = cache.get(manifest_url) {
                return Ok(m.clone());
            }
        }
        let manifest = self
            .addon_client
            .fetch_manifest(manifest_url, false)
            .await
            .map_err(|e| e.to_string())?;
        let mut cache = self.manifest_cache.write().await;
        cache.insert(manifest_url.to_string(), manifest.clone());
        Ok(manifest)
    }

    pub(crate) async fn active_profile_index(&self) -> Result<i32, String> {
        ProfileRepository::new(self.db.clone())
            .get_active_profile()
            .await
            .map(|p| p.profile_index)
            .map_err(|e| e.to_string())
    }

    async fn effective_addon_profile_index(&self) -> Result<i32, String> {
        let profile = ProfileRepository::new(self.db.clone())
            .get_active_profile()
            .await
            .map_err(|e| e.to_string())?;
        if profile.uses_primary_addons {
            Ok(PRIMARY_PROFILE_INDEX)
        } else {
            Ok(profile.profile_index)
        }
    }
}

async fn init_or_get_p2p_runtime(
    runtime: &Mutex<Option<P2pRuntime>>,
    bridge: &Arc<LocalHttpBridge>,
    torrent_cache_dir: &Path,
) -> Result<(Arc<TorrentEngine>, Arc<LocalHttpBridge>), String> {
    let mut guard = runtime.lock().await;
    if let Some(ref rt) = *guard {
        return Ok((Arc::clone(&rt.engine), Arc::clone(&rt.bridge)));
    }
    let engine = Arc::new(
        TorrentEngine::new(torrent_cache_dir)
            .await
            .map_err(|e| e.to_string())?,
    );
    bridge.attach_torrent_engine(Arc::clone(&engine)).await;
    *guard = Some(P2pRuntime {
        engine: Arc::clone(&engine),
        bridge: Arc::clone(bridge),
    });
    Ok((engine, Arc::clone(bridge)))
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
    pub fn from_manifest(addon: InstalledAddon, manifest: Manifest) -> Self {
        let home_catalogs = manifest.home_catalogs();
        Self {
            addon,
            manifest: Some(manifest),
            home_catalogs,
            error: None,
        }
    }

    pub fn from_error(addon: InstalledAddon, error: String) -> Self {
        Self {
            addon,
            manifest: None,
            home_catalogs: Vec::new(),
            error: Some(error),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootstrapPayload {
    pub active_profile: ProfileRecord,
    pub profiles: Vec<ProfileRecord>,
    pub addons: Vec<AddonWithManifest>,
    pub continue_watching: Vec<WatchProgressEntry>,
    #[serde(default)]
    pub watched_keys: Vec<String>,
    pub library_items: Vec<LibraryItem>,
    pub settings: PlayerSettings,
    pub trakt_connected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct P2pStartResponse {
    pub session_id: String,
    pub stream_url: String,
    pub file_name: String,
    pub file_len: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryToggleResult {
    pub saved: bool,
    pub item: Option<LibraryItem>,
}

async fn build_bootstrap_payload(
    state: &AppState,
    force_refresh: bool,
) -> Result<BootstrapPayload, String> {
    let profile_repo = ProfileRepository::new(state.db.clone());
    let addon_repo = AddonRepository::new(state.db.clone());
    let wp_repo = WatchProgressRepository::new(state.db.clone());
    let lib_repo = LibraryRepository::new(state.db.clone());

    // First-launch bootstrap: seed Cinemeta on Profile 1 if it has zero addons.
    {
        let _guard = state.bootstrap_lock.lock().await;
        let primary_addons = addon_repo
            .list_addons(PRIMARY_PROFILE_INDEX)
            .await
            .map_err(|e| e.to_string())?;
        if primary_addons.is_empty() {
            addon_repo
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
        }
    }

    let profiles = profile_repo.list_profiles().await.map_err(|e| e.to_string())?;
    let active_profile = profile_repo
        .get_active_profile()
        .await
        .map_err(|e| e.to_string())?;
    let installed = addon_repo
        .list_addons(active_profile.profile_index)
        .await
        .map_err(|e| e.to_string())?;

    let now_ms = now_epoch_ms();
    let mut manifest_tasks = JoinSet::new();
    let mut stale_refreshes: Vec<String> = Vec::new();
    for (idx, entry) in installed.iter().cloned().enumerate() {
        let client = state.addon_client.clone();
        let addon_repo_task = addon_repo.clone();
        let mem_cached = if force_refresh {
            None
        } else {
            let guard = state.manifest_cache.read().await;
            guard.get(&entry.manifest_url).cloned()
        };
        let db_cached = if force_refresh || mem_cached.is_some() {
            None
        } else {
            addon_repo
                .get_cached_manifest(&entry.manifest_url)
                .await
                .ok()
                .flatten()
                .and_then(|row| {
                    serde_json::from_str::<Manifest>(&row.manifest_json)
                        .ok()
                        .map(|m| (m, row.updated_at_epoch_ms))
                })
        };
        if let Some((_, updated_at)) = &db_cached {
            if now_ms.saturating_sub(*updated_at) > MANIFEST_STALE_AFTER_MS {
                stale_refreshes.push(entry.manifest_url.clone());
            }
        }
        manifest_tasks.spawn(async move {
            if let Some(m) = mem_cached {
                return (idx, entry, Ok(m));
            }
            if let Some((m, _)) = db_cached {
                return (idx, entry, Ok(m));
            }
            let res = client
                .fetch_manifest(&entry.manifest_url, force_refresh)
                .await
                .map_err(|e| e.to_string());
            if let Ok(ref manifest) = res {
                if let Ok(json) = serde_json::to_string(manifest) {
                    let _ = addon_repo_task
                        .upsert_cached_manifest(&entry.manifest_url, &json, now_epoch_ms())
                        .await;
                }
            }
            (idx, entry, res)
        });
    }

    // Refresh stale cached manifests in the background (SWR) without blocking startup
    for stale_url in stale_refreshes {
        let client = state.addon_client.clone();
        let repo = addon_repo.clone();
        tokio::spawn(async move {
            if let Ok(manifest) = client.fetch_manifest(&stale_url, true).await {
                if let Ok(json) = serde_json::to_string(&manifest) {
                    let _ = repo
                        .upsert_cached_manifest(&stale_url, &json, now_epoch_ms())
                        .await;
                }
            }
        });
    }

    let mut ordered: Vec<Option<AddonWithManifest>> = vec![None; installed.len()];
    while let Some(joined) = manifest_tasks.join_next().await {
        if let Ok((idx, addon, res)) = joined {
            let item = match res {
                Ok(manifest) => {
                    state
                        .manifest_cache
                        .write()
                        .await
                        .insert(addon.manifest_url.clone(), manifest.clone());
                    AddonWithManifest::from_manifest(addon, manifest)
                }
                Err(err) => {
                    tracing::warn!(
                        manifest_url = %addon.manifest_url,
                        error = %err,
                        "[nuvio-tauri] manifest fetch failed"
                    );
                    AddonWithManifest::from_error(addon, err)
                }
            };
            if idx < ordered.len() {
                ordered[idx] = Some(item);
            }
        }
    }

    let addons = ordered.into_iter().flatten().collect();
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
    let settings_repo = SettingsRepository::new(state.db.clone());
    let settings = settings_repo
        .get_typed_player_settings(active_profile.profile_index)
        .await
        .map_err(|e| e.to_string())?;
    let trakt_account = settings_repo
        .get_trakt_account(active_profile.profile_index)
        .await
        .map_err(|e| e.to_string())?;
    let trakt_connected =
        trakt_account.connected && !trakt_account.access_token.trim().is_empty();

    // Index library items and continue watching into SQLite FTS5 asynchronously for instant Ctrl+K search.
    let db_for_index = state.db.clone();
    let profile_idx_for_index = active_profile.profile_index;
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
        tauri::async_runtime::spawn(async move {
            let _ = LocalSearchRepository::new(db_for_index)
                .upsert_batch(profile_idx_for_index, entries_to_index)
                .await;
        });
    }

    Ok(BootstrapPayload {
        active_profile,
        profiles,
        addons,
        continue_watching,
        watched_keys,
        library_items,
        settings,
        trakt_connected,
    })
}

async fn resolve_addon_targets(
    state: &AppState,
    profile_index: i32,
) -> Result<Vec<AddonTarget>, String> {
    let addon_repo = AddonRepository::new(state.db.clone());
    let installed = addon_repo
        .list_addons(profile_index)
        .await
        .map_err(|e| e.to_string())?;

    let mut out = Vec::new();
    for addon in installed.into_iter().filter(|a| a.enabled) {
        if let Ok(manifest) = state.get_or_fetch_manifest(&addon.manifest_url).await {
            out.push(AddonTarget {
                manifest_url: addon.manifest_url,
                manifest,
                sort_order: addon.sort_order,
            });
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn bootstrap_app(
    state: State<'_, AppState>,
    force_refresh: Option<bool>,
) -> Result<BootstrapPayload, String> {
    build_bootstrap_payload(&state, force_refresh.unwrap_or(false)).await
}

#[tauri::command]
pub async fn profile_switch(
    state: State<'_, AppState>,
    profile_index: i32,
) -> Result<BootstrapPayload, String> {
    ProfileRepository::new(state.db.clone())
        .set_active_profile(profile_index)
        .await
        .map_err(|e| e.to_string())?;
    build_bootstrap_payload(&state, false).await
}

#[tauri::command]
pub async fn profile_create(
    state: State<'_, AppState>,
    name: String,
    uses_primary_addons: bool,
) -> Result<BootstrapPayload, String> {
    let created = ProfileRepository::new(state.db.clone())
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
    ProfileRepository::new(state.db.clone())
        .set_active_profile(created.profile_index)
        .await
        .map_err(|e| e.to_string())?;
    build_bootstrap_payload(&state, false).await
}

#[tauri::command]
pub async fn profile_delete(
    state: State<'_, AppState>,
    profile_index: i32,
) -> Result<BootstrapPayload, String> {
    if profile_index == PRIMARY_PROFILE_INDEX {
        return Err("primary profile 1 cannot be deleted".to_string());
    }
    ProfileRepository::new(state.db.clone())
        .delete_profile(profile_index)
        .await
        .map_err(|e| e.to_string())?;
    build_bootstrap_payload(&state, false).await
}

#[tauri::command]
pub async fn addon_install(
    state: State<'_, AppState>,
    url: String,
) -> Result<AddonWithManifest, String> {
    let normalized = normalize_manifest_url(&url).map_err(|e| e.to_string())?;
    let manifest_url = normalized.to_string();

    let manifest = state
        .addon_client
        .fetch_manifest(&manifest_url, true)
        .await
        .map_err(|e| e.to_string())?;

    let profile_index = state.effective_addon_profile_index().await?;
    let repo = AddonRepository::new(state.db.clone());
    let existing = repo.list_addons(profile_index).await.map_err(|e| e.to_string())?;
    let next_order = existing
        .iter()
        .find(|a| a.manifest_url == manifest_url)
        .map(|a| a.sort_order)
        .unwrap_or_else(|| {
            existing
                .iter()
                .map(|a| a.sort_order)
                .max()
                .map(|m| m + 1)
                .unwrap_or(0)
        });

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

    state
        .manifest_cache
        .write()
        .await
        .insert(manifest_url, manifest.clone());

    Ok(AddonWithManifest::from_manifest(addon, manifest))
}

#[tauri::command]
pub async fn addon_toggle(
    state: State<'_, AppState>,
    url: String,
    enabled: bool,
) -> Result<bool, String> {
    let profile_index = state.effective_addon_profile_index().await?;
    AddonRepository::new(state.db.clone())
        .set_addon_enabled(profile_index, &url, enabled)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn addon_remove(state: State<'_, AppState>, url: String) -> Result<bool, String> {
    let profile_index = state.effective_addon_profile_index().await?;
    AddonRepository::new(state.db.clone())
        .remove_addon(profile_index, &url)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn addon_reorder(
    state: State<'_, AppState>,
    ordered_urls: Vec<String>,
) -> Result<Vec<InstalledAddon>, String> {
    let profile_index = state.effective_addon_profile_index().await?;
    let repo = AddonRepository::new(state.db.clone());
    repo.reorder_addons(profile_index, &ordered_urls)
        .await
        .map_err(|e| e.to_string())?;
    repo.list_addons(profile_index)
        .await
        .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamsChunkPayload {
    pub request_id: String,
    pub group: AddonStreamGroup,
}

#[tauri::command]
pub async fn catalog_fetch(
    state: State<'_, AppState>,
    manifest_url: String,
    media_type: String,
    catalog_id: String,
    search: Option<String>,
    genre: Option<String>,
    skip: Option<usize>,
) -> Result<CatalogResponse, String> {
    let cache_key = format!(
        "{}|{}|{}|{}|{}|{}",
        manifest_url,
        media_type,
        catalog_id,
        search.as_deref().unwrap_or(""),
        genre.as_deref().unwrap_or(""),
        skip.unwrap_or(0)
    );
    if search.as_deref().map(str::trim).unwrap_or("").is_empty() {
        let guard = state.catalog_cache.read().await;
        if let Some((fetched_at, payload)) = guard.get(&cache_key) {
            if fetched_at.elapsed() < META_CATALOG_CACHE_TTL {
                return Ok(payload.clone());
            }
        }
    }

    let supports_skip = {
        let cache = state.manifest_cache.read().await;
        cache
            .get(&manifest_url)
            .and_then(|m| {
                m.catalogs
                    .iter()
                    .find(|c| c.id == catalog_id && c.media_type.eq_ignore_ascii_case(&media_type))
            })
            .map(|c| {
                c.extra
                    .iter()
                    .any(|e| e.name.eq_ignore_ascii_case("skip"))
            })
            .unwrap_or(false)
    };

    let res = state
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

    if search.as_deref().map(str::trim).unwrap_or("").is_empty() {
        {
            let mut guard = state.catalog_cache.write().await;
            evict_oldest_half(&mut guard, 200);
            guard.insert(cache_key, (Instant::now(), res.clone()));
        }

        // Index fetched catalog metas into SQLite FTS5 asynchronously (profile_id=0 shared catalog entries).
        if !res.metas.is_empty() {
            let db_for_index = state.db.clone();
            let entries: Vec<LocalSearchEntry> = res
                .metas
                .iter()
                .map(|m| LocalSearchEntry {
                    media_type: m.media_type.clone(),
                    content_id: m.id.clone(),
                    name: m.name.clone(),
                    poster: m.poster.clone(),
                    release_info: m.release_info.clone(),
                    source_kind: "catalog".to_string(),
                })
                .collect();
            tauri::async_runtime::spawn(async move {
                let _ = LocalSearchRepository::new(db_for_index)
                    .upsert_batch(0, entries)
                    .await;
            });
        }
    }

    Ok(res)
}

#[tauri::command]
pub async fn search_addons(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<SearchAddonGroup>, String> {
    let profile_index = state.active_profile_index().await?;
    let targets = resolve_addon_targets(&state, profile_index).await?;
    Ok(state.addon_aggregator.search(&targets, &query).await)
}

#[tauri::command]
pub async fn local_search_query(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<LocalSearchEntry>, String> {
    let profile_index = state.active_profile_index().await?;
    LocalSearchRepository::new(state.db.clone())
        .search_prefix(profile_index, &query, limit.unwrap_or(8))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn image_bridge_url(state: State<'_, AppState>) -> Result<String, String> {
    Ok(state.bridge.base_url())
}

#[tauri::command]
pub async fn meta_fetch(
    state: State<'_, AppState>,
    media_type: String,
    id: String,
) -> Result<MetaResponse, String> {
    let cache_key = format!("{}:{}", media_type.trim().to_ascii_lowercase(), id.trim());
    {
        let guard = state.meta_cache.read().await;
        if let Some((fetched_at, payload)) = guard.get(&cache_key) {
            if fetched_at.elapsed() < META_CATALOG_CACHE_TTL {
                return Ok(payload.clone());
            }
        }
    }

    let started = std::time::Instant::now();
    let profile_index = state.active_profile_index().await?;
    let targets = resolve_addon_targets(&state, profile_index).await?;
    let res = state
        .addon_aggregator
        .fetch_meta(&targets, &media_type, &id)
        .await
        .map_err(|e| e.to_string())?;
    tracing::info!(
        media_type = %media_type,
        id = %id,
        videos = res.meta.videos.len(),
        elapsed_ms = started.elapsed().as_millis() as u64,
        "[nuvio-episode] meta_fetch"
    );

    {
        let mut guard = state.meta_cache.write().await;
        evict_oldest_half(&mut guard, 200);
        guard.insert(cache_key, (Instant::now(), res.clone()));
    }

    let db_for_index = state.db.clone();
    let meta_entry = LocalSearchEntry {
        media_type: res.meta.media_type.clone(),
        content_id: res.meta.id.clone(),
        name: res.meta.name.clone(),
        poster: res.meta.poster.clone(),
        release_info: res.meta.release_info.clone(),
        source_kind: "catalog".to_string(),
    };
    tauri::async_runtime::spawn(async move {
        let _ = LocalSearchRepository::new(db_for_index)
            .upsert_batch(0, vec![meta_entry])
            .await;
    });

    Ok(res)
}

#[tauri::command]
pub async fn streams_fetch(
    state: State<'_, AppState>,
    media_type: String,
    video_id: String,
) -> Result<Vec<AddonStreamGroup>, String> {
    let started = std::time::Instant::now();
    let profile_index = state.active_profile_index().await?;
    let targets = resolve_addon_targets(&state, profile_index).await?;
    let groups = state
        .addon_aggregator
        .fetch_streams(&targets, &media_type, &video_id)
        .await;
    let total_streams: usize = groups.iter().map(|g| g.streams.len()).sum();
    tracing::info!(
        media_type = %media_type,
        video_id = %video_id,
        groups = groups.len(),
        total_streams,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "[nuvio-episode] streams_fetch"
    );
    Ok(groups)
}

#[tauri::command]
pub async fn streams_fetch_progressive<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    request_id: String,
    media_type: String,
    video_id: String,
) -> Result<Vec<AddonStreamGroup>, String> {
    let started = std::time::Instant::now();
    let profile_index = state.active_profile_index().await?;
    let targets = resolve_addon_targets(&state, profile_index).await?;
    let groups = state
        .addon_aggregator
        .fetch_streams_with_callback(&targets, &media_type, &video_id, |group| {
            let _ = app.emit_to(
                "main",
                STREAMS_CHUNK_EVENT,
                StreamsChunkPayload {
                    request_id: request_id.clone(),
                    group,
                },
            );
        })
        .await;
    let total_streams: usize = groups.iter().map(|g| g.streams.len()).sum();
    tracing::info!(
        media_type = %media_type,
        video_id = %video_id,
        groups = groups.len(),
        total_streams,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "[nuvio-episode] streams_fetch_progressive"
    );
    Ok(groups)
}

#[tauri::command]
pub async fn stream_link_cache_get(
    state: State<'_, AppState>,
    cache_key: String,
) -> Result<Option<CachedStreamLink>, String> {
    let profile_index = state.active_profile_index().await?;
    StreamLinkCacheRepository::new(state.db.clone())
        .get_valid(profile_index, &cache_key, STREAM_LINK_CACHE_TTL_MS, None)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn stream_link_cache_set(
    state: State<'_, AppState>,
    entry: UpsertCachedStreamLink,
) -> Result<CachedStreamLink, String> {
    if nuvio_player::config::is_loopback_stream_url(&entry.url) {
        return Err("Loopback proxy URLs are ephemeral and cannot be cached.".to_string());
    }
    let profile_index = state.active_profile_index().await?;
    StreamLinkCacheRepository::new(state.db.clone())
        .upsert(profile_index, entry, None)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn stream_link_cache_invalidate(
    state: State<'_, AppState>,
    cache_key: String,
) -> Result<bool, String> {
    let profile_index = state.active_profile_index().await?;
    StreamLinkCacheRepository::new(state.db.clone())
        .invalidate(profile_index, &cache_key)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn subtitles_fetch(
    state: State<'_, AppState>,
    media_type: String,
    video_id: String,
    video_hash: Option<String>,
    video_size: Option<u64>,
    filename: Option<String>,
) -> Result<Vec<AddonSubtitleGroup>, String> {
    let profile_index = state.active_profile_index().await?;
    let targets = resolve_addon_targets(&state, profile_index).await?;
    Ok(state
        .addon_aggregator
        .fetch_subtitles(
            &targets,
            &media_type,
            &video_id,
            video_hash.as_deref(),
            video_size,
            filename.as_deref(),
        )
        .await)
}

#[tauri::command]
pub async fn library_toggle(
    state: State<'_, AppState>,
    item: LibraryItemInput,
) -> Result<LibraryToggleResult, String> {
    let profile_index = state.active_profile_index().await?;
    let repo = LibraryRepository::new(state.db.clone());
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
            let db = state.db.clone();
            let service = Arc::clone(&state.trakt_service);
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
                let now_sec = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                if let Ok((_, Some(new_tokens))) = service
                    .remove_watchlist_with_refresh(
                        &client_id,
                        &client_secret,
                        &tokens,
                        &payload,
                        now_sec,
                    )
                    .await
                {
                    account.access_token = new_tokens.access_token;
                    account.refresh_token = new_tokens.refresh_token;
                    account.expires_at_epoch_sec = new_tokens.expires_at_epoch_sec;
                    let _ = settings_repo.save_trakt_account(profile_index, &account).await;
                }
            });
        }
        Ok(LibraryToggleResult {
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
            let db = state.db.clone();
            let service = Arc::clone(&state.trakt_service);
            tokio::spawn(async move {
                let Ok((client_id, access)) =
                    prepare_authed_trakt(&db, &service, profile_index).await
                else {
                    return;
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
                let _ = service
                    .client()
                    .push_watchlist(&client_id, &access, &payload)
                    .await;
            });
        }
        Ok(LibraryToggleResult {
            saved: true,
            item: Some(saved),
        })
    }
}

#[tauri::command]
pub async fn library_list(state: State<'_, AppState>) -> Result<Vec<LibraryItem>, String> {
    let profile_index = state.active_profile_index().await?;
    LibraryRepository::new(state.db.clone())
        .list_items(profile_index)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn watch_progress_upsert(
    state: State<'_, AppState>,
    entry: UpsertWatchProgress,
) -> Result<Option<WatchProgressEntry>, String> {
    let profile_index = state.active_profile_index().await?;
    WatchProgressRepository::new(state.db.clone())
        .upsert_progress(profile_index, entry)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn watch_progress_list(
    state: State<'_, AppState>,
) -> Result<Vec<WatchProgressEntry>, String> {
    let profile_index = state.active_profile_index().await?;
    WatchProgressRepository::new(state.db.clone())
        .list_continue_watching(profile_index)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn watch_progress_remove(
    state: State<'_, AppState>,
    progress_key: String,
) -> Result<bool, String> {
    let profile_index = state.active_profile_index().await?;
    WatchProgressRepository::new(state.db.clone())
        .remove_progress(profile_index, &progress_key)
        .await
        .map_err(|e| e.to_string())
}

async fn prepare_authed_trakt(
    db: &StorageDatabase,
    service: &TraktScrobbleService,
    profile_index: i32,
) -> Result<(String, String), String> {
    let repo = SettingsRepository::new(db.clone());
    let mut account = repo
        .get_trakt_account(profile_index)
        .await
        .map_err(|e| e.to_string())?;

    if !account.connected || account.access_token.trim().is_empty() {
        return Err("Trakt account is not connected".to_string());
    }

    let (resolved_id, resolved_secret) = resolve_trakt_credentials(Some(&account), None, None)?;
    let tokens = TraktSessionTokens {
        access_token: account.access_token.clone(),
        refresh_token: account.refresh_token.clone(),
        expires_at_epoch_sec: account.expires_at_epoch_sec,
    };

    let (active_access, refreshed) = service
        .ensure_valid_access_token(&resolved_id, &resolved_secret, &tokens, now_epoch_secs())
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

    Ok((resolved_id, active_access))
}

#[tauri::command]
pub async fn watch_progress_mark_watched(
    state: State<'_, AppState>,
    entry: MarkWatchedInput,
) -> Result<WatchProgressEntry, String> {
    let profile_index = state.active_profile_index().await?;
    let cid = entry.content_id.trim().to_string();
    let ct = entry.content_type.trim().to_string();
    let season_num = entry.season_number;
    let episode_num = entry.episode_number;
    let saved = WatchProgressRepository::new(state.db.clone())
        .mark_watched(profile_index, entry)
        .await
        .map_err(|e| e.to_string())?;

    if cid.starts_with("tt") {
        let db = state.db.clone();
        let service = Arc::clone(&state.trakt_service);
        tokio::spawn(async move {
            let Ok((client_id, access)) =
                prepare_authed_trakt(&db, &service, profile_index).await
            else {
                return;
            };
            let payload = if ct.eq_ignore_ascii_case("movie") {
                TraktHistoryPush {
                    movies: vec![cid],
                    shows: Vec::new(),
                }
            } else if let (Some(s), Some(e)) = (season_num, episode_num) {
                TraktHistoryPush {
                    movies: Vec::new(),
                    shows: vec![TraktSyncShowTarget {
                        imdb_id: cid,
                        episodes: vec![TraktSyncEpisodeTarget {
                            season: s,
                            episode: e,
                        }],
                    }],
                }
            } else {
                return;
            };
            let _ = service.client().push_history(&client_id, &access, &payload).await;
        });
    }

    Ok(saved)
}

#[tauri::command]
pub async fn backup_export(state: State<'_, AppState>) -> Result<String, String> {
    let payload = export_backup(&state.db).await.map_err(|e| e.to_string())?;
    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn backup_import(
    state: State<'_, AppState>,
    json: String,
) -> Result<BootstrapPayload, String> {
    let payload: NuvioBackupPayload =
        serde_json::from_str(&json).map_err(|e| format!("Invalid backup JSON: {e}"))?;
    import_backup(&state.db, &payload)
        .await
        .map_err(|e| e.to_string())?;
    state.manifest_cache.write().await.clear();
    build_bootstrap_payload(&state, false).await
}

#[tauri::command]
pub async fn engine_start_p2p(
    state: State<'_, AppState>,
    info_hash: Option<String>,
    file_idx: Option<usize>,
    magnet_uri: Option<String>,
    sources: Option<Vec<String>>,
    file_must_include: Option<String>,
) -> Result<P2pStartResponse, String> {
    let started = std::time::Instant::now();
    let (engine, bridge) = state.ensure_p2p_runtime().await?;
    let session = engine
        .start_stream(P2pStartRequest {
            info_hash,
            file_idx,
            magnet_uri,
            sources: sources.unwrap_or_default(),
            file_must_include,
        })
        .await
        .map_err(|e| e.to_string())?;

    let stream_url = bridge.stream_url(&session.session_id);
    tracing::info!(
        file_idx = ?file_idx,
        selected_file_idx = session.file_idx,
        file_name = %session.file_name,
        file_len = session.file_len,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "[nuvio-episode] engine_start_p2p"
    );
    Ok(P2pStartResponse {
        session_id: session.session_id,
        stream_url,
        file_name: session.file_name,
        file_len: session.file_len,
    })
}

#[tauri::command]
pub async fn engine_stop_session(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<bool, String> {
    let guard = state.p2p_runtime.lock().await;
    let Some(ref rt) = *guard else {
        return Ok(false);
    };
    let res = rt
        .engine
        .stop_session(&session_id)
        .await
        .map_err(|e| e.to_string())?;
    tracing::info!(
        session_id = %session_id,
        stopped = res,
        "[nuvio-p2p] engine_stop_session completed"
    );
    Ok(res)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TorrentCacheStats {
    pub size_bytes: u64,
    pub cache_dir: String,
}

#[tauri::command]
pub async fn engine_cache_stats(state: State<'_, AppState>) -> Result<TorrentCacheStats, String> {
    let guard = state.p2p_runtime.lock().await;
    let size_bytes = if let Some(ref rt) = *guard {
        rt.engine
            .cache_size_bytes()
            .await
            .map_err(|e| e.to_string())?
    } else {
        let dir = state.torrent_cache_dir.clone();
        tokio::task::spawn_blocking(move || dir_size_bytes_sync(&dir))
            .await
            .map_err(|e| format!("cache stats worker failed: {e}"))?
    };
    Ok(TorrentCacheStats {
        size_bytes,
        cache_dir: state.torrent_cache_dir.to_string_lossy().into_owned(),
    })
}

#[tauri::command]
pub async fn engine_clear_cache(state: State<'_, AppState>) -> Result<u64, String> {
    let guard = state.p2p_runtime.lock().await;
    if let Some(ref rt) = *guard {
        rt.engine.clear_cache().await.map_err(|e| e.to_string())
    } else {
        nuvio_engine::sweep_orphan_cache(&state.torrent_cache_dir)
            .await
            .map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn engine_session_stats(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Option<TorrentStats>, String> {
    let guard = state.p2p_runtime.lock().await;
    let Some(ref rt) = *guard else {
        return Ok(None);
    };
    Ok(rt.engine.stats(&session_id).await)
}

#[tauri::command]
pub async fn introdb_segments(
    state: State<'_, AppState>,
    imdb_id: String,
    content_id: Option<String>,
    video_id: Option<String>,
    season: Option<i32>,
    episode: Option<i32>,
    is_movie: bool,
) -> Result<Vec<SkipSegment>, String> {
    let started = std::time::Instant::now();
    let imdb_opt = if imdb_id.trim().is_empty() {
        None
    } else {
        Some(imdb_id.as_str())
    };
    let (introdb_segments, aniskip_segments) = tokio::join!(
        state
            .introdb_client
            .fetch_skip_segments(&imdb_id, season, episode, is_movie),
        state.aniskip_client.fetch_skip_segments(
            imdb_opt,
            content_id.as_deref(),
            video_id.as_deref(),
            season,
            episode,
            is_movie,
        )
    );
    let segments = merge_skip_segments(introdb_segments, aniskip_segments);
    let found_intro = segments
        .iter()
        .any(|s| s.kind == nuvio_core::SkipSegmentKind::Intro);
    let found_recap = segments
        .iter()
        .any(|s| s.kind == nuvio_core::SkipSegmentKind::Recap);
    let found_outro = segments
        .iter()
        .any(|s| s.kind == nuvio_core::SkipSegmentKind::Outro);
    tracing::info!(
        imdb_id = %imdb_id,
        content_id = ?content_id,
        video_id = ?video_id,
        season = ?season,
        episode = ?episode,
        is_movie,
        found_intro,
        found_recap,
        found_outro,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "[nuvio-episode] introdb_segments"
    );
    Ok(segments)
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

fn non_empty_trimmed(val: Option<String>) -> Option<String> {
    val.map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn resolve_trakt_credentials(
    stored: Option<&TraktAccountState>,
    client_id: Option<String>,
    client_secret: Option<String>,
) -> Result<(String, String), String> {
    let resolved_id = non_empty_trimmed(client_id)
        .or_else(|| stored.and_then(|s| non_empty_trimmed(Some(s.client_id.clone()))))
        .or_else(|| non_empty_trimmed(std::env::var("NUVIO_TRAKT_CLIENT_ID").ok()))
        .ok_or_else(|| {
            "Trakt client_id is required (enter it in Settings or set NUVIO_TRAKT_CLIENT_ID)"
                .to_string()
        })?;

    let resolved_secret = non_empty_trimmed(client_secret)
        .or_else(|| stored.and_then(|s| non_empty_trimmed(Some(s.client_secret.clone()))))
        .or_else(|| non_empty_trimmed(std::env::var("NUVIO_TRAKT_CLIENT_SECRET").ok()))
        .ok_or_else(|| {
            "Trakt client_secret is required (enter it in Settings or set NUVIO_TRAKT_CLIENT_SECRET)"
                .to_string()
        })?;

    Ok((resolved_id, resolved_secret))
}

fn now_epoch_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[tauri::command]
pub async fn settings_get(state: State<'_, AppState>) -> Result<PlayerSettings, String> {
    let active = ProfileRepository::new(state.db.clone())
        .get_active_profile()
        .await
        .map_err(|e| e.to_string())?;
    SettingsRepository::new(state.db.clone())
        .get_typed_player_settings(active.profile_index)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn settings_save(
    state: State<'_, AppState>,
    settings: PlayerSettings,
) -> Result<PlayerSettings, String> {
    let active = ProfileRepository::new(state.db.clone())
        .get_active_profile()
        .await
        .map_err(|e| e.to_string())?;
    SettingsRepository::new(state.db.clone())
        .save_typed_player_settings(active.profile_index, &settings)
        .await
        .map_err(|e| e.to_string())?;
    Ok(settings)
}

#[tauri::command]
pub async fn track_pref_get(
    state: State<'_, AppState>,
    content_id: String,
) -> Result<Option<TrackPreference>, String> {
    let clean_id = content_id.trim();
    if clean_id.is_empty() {
        return Ok(None);
    }
    let active = ProfileRepository::new(state.db.clone())
        .get_active_profile()
        .await
        .map_err(|e| e.to_string())?;
    SettingsRepository::new(state.db.clone())
        .get_typed_track_preference(active.profile_index, clean_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn track_pref_save(
    state: State<'_, AppState>,
    pref: TrackPreference,
) -> Result<(), String> {
    if pref.content_id.trim().is_empty() {
        return Ok(());
    }
    let active = ProfileRepository::new(state.db.clone())
        .get_active_profile()
        .await
        .map_err(|e| e.to_string())?;
    SettingsRepository::new(state.db.clone())
        .save_typed_track_preference(active.profile_index, &pref)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn content_track_pref_get(
    state: State<'_, AppState>,
    content_id: String,
) -> Result<Option<ContentTrackPref>, String> {
    let clean_id = content_id.trim();
    if clean_id.is_empty() {
        return Ok(None);
    }
    let active = ProfileRepository::new(state.db.clone())
        .get_active_profile()
        .await
        .map_err(|e| e.to_string())?;
    SettingsRepository::new(state.db.clone())
        .get_content_track_pref(active.profile_index, clean_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn content_track_pref_set(
    state: State<'_, AppState>,
    pref: UpsertContentTrackPref,
) -> Result<ContentTrackPref, String> {
    let active = ProfileRepository::new(state.db.clone())
        .get_active_profile()
        .await
        .map_err(|e| e.to_string())?;
    SettingsRepository::new(state.db.clone())
        .set_content_track_pref(active.profile_index, &pref)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn trakt_status(state: State<'_, AppState>) -> Result<TraktStatusResponse, String> {
    let active = ProfileRepository::new(state.db.clone())
        .get_active_profile()
        .await
        .map_err(|e| e.to_string())?;
    let acc = SettingsRepository::new(state.db.clone())
        .get_trakt_account(active.profile_index)
        .await
        .map_err(|e| e.to_string())?;

    let env_id = non_empty_trimmed(std::env::var("NUVIO_TRAKT_CLIENT_ID").ok());
    let env_secret = non_empty_trimmed(std::env::var("NUVIO_TRAKT_CLIENT_SECRET").ok());

    let has_secret = !acc.client_secret.trim().is_empty() || env_secret.is_some();
    let connected = acc.connected && !acc.access_token.trim().is_empty();
    let client_id = non_empty_trimmed(Some(acc.client_id))
        .or(env_id)
        .unwrap_or_default();

    Ok(TraktStatusResponse {
        connected,
        client_id,
        has_client_secret: has_secret,
        expires_at_epoch_sec: if connected && acc.expires_at_epoch_sec > 0 {
            Some(acc.expires_at_epoch_sec)
        } else {
            None
        },
    })
}

#[tauri::command]
pub async fn trakt_device_start(
    state: State<'_, AppState>,
    client_id: Option<String>,
    client_secret: Option<String>,
) -> Result<TraktDeviceCode, String> {
    let active = ProfileRepository::new(state.db.clone())
        .get_active_profile()
        .await
        .map_err(|e| e.to_string())?;
    let repo = SettingsRepository::new(state.db.clone());
    let mut existing = repo
        .get_trakt_account(active.profile_index)
        .await
        .map_err(|e| e.to_string())?;

    let (resolved_id, resolved_secret) =
        resolve_trakt_credentials(Some(&existing), client_id, client_secret)?;

    let device = state
        .trakt_service
        .client()
        .request_device_code(&resolved_id)
        .await
        .map_err(|e| e.to_string())?;

    existing.client_id = resolved_id;
    existing.client_secret = resolved_secret;
    repo.save_trakt_account(active.profile_index, &existing)
        .await
        .map_err(|e| e.to_string())?;

    Ok(device)
}

#[tauri::command]
pub async fn trakt_device_poll(
    state: State<'_, AppState>,
    device_code: String,
) -> Result<TraktDevicePollResponse, String> {
    let active = ProfileRepository::new(state.db.clone())
        .get_active_profile()
        .await
        .map_err(|e| e.to_string())?;
    let repo = SettingsRepository::new(state.db.clone());
    let existing = repo
        .get_trakt_account(active.profile_index)
        .await
        .map_err(|e| e.to_string())?;

    let (resolved_id, resolved_secret) = resolve_trakt_credentials(Some(&existing), None, None)?;
    let poll = state
        .trakt_service
        .client()
        .poll_device_token(&resolved_id, &resolved_secret, &device_code)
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
            let account = TraktAccountState {
                client_id: resolved_id,
                client_secret: resolved_secret,
                access_token: tokens.access_token,
                refresh_token: tokens.refresh_token,
                expires_at_epoch_sec: expires_at,
                connected: true,
            };
            repo.save_trakt_account(active.profile_index, &account)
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

#[tauri::command]
pub async fn trakt_disconnect(state: State<'_, AppState>) -> Result<(), String> {
    let active = ProfileRepository::new(state.db.clone())
        .get_active_profile()
        .await
        .map_err(|e| e.to_string())?;
    SettingsRepository::new(state.db.clone())
        .clear_trakt_account(active.profile_index)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn trakt_scrobble(
    state: State<'_, AppState>,
    action: TraktScrobbleAction,
    media_type: String,
    imdb_id: String,
    season: Option<i32>,
    episode: Option<i32>,
    progress: f64,
) -> Result<bool, String> {
    let Some(item) =
        TraktScrobbleService::build_scrobble_item(&media_type, &imdb_id, season, episode)
    else {
        return Ok(false);
    };

    let active = ProfileRepository::new(state.db.clone())
        .get_active_profile()
        .await
        .map_err(|e| e.to_string())?;
    let repo = SettingsRepository::new(state.db.clone());
    let mut account = repo
        .get_trakt_account(active.profile_index)
        .await
        .map_err(|e| e.to_string())?;

    if !account.connected || account.access_token.trim().is_empty() {
        return Ok(false);
    }

    let (resolved_id, resolved_secret) = resolve_trakt_credentials(Some(&account), None, None)?;

    let mut tokens = TraktSessionTokens {
        access_token: account.access_token.clone(),
        refresh_token: account.refresh_token.clone(),
        expires_at_epoch_sec: account.expires_at_epoch_sec,
    };
    let (_, pre_refreshed) = state
        .trakt_service
        .ensure_valid_access_token(&resolved_id, &resolved_secret, &tokens, now_epoch_secs())
        .await
        .map_err(|e| e.to_string())?;
    if let Some(refreshed) = pre_refreshed {
        tokens = refreshed.clone();
        account.access_token = refreshed.access_token;
        account.refresh_token = refreshed.refresh_token;
        account.expires_at_epoch_sec = refreshed.expires_at_epoch_sec;
        repo.save_trakt_account(active.profile_index, &account)
            .await
            .map_err(|e| e.to_string())?;
    }

    let outcome = state
        .trakt_service
        .scrobble_with_refresh(
            &resolved_id,
            &resolved_secret,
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
        repo.save_trakt_account(active.profile_index, &account)
            .await
            .map_err(|e| e.to_string())?;
    }

    Ok(outcome.sent)
}

#[tauri::command]
pub async fn trakt_sync_now(state: State<'_, AppState>) -> Result<TraktSyncReport, String> {
    let profile_index = state.active_profile_index().await?;
    let (client_id, access_token) =
        prepare_authed_trakt(&state.db, &state.trakt_service, profile_index).await?;
    let client = state.trakt_service.client();

    let (remote_movies, remote_shows, remote_wl_movies, remote_wl_shows) = tokio::try_join!(
        client.get_watched_movies(&client_id, &access_token),
        client.get_watched_shows(&client_id, &access_token),
        client.get_watchlist_movies(&client_id, &access_token),
        client.get_watchlist_shows(&client_id, &access_token),
    )
    .map_err(|e| e.to_string())?;

    let wp_repo = WatchProgressRepository::new(state.db.clone());
    let lib_repo = LibraryRepository::new(state.db.clone());

    let local_progress = wp_repo
        .list_all_progress(profile_index)
        .await
        .map_err(|e| e.to_string())?;
    let local_library = lib_repo
        .list_items(profile_index)
        .await
        .map_err(|e| e.to_string())?;

    let mut local_watched_keys: std::collections::HashSet<String> = local_progress
        .iter()
        .filter(|e| e.is_completed)
        .map(|e| e.progress_key.clone())
        .collect();
    let local_library_keys: std::collections::HashSet<String> =
        local_library.iter().map(|i| i.item_key.clone()).collect();

    let mut remote_watched_movie_ids = std::collections::HashSet::new();
    let mut remote_watched_episode_keys = std::collections::HashSet::new();
    let mut pulled_watched_movies = 0usize;
    let mut pulled_watched_episodes = 0usize;

    for wm in &remote_movies {
        let Some(imdb) = wm.movie.ids.imdb.as_deref().map(str::trim).filter(|s| !s.is_empty())
        else {
            continue;
        };
        remote_watched_movie_ids.insert(imdb.to_string());
        if local_watched_keys.insert(imdb.to_string()) {
            match wp_repo
                .mark_watched(
                    profile_index,
                    MarkWatchedInput {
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
                    },
                )
                .await
            {
                Ok(_) => pulled_watched_movies += 1,
                Err(e) => tracing::warn!("trakt_sync_now movie mark_watched failed for {imdb}: {e}"),
            }
        }
    }

    for ws in &remote_shows {
        let Some(imdb) = ws.show.ids.imdb.as_deref().map(str::trim).filter(|s| !s.is_empty())
        else {
            continue;
        };
        let show_title = if ws.show.title.trim().is_empty() {
            imdb.to_string()
        } else {
            ws.show.title.clone()
        };
        for season in &ws.seasons {
            for ep in &season.episodes {
                let ep_key = format!("{imdb}_s{}e{}", season.number, ep.number);
                remote_watched_episode_keys.insert(ep_key.clone());
                if local_watched_keys.insert(ep_key) {
                    match wp_repo
                        .mark_watched(
                            profile_index,
                            MarkWatchedInput {
                                content_id: imdb.to_string(),
                                content_type: "series".to_string(),
                                video_id: format!("{imdb}:{}:{}", season.number, ep.number),
                                title: show_title.clone(),
                                poster: None,
                                backdrop: None,
                                season_number: Some(season.number),
                                episode_number: Some(ep.number),
                                episode_title: None,
                                duration_ms: None,
                            },
                        )
                        .await
                    {
                        Ok(_) => pulled_watched_episodes += 1,
                        Err(e) => tracing::warn!(
                            "trakt_sync_now episode mark_watched failed for {imdb} S{}E{}: {e}",
                            season.number,
                            ep.number
                        ),
                    }
                }
            }
        }
    }

    // Collect local completed items missing on Trakt and push in a single batch
    let mut push_movies = Vec::new();
    let mut push_shows_map: std::collections::BTreeMap<String, Vec<TraktSyncEpisodeTarget>> =
        std::collections::BTreeMap::new();
    for entry in local_progress.iter().filter(|e| e.is_completed) {
        let cid = entry.content_id.trim();
        if !cid.starts_with("tt") {
            continue;
        }
        if entry.content_type.eq_ignore_ascii_case("movie") {
            if !remote_watched_movie_ids.contains(cid) && !push_movies.contains(&cid.to_string()) {
                push_movies.push(cid.to_string());
            }
        } else if let (Some(s), Some(e)) = (entry.season_number, entry.episode_number) {
            let ep_key = format!("{cid}_s{s}e{e}");
            if !remote_watched_episode_keys.contains(&ep_key) {
                push_shows_map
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
    let pushed_watched_episodes: usize = push_shows_map.values().map(Vec::len).sum();
    if pushed_watched_movies > 0 || pushed_watched_episodes > 0 {
        let shows = push_shows_map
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

    // Pull Trakt watchlist movies & shows into LibraryRepository and push missing local IMDb library items
    let mut remote_wl_keys = std::collections::HashSet::new();
    let mut pulled_watchlist = 0usize;

    for (content_type, items) in [
        ("movie", remote_wl_movies.iter().filter_map(|i| i.movie.as_ref()).collect::<Vec<_>>()),
        ("series", remote_wl_shows.iter().filter_map(|i| i.show.as_ref()).collect::<Vec<_>>()),
    ] {
        for media in items {
            let Some(imdb) = media.ids.imdb.as_deref().map(str::trim).filter(|s| !s.is_empty())
            else {
                continue;
            };
            let key = format!("{content_type}:{imdb}");
            remote_wl_keys.insert(key.clone());
            if !local_library_keys.contains(&key) {
                match lib_repo
                    .upsert_item(
                        profile_index,
                        LibraryItemInput {
                            content_id: imdb.to_string(),
                            content_type: content_type.to_string(),
                            name: if media.title.trim().is_empty() {
                                imdb.to_string()
                            } else {
                                media.title.clone()
                            },
                            poster: None,
                            banner: None,
                            logo: None,
                            description: None,
                            release_info: media.year.map(|y| y.to_string()),
                            imdb_rating: None,
                            genres: Vec::new(),
                            addon_base_url: None,
                            saved_at_epoch_ms: None,
                        },
                    )
                    .await
                {
                    Ok(_) => pulled_watchlist += 1,
                    Err(e) => {
                        tracing::warn!("trakt_sync_now watchlist upsert failed for {key}: {e}");
                    }
                }
            }
        }
    }

    let mut wl_push_movies = Vec::new();
    let mut wl_push_shows = Vec::new();
    for item in &local_library {
        let cid = item.content_id.trim();
        if !cid.starts_with("tt") {
            continue;
        }
        let ct = item.content_type.trim().to_ascii_lowercase();
        let key = format!("{ct}:{cid}");
        if remote_wl_keys.contains(&key) {
            continue;
        }
        if ct == "movie" {
            wl_push_movies.push(cid.to_string());
        } else if ct == "series" {
            wl_push_shows.push(cid.to_string());
        }
    }
    let pushed_watchlist = wl_push_movies.len() + wl_push_shows.len();
    if pushed_watchlist > 0 {
        client
            .push_watchlist(
                &client_id,
                &access_token,
                &TraktWatchlistPush {
                    movies: wl_push_movies,
                    shows: wl_push_shows,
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

#[tauri::command]
pub async fn deep_link_take_pending(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let mut guard = state.pending_deep_links.lock().await;
    Ok(std::mem::take(&mut *guard))
}

#[tauri::command]
pub async fn diagnostics_summary(state: State<'_, AppState>) -> Result<DiagnosticsSummary, String> {
    let active_idx = state.active_profile_index().await?;
    let settings = SettingsRepository::new(state.db.clone())
        .get_typed_player_settings(active_idx)
        .await
        .map_err(|e| e.to_string())?;
    let cache_size_bytes = {
        let guard = state.p2p_runtime.lock().await;
        if let Some(ref rt) = *guard {
            rt.engine.cache_size_bytes().await.unwrap_or(0)
        } else {
            0
        }
    };

    Ok(DiagnosticsSummary {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        target_arch: std::env::consts::ARCH.to_string(),
        target_os: std::env::consts::OS.to_string(),
        graphics_profile: settings.graphics_profile,
        hwdec_mode: settings.hwdec_mode,
        log_dir: state.log_dir.to_string_lossy().into_owned(),
        cache_dir: state.torrent_cache_dir.to_string_lossy().into_owned(),
        cache_size_bytes,
    })
}

#[tauri::command]
pub async fn diagnostics_open_logs_folder(state: State<'_, AppState>) -> Result<(), String> {
    let dir = state.log_dir.clone();
    tokio::task::spawn_blocking(move || open_directory(&dir))
        .await
        .map_err(|e| format!("Failed to open logs folder task: {e}"))?
}

#[tauri::command]
pub async fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '"')
    {
        return Err("Invalid URL format".to_string());
    }
    let parsed = Url::parse(trimmed).map_err(|e| format!("Invalid URL: {e}"))?;
    if parsed.scheme() != "https" || !parsed.has_host() {
        return Err("Only HTTPS external URLs are permitted".to_string());
    }
    let target = parsed.to_string();
    tokio::task::spawn_blocking(move || {
        #[cfg(target_os = "windows")]
        {
            std::process::Command::new("explorer.exe")
                .arg(&target)
                .spawn()
                .map_err(|e| format!("Failed to open external URL: {e}"))?;
        }
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("open")
                .arg(&target)
                .spawn()
                .map_err(|e| format!("Failed to open external URL: {e}"))?;
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            std::process::Command::new("xdg-open")
                .arg(&target)
                .spawn()
                .map_err(|e| format!("Failed to open external URL: {e}"))?;
        }
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| format!("Failed to spawn external browser opener: {e}"))?
}

fn find_exe_in_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn resolve_external_player_exe(
    preset: &str,
    custom_path: Option<&str>,
) -> Result<PathBuf, String> {
    if let Some(raw) = custom_path.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        if p.is_file() {
            return Ok(p);
        }
        return Err(format!("Configured external player path not found: {raw}"));
    }

    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from);
    let program_files_x86 = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from);

    let (candidates, path_bin): (Vec<PathBuf>, &str) = match preset.trim().to_ascii_lowercase().as_str() {
        "vlc" => {
            let mut c = Vec::new();
            if let Some(ref pf) = program_files {
                c.push(pf.join("VideoLAN").join("VLC").join("vlc.exe"));
            }
            if let Some(ref pf86) = program_files_x86 {
                c.push(pf86.join("VideoLAN").join("VLC").join("vlc.exe"));
            }
            if let Some(ref lad) = local_app_data {
                c.push(lad.join("Programs").join("VLC").join("vlc.exe"));
            }
            (c, if cfg!(windows) { "vlc.exe" } else { "vlc" })
        }
        "mpv" => {
            let mut c = Vec::new();
            if let Some(ref lad) = local_app_data {
                c.push(lad.join("Programs").join("mpv").join("mpv.exe"));
            }
            if let Some(ref pf) = program_files {
                c.push(pf.join("mpv").join("mpv.exe"));
            }
            c.push(PathBuf::from(r"C:\ProgramData\chocolatey\bin\mpv.exe"));
            (c, if cfg!(windows) { "mpv.exe" } else { "mpv" })
        }
        "mpc_hc" | "mpc-hc" => {
            let mut c = Vec::new();
            if let Some(ref pf) = program_files {
                c.push(pf.join("MPC-HC").join("mpc-hc64.exe"));
                c.push(pf.join("K-Lite Codec Pack").join("MPC-HC64").join("mpc-hc64.exe"));
            }
            if let Some(ref pf86) = program_files_x86 {
                c.push(pf86.join("MPC-HC").join("mpc-hc.exe"));
            }
            (c, if cfg!(windows) { "mpc-hc64.exe" } else { "mpc-hc" })
        }
        "none" | "" => {
            return Err(
                "No external player configured. Select VLC, mpv, MPC-HC, or a custom executable in Settings."
                    .to_string(),
            );
        }
        other => {
            return Err(format!(
                "Unsupported external player preset '{other}'. Set a custom executable path in Settings."
            ));
        }
    };

    for path in candidates {
        if path.is_file() {
            return Ok(path);
        }
    }
    if let Some(found) = find_exe_in_path(path_bin) {
        return Ok(found);
    }

    Err(format!(
        "Could not locate {preset} automatically. Specify its executable path in Settings -> Playback."
    ))
}

#[tauri::command]
pub async fn open_in_external_player(
    state: State<'_, AppState>,
    url: String,
    title: Option<String>,
) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c == '"') {
        return Err("Invalid playback URL".to_string());
    }
    let parsed = Url::parse(trimmed).map_err(|e| format!("Invalid playback URL: {e}"))?;
    let scheme = parsed.scheme();
    if (scheme != "http" && scheme != "https") || !parsed.has_host() {
        return Err("Only http:// and https:// URLs can be handed off to an external player".to_string());
    }

    let profile_index = state.active_profile_index().await?;
    let settings = SettingsRepository::new(state.db.clone())
        .get_typed_player_settings(profile_index)
        .await
        .map_err(|e| e.to_string())?;
    let preset_clone = settings.external_player_preset.clone();
    let custom_path_clone = settings.external_player_path.clone();
    let target_url = parsed.to_string();
    let preset_lower = settings.external_player_preset.trim().to_ascii_lowercase();
    tokio::task::spawn_blocking(move || {
        let exe = resolve_external_player_exe(&preset_clone, custom_path_clone.as_deref())?;
        let mut cmd = std::process::Command::new(&exe);
        cmd.arg(&target_url);
        if preset_lower == "mpv" {
            if let Some(t) = title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                cmd.arg(format!("--force-media-title={t}"));
            }
        }
        cmd.spawn()
            .map_err(|e| format!("Failed to launch external player: {e}"))?;
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| format!("Failed to spawn external player task: {e}"))?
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

fn parse_local_media_filename(file_name: &str) -> (String, Option<i32>, Option<i32>) {
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    let cleaned = stem.replace(['.', '_'], " ");
    let words: Vec<&str> = cleaned.split_whitespace().collect();

    for (idx, w) in words.iter().enumerate() {
        let lower = w.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix('s') {
            if let Some((s_str, e_str)) = rest.split_once('e') {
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

    // Trim trailing release/resolution noise without stripping years that belong to the title
    // (e.g. "Blade Runner 2049" or "Blade.Runner.2049.2017.2160p.mkv").
    let is_release_tag = |lw: &str| {
        matches!(
            lw,
            "2160p"
                | "1080p"
                | "720p"
                | "480p"
                | "4k"
                | "uhd"
                | "hdr"
                | "hdr10"
                | "remux"
                | "bluray"
                | "bdrip"
                | "webrip"
                | "web-dl"
                | "webdl"
                | "web"
                | "hdtv"
                | "x264"
                | "x265"
                | "hevc"
        )
    };
    let is_release_year = |w: &str| -> bool {
        let stripped = w
            .trim_start_matches('(')
            .trim_end_matches(')')
            .trim_start_matches('[')
            .trim_end_matches(']');
        if stripped.len() != 4 || !stripped.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
        matches!(stripped.parse::<u32>(), Ok(1920..=2030))
    };

    let tag_cut = words
        .iter()
        .position(|w| is_release_tag(&w.to_ascii_lowercase()));

    let mut cut_idx = tag_cut.unwrap_or(words.len());
    // Strip a release year immediately preceding the first release tag (keeping earlier title numbers like 2049).
    if let Some(tag_idx) = tag_cut {
        if tag_idx >= 2 && is_release_year(words[tag_idx - 1]) {
            cut_idx = tag_idx - 1;
        }
    } else if words.len() >= 2 && is_release_year(words[words.len() - 1]) {
        // Without release tags, only strip a trailing release year token in 1920..=2030.
        cut_idx = words.len() - 1;
    }

    let title = if cut_idx > 0 {
        words[..cut_idx].join(" ")
    } else {
        cleaned.trim().to_string()
    };
    (title, None, None)
}

#[tauri::command]
pub async fn local_media_register_file(
    state: State<'_, AppState>,
    path: String,
) -> Result<LocalMediaPlayResult, String> {
    let trimmed = path.trim();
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
    let allowed = [".mkv", ".mp4", ".webm", ".avi", ".mov", ".m4v", ".ts", ".m2ts"]
        .iter()
        .any(|ext| lower_name.ends_with(ext));
    if !allowed {
        return Err(format!(
            "Unsupported media extension for '{file_name}'. Drop a .mkv, .mp4, .webm, .mov, .m4v, .ts, or .avi file."
        ));
    }

    let source = LocalFileRangeSource::from_path(&path_buf)
        .await
        .map_err(|e| e.to_string())?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let session_id = format!("local-{ts:016x}");
    state
        .bridge
        .register_source(session_id.clone(), Arc::new(source))
        .await;
    let stream_url = state.bridge.stream_url(&session_id);
    let (parsed_title, season_number, episode_number) = parse_local_media_filename(&file_name);

    Ok(LocalMediaPlayResult {
        session_id,
        stream_url,
        file_name,
        parsed_title,
        season_number,
        episode_number,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpProxyStartResponse {
    pub proxied: bool,
    pub session_id: Option<String>,
    pub stream_url: String,
    pub headers: Option<HashMap<String, String>>,
    pub range_supported: bool,
    pub total_len: Option<u64>,
}

/// Starts an in-process 8-worker parallel Range proxy for remote non-HLS HTTP(S) streams.
/// Loopback proxies (e.g. `veloce-4k` `/play/<token>`) and HLS playlists bypass proxying cleanly.
#[tauri::command]
pub async fn http_proxy_start(
    state: State<'_, AppState>,
    url: String,
    headers: Option<HashMap<String, String>>,
    video_size: Option<u64>,
) -> Result<HttpProxyStartResponse, String> {
    let trimmed = url.trim().to_string();
    let parsed = Url::parse(&trimmed).map_err(|e| format!("Invalid stream URL: {e}"))?;
    if !should_use_range_proxy(&parsed) {
        return Ok(HttpProxyStartResponse {
            proxied: false,
            session_id: None,
            stream_url: trimmed,
            headers,
            range_supported: false,
            total_len: video_size,
        });
    }

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let session_id = format!("http-{ts:016x}");
    let (stream_url, range_supported, total_len) = state
        .bridge
        .open_and_register_http_proxy(session_id.clone(), trimmed, headers.as_ref(), video_size)
        .await
        .map_err(|e| e.to_string())?;

    Ok(HttpProxyStartResponse {
        proxied: true,
        session_id: Some(session_id),
        stream_url,
        headers: None,
        range_supported,
        total_len: (total_len > 0).then_some(total_len).or(video_size),
    })
}

#[tauri::command]
pub async fn local_media_unregister(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<bool, String> {
    Ok(state.bridge.unregister_source(session_id.trim()).await)
}

#[tauri::command]
pub async fn meta_related(
    state: State<'_, AppState>,
    media_type: String,
    id: String,
    title: Option<String>,
    genres: Option<Vec<String>>,
) -> Result<Vec<MetaPreview>, String> {
    let clean_type = media_type.trim().to_ascii_lowercase();
    let clean_id = id.trim().to_string();
    let profile_index = state.active_profile_index().await?;

    // 1. Try Trakt public /related endpoint when an IMDb ID and Trakt client_id are available.
    if clean_id.starts_with("tt") {
        let acc = SettingsRepository::new(state.db.clone())
            .get_trakt_account(profile_index)
            .await
            .ok();
        let client_id = resolve_trakt_credentials(acc.as_ref(), None, None)
            .ok()
            .map(|(cid, _)| cid);
        if let Some(cid) = client_id {
            if let Ok(related) = state
                .trakt_service
                .client()
                .get_related(&cid, &clean_type, &clean_id, 18)
                .await
            {
                let mut mapped = Vec::new();
                for item in related {
                    let Some(imdb) = item
                        .ids
                        .imdb
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| s.starts_with("tt"))
                    else {
                        continue;
                    };
                    if imdb == clean_id {
                        continue;
                    }
                    mapped.push(MetaPreview {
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
                    });
                }
                if !mapped.is_empty() {
                    return Ok(mapped);
                }
            }
        }
    }

    // 2. Fallback: search enabled catalog addons using franchise root keywords + primary genre.
    let targets = resolve_addon_targets(&state, profile_index).await?;
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    seen.insert(clean_id.clone());

    if let Some(raw_title) = title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let franchise_query = raw_title
            .split([':', '-'])
            .next()
            .unwrap_or(raw_title)
            .trim();
        if franchise_query.len() >= 2 {
            for group in state.addon_aggregator.search(&targets, franchise_query).await {
                for m in group.metas {
                    if m.media_type.eq_ignore_ascii_case(&clean_type) && seen.insert(m.id.clone()) {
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
            let cached_manifest = {
                state
                    .manifest_cache
                    .read()
                    .await
                    .get(&target.manifest_url)
                    .cloned()
            };
            let manifest = match cached_manifest {
                Some(m) => m,
                None => match state.addon_client.fetch_manifest(&target.manifest_url, false).await {
                    Ok(m) => m,
                    Err(_) => continue,
                },
            };
            if let Some(cat) = manifest.catalogs.iter().find(|c| {
                c.media_type.eq_ignore_ascii_case(&clean_type)
                    && c.extra
                        .iter()
                        .any(|e| e.name.eq_ignore_ascii_case("genre"))
            }) {
                if let Ok(res) = state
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

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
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
    let days = days_from_civil(year, month, day);
    Some(days * 86_400_000)
}

#[tauri::command]
pub async fn calendar_upcoming(state: State<'_, AppState>) -> Result<Vec<CalendarEpisodeItem>, String> {
    let profile_index = state.active_profile_index().await?;
    let lib_items = LibraryRepository::new(state.db.clone())
        .list_items(profile_index)
        .await
        .map_err(|e| e.to_string())?;
    let cw_items = WatchProgressRepository::new(state.db.clone())
        .list_continue_watching(profile_index)
        .await
        .map_err(|e| e.to_string())?;
    let targets = resolve_addon_targets(&state, profile_index).await?;

    let mut tracked_series: Vec<(String, String, String, Option<String>)> = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();

    for item in lib_items {
        let ct = item.content_type.trim().to_ascii_lowercase();
        if matches!(ct.as_str(), "series" | "tv" | "anime") && seen_ids.insert(item.content_id.clone()) {
            tracked_series.push((ct, item.content_id, item.name, item.poster));
        }
    }
    for cw in cw_items {
        let ct = cw.content_type.trim().to_ascii_lowercase();
        if matches!(ct.as_str(), "series" | "tv" | "anime") && seen_ids.insert(cw.content_id.clone()) {
            tracked_series.push((ct, cw.content_id, cw.title, cw.poster));
        }
    }
    tracked_series.truncate(24);

    if tracked_series.is_empty() || targets.is_empty() {
        return Ok(Vec::new());
    }

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let min_ms = now_ms - 14 * 86_400_000;
    let max_ms = now_ms + 45 * 86_400_000;

    let mut join_set = JoinSet::new();
    for (ct, cid, fallback_title, fallback_poster) in tracked_series {
        let cache_key = format!("{}:{}", ct, cid);
        let cached = {
            let guard = state.meta_cache.read().await;
            guard
                .get(&cache_key)
                .filter(|(t, _)| t.elapsed() < META_CATALOG_CACHE_TTL)
                .map(|(_, m)| m.clone())
        };
        let aggregator = state.addon_aggregator.clone();
        let tgs = targets.clone();
        join_set.spawn(async move {
            let meta = if let Some(m) = cached {
                Some(m)
            } else {
                aggregator.fetch_meta(&tgs, &ct, &cid).await.ok()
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
                thumbnail: ep.thumbnail.or_else(|| meta_res.meta.background.clone()),
                released_iso: rel.clone(),
                released_epoch_ms: rel_ms,
            });
        }
    }

    events.sort_by_key(|e| (e.released_epoch_ms, e.season_number, e.episode_number));
    Ok(events)
}

#[tauri::command]
pub async fn discord_update_presence<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    activity: Option<DiscordActivityInput>,
) -> Result<(), String> {
    let Some(discord) = app.try_state::<DiscordRpcController>() else {
        return Ok(());
    };
    let profile_index = state.active_profile_index().await?;
    let settings = SettingsRepository::new(state.db.clone())
        .get_typed_player_settings(profile_index)
        .await
        .map_err(|e| e.to_string())?;

    if !settings.discord_rpc_enabled {
        discord.clear();
        return Ok(());
    }

    let client_id = settings
        .discord_client_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_DISCORD_CLIENT_ID)
        .to_string();
    discord.update_async(client_id, activity);
    Ok(())
}

#[tauri::command]
pub async fn app_check_update<R: Runtime>(app: AppHandle<R>) -> Result<UpdateCheckResult, String> {
    let current_version = app.package_info().version.to_string();
    let updater_has_pubkey = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.get("pubkey"))
        .and_then(|v| v.as_str())
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);

    if updater_has_pubkey {
        use tauri_plugin_updater::UpdaterExt;
        if let Ok(updater) = app.updater() {
            match updater.check().await {
                Ok(Some(update)) => {
                    return Ok(UpdateCheckResult {
                        current_version,
                        latest_version: update.version,
                        update_available: true,
                        release_url: update.download_url.to_string(),
                        download_url: Some(update.download_url.to_string()),
                        asset_name: None,
                        portable_url: None,
                        portable_asset_name: None,
                        notes: update.body,
                        source: "tauri_updater".to_string(),
                    });
                }
                Ok(None) => {
                    return Ok(UpdateCheckResult {
                        current_version: current_version.clone(),
                        latest_version: current_version,
                        update_available: false,
                        release_url:
                            "https://github.com/anshux1098/Nuvio-rs/releases/latest".to_string(),
                        download_url: None,
                        asset_name: None,
                        portable_url: None,
                        portable_asset_name: None,
                        notes: None,
                        source: "tauri_updater".to_string(),
                    });
                }
                Err(e) => {
                    tracing::warn!("tauri updater check failed, falling back to GitHub check: {e}");
                }
            }
        }
    }

    let _ = app.state::<AppState>();
    check_github_release_update(&current_version, std::env::consts::ARCH).await
}

#[tauri::command]
pub async fn app_install_update<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    let updater_has_pubkey = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.get("pubkey"))
        .and_then(|v| v.as_str())
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);

    if !updater_has_pubkey {
        return Err("Signed Tauri updater public key is not configured for this build.".to_string());
    }

    use tauri_plugin_updater::UpdaterExt;
    let updater = app.updater().map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
        return Ok(false);
    };

    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| e.to_string())?;
    app.restart();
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

#[tauri::command]
pub async fn downloads_list(state: State<'_, AppState>) -> Result<DownloadsSnapshotDto, String> {
    let profile_id = state.active_profile_index().await?;
    let items = DownloadsRepository::new(state.db.clone())
        .list(profile_id)
        .await
        .map_err(|e| e.to_string())?;
    let total_disk_bytes = DownloadEngine::directory_size_bytes(&state.downloads_dir)
        .await
        .unwrap_or(0);
    Ok(DownloadsSnapshotDto {
        items,
        total_disk_bytes,
        downloads_dir: state.downloads_dir.to_string_lossy().into_owned(),
    })
}

#[tauri::command]
pub async fn downloads_start(
    state: State<'_, AppState>,
    input: StartDownloadInput,
) -> Result<OfflineDownloadRecord, String> {
    let profile_id = state.active_profile_index().await?;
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
        let Some(url) = source_url.as_deref() else {
            return Err("Download requires a valid HTTP(S) URL or P2P info_hash".to_string());
        };
        let parsed = Url::parse(url).map_err(|e| format!("Invalid download URL: {e}"))?;
        if parsed.scheme() != "http" && parsed.scheme() != "https" {
            return Err("Only HTTP/HTTPS or P2P streams can be downloaded offline".to_string());
        }
    }

    static DOWNLOAD_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let seq = DOWNLOAD_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let id = format!("dl-{ts:x}-{seq:x}");
    let fallback_name = if let (Some(s), Some(e)) = (input.season_number, input.episode_number) {
        format!("{} S{:02}E{:02}", input.title, s, e)
    } else {
        input.title.clone()
    };
    let safe_name = sanitize_download_filename(
        input
            .suggested_file_name
            .as_deref()
            .unwrap_or(&fallback_name),
        &fallback_name,
    );
    let disk_name = format!("{id}-{safe_name}");
    let target_path = state.downloads_dir.join(&disk_name);

    let headers = input.headers.unwrap_or_default();
    let sources = input.sources.unwrap_or_default();
    let headers_json = serde_json::to_string(&headers).unwrap_or_else(|_| "{}".to_string());
    let sources_json = serde_json::to_string(&sources).unwrap_or_else(|_| "[]".to_string());
    let source_kind = if is_p2p { "p2p" } else { "http" }.to_string();

    let record = DownloadsRepository::new(state.db.clone())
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

    state
        .download_engine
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
            p2p_temp_dir: state.downloads_dir.join(".p2p_tmp"),
        })
        .await
        .map_err(|e| e.to_string())?;

    Ok(record)
}

#[tauri::command]
pub async fn downloads_pause<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<OfflineDownloadRecord>, String> {
    let profile_id = state.active_profile_index().await?;
    let repo = DownloadsRepository::new(state.db.clone());
    let Some(existing) = repo.get(&id).await.map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    if existing.profile_id != profile_id {
        return Err("Download does not belong to the active profile".to_string());
    }
    let was_active = state.download_engine.pause(&id).await;
    if !was_active {
        let updated = repo
            .update_state(
                id,
                DOWNLOAD_STATUS_PAUSED,
                None,
                None,
                None,
                None,
                None,
            )
            .await
            .map_err(|e| e.to_string())?;
        if let Some(ref rec) = updated {
            let _ = app.emit_to("main", DOWNLOADS_UPDATED_EVENT, rec);
        }
        return Ok(updated);
    }
    repo.get(id).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn downloads_resume(
    state: State<'_, AppState>,
    id: String,
) -> Result<OfflineDownloadRecord, String> {
    let profile_id = state.active_profile_index().await?;
    let repo = DownloadsRepository::new(state.db.clone());
    let rec = repo
        .get(&id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("Download '{id}' not found"))?;
    if rec.profile_id != profile_id {
        return Err("Download does not belong to the active profile".to_string());
    }
    if rec.status == DOWNLOAD_STATUS_COMPLETED {
        return Ok(rec);
    }

    let headers: HashMap<String, String> =
        serde_json::from_str(&rec.headers_json).unwrap_or_default();
    let sources: Vec<String> = serde_json::from_str(&rec.sources_json).unwrap_or_default();

    let updated = repo
        .update_state(
            id.clone(),
            DOWNLOAD_STATUS_QUEUED,
            None,
            None,
            None,
            None,
            None,
        )
        .await
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| rec.clone());

    state
        .download_engine
        .enqueue(DownloadTransferRequest {
            id,
            target_path: PathBuf::from(&rec.file_path),
            source_kind: rec.source_kind,
            source_url: rec.source_url,
            headers,
            info_hash: rec.info_hash,
            file_idx: rec.file_idx.and_then(|v| usize::try_from(v).ok()),
            file_must_include: rec.file_must_include,
            sources,
            p2p_temp_dir: state.downloads_dir.join(".p2p_tmp"),
        })
        .await
        .map_err(|e| e.to_string())?;

    Ok(updated)
}

#[tauri::command]
pub async fn downloads_remove(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let profile_id = state.active_profile_index().await?;
    let repo = DownloadsRepository::new(state.db.clone());
    let Some(existing) = repo.get(&id).await.map_err(|e| e.to_string())? else {
        return Ok(false);
    };
    if existing.profile_id != profile_id {
        return Err("Download does not belong to the active profile".to_string());
    }
    let _ = state
        .download_engine
        .pause_and_wait(&id, Duration::from_secs(2))
        .await;
    let removed = repo.delete(&id).await.map_err(|e| e.to_string())?;
    let Some(record) = removed else {
        return Ok(false);
    };
    let path = PathBuf::from(record.file_path);
    let downloads_dir = state.downloads_dir.clone();
    let path_for_check = path.clone();
    let within_downloads = tokio::task::spawn_blocking(move || {
        is_path_within_dir(&path_for_check, &downloads_dir)
    })
    .await
    .unwrap_or(false);
    if !within_downloads {
        tracing::warn!(
            path = %path.display(),
            "refused to delete download path outside downloads_dir"
        );
        return Ok(true);
    }
    let part_path = nuvio_engine::downloads::part_file_path(&path);
    for candidate in [&path, &part_path] {
        let mut deleted_or_missing = false;
        for _ in 0..8 {
            match tokio::fs::remove_file(candidate).await {
                Ok(()) => {
                    deleted_or_missing = true;
                    break;
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    deleted_or_missing = true;
                    break;
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(120)).await,
            }
        }
        if !deleted_or_missing {
            tracing::warn!(
                path = %candidate.display(),
                "could not delete download file immediately (still in use)"
            );
        }
    }
    Ok(true)
}

#[tauri::command]
pub async fn downloads_play(
    state: State<'_, AppState>,
    id: String,
) -> Result<LocalMediaPlayResult, String> {
    let profile_id = state.active_profile_index().await?;
    let repo = DownloadsRepository::new(state.db.clone());
    let rec = repo
        .get(&id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("Download '{id}' not found"))?;
    if rec.profile_id != profile_id {
        return Err("Download does not belong to the active profile".to_string());
    }
    if rec.status != DOWNLOAD_STATUS_COMPLETED {
        return Err("Download is not finished yet".to_string());
    }
    let path_buf = PathBuf::from(&rec.file_path);
    let source = LocalFileRangeSource::from_path(&path_buf)
        .await
        .map_err(|e| format!("Offline media file missing or unreadable: {e}"))?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let session_id = format!("offline-{ts:016x}");
    state
        .bridge
        .register_source(session_id.clone(), Arc::new(source))
        .await;
    let stream_url = state.bridge.stream_url(&session_id);
    Ok(LocalMediaPlayResult {
        session_id,
        stream_url,
        file_name: rec.file_name,
        parsed_title: rec.title,
        season_number: rec.season_number,
        episode_number: rec.episode_number,
    })
}

#[tauri::command]
pub async fn downloads_open_folder(state: State<'_, AppState>) -> Result<(), String> {
    tokio::fs::create_dir_all(&state.downloads_dir)
        .await
        .map_err(|e| format!("Failed to create downloads folder: {e}"))?;
    let dir = state.downloads_dir.clone();
    tokio::task::spawn_blocking(move || open_directory(&dir))
        .await
        .map_err(|e| format!("Failed to open downloads folder task: {e}"))?
}

#[tauri::command]
pub async fn watch_party_status(state: State<'_, AppState>) -> Result<WatchPartyStatus, String> {
    Ok(state.watch_party.status().await)
}

#[tauri::command]
pub async fn watch_party_host(
    state: State<'_, AppState>,
    room_code: Option<String>,
    nickname: String,
    port: Option<u16>,
) -> Result<WatchPartyStatus, String> {
    state
        .watch_party
        .host_room(room_code, nickname, port)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn watch_party_join(
    state: State<'_, AppState>,
    server_url: String,
    room_code: String,
    nickname: String,
) -> Result<WatchPartyStatus, String> {
    state
        .watch_party
        .join_room(server_url, room_code, nickname)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn watch_party_sync(
    state: State<'_, AppState>,
    payload: WatchPartySyncPayload,
) -> Result<(), String> {
    state
        .watch_party
        .send_sync(payload)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn watch_party_chat(state: State<'_, AppState>, text: String) -> Result<(), String> {
    state
        .watch_party
        .send_chat(text)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn watch_party_leave(state: State<'_, AppState>) -> Result<(), String> {
    state.watch_party.leave().await;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeDiscoveryFeed {
    pub top_ten: Vec<RankedPick>,
    pub mood_rows: Vec<MoodShelf>,
    pub surprise_pick: Option<SurprisePick>,
}

#[tauri::command]
pub async fn home_discovery_feed(
    items: Vec<MetaPreview>,
    watched_keys: Vec<String>,
    preferred_genres: Option<Vec<String>>,
    seed: Option<usize>,
) -> Result<HomeDiscoveryFeed, String> {
    let watched_set: std::collections::HashSet<String> = watched_keys.into_iter().collect();
    let genres = preferred_genres.unwrap_or_default();
    let top_ten = build_top_ten_picks(&items);
    let mood_rows = build_mood_rows(&items);
    let surprise_pick = pick_surprise_me(&items, &watched_set, &genres, seed.unwrap_or(0));
    Ok(HomeDiscoveryFeed {
        top_ten,
        mood_rows,
        surprise_pick,
    })
}

#[tauri::command]
pub async fn handoff_start_receiver(
    state: State<'_, AppState>,
) -> Result<HandoffReceiverInfo, String> {
    state
        .handoff
        .start_receiver(state.handoff_tx.clone())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn handoff_stop_receiver(state: State<'_, AppState>) -> Result<bool, String> {
    state.handoff.stop_receiver().await;
    Ok(true)
}

#[tauri::command]
pub async fn handoff_status(
    state: State<'_, AppState>,
) -> Result<Option<HandoffReceiverInfo>, String> {
    Ok(state.handoff.status().await)
}

#[tauri::command]
pub async fn handoff_send(target_url: String, payload: HandoffPayload) -> Result<bool, String> {
    send_handoff_payload(&target_url, payload)
        .await
        .map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::{normalize_deep_link_addon_url, AddonWithManifest, DEFAULT_CINEMETA_URL};
    use nuvio_core::Manifest;
    use nuvio_storage::InstalledAddon;
    use serde_json::json;

    #[test]
    fn addon_with_manifest_dto_preserves_cinemeta_home_catalogs() {
        let raw = json!({
            "id": "com.linvo.cinemeta",
            "version": "3.0.14",
            "description": "The official addon for movie and series catalogs",
            "name": "Cinemeta",
            "resources": ["catalog", "meta", "addon_catalog"],
            "types": ["movie", "series"],
            "idPrefixes": ["tt"],
            "catalogs": [
                {
                    "type": "movie",
                    "id": "top",
                    "name": "Popular",
                    "extra": [
                        { "name": "genre", "options": ["Action"] },
                        { "name": "search" },
                        { "name": "skip" }
                    ]
                },
                {
                    "type": "movie",
                    "id": "year",
                    "name": "New",
                    "extra": [
                        { "name": "genre", "options": ["2026"], "isRequired": true },
                        { "name": "skip" }
                    ]
                },
                {
                    "type": "series",
                    "id": "curated",
                    "name": "Curated"
                }
            ]
        });

        let manifest =
            Manifest::from_json_value(&raw, Some(DEFAULT_CINEMETA_URL)).expect("manifest parses");
        let dto = AddonWithManifest::from_manifest(
            InstalledAddon {
                profile_id: 1,
                manifest_url: DEFAULT_CINEMETA_URL.to_string(),
                enabled: true,
                sort_order: 0,
            },
            manifest,
        );

        let serialized = serde_json::to_value(&dto).expect("serialize AddonWithManifest");
        let home_catalogs = serialized["home_catalogs"]
            .as_array()
            .expect("home_catalogs array");
        assert_eq!(home_catalogs.len(), 2);
        assert_eq!(home_catalogs[0]["catalogId"], "top");
        assert_eq!(home_catalogs[0]["mediaType"], "movie");
        assert_eq!(home_catalogs[0]["isHomeCatalog"], true);
        assert_eq!(home_catalogs[1]["catalogId"], "curated");
        assert_eq!(home_catalogs[1]["mediaType"], "series");
    }

    #[test]
    fn normalizes_stremio_deep_link_addon_urls_and_rejects_others() {
        assert_eq!(
            normalize_deep_link_addon_url("stremio://v3-cinemeta.strem.io"),
            Some("https://v3-cinemeta.strem.io/manifest.json".to_string())
        );
        assert_eq!(
            normalize_deep_link_addon_url("  STREMIO://torrentio.strem.fun/lite/manifest.json  "),
            Some("https://torrentio.strem.fun/lite/manifest.json".to_string())
        );
        assert_eq!(
            normalize_deep_link_addon_url("https://v3-cinemeta.strem.io/manifest.json"),
            None
        );
        assert_eq!(normalize_deep_link_addon_url("javascript:alert(1)"), None);
        assert_eq!(normalize_deep_link_addon_url("stremio://"), None);
    }
}
