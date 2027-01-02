//! Thin Tauri v2 IPC adapter bridging `nuvio_player` types to `tauri_plugin_libmpv`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nuvio_player::{
    build_audio_filter_graph, clamp_audio_delay, clamp_speed, clamp_subtitle_delay, clamp_volume,
    parse_mpv_chapter_list, parse_mpv_track_list, AspectMode, HwdecMode, MpvLaunchConfig,
    PlaybackStats, PlayerCommand, PlayerSnapshot, VideoAdjustments,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, Runtime, Size, State,
};
use tauri_plugin_libmpv::{MpvConfig, MpvExt};
use tokio_util::sync::CancellationToken;
use url::Url;

use nuvio_storage::SettingsRepository;

use crate::app_state::AppState;
use crate::discord_rpc::DiscordRpcController;
use crate::smtc::SmtcController;

const MAIN_WINDOW_LABEL: &str = "main";
pub const PLAYER_SNAPSHOT_EVENT: &str = "player://snapshot";
const SNAPSHOT_INTERVAL: Duration = Duration::from_millis(500);
const TELEMETRY_INTERVAL: Duration = Duration::from_secs(10);

/// Structured error returned to the frontend HUD on playback or DLL loading failures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerErrorPayload {
    pub code: String,
    pub message: String,
    pub detail: String,
    pub dll_search_paths: Vec<String>,
}

/// Result returned when initializing the embedded mpv instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerInitStatus {
    pub initialized: bool,
    pub snapshot: PlayerSnapshot,
}

/// Managed Tauri state tracking the active embedded player session.
#[derive(Default)]
pub struct PlayerSessionState {
    inner: Mutex<PlayerSessionInner>,
    init_lock: tokio::sync::Mutex<()>,
    emitter_cancel: Mutex<Option<CancellationToken>>,
    stats_enabled: AtomicBool,
}

#[derive(Debug, Clone)]
struct SavedWindowGeometry {
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    maximized: bool,
}

#[derive(Default)]
struct PlayerSessionInner {
    initialized: bool,
    aspect_mode: AspectMode,
    custom_headers_active: bool,
    active_custom_headers: Vec<String>,
    night_mode: bool,
    dialogue_boost: bool,
    video_adjustments: VideoAdjustments,
    mini_mode: bool,
    saved_window_geometry: Option<SavedWindowGeometry>,
    last_error: Option<String>,
    last_emitted_snapshot: Option<PlayerSnapshot>,
}

/// Validates that playback and subtitle URLs passed to `libmpv` use `http://` or `https://` only.
pub fn validate_playable_url(raw: &str) -> Result<String, PlayerErrorPayload> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed).map_err(|err| PlayerErrorPayload {
        code: "MPV_INVALID_URL".to_string(),
        message: "Only valid http:// and https:// URLs are allowed for media playback.".to_string(),
        detail: format!("invalid URL '{trimmed}': {err}"),
        dll_search_paths: Vec::new(),
    })?;

    let scheme = parsed.scheme();
    if (scheme == "http" || scheme == "https") && parsed.has_host() {
        Ok(parsed.into())
    } else {
        Err(PlayerErrorPayload {
            code: "MPV_INVALID_URL".to_string(),
            message: "Blocked unsupported or unsafe URL scheme for media playback.".to_string(),
            detail: format!("disallowed URL scheme '{scheme}' in '{trimmed}'"),
            dll_search_paths: Vec::new(),
        })
    }
}

fn sanitize_http_headers(
    headers: Option<&BTreeMap<String, String>>,
) -> Result<Vec<String>, PlayerErrorPayload> {
    let Some(map) = headers else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(map.len());
    for (k, v) in map {
        let key = k.trim();
        let val = v.trim();
        if key.is_empty() || val.is_empty() {
            continue;
        }
        if key.contains(['\r', '\n', '\0', ':']) || val.contains(['\r', '\n', '\0']) {
            return Err(PlayerErrorPayload {
                code: "MPV_INVALID_HEADER".to_string(),
                message: "Blocked invalid HTTP header passed for media playback.".to_string(),
                detail: format!("rejected header '{key}'"),
                dll_search_paths: Vec::new(),
            });
        }
        out.push(format!("{key}: {val}"));
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MpvHeaderOp {
    SetStringProp(&'static str, String),
    AppendHeaderField(String),
}

/// Translates sanitized `"Key: Value"` headers into scalar-only `libmpv` operations
/// (`libmpv-wrapper` rejects array `Value`s in `set_property`).
fn plan_mpv_header_ops(header_list: &[String], had_custom_headers: bool) -> Vec<MpvHeaderOp> {
    let mut ops = Vec::new();
    if !had_custom_headers && header_list.is_empty() {
        return ops;
    }

    ops.push(MpvHeaderOp::SetStringProp(
        "http-header-fields",
        String::new(),
    ));
    let mut has_referer = false;
    let mut has_user_agent = false;

    for header in header_list {
        if let Some((k, v)) = header.split_once(':') {
            let val = v.trim();
            if k.trim().eq_ignore_ascii_case("user-agent") {
                has_user_agent = true;
                ops.push(MpvHeaderOp::SetStringProp("user-agent", val.to_string()));
                continue;
            }
            if k.trim().eq_ignore_ascii_case("referer") {
                has_referer = true;
                ops.push(MpvHeaderOp::SetStringProp("referrer", val.to_string()));
                continue;
            }
        }
        ops.push(MpvHeaderOp::AppendHeaderField(header.clone()));
    }

    if had_custom_headers && !has_referer {
        ops.push(MpvHeaderOp::SetStringProp("referrer", String::new()));
    }
    if had_custom_headers && !has_user_agent {
        ops.push(MpvHeaderOp::SetStringProp("user-agent", String::new()));
    }
    ops
}

fn should_emit_snapshot(last: &Option<PlayerSnapshot>, next: &PlayerSnapshot) -> bool {
    last.as_ref() != Some(next)
}

/// Maps `None` -> `"no"` and `Some(id >= 1)` -> `id.to_string()` as a JSON string for `aid`/`sid`.
fn track_selection_property_value(track_id: Option<i64>) -> Result<Value, PlayerErrorPayload> {
    match track_id {
        None => Ok(json!("no")),
        Some(id) if id >= 1 => Ok(json!(id.to_string())),
        Some(id) => Err(PlayerErrorPayload {
            code: "MPV_INVALID_TRACK_ID".to_string(),
            message: format!("Invalid track ID {id}: track IDs must be >= 1."),
            detail: format!("rejected track_id={id} for aid/sid selection"),
            dll_search_paths: Vec::new(),
        }),
    }
}

/// Extracts `(mpv_property, mapped_value)` for track selection commands (`aid` / `sid`).
fn map_track_selection_command(
    command: &PlayerCommand,
) -> Option<(&'static str, Result<Value, PlayerErrorPayload>)> {
    match command {
        PlayerCommand::SelectAudioTrack { track_id } => {
            Some(("aid", track_selection_property_value(*track_id)))
        }
        PlayerCommand::SelectSubtitleTrack { track_id } => {
            Some(("sid", track_selection_property_value(*track_id)))
        }
        PlayerCommand::SelectSecondarySubtitleTrack { track_id } => {
            Some(("secondary-sid", track_selection_property_value(*track_id)))
        }
        _ => None,
    }
}

fn resolve_active_track_id(
    prop_value: Option<&str>,
    tracks: &[nuvio_player::MediaTrack],
    fallback: Option<i64>,
) -> Option<i64> {
    let trimmed = prop_value?.trim();
    if trimmed.eq_ignore_ascii_case("no") {
        return None;
    }
    if let Ok(id) = trimmed.parse::<i64>() {
        if id >= 1 && tracks.iter().any(|t| t.id == id) {
            return Some(id);
        }
    }
    fallback
}

impl PlayerSessionState {
    fn cancel_emitter(&self) {
        if let Ok(mut guard) = self.emitter_cancel.lock() {
            if let Some(token) = guard.take() {
                token.cancel();
            }
        }
    }

    fn replace_emitter_token(&self) -> CancellationToken {
        let next = CancellationToken::new();
        if let Ok(mut guard) = self.emitter_cancel.lock() {
            if let Some(prev) = guard.replace(next.clone()) {
                prev.cancel();
            }
        }
        next
    }
    pub(crate) fn is_initialized(&self) -> bool {
        self.inner
            .lock()
            .map(|guard| guard.initialized)
            .unwrap_or(false)
    }

    pub(crate) fn is_player_active(&self) -> bool {
        self.inner.try_lock().map(|g| g.initialized).unwrap_or(true)
    }

    fn set_initialized(&self, initialized: bool) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.initialized = initialized;
            if !initialized {
                guard.last_emitted_snapshot = None;
                guard.custom_headers_active = false;
                guard.active_custom_headers.clear();
                guard.night_mode = false;
                guard.dialogue_boost = false;
                guard.video_adjustments = VideoAdjustments::default();
            }
        }
        if !initialized {
            self.stats_enabled.store(false, Ordering::Relaxed);
        }
    }

    fn audio_enhancements(&self) -> (bool, bool) {
        self.inner
            .lock()
            .map(|guard| (guard.night_mode, guard.dialogue_boost))
            .unwrap_or((false, false))
    }

    fn set_audio_enhancements(&self, night_mode: bool, dialogue_boost: bool) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.night_mode = night_mode;
            guard.dialogue_boost = dialogue_boost;
        }
    }

    fn video_adjustments(&self) -> VideoAdjustments {
        self.inner
            .lock()
            .map(|guard| guard.video_adjustments)
            .unwrap_or_default()
    }

    fn set_video_adjustments(&self, adjustments: VideoAdjustments) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.video_adjustments = adjustments;
        }
    }

    fn take_saved_geometry_if_mini(&self) -> Option<SavedWindowGeometry> {
        self.inner.lock().ok().and_then(|mut guard| {
            if guard.mini_mode {
                guard.mini_mode = false;
                guard.saved_window_geometry.take()
            } else {
                None
            }
        })
    }

    fn custom_headers_active(&self) -> bool {
        self.inner
            .lock()
            .map(|guard| guard.custom_headers_active)
            .unwrap_or(false)
    }

    fn set_custom_headers_active(&self, active: bool) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.custom_headers_active = active;
            if !active {
                guard.active_custom_headers.clear();
            }
        }
    }

    fn set_active_custom_headers(&self, headers: Vec<String>) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.custom_headers_active = !headers.is_empty();
            guard.active_custom_headers = headers;
        }
    }

    fn active_custom_headers(&self) -> Vec<String> {
        self.inner
            .lock()
            .map(|guard| guard.active_custom_headers.clone())
            .unwrap_or_default()
    }

    fn emit_snapshot_if_changed<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        snapshot: &PlayerSnapshot,
    ) -> bool {
        let changed = self
            .inner
            .lock()
            .map(|mut guard| {
                if should_emit_snapshot(&guard.last_emitted_snapshot, snapshot) {
                    guard.last_emitted_snapshot = Some(snapshot.clone());
                    true
                } else {
                    false
                }
            })
            .unwrap_or(true);
        if changed {
            if !self.is_initialized() {
                return false;
            }
            let _ = app.emit_to(MAIN_WINDOW_LABEL, PLAYER_SNAPSHOT_EVENT, snapshot);
            if let Some(smtc) = app.try_state::<SmtcController>() {
                smtc.set_playback(snapshot.paused, snapshot.position_sec, false);
            }
        }
        changed
    }

    fn aspect_mode(&self) -> AspectMode {
        self.inner
            .lock()
            .map(|guard| guard.aspect_mode)
            .unwrap_or_default()
    }

    fn set_aspect_mode(&self, mode: AspectMode) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.aspect_mode = mode;
        }
    }

    fn set_last_error(&self, err: Option<String>) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.last_error = err;
        }
    }

    fn last_error(&self) -> Option<String> {
        self.inner
            .lock()
            .ok()
            .and_then(|guard| guard.last_error.clone())
    }
}

