//! Cross-device and profile synchronization models.

use serde::{Deserialize, Serialize};

/// Represents a syncable profile snapshot marker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncCheckpoint {
    pub profile_id: String,
    pub updated_at_epoch_ms: i64,
}
