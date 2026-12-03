//! P2P torrent session abstraction (backed by `librqbit` in streaming phases).

use async_trait::async_trait;

use crate::error::EngineResult;

/// Status summary for an active torrent stream session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentStats {
    pub info_hash: String,
    pub peer_count: usize,
    pub downloaded_bytes: u64,
}

/// Abstract P2P torrent provider interface.
#[async_trait]
pub trait TorrentBackend: Send + Sync {
    async fn start_magnet(&self, magnet_or_hash: &str) -> EngineResult<String>;
    async fn stats(&self, info_hash: &str) -> EngineResult<Option<TorrentStats>>;
}
