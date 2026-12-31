//! Serializable player commands and scalar clamping rules.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::controller::AspectMode;
use crate::subtitle_style::SubtitleStyle;

/// Minimum and maximum supported playback volume percentage (allows 200% boost).
pub const MIN_VOLUME: f64 = 0.0;
pub const MAX_VOLUME: f64 = 200.0;

/// Minimum and maximum supported playback speed multiplier.
pub const MIN_SPEED: f64 = 0.25;
pub const MAX_SPEED: f64 = 4.0;

/// Minimum and maximum supported subtitle/audio delay in seconds (`-60s..=+60s`).
pub const MIN_SUBTITLE_DELAY_SEC: f64 = -60.0;
pub const MAX_SUBTITLE_DELAY_SEC: f64 = 60.0;

/// Minimum and maximum supported video picture adjustment slider value (`-100..=+100`).
pub const MIN_VIDEO_ADJ: i32 = -100;
pub const MAX_VIDEO_ADJ: i32 = 100;

/// User-adjustable picture controls mapped directly to `libmpv` video properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoAdjustments {
    pub brightness: i32,
    pub contrast: i32,
    pub saturation: i32,
    pub gamma: i32,
    pub deinterlace: bool,
}

impl VideoAdjustments {
    pub fn clamped(self) -> Self {
        Self {
            brightness: self.brightness.clamp(MIN_VIDEO_ADJ, MAX_VIDEO_ADJ),
            contrast: self.contrast.clamp(MIN_VIDEO_ADJ, MAX_VIDEO_ADJ),
            saturation: self.saturation.clamp(MIN_VIDEO_ADJ, MAX_VIDEO_ADJ),
            gamma: self.gamma.clamp(MIN_VIDEO_ADJ, MAX_VIDEO_ADJ),
            deinterlace: self.deinterlace,
        }
    }
}

/// Builds a `libmpv` audio filter graph string for Night Mode and Dialogue Boost.
pub fn build_audio_filter_graph(night_mode: bool, dialogue_boost: bool) -> String {
    let mut filters = Vec::new();
    if night_mode {
        filters.push("dynaudnorm=f=150:g=15:p=0.9:m=10");
    }
    if dialogue_boost {
        filters.push("equalizer=f=2200:t=q:w=1.2:g=5");
    }
    filters.join(",")
}

/// Clamps audio delay to `[-60.0, 60.0]` seconds, defaulting non-finite values to `0.0`.
pub fn clamp_audio_delay(delay_sec: f64) -> f64 {
    if !delay_sec.is_finite() {
        return 0.0;
    }
    delay_sec.clamp(MIN_SUBTITLE_DELAY_SEC, MAX_SUBTITLE_DELAY_SEC)
}

/// Clamps volume to `[0.0, 200.0]`, defaulting non-finite values to `100.0`.
pub fn clamp_volume(volume: f64) -> f64 {
    if !volume.is_finite() {
        return 100.0;
    }
    volume.clamp(MIN_VOLUME, MAX_VOLUME)
}

/// Clamps playback speed to `[0.25, 4.0]`, defaulting non-finite values to `1.0`.
pub fn clamp_speed(speed: f64) -> f64 {
    if !speed.is_finite() {
        return 1.0;
    }
    speed.clamp(MIN_SPEED, MAX_SPEED)
}

/// Clamps subtitle delay to `[-60.0, 60.0]` seconds, defaulting non-finite values to `0.0`.
pub fn clamp_subtitle_delay(delay_sec: f64) -> f64 {
    if !delay_sec.is_finite() {
        return 0.0;
    }
    delay_sec.clamp(MIN_SUBTITLE_DELAY_SEC, MAX_SUBTITLE_DELAY_SEC)
}

/// Commands dispatched from the frontend HUD to the player backend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlayerCommand {
    LoadUrl {
        url: String,
        #[serde(default)]
        headers: Option<BTreeMap<String, String>>,
        #[serde(default)]
        video_size_bytes: Option<u64>,
    },
    TogglePause,
    SeekAbsolute {
        position_sec: f64,
    },
    SeekRelative {
        delta_sec: f64,
    },
    SetVolume {
        volume: f64,
    },
    ToggleMute,
    SetSpeed {
        speed: f64,
    },
    SetAspectMode {
        mode: AspectMode,
    },
    SelectAudioTrack {
        track_id: Option<i64>,
    },
    SelectSubtitleTrack {
        track_id: Option<i64>,
    },
    SelectSecondarySubtitleTrack {
        track_id: Option<i64>,
    },
    AddExternalSubtitle {
        url: String,
        title: Option<String>,
        language: Option<String>,
    },
    SetSubtitleDelay {
        delay_sec: f64,
    },
    SetAudioDelay {
        delay_sec: f64,
    },
    SetAudioEnhancement {
        night_mode: bool,
        dialogue_boost: bool,
    },
    SetVideoAdjustments {
        adjustments: VideoAdjustments,
    },
    ApplySubtitleStyle {
        style: SubtitleStyle,
    },
    SetVideoDisabled {
        disabled: bool,
    },
    Stop,
}