/// Resolves the executable directories searched for native mpv DLLs at runtime.
pub fn resolve_dll_search_paths() -> Vec<String> {
    let mut paths = Vec::new();
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            paths.push(exe_dir.to_string_lossy().into_owned());
            paths.push(exe_dir.join("lib").to_string_lossy().into_owned());
            paths.push(
                exe_dir
                    .join("resources")
                    .join("mpv")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    paths
}

/// Builds a `tauri_plugin_libmpv::MpvConfig` from `nuvio_player::MpvLaunchConfig`.
pub fn build_mpv_config(launch_config: &MpvLaunchConfig) -> Result<MpvConfig, String> {
    let payload = json!({
        "initialOptions": launch_config.to_mpv_options(),
        "observedProperties": {
            "track-list": "string",
            "chapter-list": "string",
            "eof-reached": "flag"
        }
    });
    serde_json::from_value(payload).map_err(|e| format!("Invalid MpvConfig payload: {e}"))
}

/// Maps low-level plugin errors into a structured UI-friendly payload.
pub fn map_mpv_error(err: &tauri_plugin_libmpv::Error) -> PlayerErrorPayload {
    let detail = err.to_string();
    let dll_search_paths = resolve_dll_search_paths();

    match err {
        tauri_plugin_libmpv::Error::FFI(_)
        | tauri_plugin_libmpv::Error::Libloading(_)
        | tauri_plugin_libmpv::Error::CreateInstance => PlayerErrorPayload {
            code: "MPV_BINARY_MISSING".to_string(),
            message: "Native libmpv binary could not be loaded. Place libmpv-2.dll / mpv-2.dll (and libmpv-wrapper.dll required by tauri-plugin-libmpv) alongside the executable.".to_string(),
            detail,
            dll_search_paths,
        },
        tauri_plugin_libmpv::Error::InstanceNotFound(_) => PlayerErrorPayload {
            code: "MPV_NOT_INITIALIZED".to_string(),
            message: "Player instance is not initialized yet.".to_string(),
            detail,
            dll_search_paths,
        },
        _ => PlayerErrorPayload {
            code: "MPV_PLAYBACK_ERROR".to_string(),
            message: format!("Playback command failed: {detail}"),
            detail,
            dll_search_paths,
        },
    }
}

async fn run_mpv_blocking<F, T>(f: F) -> Result<T, PlayerErrorPayload>
where
    F: FnOnce() -> tauri_plugin_libmpv::Result<T> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| PlayerErrorPayload {
            code: "MPV_TASK_JOIN_ERROR".to_string(),
            message: "Internal worker thread error while communicating with libmpv.".to_string(),
            detail: e.to_string(),
            dll_search_paths: resolve_dll_search_paths(),
        })?
        .map_err(|e| map_mpv_error(&e))
}

async fn ensure_initialized<R: Runtime>(
    app: &AppHandle<R>,
    state: &PlayerSessionState,
    config: Option<MpvLaunchConfig>,
) -> Result<(), PlayerErrorPayload> {
    let _init_guard = state.init_lock.lock().await;
    ensure_initialized_locked(app, state, config).await
}

async fn resolve_saved_launch_config<R: Runtime>(app: &AppHandle<R>) -> MpvLaunchConfig {
    let Some(app_state) = app.try_state::<AppState>() else {
        return MpvLaunchConfig::desktop_default();
    };
    let active_file_len = app_state.active_p2p_file_len().await;
    let Ok(profile_index) = app_state.active_profile_index().await else {
        return MpvLaunchConfig::desktop_default().with_large_file_buffer(active_file_len);
    };
    let settings_repo = SettingsRepository::new(app_state.db.clone());
    match settings_repo.get_typed_player_settings(profile_index).await {
        Ok(settings) => {
            let mut cfg =
                MpvLaunchConfig::from_profile(settings.graphics_profile, settings.hwdec_mode);
            cfg.map_dv7_to_hevc = settings.map_dv7_to_hevc;
            cfg.nvidia_rtx_super_resolution_enabled = settings.nvidia_rtx_super_resolution_enabled;
            cfg.nvidia_rtx_hdr_enabled = settings.nvidia_rtx_hdr_enabled;
            cfg.with_large_file_buffer(active_file_len)
        }
        Err(_) => MpvLaunchConfig::desktop_default().with_large_file_buffer(active_file_len),
    }
}

