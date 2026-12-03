//! Thin Tauri v2 IPC adapter forwarding frontend commands to `nuvio-*` workspace crates.

mod player_adapter;

use nuvio_core::addon::AddonClient;
use player_adapter::{
    player_command, player_destroy, player_init, player_snapshot, PlayerSessionState,
};

#[tauri::command]
async fn health_check() -> Result<String, String> {
    let _client = AddonClient::new();
    Ok("Phase 1 player spike ready".to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    eprintln!("[nuvio-tauri] starting Tauri application");
    tauri::Builder::default()
        .plugin(tauri_plugin_libmpv::init())
        .manage(PlayerSessionState::default())
        .invoke_handler(tauri::generate_handler![
            health_check,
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
        assert_eq!(res, "Phase 1 player spike ready");
    }
}
