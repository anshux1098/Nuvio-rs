//! Stream resolution models mapping addon stream descriptors to playable sources.

use serde::{Deserialize, Serialize};

/// Resolved playback target produced by the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ResolvedStream {
    DirectHttp { url: String },
    TorrentBridge { info_hash: String, local_url: String },
}
