//! Thin Tauri v2 IPC adapter forwarding frontend commands to `nuvio-*` workspace crates.

mod app_state;
mod player_adapter;

use app_state::{
    addon_install, addon_remove, addon_toggle, bootstrap_app, catalog_fetch, library_list,
    library_toggle, meta_fetch, profile_create, profile_switch, search_addons, streams_fetch,
    subtitles_fetch, watch_progress_list, watch_progress_upsert, AppState,
};
use nuvio_core::addon::AddonClient;
use player_adapter::{
    player_command, player_destroy, player_init, player_snapshot, PlayerSessionState,
};
use tauri::Manager;

#[tauri::command]
async fn health_check() -> Result<String, String> {
    let _client = AddonClient::new();
    Ok("Phase 3 app ready".to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    eprintln!("[nuvio-tauri] starting Tauri application");
    tauri::Builder::default()
        .plugin(tauri_plugin_libmpv::init())
        .manage(PlayerSessionState::default())
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("failed to resolve app_data_dir: {e}"))?;
            let db_path = app_data_dir.join("nuvio.db");
            let state = tauri::async_runtime::block_on(AppState::initialize(&db_path))?;
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            health_check,
            bootstrap_app,
            profile_switch,
            profile_create,
            addon_install,
            addon_toggle,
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
            player_init,
            player_command,
            player_snapshot,
            player_destroy,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn health_check_returns_ready() {
        let res = super::health_check().await.expect("health check");
        assert_eq!(res, "Phase 3 app ready");
    }
}
