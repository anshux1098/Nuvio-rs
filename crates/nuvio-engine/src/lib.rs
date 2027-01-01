//! Stream resolution, P2P torrent engine (`librqbit`), and local HTTP range bridge.
//!
//! All I/O executes asynchronously on Tokio; this crate has zero UI or Tauri dependencies.

pub mod downloads;
pub mod error;
pub mod handoff;
pub mod http_bridge;
pub mod p2p;
pub mod range_ring;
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
pub use range_ring::{
    build_range_http_client, is_loopback_url, mkv_pin_windows, parse_content_range_bounds,
    parse_content_range_total, sanitize_proxy_headers, select_chunk_size, should_use_range_proxy,
    GlobalBufferBudget, HttpProbeResult, ProxyReaderGuard, RangeRingBuffer, RemoteHttpProxySession,
    DEFAULT_MKV_PIN_BYTES, DEFAULT_MKV_TAIL_LARGE_BYTES, DEFAULT_PREFETCH_WORKERS,
    DEFAULT_PROXY_IDLE_SECS, DEFAULT_RANGE_CHUNK_SIZE, DEFAULT_RANGE_PROXY_BUDGET_BYTES,
    LARGE_MKV_TAIL_THRESHOLD_BYTES, RING_CHUNK_STEP_DOWNS,
};
pub use watch_party::{
    normalize_ws_server_url, WatchPartyManager, WatchPartyStatus, WatchPartySyncPayload,
    WatchPartyUiEvent, WatchPartyWireMessage,
};