fn normalize_launch_config(partial: MpvLaunchConfig) -> MpvLaunchConfig {
    let mut base = MpvLaunchConfig::from_profile(partial.graphics_profile, partial.hwdec_mode);
    base.low_memory_mode = partial.low_memory_mode;
    base.hwdec = partial.hwdec;
    base.map_dv7_to_hevc = partial.map_dv7_to_hevc;
    base.nvidia_rtx_super_resolution_enabled = partial.nvidia_rtx_super_resolution_enabled;
    base.nvidia_rtx_hdr_enabled = partial.nvidia_rtx_hdr_enabled;
    base
}

async fn ensure_initialized_locked<R: Runtime>(
    app: &AppHandle<R>,
    state: &PlayerSessionState,
    config: Option<MpvLaunchConfig>,
) -> Result<(), PlayerErrorPayload> {
    if state.is_initialized() {
        return Ok(());
    }

    let launch_config = match config {
        Some(cfg) => {
            let active_file_len = match app.try_state::<AppState>() {
                Some(s) => s.active_p2p_file_len().await,
                None => None,
            };
            normalize_launch_config(cfg).with_large_file_buffer(active_file_len)
        }
        None => resolve_saved_launch_config(app).await,
    };
    let mpv_config = build_mpv_config(&launch_config).map_err(|detail| PlayerErrorPayload {
        code: "MPV_CONFIG_ERROR".to_string(),
        message: "Failed to construct libmpv launch configuration.".to_string(),
        detail,
        dll_search_paths: resolve_dll_search_paths(),
    })?;

    tracing::info!(
        graphics_profile = ?launch_config.graphics_profile,
        hwdec_mode = ?launch_config.hwdec_mode,
        vo = %launch_config.vo,
        hwdec = %launch_config.hwdec,
        "[nuvio-player] initializing libmpv"
    );

    let app_for_init = app.clone();
    match run_mpv_blocking(move || app_for_init.mpv().init(mpv_config, MAIN_WINDOW_LABEL)).await {
        Ok(_) => {
            tracing::info!("[nuvio-player] libmpv initialized successfully");
            state.set_initialized(true);
            state.set_last_error(None);
            start_snapshot_emitter(app.clone());
            Ok(())
        }
        Err(first_err) => {
            let hwdec_enabled =
                launch_config.hwdec_mode != HwdecMode::Software && launch_config.hwdec != "no";
            if hwdec_enabled {
                tracing::warn!(
                    code = %first_err.code,
                    detail = %first_err.detail,
                    "[nuvio-player] libmpv init failed with hwdec enabled; retrying once with vo=gpu and hwdec=no"
                );
                let fallback_cfg = launch_config.with_software_fallback();
                if let Ok(fallback_mpv_cfg) = build_mpv_config(&fallback_cfg) {
                    let app_retry = app.clone();
                    if run_mpv_blocking(move || {
                        app_retry.mpv().init(fallback_mpv_cfg, MAIN_WINDOW_LABEL)
                    })
                    .await
                    .is_ok()
                    {
                        tracing::info!(
                            "[nuvio-player] libmpv initialized via vo=gpu + hwdec=no fallback"
                        );
                        state.set_initialized(true);
                        state.set_last_error(None);
                        start_snapshot_emitter(app.clone());
                        return Ok(());
                    }
                }
            }

            tracing::warn!(
                code = %first_err.code,
                detail = %first_err.detail,
                "[nuvio-player] libmpv init failed"
            );
            state.set_initialized(false);
            state.set_last_error(Some(first_err.message.clone()));
            Err(first_err)
        }
    }
}

#[cfg(target_os = "windows")]
fn process_memory_mib() -> Option<(f64, f64)> {
    #[repr(C)]
    #[allow(non_snake_case)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut std::ffi::c_void,
            ppsmemcounters: *mut ProcessMemoryCountersEx,
            cb: u32,
        ) -> i32;
    }

    let mut counters = ProcessMemoryCountersEx {
        cb: std::mem::size_of::<ProcessMemoryCountersEx>() as u32,
        page_fault_count: 0,
        peak_working_set_size: 0,
        working_set_size: 0,
        quota_peak_paged_pool_usage: 0,
        quota_paged_pool_usage: 0,
        quota_peak_non_paged_pool_usage: 0,
        quota_non_paged_pool_usage: 0,
        pagefile_usage: 0,
        peak_pagefile_usage: 0,
        private_usage: 0,
    };

    // SAFETY: `counters` is properly aligned and `cb` matches its exact byte size.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    if ok == 0 {
        return None;
    }

    const MIB: f64 = 1024.0 * 1024.0;
    Some((
        counters.working_set_size as f64 / MIB,
        counters.private_usage as f64 / MIB,
    ))
}

#[cfg(not(target_os = "windows"))]
fn process_memory_mib() -> Option<(f64, f64)> {
    None
}

fn parse_demuxer_cache_state_bytes(raw: &Value) -> (u64, u64) {
    let parsed_owned;
    let obj = match raw {
        Value::String(json_str) => match serde_json::from_str::<Value>(json_str) {
            Ok(v) => {
                parsed_owned = v;
                &parsed_owned
            }
            Err(_) => return (0, 0),
        },
        other => other,
    };
    let read_u64 = |key: &str| -> u64 {
        obj.get(key)
            .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)))
            .unwrap_or(0)
    };
    (read_u64("total-bytes"), read_u64("fw-bytes"))
}

async fn log_playback_telemetry<R: Runtime>(app: &AppHandle<R>) {
    let app_clone = app.clone();
    let Ok((vo, hwdec, width, height, total_bytes, fw_bytes, cache_dur)) = run_mpv_blocking(move || {
        let mpv = app_clone.mpv();
        let get_str = |name: &str, default: &str| -> String {
            mpv.get_property(name.to_string(), "string".to_string(), MAIN_WINDOW_LABEL)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| default.to_string())
        };
        let get_i64 = |name: &str| -> i64 {
            mpv.get_property(name.to_string(), "int64".to_string(), MAIN_WINDOW_LABEL)
                .ok()
                .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
                .unwrap_or(0)
        };
        let get_f64 = |name: &str| -> f64 {
            mpv.get_property(name.to_string(), "double".to_string(), MAIN_WINDOW_LABEL)
                .ok()
                .and_then(|v| v.as_f64())
                .filter(|v| v.is_finite())
                .unwrap_or(0.0)
        };

        let vo = get_str("vo-configured", "unknown");
        let hwdec = get_str("hwdec-current", "none");
        let width = get_i64("video-params/w");
        let height = get_i64("video-params/h");
        // Query `demuxer-cache-state` as JSON `"string"` instead of `"node"`: ARM64
        // `libmpv-wrapper.dll` faults with 0xC0000005 when marshaling MPV_FORMAT_NODE maps.
        let (total_bytes, fw_bytes) = mpv
            .get_property(
                "demuxer-cache-state".to_string(),
                "string".to_string(),
                MAIN_WINDOW_LABEL,
            )
            .ok()
            .map(|raw| parse_demuxer_cache_state_bytes(&raw))
            .unwrap_or((0, 0));
        let cache_dur = get_f64("demuxer-cache-duration").max(0.0);

        Ok((vo, hwdec, width, height, total_bytes, fw_bytes, cache_dur))
    })
    .await
    else {
        return;
    };

    const MIB: f64 = 1024.0 * 1024.0;
    let total_mib = total_bytes as f64 / MIB;
    let fw_mib = fw_bytes as f64 / MIB;
    match process_memory_mib() {
        Some((ws_mib, priv_mib)) => tracing::info!(
            "[nuvio-telemetry] vo={} hwdec={} res={}x{} cache_total={:.2}MiB cache_fw={:.2}MiB cache_dur={:.1}s ws={:.2}MiB private={:.2}MiB",
            vo, hwdec, width, height, total_mib, fw_mib, cache_dur, ws_mib, priv_mib
        ),
        None => tracing::info!(
            "[nuvio-telemetry] vo={} hwdec={} res={}x{} cache_total={:.2}MiB cache_fw={:.2}MiB cache_dur={:.1}s",
            vo, hwdec, width, height, total_mib, fw_mib, cache_dur
        ),
    }
}

