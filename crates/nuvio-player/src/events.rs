//! Playback lifecycle and progress events emitted by the player backend.

use serde::{Deserialize, Serialize};

/// Discrete player event emitted over async channels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlaybackEvent {
    Loaded { duration_ms: i64 },
    PositionChanged { position_ms: i64, duration_ms: i64 },
    Paused { paused: bool },
    Buffering { active: bool },
    Ended,
    Error { message: String },
}
