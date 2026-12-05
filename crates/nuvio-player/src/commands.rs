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

/// Minimum and maximum supported subtitle delay in seconds (`-60s..=+60s`).
pub const MIN_SUBTITLE_DELAY_SEC: f64 = -60.0;
pub const MAX_SUBTITLE_DELAY_SEC: f64 = 60.0;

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
    AddExternalSubtitle {
        url: String,
        title: Option<String>,
        language: Option<String>,
    },
    SetSubtitleDelay {
        delay_sec: f64,
    },
    ApplySubtitleStyle {
        style: SubtitleStyle,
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
}