fn start_snapshot_emitter<R: Runtime>(app: AppHandle<R>) {
    let cancel = app.state::<PlayerSessionState>().replace_emitter_token();

    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(SNAPSHOT_INTERVAL);
        let mut last_telemetry_at = Instant::now();
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = interval.tick() => {}
            }
            if cancel.is_cancelled() {
                break;
            }
            let session = app.state::<PlayerSessionState>();
            if !session.is_initialized() {
                break;
            }
            if cancel.is_cancelled() || !session.is_initialized() {
                break;
            }
            match query_snapshot(&app, &session).await {
                Ok(snapshot) => {
                    if cancel.is_cancelled() || !session.is_initialized() {
                        break;
                    }
                    session.emit_snapshot_if_changed(&app, &snapshot);
                    if !snapshot.paused && last_telemetry_at.elapsed() >= TELEMETRY_INTERVAL {
                        last_telemetry_at = Instant::now();
                        log_playback_telemetry(&app).await;
                    }
                }
                Err(err) if err.code == "MPV_NOT_INITIALIZED" => {
                    session.set_initialized(false);
                    break;
                }
                Err(_) => {}
            }
        }
    });
}

async fn query_snapshot<R: Runtime>(
    app: &AppHandle<R>,
    state: &PlayerSessionState,
) -> Result<PlayerSnapshot, PlayerErrorPayload> {
    if !state.is_initialized() {
        return Ok(PlayerSnapshot {
            aspect_mode: state.aspect_mode(),
            error: state.last_error(),
            ..PlayerSnapshot::default()
        });
    }

    let app_clone = app.clone();
    let aspect_mode = state.aspect_mode();
    let (night_mode, dialogue_boost) = state.audio_enhancements();
    let video_adjustments = state.video_adjustments();
    let include_stats = state.stats_enabled.load(Ordering::Relaxed);
    let last_error = state.last_error();

    let mut snapshot = run_mpv_blocking(move || {
        let mpv = app_clone.mpv();
        let get_f64 = |name: &str, default: f64| -> f64 {
            mpv.get_property(name.to_string(), "double".to_string(), MAIN_WINDOW_LABEL)
                .ok()
                .and_then(|v| v.as_f64())
                .filter(|v| v.is_finite())
                .unwrap_or(default)
        };
        let get_bool = |name: &str, default: bool| -> bool {
            mpv.get_property(name.to_string(), "flag".to_string(), MAIN_WINDOW_LABEL)
                .ok()
                .and_then(|v| v.as_bool())
                .unwrap_or(default)
        };
        let paused = match mpv.get_property(
            "pause".to_string(),
            "flag".to_string(),
            MAIN_WINDOW_LABEL,
        ) {
            Ok(val) => val.as_bool().unwrap_or(true),
            Err(err @ tauri_plugin_libmpv::Error::InstanceNotFound(_)) => {
                return Err(err);
            }
            Err(_) => true,
        };

        let position_sec = get_f64("time-pos", 0.0).max(0.0);
        let duration_sec = get_f64("duration", 0.0).max(0.0);
        let cache_ahead = get_f64("demuxer-cache-duration", 0.0).max(0.0);
        let buffered_sec = if duration_sec > 0.0 {
            (position_sec + cache_ahead).min(duration_sec)
        } else {
            position_sec + cache_ahead
        };
        let volume = clamp_volume(get_f64("volume", 100.0));
        let muted = get_bool("mute", false);
        let speed = clamp_speed(get_f64("speed", 1.0));
        let subtitle_delay_sec = clamp_subtitle_delay(get_f64("sub-delay", 0.0));
        let audio_delay_sec = clamp_audio_delay(get_f64("audio-delay", 0.0));
        let eof_reached = get_bool("eof-reached", false);

        let raw_tracks_val = mpv
            .get_property(
                "track-list".to_string(),
                "string".to_string(),
                MAIN_WINDOW_LABEL,
            )
            .unwrap_or(Value::Null);
        let raw_tracks = match raw_tracks_val {
            Value::String(ref json_str) => serde_json::from_str(json_str).unwrap_or(Value::Null),
            other => other,
        };
        let parsed = parse_mpv_track_list(&raw_tracks);
        let raw_chapters_val = mpv
            .get_property(
                "chapter-list".to_string(),
                "string".to_string(),
                MAIN_WINDOW_LABEL,
            )
            .unwrap_or(Value::Null);
        let raw_chapters = match raw_chapters_val {
            Value::String(ref json_str) => serde_json::from_str(json_str).unwrap_or(Value::Null),
            other => other,
        };
        let chapters = parse_mpv_chapter_list(&raw_chapters);
        let get_str = |name: &str| -> Option<String> {
            mpv.get_property(name.to_string(), "string".to_string(), MAIN_WINDOW_LABEL)
                .ok()
                .and_then(|v| v.as_str().map(ToOwned::to_owned))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let get_i64 = |name: &str| -> i64 {
            mpv.get_property(name.to_string(), "int64".to_string(), MAIN_WINDOW_LABEL)
                .ok()
                .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
                .unwrap_or(0)
        };
        let active_audio_id = resolve_active_track_id(
            get_str("aid").as_deref(),
            &parsed.audio_tracks,
            parsed.active_audio_id,
        );
        let active_secondary_sub_id =
            resolve_active_track_id(get_str("secondary-sid").as_deref(), &parsed.subtitle_tracks, None);
        let fallback_primary_sub = parsed
            .subtitle_tracks
            .iter()
            .find(|t| t.selected && Some(t.id) != active_secondary_sub_id)
            .map(|t| t.id)
            .or(parsed.active_sub_id);
        let active_sub_id = resolve_active_track_id(
            get_str("sid").as_deref(),
            &parsed.subtitle_tracks,
            fallback_primary_sub,
        );

        let stats = if include_stats {
            let video_bitrate_bps = get_f64("video-bitrate", 0.0);
            let fps_est = get_f64("estimated-vf-fps", 0.0);
            let fps = if fps_est > 0.0 {
                fps_est
            } else {
                get_f64("container-fps", 0.0)
            };
            let (cache_total_u64, _) = mpv
                .get_property(
                    "demuxer-cache-state".to_string(),
                    "string".to_string(),
                    MAIN_WINDOW_LABEL,
                )
                .ok()
                .map(|raw| parse_demuxer_cache_state_bytes(&raw))
                .unwrap_or((0, 0));
            let cache_total_bytes = cache_total_u64 as f64;
            Some(PlaybackStats {
                video_codec: get_str("video-codec").or_else(|| get_str("video-format")),
                width: get_i64("video-params/w"),
                height: get_i64("video-params/h"),
                fps,
                dropped_frames: get_i64("frame-drop-count") + get_i64("decoder-frame-drop-count"),
                vo: get_str("vo-configured"),
                hwdec: get_str("hwdec-current"),
                audio_codec: get_str("audio-codec-name").or_else(|| get_str("audio-codec")),
                audio_channels: get_str("audio-params/channel-count")
                    .or_else(|| get_str("audio-params/channels")),
                video_bitrate_kbps: if video_bitrate_bps > 0.0 {
                    Some((video_bitrate_bps / 1000.0).round())
                } else {
                    None
                },
                cache_total_mib: (cache_total_bytes / (1024.0 * 1024.0) * 10.0).round() / 10.0,
                cache_duration_sec: cache_ahead,
            })
        } else {
            None
        };

        Ok(PlayerSnapshot {
            position_sec,
            duration_sec,
            buffered_sec,
            paused,
            volume,
            muted,
            speed,
            aspect_mode,
            audio_tracks: parsed.audio_tracks,
            subtitle_tracks: parsed.subtitle_tracks,
            active_audio_id,
            active_sub_id,
            active_secondary_sub_id,
            subtitle_delay_sec,
            audio_delay_sec,
            night_mode,
            dialogue_boost,
            video_adjustments,
            stats,
            chapters,
            eof_reached,
            error: None,
        })
    })
    .await?;

    snapshot.error = last_error;
    Ok(snapshot)
}

#[tauri::command]
pub async fn player_init<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, PlayerSessionState>,
    config: Option<MpvLaunchConfig>,
) -> Result<PlayerInitStatus, PlayerErrorPayload> {
    ensure_initialized(&app, &state, config).await?;
    let snapshot = query_snapshot(&app, &state).await?;
    Ok(PlayerInitStatus {
        initialized: true,
        snapshot,
    })
}

