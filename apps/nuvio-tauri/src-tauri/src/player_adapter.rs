//! Thin Tauri v2 IPC adapter bridging `nuvio_player` types to `tauri_plugin_libmpv`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
        }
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
        let mut interval = tokio::time::interval(Duration::from_millis(250));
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
                    let _ = app.emit_to(MAIN_WINDOW_LABEL, PLAYER_SNAPSHOT_EVENT, &snapshot);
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
    let _ = app.emit_to(MAIN_WINDOW_LABEL, PLAYER_SNAPSHOT_EVENT, &snapshot);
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
    use nuvio_player::MpvLaunchConfig;

    use super::{build_mpv_config, map_mpv_error};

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
            mpv_cfg.observed_properties.get("track-list").map(String::as_str),
            Some("string")
        );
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
