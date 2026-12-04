//! Thin Tauri v2 IPC adapter forwarding frontend commands to `nuvio-*` workspace crates.

mod app_state;
mod player_adapter;

use app_state::{
    addon_install, addon_remove, addon_reorder, addon_toggle, backup_export, backup_import,
    bootstrap_app, catalog_fetch, engine_cache_stats, engine_clear_cache, engine_session_stats,
    engine_start_p2p, engine_stop_session, introdb_segments, library_list, library_toggle,
    meta_fetch, profile_create, profile_switch, search_addons, settings_get, settings_save,
    streams_fetch, subtitles_fetch, track_pref_get, track_pref_save, trakt_device_poll,
    trakt_device_start, trakt_disconnect, trakt_scrobble, trakt_status, watch_progress_list,
    watch_progress_mark_watched, watch_progress_remove, watch_progress_upsert, AppState,
};
use nuvio_core::addon::AddonClient;
use player_adapter::{
    destroy_player_if_initialized, player_command, player_destroy, player_init, player_snapshot,
    PlayerSessionState,
};
use tauri::Manager;

#[tauri::command]
async fn health_check() -> Result<String, String> {
    let _client = AddonClient::new();
    Ok("Nuvio ready".to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    eprintln!("[nuvio-tauri] starting Tauri application");
    let app = tauri::Builder::default()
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
            let db_path = app_data_dir.join("nuvio.db");
            let torrent_cache_dir = app_cache_dir.join("torrents");
            let state =
                tauri::async_runtime::block_on(AppState::initialize(&db_path, &torrent_cache_dir))?;
            state.spawn_p2p_warmup();
            app.manage(state);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                let app_handle = window.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    let _ = destroy_player_if_initialized(&app_handle).await;
                    app_handle.state::<AppState>().shutdown().await;
                });
            }
        })
        .invoke_handler(tauri::generate_handler![
            health_check,
            bootstrap_app,
            profile_switch,
            profile_create,
            addon_install,
            addon_toggle,
            addon_reorder,
            addon_remove,
            catalog_fetch,
            search_addons,
            meta_fetch,
            streams_fetch,
            subtitles_fetch,
            library_toggle,
            library_list,
            watch_progress_upsert,
            watch_progress_list,
            watch_progress_remove,
            watch_progress_mark_watched,
            backup_export,
            backup_import,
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
            trakt_status,
            trakt_device_start,
            trakt_device_poll,
            trakt_disconnect,
            trakt_scrobble,
            player_init,
            player_command,
            player_snapshot,
            player_destroy,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            tauri::async_runtime::block_on(async {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(3), async {
                    let _ = destroy_player_if_initialized(app_handle).await;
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