#[tauri::command]
pub async fn player_command<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, PlayerSessionState>,
    mut command: PlayerCommand,
) -> Result<PlayerSnapshot, PlayerErrorPayload> {
    // Hold `init_lock` only for commands that can initialize mpv or mutate header scope;
    // keep lightweight HUD commands (pause, seek, volume, speed, etc.) non-blocking.
    let _init_guard = match &command {
        PlayerCommand::LoadUrl { .. } | PlayerCommand::AddExternalSubtitle { .. } => {
            Some(state.init_lock.lock().await)
        }
        _ => None,
    };
    let validated_track_prop = match map_track_selection_command(&command) {
        Some((prop, res)) => Some((prop, res?)),
        None => None,
    };

    let validated_headers = match &command {
        PlayerCommand::LoadUrl { headers, .. } => Some(sanitize_http_headers(headers.as_ref())?),
        _ => None,
    };

    match &mut command {
        PlayerCommand::LoadUrl { url, .. } => {
            *url = validate_playable_url(url)?;
            if !state.is_initialized() {
                return Err(PlayerErrorPayload {
                    code: "MPV_NOT_INITIALIZED".to_string(),
                    message: state.last_error().unwrap_or_else(|| {
                        "Player is not initialized. Initialize libmpv before loading a stream."
                            .to_string()
                    }),
                    detail: "no active mpv instance".to_string(),
                    dll_search_paths: resolve_dll_search_paths(),
                });
            }
        }
        PlayerCommand::AddExternalSubtitle { url, .. } => {
            *url = validate_playable_url(url)?;
            if !state.is_initialized() {
                return Err(PlayerErrorPayload {
                    code: "MPV_NOT_INITIALIZED".to_string(),
                    message: state.last_error().unwrap_or_else(|| {
                        "Player is not initialized. Load a stream URL or initialize libmpv first."
                            .to_string()
                    }),
                    detail: "no active mpv instance".to_string(),
                    dll_search_paths: resolve_dll_search_paths(),
                });
            }
        }
        _ if !state.is_initialized() => {
            return Err(PlayerErrorPayload {
                code: "MPV_NOT_INITIALIZED".to_string(),
                message: state.last_error().unwrap_or_else(|| {
                    "Player is not initialized. Load a stream URL or initialize libmpv first."
                        .to_string()
                }),
                detail: "no active mpv instance".to_string(),
                dll_search_paths: resolve_dll_search_paths(),
            });
        }
        _ => {}
    }

    let app_clone = app.clone();
    let aspect_to_persist = match &command {
        PlayerCommand::SetAspectMode { mode } => Some(*mode),
        _ => None,
    };
    let audio_enhancement_to_persist = match &command {
        PlayerCommand::SetAudioEnhancement {
            night_mode,
            dialogue_boost,
        } => Some((*night_mode, *dialogue_boost)),
        _ => None,
    };
    let video_adjustments_to_persist = match &command {
        PlayerCommand::SetVideoAdjustments { adjustments } => Some(adjustments.clamped()),
        _ => None,
    };
    let is_load_url = matches!(&command, PlayerCommand::LoadUrl { .. });
    let next_headers_to_persist = validated_headers.clone();
    let had_custom_headers = state.custom_headers_active();
    let saved_headers_for_sub = if matches!(&command, PlayerCommand::AddExternalSubtitle { .. }) {
        state.active_custom_headers()
    } else {
        Vec::new()
    };
    if let Some(ref list) = next_headers_to_persist {
        if !list.is_empty() {
            state.set_active_custom_headers(list.clone());
        }
    }
    let current_aspect = state.aspect_mode();
    let (launch_cfg_for_buffer, is_own_p2p_bridge, p2p_file_len_for_buffer) = match &command {
        PlayerCommand::LoadUrl { url, .. } => {
            let cfg = resolve_saved_launch_config(&app).await;
            let (is_own, p2p_len) = match app.try_state::<AppState>() {
                Some(s) => s.p2p_file_len_for_bridge_url(url).await,
                None => (false, None),
            };
            (Some(cfg), is_own, p2p_len)
        }
        _ => (None, false, None),
    };

    let cmd_res = run_mpv_blocking(move || {
        let mpv = app_clone.mpv();
        let set_prop = |name: &str, value: &Value| -> tauri_plugin_libmpv::Result<()> {
            if let Err(err) = mpv.set_property(name, value, MAIN_WINDOW_LABEL) {
                let kind = match value {
                    Value::Null => "null",
                    Value::Bool(_) => "bool",
                    Value::Number(_) => "number",
                    Value::String(_) => "string",
                    Value::Array(_) => "array",
                    Value::Object(_) => "object",
                };
                tracing::warn!(
                    property = %name,
                    value_type = kind,
                    error = %err,
                    "[nuvio-player] set_property failed"
                );
                return Err(err);
            }
            Ok(())
        };
        match command {
            PlayerCommand::LoadUrl {
                url,
                video_size_bytes,
                ..
            } => {
                let sanitized_target = Url::parse(&url)
                    .map(|parsed| {
                        let host = parsed.host_str().unwrap_or("<unknown>");
                        match parsed.port() {
                            Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
                            None => format!("{}://{host}", parsed.scheme()),
                        }
                    })
                    .unwrap_or_else(|_| "<invalid-url>".to_string());
                let is_loopback = nuvio_player::config::is_loopback_stream_url(&url);
                let is_p2p_bridge = is_own_p2p_bridge;
                let effective_size = if is_p2p_bridge {
                    video_size_bytes.or(p2p_file_len_for_buffer)
                } else {
                    video_size_bytes
                };
                let base_cfg = launch_cfg_for_buffer
                    .clone()
                    .unwrap_or_else(MpvLaunchConfig::desktop_default);
                let (max_bytes, back_bytes, readahead_secs, cache_secs) =
                    base_cfg.runtime_buffer_properties(&url, effective_size, is_p2p_bridge);
                tracing::info!(
                    target = %sanitized_target,
                    is_loopback,
                    is_p2p_bridge,
                    demuxer_max_bytes = max_bytes,
                    demuxer_max_back_bytes = back_bytes,
                    cache_secs,
                    "[nuvio-player] LoadUrl"
                );
                let _ = set_prop("demuxer-max-bytes", &json!(max_bytes));
                let _ = set_prop("demuxer-max-back-bytes", &json!(back_bytes));
                let _ = set_prop("demuxer-readahead-secs", &json!(readahead_secs));
                let _ = set_prop("cache-secs", &json!(cache_secs));
                let _ = set_prop("cache-pause-wait", &json!(1));
                let _ = set_prop(
                    "stream-lavf-o",
                    &json!(if is_loopback {
                        ""
                    } else {
                        "reconnect=1,reconnect_streamed=1,reconnect_delay_max=3"
                    }),
                );
                let (keepaspect, panscan) = current_aspect.mpv_properties();
                let header_list = validated_headers.unwrap_or_default();
                let clear_headers = || {
                    for op in plan_mpv_header_ops(&[], !header_list.is_empty() || had_custom_headers) {
                        if let MpvHeaderOp::SetStringProp(prop, val) = op {
                            let _ = set_prop(prop, &json!(val));
                        }
                    }
                };
                for op in plan_mpv_header_ops(&header_list, had_custom_headers) {
                    let step_res = match op {
                        MpvHeaderOp::SetStringProp(prop, val) => set_prop(prop, &json!(val)),
                        MpvHeaderOp::AppendHeaderField(header) => mpv.command(
                            "change-list",
                            &vec![json!("http-header-fields"), json!("append"), json!(header)],
                            MAIN_WINDOW_LABEL,
                        ),
                    };
                    if let Err(err) = step_res {
                        clear_headers();
                        return Err(err);
                    }
                }
                set_prop("keepaspect", &json!(keepaspect))?;
                set_prop("panscan", &json!(panscan))?;
                set_prop("video-unscaled", &json!("no"))?;
                let res = mpv.command(
                    "loadfile",
                    &vec![json!(url), json!("replace")],
                    MAIN_WINDOW_LABEL,
                );
                if let Err(err) = res {
                    tracing::warn!("[nuvio-player] mpv loadfile failed for {sanitized_target}: {err:?}");
                    clear_headers();
                    return Err(err);
                }
                set_prop("pause", &json!(false))?;
            }
            PlayerCommand::TogglePause => {
                mpv.command("cycle", &vec![json!("pause")], MAIN_WINDOW_LABEL)?;
            }
            PlayerCommand::SeekAbsolute { position_sec } => {
                let target = if position_sec.is_finite() {
                    position_sec.max(0.0)
                } else {
                    0.0
                };
                mpv.command(
                    "seek",
                    &vec![json!(target.to_string()), json!("absolute+exact")],
                    MAIN_WINDOW_LABEL,
                )?;
            }
            PlayerCommand::SeekRelative { delta_sec } => {
                let delta = if delta_sec.is_finite() { delta_sec } else { 0.0 };
                mpv.command(
                    "seek",
                    &vec![json!(delta.to_string()), json!("relative")],
                    MAIN_WINDOW_LABEL,
                )?;
            }
            PlayerCommand::SetVolume { volume } => {
                let clamped = clamp_volume(volume);
                mpv.set_property("volume", &json!(clamped), MAIN_WINDOW_LABEL)?;
                if clamped > 0.0 {
                    mpv.set_property("mute", &json!(false), MAIN_WINDOW_LABEL)?;
                }
            }
            PlayerCommand::ToggleMute => {
                mpv.command("cycle", &vec![json!("mute")], MAIN_WINDOW_LABEL)?;
            }
            PlayerCommand::SetSpeed { speed } => {
                let clamped = clamp_speed(speed);
                mpv.set_property("speed", &json!(clamped), MAIN_WINDOW_LABEL)?;
            }
            PlayerCommand::SetAspectMode { mode } => {
                let (keepaspect, panscan) = mode.mpv_properties();
                mpv.set_property("keepaspect", &json!(keepaspect), MAIN_WINDOW_LABEL)?;
                mpv.set_property("panscan", &json!(panscan), MAIN_WINDOW_LABEL)?;
                mpv.set_property("video-unscaled", &json!("no"), MAIN_WINDOW_LABEL)?;
            }
            PlayerCommand::SelectAudioTrack { .. }
            | PlayerCommand::SelectSubtitleTrack { .. }
            | PlayerCommand::SelectSecondarySubtitleTrack { .. } => {
                if let Some((prop, val)) = validated_track_prop {
                    mpv.set_property(prop, &val, MAIN_WINDOW_LABEL)?;
                }
            }
            PlayerCommand::AddExternalSubtitle {
                url,
                title,
                language,
            } => {
                if had_custom_headers {
                    for op in plan_mpv_header_ops(&[], true) {
                        if let MpvHeaderOp::SetStringProp(prop, val) = op {
                            let _ = mpv.set_property(prop, &json!(val), MAIN_WINDOW_LABEL);
                        }
                    }
                }
                let mut args = vec![json!(url), json!("select")];
                if let Some(t) = title {
                    args.push(json!(t));
                    if let Some(l) = language {
                        args.push(json!(l));
                    }
                } else if let Some(l) = language {
                    args.push(json!(""));
                    args.push(json!(l));
                }
                let sub_res = mpv.command("sub-add", &args, MAIN_WINDOW_LABEL);
                if had_custom_headers && !saved_headers_for_sub.is_empty() {
                    for op in plan_mpv_header_ops(&saved_headers_for_sub, true) {
                        match op {
                            MpvHeaderOp::SetStringProp(prop, val) => {
                                let _ = mpv.set_property(prop, &json!(val), MAIN_WINDOW_LABEL);
                            }
                            MpvHeaderOp::AppendHeaderField(header) => {
                                let _ = mpv.command(
                                    "change-list",
                                    &vec![json!("http-header-fields"), json!("append"), json!(header)],
                                    MAIN_WINDOW_LABEL,
                                );
                            }
                        }
                    }
                }
                sub_res?;
            }
            PlayerCommand::SetSubtitleDelay { delay_sec } => {
                let clamped = clamp_subtitle_delay(delay_sec);
                mpv.set_property("sub-delay", &json!(clamped), MAIN_WINDOW_LABEL)?;
            }
            PlayerCommand::SetAudioDelay { delay_sec } => {
                let clamped = clamp_audio_delay(delay_sec);
                mpv.set_property("audio-delay", &json!(clamped), MAIN_WINDOW_LABEL)?;
            }
            PlayerCommand::SetAudioEnhancement {
                night_mode,
                dialogue_boost,
            } => {
                let af = build_audio_filter_graph(night_mode, dialogue_boost);
                mpv.set_property("af", &json!(af), MAIN_WINDOW_LABEL)?;
            }
            PlayerCommand::SetVideoAdjustments { adjustments } => {
                let clamped = adjustments.clamped();
                mpv.set_property("brightness", &json!(clamped.brightness), MAIN_WINDOW_LABEL)?;
                mpv.set_property("contrast", &json!(clamped.contrast), MAIN_WINDOW_LABEL)?;
                mpv.set_property("saturation", &json!(clamped.saturation), MAIN_WINDOW_LABEL)?;
                mpv.set_property("gamma", &json!(clamped.gamma), MAIN_WINDOW_LABEL)?;
                mpv.set_property(
                    "deinterlace",
                    &json!(if clamped.deinterlace { "yes" } else { "no" }),
                    MAIN_WINDOW_LABEL,
                )?;
            }
            PlayerCommand::ApplySubtitleStyle { style } => {
                for (prop, val) in style.to_mpv_properties() {
                    mpv.set_property(prop, &json!(val), MAIN_WINDOW_LABEL)?;
                }
            }
            PlayerCommand::SetVideoDisabled { disabled } => {
                mpv.set_property(
                    "vid",
                    &json!(if disabled { "no" } else { "auto" }),
                    MAIN_WINDOW_LABEL,
                )?;
            }
            PlayerCommand::Stop => {
                mpv.command("stop", &Vec::new(), MAIN_WINDOW_LABEL)?;
            }
        }
        Ok(())
    })
    .await;

    if let Err(err) = cmd_res {
        if is_load_url {
            state.set_custom_headers_active(false);
        }
        return Err(err);
    }

    if let Some(mode) = aspect_to_persist {
        state.set_aspect_mode(mode);
    }
    if let Some((night, boost)) = audio_enhancement_to_persist {
        state.set_audio_enhancements(night, boost);
    }
    if let Some(adj) = video_adjustments_to_persist {
        state.set_video_adjustments(adj);
    }
    if let Some(headers) = next_headers_to_persist {
        state.set_active_custom_headers(headers);
    }
    state.set_last_error(None);

    let snapshot = query_snapshot(&app, &state).await?;
    state.emit_snapshot_if_changed(&app, &snapshot);
    Ok(snapshot)
}

