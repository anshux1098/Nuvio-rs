//! Thin Tauri v2 IPC commands and managed application state for `nuvio-core` and `nuvio-storage`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nuvio_core::addon::normalize_manifest_url;
use nuvio_core::{
    score_stream, AddonClient, CatalogResponse, HomeCatalogSummary, IntroDbClient, Manifest,
    MetaResponse, ScrobbleDeduplicator, SkipSegment, StreamItem, StreamScore, SubtitleItem,
    TraktClient, TraktDeviceCode, TraktScrobbleAction, TraktScrobbleItem, TraktTokenPollResult,
};
use nuvio_engine::{LocalHttpBridge, P2pStartRequest, TorrentEngine, TorrentStats};
use nuvio_storage::{
    AddonRepository, InstalledAddon, InstalledAddonInput, LibraryItem, LibraryItemInput,
    LibraryRepository, PlayerSettings, ProfileRecord, ProfileRepository, SettingsRepository,
    StorageDatabase, TrackPreference, TraktAccountState, UpsertWatchProgress, WatchProgressEntry,
    WatchProgressRepository, PRIMARY_PROFILE_INDEX,
};
use serde::{Deserialize, Serialize};
use tauri::State;
use tokio::sync::{Mutex, RwLock};
use tokio::task::JoinSet;

pub const DEFAULT_CINEMETA_URL: &str = "https://v3-cinemeta.strem.io/manifest.json";

struct P2pRuntime {
    engine: Arc<TorrentEngine>,
    bridge: Arc<LocalHttpBridge>,
}

/// Managed application state shared across Tauri async commands.
pub struct AppState {
    pub addon_client: AddonClient,
    pub introdb_client: IntroDbClient,
    pub trakt_client: TraktClient,
    pub scrobble_dedup: Mutex<ScrobbleDeduplicator>,
    pub db: StorageDatabase,
    pub manifest_cache: RwLock<HashMap<String, Manifest>>,
    pub bootstrap_lock: Mutex<()>,
    torrent_cache_dir: PathBuf,
    p2p_runtime: Arc<Mutex<Option<P2pRuntime>>>,
}

impl AppState {
    /// Opens SQLite at `db_path` (running migrations) and configures lazy P2P cache directory.
    pub async fn initialize(
        db_path: impl AsRef<Path>,
        torrent_cache_dir: impl AsRef<Path>,
    ) -> Result<Self, String> {
        let db = StorageDatabase::open(db_path)
            .await
            .map_err(|e| format!("failed to open storage database: {e}"))?;
        Ok(Self {
            addon_client: AddonClient::new(),
            introdb_client: IntroDbClient::new(),
            trakt_client: TraktClient::new(),
            scrobble_dedup: Mutex::new(ScrobbleDeduplicator::new()),
            db,
            manifest_cache: RwLock::new(HashMap::new()),
            bootstrap_lock: Mutex::new(()),
            torrent_cache_dir: torrent_cache_dir.as_ref().to_path_buf(),
            p2p_runtime: Arc::new(Mutex::new(None)),
        })
    }

