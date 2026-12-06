//! Serializable playback state snapshot emitted to the UI HUD.

use serde::{Deserialize, Serialize};

use crate::commands::VideoAdjustments;
use crate::controller::AspectMode;
use crate::tracks::{ChapterMarker, MediaTrack};

/// Live technical playback metrics sampled for the Stats for Nerds overlay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PlaybackStats {
    pub video_codec: Option<String>,
    pub width: i64,
    pub height: i64,
    pub fps: f64,
    pub dropped_frames: i64,
    pub vo: Option<String>,
    pub hwdec: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<String>,
    pub video_bitrate_kbps: Option<f64>,
    pub cache_total_mib: f64,
    pub cache_duration_sec: f64,
}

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
    #[serde(default)]
    pub active_secondary_sub_id: Option<i64>,
    pub subtitle_delay_sec: f64,
    #[serde(default)]
    pub audio_delay_sec: f64,
    #[serde(default)]
    pub night_mode: bool,
    #[serde(default)]
    pub dialogue_boost: bool,
    #[serde(default)]
    pub video_adjustments: VideoAdjustments,
    #[serde(default)]
    pub stats: Option<PlaybackStats>,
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
            active_secondary_sub_id: None,
            subtitle_delay_sec: 0.0,
            audio_delay_sec: 0.0,
            night_mode: false,
            dialogue_boost: false,
            video_adjustments: VideoAdjustments::default(),
            stats: None,
            chapters: Vec::new(),
            eof_reached: false,
            error: None,
        }
    }
}
