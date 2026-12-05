//! Audio, subtitle, and video track descriptors and mpv track-list parser.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Category of an elementary media stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Video,
    Audio,
    Subtitle,
}

/// Metadata for a selectable audio, video, or subtitle track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaTrack {
    pub id: i64,
    pub kind: TrackKind,
    pub title: Option<String>,
    pub language: Option<String>,
    pub selected: bool,
}

/// Chapter marker extracted from mpv's `chapter-list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChapterMarker {
    pub title: String,
    pub time_sec: f64,
}

/// Parses an mpv `chapter-list` JSON array into normalized `ChapterMarker` entries.
pub fn parse_mpv_chapter_list(value: &Value) -> Vec<ChapterMarker> {
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    let mut chapters = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let Some(time_sec) = item.get("time").and_then(Value::as_f64) else {
            continue;
        };
        if !time_sec.is_finite() || time_sec < 0.0 {
            continue;
        }
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("Chapter {}", idx + 1));
        chapters.push(ChapterMarker { title, time_sec });
    }
    chapters
}

/// Parsed audio and subtitle track collections extracted from mpv's `track-list`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedTracks {
    pub audio_tracks: Vec<MediaTrack>,
    pub subtitle_tracks: Vec<MediaTrack>,
    pub active_audio_id: Option<i64>,
    pub active_sub_id: Option<i64>,
}

/// Parses an mpv `track-list` JSON array into typed audio and subtitle tracks.
pub fn parse_mpv_track_list(value: &Value) -> ParsedTracks {
    let mut parsed = ParsedTracks::default();
    let Some(items) = value.as_array() else {
        return parsed;
    };

    for item in items {
        let Some(kind_str) = item.get("type").and_then(Value::as_str) else {
            continue;
        };
        let Some(id) = item.get("id").and_then(Value::as_i64) else {
            continue;
        };
        let kind = match kind_str {
            "audio" => TrackKind::Audio,
            "sub" => TrackKind::Subtitle,
            "video" => TrackKind::Video,
            _ => continue,
        };
        let selected = item
            .get("selected")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let language = item
            .get("lang")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        let track = MediaTrack {
            id,
            kind,
            title,
            language,
            selected,
        };

        match kind {
            TrackKind::Audio => {
                if selected {
                    parsed.active_audio_id = Some(id);
                }
                parsed.audio_tracks.push(track);
            }
            TrackKind::Subtitle => {
                if selected {
                    parsed.active_sub_id = Some(id);
                }
                parsed.subtitle_tracks.push(track);
            }
            TrackKind::Video => {}
        }
    }

    parsed
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{parse_mpv_chapter_list, parse_mpv_track_list, TrackKind};

    #[test]
    fn parses_mpv_chapters_and_handles_missing_titles() {
        let raw = json!([
            { "title": "Opening", "time": 0.0 },
            { "title": "", "time": 92.5 },
            { "time": 1200.0 },
            { "title": "Broken", "time": -5.0 }
        ]);
        let chapters = parse_mpv_chapter_list(&raw);
        assert_eq!(chapters.len(), 3);
        assert_eq!(chapters[0].title, "Opening");
        assert_eq!(chapters[0].time_sec, 0.0);
        assert_eq!(chapters[1].title, "Chapter 2");
        assert_eq!(chapters[1].time_sec, 92.5);
        assert_eq!(chapters[2].title, "Chapter 3");
    }

    #[test]
    fn parses_mpv_audio_and_subtitle_tracks() {
        let raw = json!([
            { "id": 1, "type": "video", "selected": true },
            { "id": 1, "type": "audio", "title": "English 5.1", "lang": "eng", "selected": true },
            { "id": 2, "type": "audio", "lang": "jpn", "selected": false },
            { "id": 1, "type": "sub", "title": "Signs & Songs", "lang": "eng", "selected": false },
            { "id": 2, "type": "sub", "lang": "spa", "selected": true }
        ]);

        let parsed = parse_mpv_track_list(&raw);
        assert_eq!(parsed.audio_tracks.len(), 2);
        assert_eq!(parsed.subtitle_tracks.len(), 2);
        assert_eq!(parsed.active_audio_id, Some(1));
        assert_eq!(parsed.active_sub_id, Some(2));
        assert_eq!(parsed.audio_tracks[0].kind, TrackKind::Audio);
        assert_eq!(parsed.audio_tracks[0].title.as_deref(), Some("English 5.1"));
        assert_eq!(parsed.subtitle_tracks[1].language.as_deref(), Some("spa"));
    }
}