#[tauri::command]
pub async fn player_snapshot<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, PlayerSessionState>,
) -> Result<PlayerSnapshot, PlayerErrorPayload> {
    query_snapshot(&app, &state).await
}

/// Destroys the active `libmpv` instance if initialized (used by commands and window/exit teardown).
pub async fn destroy_player_if_initialized<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<(), PlayerErrorPayload> {
    let state = app.state::<PlayerSessionState>();
    let _init_guard = state.init_lock.lock().await;
    state.cancel_emitter();
    if let Some(saved) = state.take_saved_geometry_if_mini() {
        restore_window_from_geometry(app, saved);
    } else if let Some(win) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        let _ = win.set_always_on_top(false);
    }
    if !state.is_initialized() {
        return Ok(());
    }
    state.set_initialized(false);

    let app_clone = app.clone();
    let destroy_res = run_mpv_blocking(move || app_clone.mpv().destroy(MAIN_WINDOW_LABEL)).await;
    if let Some(smtc) = app.try_state::<SmtcController>() {
        smtc.clear();
    }
    if let Some(discord) = app.try_state::<DiscordRpcController>() {
        discord.clear_async().await;
    }
    destroy_res?;
    Ok(())
}

#[tauri::command]
pub async fn player_set_media_metadata<R: Runtime>(
    app: AppHandle<R>,
    title: String,
    subtitle: Option<String>,
    cover_url: Option<String>,
    duration_sec: Option<f64>,
) -> Result<(), PlayerErrorPayload> {
    if let Some(smtc) = app.try_state::<SmtcController>() {
        smtc.set_metadata(title, subtitle, cover_url, duration_sec.unwrap_or(0.0));
    }
    Ok(())
}