    /// Warms up `TorrentEngine` and DHT bootstrap in a background Tokio task without blocking UI launch.
    pub fn spawn_p2p_warmup(&self) {
        let runtime = Arc::clone(&self.p2p_runtime);
        let cache_dir = self.torrent_cache_dir.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            if let Err(err) = init_or_get_p2p_runtime(&runtime, &cache_dir).await {
                eprintln!("[nuvio-tauri] background P2P DHT warmup failed: {err}");
            } else {
                eprintln!("[nuvio-tauri] background P2P DHT warmup complete");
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
    pub library_items: Vec<LibraryItem>,
    pub settings: PlayerSettings,
    pub trakt_connected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchAddonGroup {
    pub addon_id: String,
    pub addon_name: String,
    pub manifest_url: String,
    pub catalog_id: String,
    pub catalog_name: String,
    pub media_type: String,
    pub metas: Vec<nuvio_core::MetaPreview>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoredStreamItem {
    #[serde(flatten)]
    pub stream: StreamItem,
    pub score: StreamScore,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddonStreamGroup {
    pub addon_id: String,
    pub addon_name: String,
    pub manifest_url: String,
    pub streams: Vec<ScoredStreamItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct P2pStartResponse {
    pub session_id: String,
    pub stream_url: String,
    pub file_name: String,
    pub file_len: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddonSubtitleGroup {
    pub addon_id: String,
    pub addon_name: String,
    pub manifest_url: String,
    pub subtitles: Vec<SubtitleItem>,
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
        library_items,
        settings,
        trakt_connected,
    })
}

async fn resolve_enabled_addons_with_manifests(
    state: &AppState,
    profile_index: i32,
) -> Result<Vec<(InstalledAddon, Manifest)>, String> {
    let addon_repo = AddonRepository::new(state.db.clone());
    let installed = addon_repo
        .list_addons(profile_index)
        .await
        .map_err(|e| e.to_string())?;

    let mut out = Vec::new();
    for addon in installed.into_iter().filter(|a| a.enabled) {
        if let Ok(manifest) = state.get_or_fetch_manifest(&addon.manifest_url).await {
            out.push((addon, manifest));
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
    let trimmed = query.trim().to_string();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    let profile_index = state.active_profile_index().await?;
    let enabled_addons = resolve_enabled_addons_with_manifests(&state, profile_index).await?;

    let mut targets = Vec::new();
    for (addon, manifest) in enabled_addons {
        for cat in manifest.catalogs.iter().filter(|c| c.is_search_catalog()) {
            targets.push((
                addon.sort_order,
                targets.len(),
                manifest.id.clone(),
                manifest.name.clone(),
                addon.manifest_url.clone(),
                cat.id.clone(),
                cat.display_name().to_string(),
                cat.media_type.clone(),
            ));
        }
    }

    let mut join_set = JoinSet::new();
    for (sort_order, seq, addon_id, addon_name, manifest_url, cat_id, cat_name, media_type) in
        targets
    {
        let client = state.addon_client.clone();
        let q = trimmed.clone();
        join_set.spawn(async move {
            let res = client
                .fetch_catalog(
                    &manifest_url,
                    &media_type,
                    &cat_id,
                    Some(&q),
                    None,
                    None,
                    false,
                    false,
                )
                .await;
            (
                sort_order,
                seq,
                addon_id,
                addon_name,
                manifest_url,
                cat_id,
                cat_name,
                media_type,
                res,
            )
        });
    }

    let mut results = Vec::new();
    while let Some(joined) = join_set.join_next().await {
        if let Ok((
            sort_order,
            seq,
            addon_id,
            addon_name,
            manifest_url,
            catalog_id,
            catalog_name,
            media_type,
            Ok(cat_res),
        )) = joined
        {
            if !cat_res.metas.is_empty() {
                results.push((
                    sort_order,
                    seq,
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
    }

    results.sort_by_key(|(order, seq, _)| (*order, *seq));
    Ok(results.into_iter().map(|(_, _, g)| g).collect())
}

#[tauri::command]
pub async fn meta_fetch(
    state: State<'_, AppState>,
    media_type: String,
    id: String,
) -> Result<MetaResponse, String> {
    let profile_index = state.active_profile_index().await?;
    let enabled_addons = resolve_enabled_addons_with_manifests(&state, profile_index).await?;

    let mut last_error: Option<String> = None;
    for (addon, manifest) in enabled_addons {
        if !manifest.supports_resource("meta", &media_type, &id) {
            continue;
        }
        match state
            .addon_client
            .fetch_meta(&addon.manifest_url, &media_type, &id, false)
            .await
        {
            Ok(meta) => return Ok(meta),
            Err(err) => {
                last_error = Some(format!("{}: {err}", manifest.name));
            }
        }
    }

    Err(last_error.unwrap_or_else(|| {
        format!("No enabled meta addon supports '{media_type}:{id}'")
    }))
}

#[tauri::command]
pub async fn streams_fetch(
    state: State<'_, AppState>,
    media_type: String,
    video_id: String,
) -> Result<Vec<AddonStreamGroup>, String> {
    let profile_index = state.active_profile_index().await?;
    let enabled_addons = resolve_enabled_addons_with_manifests(&state, profile_index).await?;

    let mut join_set = JoinSet::new();
    for (idx, (addon, manifest)) in enabled_addons.into_iter().enumerate() {
        if !manifest.supports_resource("stream", &media_type, &video_id) {
            continue;
        }
        let client = state.addon_client.clone();
        let mt = media_type.clone();
        let vid = video_id.clone();
        join_set.spawn(async move {
            let res = client
                .fetch_streams(&addon.manifest_url, &mt, &vid, false)
                .await;
            (
                addon.sort_order,
                idx,
                manifest.id,
                manifest.name,
                addon.manifest_url,
                res,
            )
        });
    }

    let mut groups = Vec::new();
    while let Some(joined) = join_set.join_next().await {
        if let Ok((order, idx, addon_id, addon_name, manifest_url, Ok(stream_res))) = joined {
            if !stream_res.streams.is_empty() {
                let mut scored: Vec<ScoredStreamItem> = stream_res
                    .streams
                    .into_iter()
                    .map(|stream| {
                        let score = score_stream(&stream);
                        ScoredStreamItem { stream, score }
                    })
                    .collect();
                scored.sort_by_key(|s| std::cmp::Reverse(s.score.score));

                groups.push((
                    order,
                    idx,
                    AddonStreamGroup {
                        addon_id,
                        addon_name,
                        manifest_url,
                        streams: scored,
                    },
                ));
            }
        }
    }

    groups.sort_by_key(|(order, idx, _)| (*order, *idx));
    Ok(groups.into_iter().map(|(_, _, g)| g).collect())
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
    let enabled_addons = resolve_enabled_addons_with_manifests(&state, profile_index).await?;

    let mut join_set = JoinSet::new();
    for (idx, (addon, manifest)) in enabled_addons.into_iter().enumerate() {
        if !manifest.supports_resource("subtitles", &media_type, &video_id) {
            continue;
        }
        let client = state.addon_client.clone();
        let mt = media_type.clone();
        let vid = video_id.clone();
        let vh = video_hash.clone();
        let fn_owned = filename.clone();
        let addon_id = manifest.id.clone();
        let addon_name = manifest.name.clone();
        let manifest_url = addon.manifest_url.clone();
        let order = addon.sort_order;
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
            (order, idx, addon_id, addon_name, manifest_url, res)
        });
    }

    let mut groups = Vec::new();
    while let Some(joined) = join_set.join_next().await {
        if let Ok((order, idx, addon_id, addon_name, manifest_url, Ok(sub_res))) = joined {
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
    }

    groups.sort_by_key(|(order, idx, _)| (*order, *idx));
    Ok(groups.into_iter().map(|(_, _, g)| g).collect())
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
pub async fn engine_start_p2p(
    state: State<'_, AppState>,
    info_hash: Option<String>,
    file_idx: Option<usize>,
    magnet_uri: Option<String>,
    sources: Option<Vec<String>>,
    file_must_include: Option<String>,
) -> Result<P2pStartResponse, String> {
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
    Ok(state
        .introdb_client
        .fetch_skip_segments(&imdb_id, season, episode, is_movie)
        .await)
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
        .trakt_client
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
        .trakt_client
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
    let clean_imdb = imdb_id.trim();
    if clean_imdb.is_empty() {
        return Ok(false);
    }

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

    let item = if media_type == "series" || (season.is_some() && episode.is_some()) {
        match (season, episode) {
            (Some(s), Some(e)) => TraktScrobbleItem::Episode {
                show_imdb_id: clean_imdb.to_string(),
                season: s,
                episode: e,
            },
            _ => return Ok(false),
        }
    } else {
        TraktScrobbleItem::Movie {
            imdb_id: clean_imdb.to_string(),
        }
    };

    let (resolved_id, resolved_secret) =
        resolve_trakt_credentials(Some(&account), None, None)?;

    let now_sec = now_epoch_secs();
    if account.expires_at_epoch_sec > 0
        && now_sec >= account.expires_at_epoch_sec.saturating_sub(60)
        && !account.refresh_token.trim().is_empty()
    {
        let refreshed = state
            .trakt_client
            .refresh_token(&resolved_id, &resolved_secret, &account.refresh_token)
            .await
            .map_err(|e| e.to_string())?;
        let base_created = if refreshed.created_at > 0 {
            refreshed.created_at
        } else {
            now_sec
        };
        account.access_token = refreshed.access_token;
        account.refresh_token = refreshed.refresh_token;
        account.expires_at_epoch_sec = base_created.saturating_add(refreshed.expires_in);
        repo.save_trakt_account(active.profile_index, &account)
            .await
            .map_err(|e| e.to_string())?;
    }

    let now_ms = now_sec.saturating_mul(1000);
    {
        let mut dedup = state.scrobble_dedup.lock().await;
        if !dedup.should_send(action, &item, progress, now_ms) {
            return Ok(false);
        }
    }

    state
        .trakt_client
        .scrobble(&resolved_id, &account.access_token, action, &item, progress)
        .await
        .map_err(|e| e.to_string())?;

    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::{AddonWithManifest, DEFAULT_CINEMETA_URL};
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
}
