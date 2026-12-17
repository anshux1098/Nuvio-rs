//! Stream resolution, P2P torrent engine (`librqbit`), and local HTTP range bridge.
//!
//! All I/O executes asynchronously on Tokio; this crate has zero UI or Tauri dependencies.

pub mod downloads;
pub mod error;
pub mod handoff;
pub mod http_bridge;
pub mod p2p;
pub mod watch_party;

pub use downloads::{DownloadEngine, DownloadTransferEvent, DownloadTransferRequest};
pub use error::{EngineError, EngineResult};
pub use handoff::{send_handoff_payload, HandoffManager, HandoffPayload, HandoffReceiverInfo};
pub use http_bridge::{
    AsyncReadSeek, ImageCacheResolver, LocalFileRangeSource, LocalHttpBridge, RangeStreamSource,
};
pub use p2p::{
    build_magnet_uri, build_magnet_uri_and_trackers, infer_video_content_type, is_video_filename,
    normalize_info_hash, parse_stremio_trackers, select_video_file_index, sweep_orphan_cache,
    P2pStartRequest, TorrentEngine, TorrentSessionHandle, TorrentStats, DEFAULT_METADATA_TIMEOUT,
    PUBLIC_FALLBACK_TRACKERS,
};
pub use watch_party::{
    normalize_ws_server_url, WatchPartyManager, WatchPartyStatus, WatchPartySyncPayload,
    WatchPartyUiEvent, WatchPartyWireMessage,
};