#[tauri::command]
pub async fn player_destroy<R: Runtime>(
    app: AppHandle<R>,
    _state: State<'_, PlayerSessionState>,
) -> Result<(), PlayerErrorPayload> {
    destroy_player_if_initialized(&app).await
}

fn restore_window_from_geometry<R: Runtime>(app: &AppHandle<R>, saved: SavedWindowGeometry) {
    let Some(win) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        return;
    };
    let _ = win.set_always_on_top(false);
    let _ = win.set_min_size(Some(Size::Logical(LogicalSize::new(1024.0, 640.0))));
    let _ = win.set_size(Size::Physical(PhysicalSize::new(saved.width, saved.height)));
    let _ = win.set_position(tauri::Position::Physical(PhysicalPosition::new(
        saved.x, saved.y,
    )));
    if saved.maximized {
        let _ = win.maximize();
    }
}

#[tauri::command]
pub async fn player_set_mini_mode<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, PlayerSessionState>,
    enabled: bool,
) -> Result<bool, String> {
    let _init_guard = state.init_lock.lock().await;
    let Some(win) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        return Err("Main window unavailable".to_string());
    };

    if enabled {
        let already = state.inner.lock().map(|g| g.mini_mode).unwrap_or(false);
        if already {
            return Ok(true);
        }

        if win.is_fullscreen().unwrap_or(false) {
            win.set_fullscreen(false).map_err(|e| e.to_string())?;
        }
        let maximized = win.is_maximized().unwrap_or(false);
        if maximized {
            let _ = win.unmaximize();
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }
        let size = win
            .outer_size()
            .unwrap_or(PhysicalSize::new(1280, 800));
        let pos = win
            .outer_position()
            .unwrap_or(PhysicalPosition::new(100, 100));

        if let Ok(mut guard) = state.inner.lock() {
            guard.mini_mode = true;
            guard.saved_window_geometry = Some(SavedWindowGeometry {
                width: size.width,
                height: size.height,
                x: pos.x,
                y: pos.y,
                maximized,
            });
        }

        win.set_min_size(Some(Size::Logical(LogicalSize::new(360.0, 202.0))))
            .map_err(|e| e.to_string())?;
        win.set_size(Size::Logical(LogicalSize::new(480.0, 270.0)))
            .map_err(|e| e.to_string())?;
        win.set_always_on_top(true).map_err(|e| e.to_string())?;

        if let Ok(Some(monitor)) = win.current_monitor() {
            let area = monitor.work_area();
            let scale = monitor.scale_factor();
            let mini_w = (480.0 * scale).round() as i32;
            let mini_h = (270.0 * scale).round() as i32;
            let margin = (24.0 * scale).round() as i32;
            let x = area.position.x + (area.size.width as i32 - mini_w - margin).max(0);
            let y = area.position.y + (area.size.height as i32 - mini_h - margin).max(0);
            let _ = win.set_position(tauri::Position::Physical(PhysicalPosition::new(x, y)));
        }
        Ok(true)
    } else {
        if let Some(saved) = state.take_saved_geometry_if_mini() {
            restore_window_from_geometry(&app, saved);
        } else {
            let _ = win.set_always_on_top(false);
            let _ = win.set_min_size(Some(Size::Logical(LogicalSize::new(1024.0, 640.0))));
        }
        Ok(false)
    }
}

#[tauri::command]
pub async fn player_set_always_on_top<R: Runtime>(
    app: AppHandle<R>,
    always_on_top: bool,
) -> Result<bool, String> {
    let Some(win) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        return Err("Main window unavailable".to_string());
    };
    win.set_always_on_top(always_on_top)
        .map_err(|e| e.to_string())?;
    Ok(always_on_top)
}

#[tauri::command]
pub async fn player_set_stats_enabled(
    state: State<'_, PlayerSessionState>,
    enabled: bool,
) -> Result<bool, String> {
    state.stats_enabled.store(enabled, Ordering::Relaxed);
    Ok(enabled)
}

#[tauri::command]
pub async fn player_take_screenshot<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, PlayerSessionState>,
) -> Result<String, PlayerErrorPayload> {
    if !state.is_initialized() {
        return Err(PlayerErrorPayload {
            code: "MPV_NOT_INITIALIZED".to_string(),
            message: "Player is not initialized.".to_string(),
            detail: "no active mpv instance".to_string(),
            dll_search_paths: resolve_dll_search_paths(),
        });
    }

    let dir: PathBuf = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|home| PathBuf::from(home).join("Pictures").join("Nuvio"))
        .or_else(|| {
            app.path()
                .app_data_dir()
                .ok()
                .map(|d| d.join("screenshots"))
        })
        .unwrap_or_else(|| PathBuf::from("screenshots"));

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let file_path = dir.join(format!("Nuvio_{ts}.png"));
    let path_str = file_path.to_string_lossy().into_owned();
    let app_clone = app.clone();
    let path_for_mpv = path_str.clone();

    let dir_for_create = dir.clone();
    tokio::task::spawn_blocking(move || std::fs::create_dir_all(&dir_for_create))
        .await
        .map_err(|e| PlayerErrorPayload {
            code: "MPV_TASK_JOIN_ERROR".to_string(),
            message: "Internal worker thread error while creating screenshots folder.".to_string(),
            detail: e.to_string(),
            dll_search_paths: Vec::new(),
        })?
        .map_err(|e| PlayerErrorPayload {
            code: "MPV_SCREENSHOT_ERROR".to_string(),
            message: format!("Failed to create screenshots folder: {e}"),
            detail: dir.to_string_lossy().into_owned(),
            dll_search_paths: Vec::new(),
        })?;

    run_mpv_blocking(move || {
        app_clone.mpv().command(
            "screenshot-to-file",
            &vec![json!(path_for_mpv), json!("subtitles")],
            MAIN_WINDOW_LABEL,
        )?;
        Ok(())
    })
    .await?;

    Ok(path_str)
}

#[cfg(test)]
mod tests {
    use nuvio_player::{MpvLaunchConfig, PlayerSnapshot};

    use super::{
        build_mpv_config, map_mpv_error, map_track_selection_command, plan_mpv_header_ops,
        resolve_active_track_id, sanitize_http_headers, should_emit_snapshot,
        validate_playable_url, MpvHeaderOp,
    };

