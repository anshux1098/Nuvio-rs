//! Media playback controller (libmpv boundary), track management, and playback events.
//!
//! This crate has zero UI or Tauri dependencies.

pub mod commands;
pub mod config;
pub mod controller;
pub mod error;
pub mod events;
pub mod snapshot;
pub mod subtitle_style;
pub mod tracks;

pub use commands::{
    build_audio_filter_graph, clamp_audio_delay, clamp_speed, clamp_subtitle_delay, clamp_volume,
    PlayerCommand, VideoAdjustments, MAX_SPEED, MAX_SUBTITLE_DELAY_SEC, MAX_VIDEO_ADJ, MAX_VOLUME,
    MIN_SPEED, MIN_SUBTITLE_DELAY_SEC, MIN_VIDEO_ADJ, MIN_VOLUME,
};
pub use config::{GraphicsProfile, HwdecMode, MpvLaunchConfig};
pub use controller::{AspectMode, PlayerController};
pub use error::{PlayerError, PlayerResult};
pub use events::PlaybackEvent;
pub use snapshot::{PlaybackStats, PlayerSnapshot};
pub use subtitle_style::{AssOverrideMode, SubtitleStyle};
pub use tracks::{
    parse_mpv_chapter_list, parse_mpv_track_list, ChapterMarker, MediaTrack, ParsedTracks,
    TrackKind,
};
