//! Thin Tauri v2 IPC adapter bridging `nuvio_player` types to `tauri_plugin_libmpv`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nuvio_player::{
    clamp_speed, clamp_subtitle_delay, clamp_volume, parse_mpv_track_list, AspectMode,
    MpvLaunchConfig, PlayerCommand, PlayerSnapshot,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};
use tauri_plugin_libmpv::{MpvConfig, MpvExt};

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
    emitter_running: Arc<AtomicBool>,
}

#[derive(Default)]
struct PlayerSessionInner {
    initialized: bool,
    aspect_mode: AspectMode,
    last_error: Option<String>,
    last_emitted_snapshot: Option<PlayerSnapshot>,
}

fn should_emit_snapshot(last: &Option<PlayerSnapshot>, next: &PlayerSnapshot) -> bool {
    last.as_ref() != Some(next)
}

impl PlayerSessionState {
    fn is_initialized(&self) -> bool {
        self.inner
            .lock()
            .map(|guard| guard.initialized)
            .unwrap_or(false)
    }

    fn set_initialized(&self, initialized: bool) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.initialized = initialized;
            if !initialized {
                guard.last_emitted_snapshot = None;
            }
        }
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
            let _ = app.emit_to(MAIN_WINDOW_LABEL, PLAYER_SNAPSHOT_EVENT, snapshot);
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
            "time-pos": "double",
            "duration": "double",
            "demuxer-cache-duration": "double",
            "pause": "flag",
            "volume": "double",
            "mute": "flag",
            "speed": "double",
            "track-list": "string",
            "aid": "string",
            "sid": "string",
            "sub-delay": "double",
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
            message: "Native libmpv binary could not be loaded. Place Windows ARM64 libmpv-2.dll / mpv-2.dll (and libmpv-wrapper.dll required by tauri-plugin-libmpv) alongside the executable.".to_string(),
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
    if state.is_initialized() {
        return Ok(());
    }

    let launch_config = config.unwrap_or_default();
    let mpv_config = build_mpv_config(&launch_config).map_err(|detail| PlayerErrorPayload {
        code: "MPV_CONFIG_ERROR".to_string(),
        message: "Failed to construct libmpv launch configuration.".to_string(),
        detail,
        dll_search_paths: resolve_dll_search_paths(),
    })?;

    eprintln!("[nuvio-player] initializing libmpv with config={:?}", launch_config);
    let app_for_init = app.clone();
    match run_mpv_blocking(move || app_for_init.mpv().init(mpv_config, MAIN_WINDOW_LABEL)).await {
        Ok(_) => {
            eprintln!("[nuvio-player] libmpv initialized successfully");
            state.set_initialized(true);
            state.set_last_error(None);
            start_snapshot_emitter(app.clone());
            Ok(())
        }
        Err(err) => {
            eprintln!("[nuvio-player] libmpv init failed: {} - {}", err.code, err.detail);
            state.set_initialized(false);
            state.set_last_error(Some(err.message.clone()));
            Err(err)
        }
    }
}

fn parse_demuxer_cache_bytes(raw: &Value) -> (u64, u64) {
    let parsed_storage;
    let obj = match raw {
        Value::Object(map) => map,
        Value::String(text) => {
            parsed_storage = serde_json::from_str::<Value>(text).unwrap_or(Value::Null);
            let Some(map) = parsed_storage.as_object() else {
                return (0, 0);
            };
            map
        }
        _ => return (0, 0),
    };

    let read_u64 = |key: &str| -> u64 {
        obj.get(key)
            .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)))
            .unwrap_or(0)
    };

    (read_u64("total-bytes"), read_u64("fw-bytes"))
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

async fn log_playback_telemetry<R: Runtime>(app: &AppHandle<R>) {
    let app_clone = app.clone();
    let Ok((vo, hwdec, width, height, total_bytes, fw_bytes)) = run_mpv_blocking(move || {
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

        let vo = get_str("vo-configured", "unknown");
        let hwdec = get_str("hwdec-current", "none");
        let width = get_i64("video-params/w");
        let height = get_i64("video-params/h");

        let cache_raw = mpv
            .get_property(
                "demuxer-cache-state".to_string(),
                "node".to_string(),
                MAIN_WINDOW_LABEL,
            )
            .or_else(|_| {
                mpv.get_property(
                    "demuxer-cache-state".to_string(),
                    "string".to_string(),
                    MAIN_WINDOW_LABEL,
                )
            })
            .unwrap_or(Value::Null);
        let (total_bytes, fw_bytes) = parse_demuxer_cache_bytes(&cache_raw);

        Ok((vo, hwdec, width, height, total_bytes, fw_bytes))
    })
    .await
    else {
        return;
    };

    const MIB: f64 = 1024.0 * 1024.0;
    let total_mib = total_bytes as f64 / MIB;
    let fw_mib = fw_bytes as f64 / MIB;
    match process_memory_mib() {
        Some((ws_mib, priv_mib)) => eprintln!(
            "[nuvio-telemetry] vo={} hwdec={} res={}x{} cache_total={:.2}MiB cache_fw={:.2}MiB ws={:.2}MiB private={:.2}MiB",
            vo, hwdec, width, height, total_mib, fw_mib, ws_mib, priv_mib
        ),
        None => eprintln!(
            "[nuvio-telemetry] vo={} hwdec={} res={}x{} cache_total={:.2}MiB cache_fw={:.2}MiB",
            vo, hwdec, width, height, total_mib, fw_mib
        ),
    }
}

