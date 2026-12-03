//! Async player controller trait and desktop aspect-ratio mapping.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::PlayerResult;
use crate::tracks::{MediaTrack, TrackKind};

/// Aspect ratio scaling modes for desktop video presentation (`Fit` -> `Zoom` -> `Stretch`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AspectMode {
    #[default]
    Fit,
    Zoom,
    Stretch,
}

impl AspectMode {
    /// Returns the `(keepaspect, panscan)` libmpv property pair for this mode.
    pub const fn mpv_properties(self) -> (&'static str, f64) {
        match self {
            Self::Fit => ("yes", 0.0),
            Self::Zoom => ("yes", 1.0),
            Self::Stretch => ("no", 0.0),
        }
    }

    /// Advances to the next aspect mode in the desktop cycle (`Fit -> Zoom -> Stretch -> Fit`).
    pub const fn next(self) -> Self {
        match self {
            Self::Fit => Self::Zoom,
            Self::Zoom => Self::Stretch,
            Self::Stretch => Self::Fit,
        }
    }
}

/// Abstract playback controller implemented by libmpv in playback phases.
#[async_trait]
pub trait PlayerController: Send + Sync {
    async fn load_url(&self, url: &str, start_position_ms: i64) -> PlayerResult<()>;
    async fn set_paused(&self, paused: bool) -> PlayerResult<()>;
    async fn seek_ms(&self, position_ms: i64) -> PlayerResult<()>;
    async fn list_tracks(&self) -> PlayerResult<Vec<MediaTrack>>;
    async fn select_track(&self, kind: TrackKind, track_id: Option<i64>) -> PlayerResult<()>;
    async fn set_aspect_mode(&self, mode: AspectMode) -> PlayerResult<()>;
}

#[cfg(test)]
mod tests {
    use super::AspectMode;

    #[test]
    fn default_aspect_mode_is_fit() {
        assert_eq!(AspectMode::default(), AspectMode::Fit);
    }

    #[test]
    fn aspect_mode_maps_to_expected_mpv_properties() {
        assert_eq!(AspectMode::Fit.mpv_properties(), ("yes", 0.0));
        assert_eq!(AspectMode::Zoom.mpv_properties(), ("yes", 1.0));
        assert_eq!(AspectMode::Stretch.mpv_properties(), ("no", 0.0));
    }

    #[test]
    fn aspect_mode_cycles_fit_zoom_stretch() {
        assert_eq!(AspectMode::Fit.next(), AspectMode::Zoom);
        assert_eq!(AspectMode::Zoom.next(), AspectMode::Stretch);
        assert_eq!(AspectMode::Stretch.next(), AspectMode::Fit);
    }
}
