//! Thin Tauri v2 IPC adapter forwarding frontend commands to `nuvio-*` workspace crates.

mod app_state;
mod discord_rpc;
mod logging;
mod player_adapter;
mod smtc;
mod updater;

use app_state::{
    addon_install, addon_remove, addon_reorder, addon_toggle, app_check_update,
    app_install_update, backup_export, backup_import, bootstrap_app, calendar_upcoming,
    catalog_fetch, content_track_pref_get, content_track_pref_set, deep_link_take_pending,
    diagnostics_open_logs_folder, diagnostics_summary, discord_update_presence, downloads_list,
    downloads_open_folder, downloads_pause, downloads_play, downloads_remove, downloads_resume,
    downloads_start, engine_cache_stats, engine_clear_cache, engine_session_stats,
    engine_start_p2p, engine_stop_session, handoff_send, handoff_start_receiver, handoff_status,
    handoff_stop_receiver, home_discovery_feed, http_proxy_start, image_bridge_url, introdb_segments, library_list,
    library_toggle, local_media_register_file, local_media_unregister, local_search_query,
    meta_fetch, meta_related, normalize_deep_link_addon_url, open_external_url,
    open_in_external_player, profile_create, profile_delete, profile_switch, search_addons, settings_get,
    settings_save, stream_link_cache_get, stream_link_cache_invalidate, stream_link_cache_set,
    streams_fetch, streams_fetch_progressive, subtitles_fetch, track_pref_get, track_pref_save,
    trakt_device_poll, trakt_device_start, trakt_disconnect, trakt_scrobble, trakt_status,
    trakt_sync_now, watch_party_chat, watch_party_host, watch_party_join, watch_party_leave,
    watch_party_status, watch_party_sync, watch_progress_list, watch_progress_mark_watched,
    watch_progress_remove, watch_progress_upsert, AppState,
};
use discord_rpc::DiscordRpcController;
use player_adapter::{
    destroy_player_if_initialized, player_command, player_destroy, player_init,
    player_set_always_on_top, player_set_media_metadata, player_set_mini_mode,
    player_set_stats_enabled, player_snapshot, player_take_screenshot, PlayerSessionState,
};
use smtc::SmtcController;
use tauri::{Emitter, Manager};
use tauri_plugin_deep_link::DeepLinkExt;

pub const DEEP_LINK_EVENT: &str = "nuvio://deep-link";

static SHUTDOWN_ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn try_claim_shutdown() -> bool {
    !SHUTDOWN_ONCE.swap(true, std::sync::atomic::Ordering::SeqCst)
}

#[tauri::command]
async fn health_check() -> Result<String, String> {
    Ok("Nuvio ready".to_string())
}

fn dispatch_deep_link_urls<R: tauri::Runtime, I, S>(app: &tauri::AppHandle<R>, raw_args: I)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let normalized: Vec<String> = raw_args
        .into_iter()
        .filter_map(|arg| normalize_deep_link_addon_url(arg.as_ref()))
        .collect();
    if normalized.is_empty() {
        return;
    }

    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(state) = app_handle.try_state::<AppState>() {
            for url in &normalized {
                state.push_deep_link(url.clone()).await;
                let _ = app_handle.emit_to("main", DEEP_LINK_EVENT, url);
            }
        }
    });
}