fn start_snapshot_emitter<R: Runtime>(app: AppHandle<R>) {
    let state = app.state::<PlayerSessionState>();
    if state
        .emitter_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    let running_flag = Arc::clone(&state.emitter_running);
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(SNAPSHOT_INTERVAL);
        let mut last_telemetry_at = Instant::now();
        loop {
            interval.tick().await;
            if !running_flag.load(Ordering::SeqCst) {
                break;
            }
            let session = app.state::<PlayerSessionState>();
            if !session.is_initialized() {
                break;
            }
            match query_snapshot(&app, &session).await {
                Ok(snapshot) => {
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
        running_flag.store(false, Ordering::SeqCst);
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

        let position_sec = get_f64("time-pos", 0.0).max(0.0);
        let duration_sec = get_f64("duration", 0.0).max(0.0);
        let cache_ahead = get_f64("demuxer-cache-duration", 0.0).max(0.0);
        let buffered_sec = if duration_sec > 0.0 {
            (position_sec + cache_ahead).min(duration_sec)
        } else {
            position_sec + cache_ahead
        };
        let paused = get_bool("pause", true);
        let volume = clamp_volume(get_f64("volume", 100.0));
        let muted = get_bool("mute", false);
        let speed = clamp_speed(get_f64("speed", 1.0));
        let subtitle_delay_sec = clamp_subtitle_delay(get_f64("sub-delay", 0.0));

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
            active_audio_id: parsed.active_audio_id,
            active_sub_id: parsed.active_sub_id,
            subtitle_delay_sec,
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
    command: PlayerCommand,
) -> Result<PlayerSnapshot, PlayerErrorPayload> {
    if let PlayerCommand::LoadUrl { .. } = &command {
        ensure_initialized(&app, &state, None).await?;
    } else if !state.is_initialized() {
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

    let app_clone = app.clone();
    let aspect_to_persist = match &command {
        PlayerCommand::SetAspectMode { mode } => Some(*mode),
        _ => None,
    };
    let current_aspect = state.aspect_mode();

    run_mpv_blocking(move || {
        let mpv = app_clone.mpv();
        match command {
            PlayerCommand::LoadUrl { url } => {
                let (keepaspect, panscan) = current_aspect.mpv_properties();
                mpv.set_property("keepaspect", &json!(keepaspect), MAIN_WINDOW_LABEL)?;
                mpv.set_property("panscan", &json!(panscan), MAIN_WINDOW_LABEL)?;
                mpv.set_property("video-unscaled", &json!("no"), MAIN_WINDOW_LABEL)?;
                mpv.command(
                    "loadfile",
                    &vec![json!(url), json!("replace")],
                    MAIN_WINDOW_LABEL,
                )?;
                mpv.set_property("pause", &json!(false), MAIN_WINDOW_LABEL)?;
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
            PlayerCommand::SelectAudioTrack { track_id } => {
                let val = match track_id {
                    Some(id) => json!(id),
                    None => json!("no"),
                };
                mpv.set_property("aid", &val, MAIN_WINDOW_LABEL)?;
            }
            PlayerCommand::SelectSubtitleTrack { track_id } => {
                let val = match track_id {
                    Some(id) => json!(id),
                    None => json!("no"),
                };
                mpv.set_property("sid", &val, MAIN_WINDOW_LABEL)?;
            }
            PlayerCommand::AddExternalSubtitle {
                url,
                title,
                language,
            } => {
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
                mpv.command("sub-add", &args, MAIN_WINDOW_LABEL)?;
            }
            PlayerCommand::SetSubtitleDelay { delay_sec } => {
                let clamped = clamp_subtitle_delay(delay_sec);
                mpv.set_property("sub-delay", &json!(clamped), MAIN_WINDOW_LABEL)?;
            }
            PlayerCommand::ApplySubtitleStyle { style } => {
                for (prop, val) in style.to_mpv_properties() {
                    mpv.set_property(prop, &json!(val), MAIN_WINDOW_LABEL)?;
                }
            }
            PlayerCommand::Stop => {
                mpv.command("stop", &Vec::new(), MAIN_WINDOW_LABEL)?;
            }
        }
        Ok(())
    })
    .await?;

    if let Some(mode) = aspect_to_persist {
        state.set_aspect_mode(mode);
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

#[tauri::command]
pub async fn player_destroy<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, PlayerSessionState>,
) -> Result<(), PlayerErrorPayload> {
    state.emitter_running.store(false, Ordering::SeqCst);
    if !state.is_initialized() {
        return Ok(());
    }

    let app_clone = app.clone();
    run_mpv_blocking(move || app_clone.mpv().destroy(MAIN_WINDOW_LABEL)).await?;
    state.set_initialized(false);
    Ok(())
}

#[cfg(test)]
mod tests {
    use nuvio_player::{MpvLaunchConfig, PlayerSnapshot};
    use serde_json::json;

    use super::{
        build_mpv_config, map_mpv_error, parse_demuxer_cache_bytes, should_emit_snapshot,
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

    #[test]
    fn parses_demuxer_cache_state_object_and_json_string() {
        let obj = json!({ "total-bytes": 16_777_216u64, "fw-bytes": 8_388_608u64 });
        assert_eq!(
            parse_demuxer_cache_bytes(&obj),
            (16_777_216, 8_388_608)
        );

        let text = json!(r#"{"total-bytes": 1048576, "fw-bytes": 524288}"#);
        assert_eq!(parse_demuxer_cache_bytes(&text), (1_048_576, 524_288));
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
}