    #[test]
    fn builds_mpv_config_with_observed_properties() {
        let cfg = MpvLaunchConfig::default();
        let mpv_cfg = build_mpv_config(&cfg).expect("valid mpv config");
        assert_eq!(
            mpv_cfg.initial_options.get("osc").and_then(|v| v.as_str()),
            Some("no")
        );
        assert_eq!(
            mpv_cfg
                .initial_options
                .get("volume-max")
                .and_then(|v| v.as_u64()),
            Some(200)
        );
        assert_eq!(
            mpv_cfg.initial_options.get("vo").and_then(|v| v.as_str()),
            Some("gpu")
        );
        assert_eq!(
            mpv_cfg
                .initial_options
                .get("demuxer-max-bytes")
                .and_then(|v| v.as_str()),
            Some("32MiB")
        );
        assert_eq!(
            mpv_cfg.observed_properties.get("track-list").map(String::as_str),
            Some("string")
        );
    }

    #[test]
    fn skips_emitting_unchanged_snapshot() {
        let snap1 = PlayerSnapshot {
            position_sec: 12.5,
            paused: false,
            ..PlayerSnapshot::default()
        };
        assert!(should_emit_snapshot(&None, &snap1));
        assert!(!should_emit_snapshot(&Some(snap1.clone()), &snap1));

        let snap2 = PlayerSnapshot {
            position_sec: 13.0,
            ..snap1
        };
        assert!(should_emit_snapshot(&Some(PlayerSnapshot {
            position_sec: 12.5,
            paused: false,
            ..PlayerSnapshot::default()
        }), &snap2));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn reads_windows_process_memory_metrics() {
        let (ws_mib, priv_mib) = super::process_memory_mib().expect("process memory metrics");
        assert!(ws_mib > 0.0);
        assert!(priv_mib > 0.0);
    }

    #[test]
    fn maps_ffi_error_to_missing_binary_payload() {
        let err = tauri_plugin_libmpv::Error::FFI("not found".to_string());
        let payload = map_mpv_error(&err);
        assert_eq!(payload.code, "MPV_BINARY_MISSING");
        assert!(payload.message.contains("libmpv-2.dll"));
        assert!(payload
            .dll_search_paths
            .iter()
            .any(|p| p.ends_with("mpv")));
    }

    #[test]
    fn validates_playable_http_https_and_blocks_unsafe_schemes() {
        assert_eq!(
            validate_playable_url(" https://cdn.example/video.m3u8 ").unwrap(),
            "https://cdn.example/video.m3u8"
        );
        assert_eq!(
            validate_playable_url("http://127.0.0.1:4567/stream/abc").unwrap(),
            "http://127.0.0.1:4567/stream/abc"
        );

        for bad in [
            "file:///C:/Windows/System32/calc.exe",
            "edl://[url]",
            "avdevice://dshow:video=foo",
            "javascript:alert(1)",
            "C:\\Users\\ASUS\\video.mkv",
            "",
        ] {
            let err = validate_playable_url(bad).unwrap_err();
            assert_eq!(err.code, "MPV_INVALID_URL", "expected rejection for {bad}");
        }
    }

    #[test]
    fn maps_track_selection_commands_to_mpv_string_properties() {
        use nuvio_player::{MediaTrack, PlayerCommand, TrackKind};
        use serde_json::json;

        let (prop, val) =
            map_track_selection_command(&PlayerCommand::SelectAudioTrack { track_id: None })
                .expect("audio off mapping");
        assert_eq!(prop, "aid");
        assert_eq!(val.unwrap(), json!("no"));

        let (prop, val) =
            map_track_selection_command(&PlayerCommand::SelectAudioTrack { track_id: Some(2) })
                .expect("audio track 2 mapping");
        assert_eq!(prop, "aid");
        assert_eq!(val.unwrap(), json!("2"));

        let (prop, val) =
            map_track_selection_command(&PlayerCommand::SelectSubtitleTrack { track_id: None })
                .expect("subtitle off mapping");
        assert_eq!(prop, "sid");
        assert_eq!(val.unwrap(), json!("no"));

        let (prop, val) =
            map_track_selection_command(&PlayerCommand::SelectSubtitleTrack { track_id: Some(2) })
                .expect("subtitle track 2 mapping");
        assert_eq!(prop, "sid");
        assert_eq!(val.unwrap(), json!("2"));

        for invalid in [0, -1] {
            let (_, audio_err) = map_track_selection_command(&PlayerCommand::SelectAudioTrack {
                track_id: Some(invalid),
            })
            .expect("audio invalid id mapping");
            assert_eq!(audio_err.unwrap_err().code, "MPV_INVALID_TRACK_ID");

            let (_, sub_err) = map_track_selection_command(&PlayerCommand::SelectSubtitleTrack {
                track_id: Some(invalid),
            })
            .expect("subtitle invalid id mapping");
            assert_eq!(sub_err.unwrap_err().code, "MPV_INVALID_TRACK_ID");
        }

        let tracks = vec![
            MediaTrack {
                id: 1,
                kind: TrackKind::Subtitle,
                title: None,
                language: Some("eng".to_string()),
                selected: true,
            },
            MediaTrack {
                id: 2,
                kind: TrackKind::Subtitle,
                title: None,
                language: Some("jpn".to_string()),
                selected: false,
            },
        ];
        assert_eq!(resolve_active_track_id(Some("no"), &tracks, Some(1)), None);
        assert_eq!(
            resolve_active_track_id(Some("2"), &tracks, Some(1)),
            Some(2)
        );
        assert_eq!(
            resolve_active_track_id(Some("auto"), &tracks, Some(1)),
            Some(1)
        );
    }

    #[test]
    fn sanitizes_http_headers_and_blocks_crlf_injection() {
        let mut ok_headers = std::collections::BTreeMap::new();
        ok_headers.insert("Referer".to_string(), "https://cdn.example/".to_string());
        ok_headers.insert("User-Agent".to_string(), "Nuvio/2.0".to_string());
        let formatted = sanitize_http_headers(Some(&ok_headers)).expect("valid headers");
        assert_eq!(
            formatted,
            vec![
                "Referer: https://cdn.example/".to_string(),
                "User-Agent: Nuvio/2.0".to_string()
            ]
        );
        assert!(sanitize_http_headers(None).unwrap().is_empty());

        let mut bad_headers = std::collections::BTreeMap::new();
        bad_headers.insert("Referer".to_string(), "https://evil\r\nX-Injected: 1".to_string());
        assert!(sanitize_http_headers(Some(&bad_headers)).is_err());
    }

    #[test]
    fn plans_scalar_mpv_header_ops_without_json_arrays() {
        assert!(plan_mpv_header_ops(&[], false).is_empty());

        assert_eq!(
            plan_mpv_header_ops(&[], true),
            vec![
                MpvHeaderOp::SetStringProp("http-header-fields", String::new()),
                MpvHeaderOp::SetStringProp("referrer", String::new()),
                MpvHeaderOp::SetStringProp("user-agent", String::new()),
            ]
        );

        let custom = vec![
            "User-Agent: Nuvio/2.0".to_string(),
            "Referer: https://cdn.example/".to_string(),
            "Authorization: Bearer tok123".to_string(),
        ];
        assert_eq!(
            plan_mpv_header_ops(&custom, false),
            vec![
                MpvHeaderOp::SetStringProp("http-header-fields", String::new()),
                MpvHeaderOp::SetStringProp("user-agent", "Nuvio/2.0".to_string()),
                MpvHeaderOp::SetStringProp("referrer", "https://cdn.example/".to_string()),
                MpvHeaderOp::AppendHeaderField("Authorization: Bearer tok123".to_string()),
            ]
        );
    }

    #[test]
    fn parses_demuxer_cache_state_json_string() {
        use super::parse_demuxer_cache_state_bytes;
        use serde_json::{json, Value};

        let raw = json!(r#"{"cache-duration":1.0,"total-bytes":4632800,"fw-bytes":1048576}"#);
        assert_eq!(parse_demuxer_cache_state_bytes(&raw), (4_632_800, 1_048_576));

        let obj = json!({"total-bytes": 2048.0, "fw-bytes": 512});
        assert_eq!(parse_demuxer_cache_state_bytes(&obj), (2048, 512));

        assert_eq!(parse_demuxer_cache_state_bytes(&json!("not-json")), (0, 0));
        assert_eq!(parse_demuxer_cache_state_bytes(&Value::Null), (0, 0));
    }
}
