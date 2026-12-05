//! Serializable playback state snapshot emitted to the UI HUD.

use serde::{Deserialize, Serialize};

use crate::controller::AspectMode;
use crate::tracks::{ChapterMarker, MediaTrack};

/// Full point-in-time player state snapshot polled/emitted every 250ms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerSnapshot {
    pub position_sec: f64,
    pub duration_sec: f64,
    pub buffered_sec: f64,
    pub paused: bool,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub aspect_mode: AspectMode,
    pub audio_tracks: Vec<MediaTrack>,
    pub subtitle_tracks: Vec<MediaTrack>,
    pub active_audio_id: Option<i64>,
    pub active_sub_id: Option<i64>,
    pub subtitle_delay_sec: f64,
    #[serde(default)]
    pub chapters: Vec<ChapterMarker>,
    #[serde(default)]
    pub eof_reached: bool,
    pub error: Option<String>,
}

impl Default for PlayerSnapshot {
    fn default() -> Self {
        Self {
            position_sec: 0.0,
            duration_sec: 0.0,
            buffered_sec: 0.0,
            paused: true,
            volume: 100.0,
            muted: false,
            speed: 1.0,
            aspect_mode: AspectMode::default(),
            audio_tracks: Vec::new(),
            subtitle_tracks: Vec::new(),
            active_audio_id: None,
            active_sub_id: None,
            subtitle_delay_sec: 0.0,
            chapters: Vec::new(),
            eof_reached: false,
            error: None,
        }
    }
}
