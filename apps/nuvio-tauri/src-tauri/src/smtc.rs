//! Windows System Media Transport Controls (SMTC) integration via `souvlaki`.

use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::player_adapter::{destroy_player_if_initialized, PlayerSessionState};

pub const PLAYER_MEDIA_NEXT_EVENT: &str = "player://media-next";
pub const PLAYER_MEDIA_STOP_EVENT: &str = "player://media-stop";
const MAIN_WINDOW_LABEL: &str = "main";

enum SmtcMessage {
    SetMetadata {
        title: String,
        subtitle: Option<String>,
        cover_url: Option<String>,
        duration_sec: f64,
    },
    SetPlayback {
        paused: bool,
        position_sec: f64,
        stopped: bool,
    },
    Clear,
}

/// Managed SMTC handle forwarding metadata and playback updates to a dedicated worker thread.
#[derive(Default)]
pub struct SmtcController {
    tx: Option<Sender<SmtcMessage>>,
}

impl SmtcController {
    /// Initializes Windows SMTC bound to the main window `HWND`.
    #[cfg(target_os = "windows")]
    pub fn initialize<R: Runtime>(app: &AppHandle<R>) -> Self {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use souvlaki::{
            MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition,
            PlatformConfig, SeekDirection,
        };
        use tauri_plugin_libmpv::MpvExt;

        let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
            tracing::warn!("SMTC initialization skipped: main window not available");
            return Self::default();
        };

        let hwnd_ptr = match window.window_handle() {
            Ok(handle) => match handle.as_raw() {
                RawWindowHandle::Win32(win32) => win32.hwnd.get() as *mut std::ffi::c_void,
                _ => {
                    tracing::warn!("SMTC initialization skipped: unsupported window handle");
                    return Self::default();
                }
            },
            Err(err) => {
                tracing::warn!("SMTC initialization skipped: failed to get window handle: {err}");
                return Self::default();
            }
        };

        let hwnd_addr = hwnd_ptr as usize;
        let (tx, rx) = mpsc::channel::<SmtcMessage>();
        let app_handle = app.clone();