#[cfg(test)]
mod tests {
    use super::{clamp_speed, clamp_subtitle_delay, clamp_volume, PlayerCommand};
    use crate::controller::AspectMode;
    use crate::subtitle_style::SubtitleStyle;

    #[test]
    fn clamps_volume_within_0_to_200() {
        assert_eq!(clamp_volume(-15.0), 0.0);
        assert_eq!(clamp_volume(0.0), 0.0);
        assert_eq!(clamp_volume(135.5), 135.5);
        assert_eq!(clamp_volume(200.0), 200.0);
        assert_eq!(clamp_volume(999.0), 200.0);
        assert_eq!(clamp_volume(f64::NAN), 100.0);
        assert_eq!(clamp_volume(f64::INFINITY), 100.0);
    }

    #[test]
    fn clamps_speed_within_025_to_40() {
        assert_eq!(clamp_speed(0.05), 0.25);
        assert_eq!(clamp_speed(0.25), 0.25);
        assert_eq!(clamp_speed(1.5), 1.5);
        assert_eq!(clamp_speed(4.0), 4.0);
        assert_eq!(clamp_speed(10.0), 4.0);
        assert_eq!(clamp_speed(f64::NAN), 1.0);
        assert_eq!(clamp_speed(f64::NEG_INFINITY), 1.0);
    }

    #[test]
    fn command_serializes_with_snake_case_tag() {
        let cmd = PlayerCommand::SetAspectMode {
            mode: AspectMode::Zoom,
        };
        let json = serde_json::to_string(&cmd).expect("serialize command");
        assert_eq!(json, r#"{"type":"set_aspect_mode","mode":"zoom"}"#);
        let roundtrip: PlayerCommand = serde_json::from_str(&json).expect("deserialize command");
        assert_eq!(roundtrip, cmd);
    }

    #[test]
    fn clamps_subtitle_delay_within_minus_60_to_plus_60() {
        assert_eq!(clamp_subtitle_delay(-120.0), -60.0);
        assert_eq!(clamp_subtitle_delay(-0.3), -0.3);
        assert_eq!(clamp_subtitle_delay(120.0), 60.0);
        assert_eq!(clamp_subtitle_delay(f64::NAN), 0.0);
        assert_eq!(clamp_subtitle_delay(f64::INFINITY), 0.0);

        let cmd = PlayerCommand::ApplySubtitleStyle {
            style: SubtitleStyle::default(),
        };
        let json = serde_json::to_string(&cmd).unwrap();
        let back: PlayerCommand = serde_json::from_str(&json).unwrap();
        assert_eq!(back, cmd);
    }

    #[test]
    fn builds_audio_filter_graph_and_clamps_video_adjustments() {
        use super::{build_audio_filter_graph, clamp_audio_delay, VideoAdjustments};

        assert_eq!(build_audio_filter_graph(false, false), "");
        assert_eq!(
            build_audio_filter_graph(true, false),
            "dynaudnorm=f=150:g=15:p=0.9:m=10"
        );
        assert_eq!(
            build_audio_filter_graph(true, true),
            "dynaudnorm=f=150:g=15:p=0.9:m=10,equalizer=f=2200:t=q:w=1.2:g=5"
        );
        assert_eq!(clamp_audio_delay(-99.0), -60.0);
        assert_eq!(clamp_audio_delay(f64::NAN), 0.0);
        let adj = VideoAdjustments {
            brightness: -150,
            contrast: 120,
            saturation: 15,
            gamma: -200,
            deinterlace: true,
        }
        .clamped();
        assert_eq!(adj.brightness, -100);
        assert_eq!(adj.contrast, 100);
        assert_eq!(adj.saturation, 15);
        assert_eq!(adj.gamma, -100);
        assert!(adj.deinterlace);
    }
}
