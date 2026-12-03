//! Thin Tauri v2 IPC commands and managed application state for `nuvio-core` and `nuvio-storage`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nuvio_core::addon::normalize_manifest_url;
use nuvio_core::{
    score_stream, AddonClient, CatalogResponse, IntroDbClient, Manifest, MetaResponse,
    SkipSegment, StreamItem, StreamScore, SubtitleItem,
};
use nuvio_engine::{LocalHttpBridge, P2pStartRequest, TorrentEngine, TorrentStats};
use nuvio_storage::{
    AddonRepository, InstalledAddon, InstalledAddonInput, LibraryItem, LibraryItemInput,
    LibraryRepository, ProfileRecord, ProfileRepository, StorageDatabase, UpsertWatchProgress,
    WatchProgressEntry, WatchProgressRepository, PRIMARY_PROFILE_INDEX,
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
    pub db: StorageDatabase,
    pub manifest_cache: RwLock<HashMap<String, Manifest>>,
    pub bootstrap_lock: Mutex<()>,
    torrent_cache_dir: PathBuf,
    p2p_runtime: Mutex<Option<P2pRuntime>>,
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
            db,
            manifest_cache: RwLock::new(HashMap::new()),
            bootstrap_lock: Mutex::new(()),
            torrent_cache_dir: torrent_cache_dir.as_ref().to_path_buf(),
            p2p_runtime: Mutex::new(None),
        })
    }

    async fn ensure_p2p_runtime(&self) -> Result<(Arc<TorrentEngine>, Arc<LocalHttpBridge>), String> {
        let mut guard = self.p2p_runtime.lock().await;
        if let Some(ref rt) = *guard {
            return Ok((Arc::clone(&rt.engine), Arc::clone(&rt.bridge)));
        }
        let engine = Arc::new(
            TorrentEngine::new(&self.torrent_cache_dir)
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddonWithManifest {
    pub addon: InstalledAddon,
    pub manifest: Option<Manifest>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootstrapPayload {
    pub active_profile: ProfileRecord,
    pub profiles: Vec<ProfileRecord>,
    pub addons: Vec<AddonWithManifest>,
    pub continue_watching: Vec<WatchProgressEntry>,
    pub library_items: Vec<LibraryItem>,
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

async fn build_bootstrap_payload(state: &AppState) -> Result<BootstrapPayload, String> {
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
        let cached = {
            let guard = state.manifest_cache.read().await;
            guard.get(&entry.manifest_url).cloned()
        };
        manifest_tasks.spawn(async move {
            if let Some(m) = cached {
                return (idx, entry, Ok(m));
            }
            let res = client
                .fetch_manifest(&entry.manifest_url, false)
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
                    AddonWithManifest {
                        addon,
                        manifest: Some(manifest),
                        error: None,
                    }
                }
                Err(err) => AddonWithManifest {
                    addon,
                    manifest: None,
                    error: Some(err),
                },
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

    Ok(BootstrapPayload {
        active_profile,
        profiles,
        addons,
        continue_watching,
        library_items,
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
pub async fn bootstrap_app(state: State<'_, AppState>) -> Result<BootstrapPayload, String> {
    build_bootstrap_payload(&state).await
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
    build_bootstrap_payload(&state).await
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
    build_bootstrap_payload(&state).await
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

    Ok(AddonWithManifest {
        addon,
        manifest: Some(manifest),
        error: None,
    })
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
                scored.sort_by(|a, b| b.score.score.cmp(&a.score.score));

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