        std::thread::Builder::new()
            .name("nuvio-smtc".to_string())
            .spawn(move || {
                let config = PlatformConfig {
                    display_name: "Nuvio",
                    dbus_name: "com.nuvio.desktop",
                    hwnd: Some(hwnd_addr as *mut std::ffi::c_void),
                };

                let mut controls = match MediaControls::new(config) {
                    Ok(c) => c,
                    Err(err) => {
                        tracing::warn!("SMTC MediaControls::new failed: {err}");
                        return;
                    }
                };

                let app_for_events = app_handle.clone();
                if let Err(err) = controls.attach(move |event| {
                    let app_clone = app_for_events.clone();
                    tauri::async_runtime::spawn(async move {
                        let session = app_clone.state::<PlayerSessionState>();
                        if !session.is_initialized() {
                            return;
                        }
                        match event {
                            MediaControlEvent::Play => {
                                let _ = tauri::async_runtime::spawn_blocking(move || {
                                    app_clone.mpv().set_property(
                                        "pause",
                                        &json!(false),
                                        MAIN_WINDOW_LABEL,
                                    )
                                })
                                .await;
                            }
                            MediaControlEvent::Pause => {
                                let _ = tauri::async_runtime::spawn_blocking(move || {
                                    app_clone.mpv().set_property(
                                        "pause",
                                        &json!(true),
                                        MAIN_WINDOW_LABEL,
                                    )
                                })
                                .await;
                            }
                            MediaControlEvent::Toggle => {
                                let _ = tauri::async_runtime::spawn_blocking(move || {
                                    app_clone.mpv().command(
                                        "cycle",
                                        &vec![json!("pause")],
                                        MAIN_WINDOW_LABEL,
                                    )
                                })
                                .await;
                            }
                            MediaControlEvent::Stop => {
                                let _ = app_clone.emit_to(
                                    MAIN_WINDOW_LABEL,
                                    PLAYER_MEDIA_STOP_EVENT,
                                    (),
                                );
                                let _ = destroy_player_if_initialized(&app_clone).await;
                            }
                            MediaControlEvent::Next => {
                                let _ = app_clone.emit_to(
                                    MAIN_WINDOW_LABEL,
                                    PLAYER_MEDIA_NEXT_EVENT,
                                    (),
                                );
                            }
                            MediaControlEvent::Previous => {
                                let _ = tauri::async_runtime::spawn_blocking(move || {
                                    app_clone.mpv().command(
                                        "seek",
                                        &vec![json!("-10"), json!("relative")],
                                        MAIN_WINDOW_LABEL,
                                    )
                                })
                                .await;
                            }
                            MediaControlEvent::Seek(dir) => {
                                let delta = match dir {
                                    SeekDirection::Forward => "10",
                                    SeekDirection::Backward => "-10",
                                };
                                let _ = tauri::async_runtime::spawn_blocking(move || {
                                    app_clone.mpv().command(
                                        "seek",
                                        &vec![json!(delta), json!("relative")],
                                        MAIN_WINDOW_LABEL,
                                    )
                                })
                                .await;
                            }
                            MediaControlEvent::SeekBy(dir, dur) => {
                                let secs = dur.as_secs_f64();
                                let signed = match dir {
                                    SeekDirection::Forward => secs,
                                    SeekDirection::Backward => -secs,
                                };
                                let _ = tauri::async_runtime::spawn_blocking(move || {
                                    app_clone.mpv().command(
                                        "seek",
                                        &vec![json!(signed.to_string()), json!("relative")],
                                        MAIN_WINDOW_LABEL,
                                    )
                                })
                                .await;
                            }
                            MediaControlEvent::SetPosition(MediaPosition(pos)) => {
                                let secs = pos.as_secs_f64().max(0.0);
                                let _ = tauri::async_runtime::spawn_blocking(move || {
                                    app_clone.mpv().command(
                                        "seek",
                                        &vec![json!(secs.to_string()), json!("absolute+exact")],
                                        MAIN_WINDOW_LABEL,
                                    )
                                })
                                .await;
                            }
                            _ => {}
                        }
                    });
                }) {
                    tracing::warn!("SMTC MediaControls::attach failed: {err}");
                    return;
                }

                tracing::info!("Windows SMTC attached to main window HWND");

                while let Ok(msg) = rx.recv() {
                    match msg {
                        SmtcMessage::SetMetadata {
                            title,
                            subtitle,
                            cover_url,
                            duration_sec,
                        } => {
                            let valid_cover = cover_url
                                .as_deref()
                                .map(str::trim)
                                .filter(|u| u.starts_with("https://") || u.starts_with("http://"));
                            let duration = (duration_sec.is_finite() && duration_sec > 0.0)
                                .then(|| Duration::from_secs_f64(duration_sec));
                            if let Err(err) = controls.set_metadata(MediaMetadata {
                                title: Some(title.as_str()),
                                artist: subtitle.as_deref(),
                                album: Some("Nuvio"),
                                cover_url: valid_cover,
                                duration,
                            }) {
                                tracing::debug!("SMTC set_metadata failed: {err}");
                            }
                        }
                        SmtcMessage::SetPlayback {
                            paused,
                            position_sec,
                            stopped,
                        } => {
                            let playback = if stopped {
                                MediaPlayback::Stopped
                            } else {
                                let pos = (position_sec.is_finite() && position_sec >= 0.0)
                                    .then(|| MediaPosition(Duration::from_secs_f64(position_sec)));
                                if paused {
                                    MediaPlayback::Paused { progress: pos }
                                } else {
                                    MediaPlayback::Playing { progress: pos }
                                }
                            };
                            if let Err(err) = controls.set_playback(playback) {
                                tracing::debug!("SMTC set_playback failed: {err}");
                            }
                        }
                        SmtcMessage::Clear => {
                            let _ = controls.set_playback(MediaPlayback::Stopped);
                        }
                    }
                }
            })
            .ok();

        Self { tx: Some(tx) }
    }

    #[cfg(not(target_os = "windows"))]
    pub fn initialize<R: Runtime>(_app: &AppHandle<R>) -> Self {
        Self::default()
    }

    pub fn set_metadata(
        &self,
        title: String,
        subtitle: Option<String>,
        cover_url: Option<String>,
        duration_sec: f64,
    ) {
        if let Some(ref tx) = self.tx {
            let _ = tx.send(SmtcMessage::SetMetadata {
                title,
                subtitle,
                cover_url,
                duration_sec,
            });
        }
    }

    pub fn set_playback(&self, paused: bool, position_sec: f64, stopped: bool) {
        if let Some(ref tx) = self.tx {
            let _ = tx.send(SmtcMessage::SetPlayback {
                paused,
                position_sec,
                stopped,
            });
        }
    }

    pub fn clear(&self) {
        if let Some(ref tx) = self.tx {
            let _ = tx.send(SmtcMessage::Clear);
        }
    }
}
