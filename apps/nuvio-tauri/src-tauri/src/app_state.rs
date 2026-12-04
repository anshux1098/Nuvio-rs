//! Thin Tauri v2 IPC commands and managed application state for `nuvio-core` and `nuvio-storage`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nuvio_core::addon::normalize_manifest_url;
use nuvio_core::{
    AddonAggregator, AddonClient, AddonStreamGroup, AddonSubtitleGroup, AddonTarget,
    CatalogResponse, HomeCatalogSummary, IntroDbClient, Manifest, MetaResponse, SearchAddonGroup,
    SkipSegment, TraktClient, TraktDeviceCode, TraktScrobbleAction, TraktScrobbleService,
    TraktSessionTokens, TraktTokenPollResult,
};
use nuvio_engine::{LocalHttpBridge, P2pStartRequest, TorrentEngine, TorrentStats};
use nuvio_storage::{
    export_backup, import_backup, AddonRepository, ContentTrackPref, InstalledAddon,
    InstalledAddonInput, LibraryItem, LibraryItemInput, LibraryRepository, MarkWatchedInput,
    NuvioBackupPayload, PlayerSettings, ProfileRecord, ProfileRepository, SettingsRepository,
    StorageDatabase, TrackPreference, TraktAccountState, UpsertContentTrackPref,
    UpsertWatchProgress, WatchProgressEntry, WatchProgressRepository, PRIMARY_PROFILE_INDEX,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime, State};
use tokio::sync::{Mutex, RwLock};
use tokio::task::JoinSet;
use tracing_appender::non_blocking::WorkerGuard;

use crate::logging::{open_directory, DiagnosticsSummary};
use crate::updater::{check_github_release_update, UpdateCheckResult};

pub const DEFAULT_CINEMETA_URL: &str = "https://v3-cinemeta.strem.io/manifest.json";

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
    pub trakt_service: TraktScrobbleService,
    pub db: StorageDatabase,
    pub manifest_cache: RwLock<HashMap<String, Manifest>>,
    pub bootstrap_lock: Mutex<()>,
    pub pending_deep_links: Mutex<Vec<String>>,
    log_dir: PathBuf,
    _log_guard: Option<WorkerGuard>,
    torrent_cache_dir: PathBuf,
    p2p_runtime: Arc<Mutex<Option<P2pRuntime>>>,
}

impl AppState {
    /// Opens SQLite at `db_path` (running migrations) and configures P2P cache and log directory.
    pub async fn initialize(
        db_path: impl AsRef<Path>,
        torrent_cache_dir: impl AsRef<Path>,
        log_dir: impl AsRef<Path>,
        log_guard: Option<WorkerGuard>,
    ) -> Result<Self, String> {
        let db = StorageDatabase::open(db_path)
            .await
            .map_err(|e| format!("failed to open storage database: {e}"))?;
        let addon_client = AddonClient::new();
        Ok(Self {
            addon_aggregator: AddonAggregator::new(addon_client.clone()),
            addon_client,
            introdb_client: IntroDbClient::new(),
            trakt_service: TraktScrobbleService::new(TraktClient::new()),
            db,
            manifest_cache: RwLock::new(HashMap::new()),
            bootstrap_lock: Mutex::new(()),
            pending_deep_links: Mutex::new(Vec::new()),
            log_dir: log_dir.as_ref().to_path_buf(),
            _log_guard: log_guard,
            torrent_cache_dir: torrent_cache_dir.as_ref().to_path_buf(),
            p2p_runtime: Arc::new(Mutex::new(None)),
        })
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
        let cache_dir = self.torrent_cache_dir.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            if let Err(err) = init_or_get_p2p_runtime(&runtime, &cache_dir).await {
                tracing::warn!("[nuvio-tauri] background P2P DHT warmup failed: {err}");
            } else {
                tracing::info!("[nuvio-tauri] background P2P DHT warmup complete");
            }
        });
    }

    async fn ensure_p2p_runtime(&self) -> Result<(Arc<TorrentEngine>, Arc<LocalHttpBridge>), String> {
        init_or_get_p2p_runtime(&self.p2p_runtime, &self.torrent_cache_dir).await
    }

    /// Stops active P2P torrent sessions cleanly during window close or application exit.
    pub async fn shutdown(&self) {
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

    async fn active_profile_index(&self) -> Result<i32, String> {
        ProfileRepository::new(self.db.clone())
            .get_active_profile()
            .await
            .map(|p| p.profile_index)
            .map_err(|e| e.to_string())
    }
}

