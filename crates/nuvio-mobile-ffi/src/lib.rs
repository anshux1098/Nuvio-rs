//! Shared mobile/TV FFI core and JNI bindings wrapping `nuvio-core`, `nuvio-storage`, and `nuvio-engine`.

pub mod pair_server;
pub mod service;

#[cfg(target_os = "android")]
pub mod jni_bridge;

pub use pair_server::{PairInputPayload, PairServerController, PairServerInfo};
pub use service::{
    AddonWithManifest, BootstrapPayload, CalendarEpisodeItem, DownloadsSnapshotDto,
    LocalMediaPlayResult, MobileCoreState, MobileEventEnvelope, P2pStartResponse,
    StartDownloadInput, TraktDevicePollResponse, TraktStatusResponse,
};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn mobile_core_bootstraps_and_dispatches_settings_and_downloads() {
        let dir = std::env::temp_dir().join(format!(
            "nuvio_mobile_ffi_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();

        let core = MobileCoreState::initialize(
            dir.join("nuvio.db"),
            dir.join("cache"),
            dir.join("downloads"),
            None,
            tx,
        )
        .await
        .expect("initialize mobile core");

        let bridge_url = core.dispatch("image_bridge_url", json!({})).await.unwrap();
        assert!(bridge_url.as_str().unwrap().starts_with("http://127.0.0.1:"));

        let settings = core.dispatch("settings_get", json!({})).await.unwrap();
        assert_eq!(settings["p2p_enabled"], json!(true));

        let dl_snap = core.dispatch("downloads_list", json!({})).await.unwrap();
        assert_eq!(dl_snap["items"], json!([]));

        let wp_status = core.dispatch("watch_party_status", json!({})).await.unwrap();
        assert_eq!(wp_status["connected"], json!(false));

        let pair_info = core.dispatch("pair_server_start", json!({})).await.unwrap();
        assert!(pair_info["pairUrl"].as_str().unwrap().contains("/pair"));
        core.dispatch("pair_server_stop", json!({})).await.unwrap();

        core.shutdown().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