#[cfg(windows)]
fn set_webview_memory_usage_low(window: &tauri::Window, low: bool, suspend_when_idle: bool) {
    let Some(webview) = window.app_handle().get_webview_window(window.label()) else {
        return;
    };
    let player_active = window
        .app_handle()
        .try_state::<PlayerSessionState>()
        .map(|s| s.is_player_active())
        .unwrap_or(false);
    let should_suspend = suspend_when_idle && !player_active;
    let _ = webview.with_webview(move |platform_webview| {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        };
        use windows_core::Interface;

        let level = if low {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
        } else {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
        };
        unsafe {
            if let Ok(core) = platform_webview.controller().CoreWebView2() {
                if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                    let _ = core19.SetMemoryUsageTargetLevel(level);
                }
                if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                    if should_suspend {
                        let _ = core3.TrySuspend(None);
                    } else if !low {
                        let _ = core3.Resume();
                    }
                }
            }
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
            dispatch_deep_link_urls(app, args);
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_libmpv::init())
        .manage(PlayerSessionState::default())
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("failed to resolve app_data_dir: {e}"))?;
            let app_cache_dir = app
                .path()
                .app_cache_dir()
                .map_err(|e| format!("failed to resolve app_cache_dir: {e}"))?;
            let log_dir = app_data_dir.join("logs");

            logging::install_panic_hook(log_dir.clone());
            let log_guard = logging::init_logging(&log_dir).ok();
            tracing::info!(version = env!("CARGO_PKG_VERSION"), "[nuvio-tauri] starting Nuvio");

            let db_path = app_data_dir.join("nuvio.db");
            let torrent_cache_dir = app_cache_dir.join("torrents");
            // Sweep any leftover torrent files from a prior unclean exit before warmup.
            if let Ok(reclaimed) = tauri::async_runtime::block_on(
                nuvio_engine::sweep_orphan_cache(&torrent_cache_dir),
            ) {
                if reclaimed > 0 {
                    tracing::info!(
                        reclaimed_bytes = reclaimed,
                        "[nuvio-tauri] startup sweep reclaimed stale torrent cache"
                    );
                }
            }
            let state = tauri::async_runtime::block_on(AppState::initialize(
                &db_path,
                &torrent_cache_dir,
                &log_dir,
                log_guard,
            ))?;
            state.spawn_p2p_warmup();
            app.manage(state);
            app.state::<AppState>().spawn_event_bridges(app.handle().clone());

            let smtc = SmtcController::initialize(app.handle());
            app.manage(smtc);
            app.manage(DiscordRpcController::default());

            if let Ok(Some(urls)) = app.deep_link().get_current() {
                dispatch_deep_link_urls(app.handle(), urls.into_iter().map(|u| u.to_string()));
            }
            let _ = app.deep_link().register_all();
            let app_for_links = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                dispatch_deep_link_urls(
                    &app_for_links,
                    event.urls().into_iter().map(|u| u.to_string()),
                );
            });

            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { .. } => {
                if !try_claim_shutdown() {
                    return;
                }
                let app_handle = window.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    let _ = destroy_player_if_initialized(&app_handle).await;
                    if let Some(discord) = app_handle.try_state::<DiscordRpcController>() {
                        discord.clear_async().await;
                    }
                    app_handle.state::<AppState>().shutdown().await;
                });
            }
            #[cfg(windows)]
            tauri::WindowEvent::Focused(focused) => {
                let minimized = window.is_minimized().unwrap_or(false);
                set_webview_memory_usage_low(window, minimized || !focused, minimized);
            }
            #[cfg(windows)]
            tauri::WindowEvent::Resized(_) if window.is_minimized().unwrap_or(false) => {
                set_webview_memory_usage_low(window, true, true);
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            health_check,
            bootstrap_app,
            profile_switch,
            profile_create,
            profile_delete,
            addon_install,
            addon_toggle,
            addon_reorder,
            addon_remove,
            catalog_fetch,
            calendar_upcoming,
            search_addons,
            local_search_query,
            image_bridge_url,
            meta_fetch,
            meta_related,
            local_media_register_file,
            local_media_unregister,
            http_proxy_start,
            discord_update_presence,
            streams_fetch,
            streams_fetch_progressive,
            stream_link_cache_get,
            stream_link_cache_set,
            stream_link_cache_invalidate,
            subtitles_fetch,
            library_toggle,
            library_list,
            watch_progress_upsert,
            watch_progress_list,
            watch_progress_remove,
            watch_progress_mark_watched,
            backup_export,
            backup_import,
            deep_link_take_pending,
            diagnostics_summary,
            diagnostics_open_logs_folder,
            open_external_url,
            open_in_external_player,
            app_check_update,
            app_install_update,
            engine_start_p2p,
            engine_stop_session,
            engine_session_stats,
            engine_cache_stats,
            engine_clear_cache,
            introdb_segments,
            settings_get,
            settings_save,
            track_pref_get,
            track_pref_save,
            content_track_pref_get,
            content_track_pref_set,
            trakt_status,
            trakt_device_start,
            trakt_device_poll,
            trakt_disconnect,
            trakt_scrobble,
            trakt_sync_now,
            player_init,
            player_command,
            player_snapshot,
            player_set_media_metadata,
            player_set_mini_mode,
            player_set_always_on_top,
            player_set_stats_enabled,
            player_take_screenshot,
            player_destroy,
            downloads_list,
            downloads_start,
            downloads_pause,
            downloads_resume,
            downloads_remove,
            downloads_play,
            downloads_open_folder,
            watch_party_status,
            watch_party_host,
            watch_party_join,
            watch_party_sync,
            watch_party_chat,
            watch_party_leave,
            home_discovery_feed,
            handoff_start_receiver,
            handoff_stop_receiver,
            handoff_status,
            handoff_send,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            if !try_claim_shutdown() {
                return;
            }
            tauri::async_runtime::block_on(async {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(3), async {
                    let _ = destroy_player_if_initialized(app_handle).await;
                    if let Some(discord) = app_handle.try_state::<DiscordRpcController>() {
                        discord.clear_async().await;
                    }
                    app_handle.state::<AppState>().shutdown().await;
                })
                .await;
            });
        }
    });
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn health_check_returns_ready() {
        let res = super::health_check().await.expect("health check");
        assert_eq!(res, "Nuvio ready");
    }
}