async fn init_or_get_p2p_runtime(
    runtime: &Mutex<Option<P2pRuntime>>,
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
    let bridge = Arc::new(
        LocalHttpBridge::start(Some(Arc::clone(&engine)))
            .await
            .map_err(|e| e.to_string())?,
    );
    *guard = Some(P2pRuntime {
        engine: Arc::clone(&engine),
        bridge: Arc::clone(&bridge),
    });
    Ok((engine, bridge))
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

    let mut manifest_tasks = JoinSet::new();
    for (idx, entry) in installed.iter().cloned().enumerate() {
        let client = state.addon_client.clone();
        let cached = if force_refresh {
            None
        } else {
            let guard = state.manifest_cache.read().await;
            guard.get(&entry.manifest_url).cloned()
        };
        manifest_tasks.spawn(async move {
            if let Some(m) = cached {
                return (idx, entry, Ok(m));
            }
            let res = client
                .fetch_manifest(&entry.manifest_url, force_refresh)
                .await
                .map_err(|e| e.to_string());
            (idx, entry, res)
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
                    eprintln!(
                        "[nuvio-tauri] manifest fetch failed for {}: {err}",
                        addon.manifest_url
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

    let profile_index = state.active_profile_index().await?;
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
    let profile_index = state.active_profile_index().await?;
    AddonRepository::new(state.db.clone())
        .set_addon_enabled(profile_index, &url, enabled)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn addon_remove(state: State<'_, AppState>, url: String) -> Result<bool, String> {
    let profile_index = state.active_profile_index().await?;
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
    let profile_index = state.active_profile_index().await?;
    let repo = AddonRepository::new(state.db.clone());
    repo.reorder_addons(profile_index, &ordered_urls)
        .await
        .map_err(|e| e.to_string())?;
    repo.list_addons(profile_index)
        .await
        .map_err(|e| e.to_string())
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

    state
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
        .map_err(|e| e.to_string())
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
pub async fn meta_fetch(
    state: State<'_, AppState>,
    media_type: String,
    id: String,
) -> Result<MetaResponse, String> {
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
        Ok(LibraryToggleResult {
            saved: false,
            item: None,
        })
    } else {
        let saved = repo
            .upsert_item(profile_index, item)
            .await
            .map_err(|e| e.to_string())?;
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

#[tauri::command]
pub async fn watch_progress_mark_watched(
    state: State<'_, AppState>,
    entry: MarkWatchedInput,
) -> Result<WatchProgressEntry, String> {
    let profile_index = state.active_profile_index().await?;
    WatchProgressRepository::new(state.db.clone())
        .mark_watched(profile_index, entry)
        .await
        .map_err(|e| e.to_string())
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
    rt.engine
        .stop_session(&session_id)
        .await
        .map_err(|e| e.to_string())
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
        0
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
    season: Option<i32>,
    episode: Option<i32>,
    is_movie: bool,
) -> Result<Vec<SkipSegment>, String> {
    let started = std::time::Instant::now();
    let segments = state
        .introdb_client
        .fetch_skip_segments(&imdb_id, season, episode, is_movie)
        .await;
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

    let tokens = TraktSessionTokens {
        access_token: account.access_token.clone(),
        refresh_token: account.refresh_token.clone(),
        expires_at_epoch_sec: account.expires_at_epoch_sec,
    };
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
    open_directory(&state.log_dir)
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
            if let Ok(Some(update)) = updater.check().await {
                return Ok(UpdateCheckResult {
                    current_version,
                    latest_version: update.version,
                    update_available: true,
                    release_url: update.download_url.to_string(),
                    download_url: Some(update.download_url.to_string()),
                    asset_name: None,
                    notes: update.body,
                    source: "tauri_updater".to_string(),
                });
            }
        }
    }

    let _ = app.state::<AppState>();
    check_github_release_update(&current_version, std::env::consts::ARCH).await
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
