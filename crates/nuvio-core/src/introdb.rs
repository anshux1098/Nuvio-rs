//! IntroDB skip-segment client matching `docs/SPEC_NOTES.md` Section 4.

use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::http::{build_hardened_client, read_limited_bytes, METADATA_API_MAX_RESPONSE_BYTES};

pub const INTRODB_TIMEOUT: Duration = Duration::from_secs(5);
pub const DEFAULT_INTRODB_BASE_URL: &str = "https://api.introdb.app";

/// Category of skippable media segment returned by IntroDB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipSegmentKind {
    Intro,
    Recap,
    Outro,
    PostCredits,
}

/// Normalized skip interval in seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkipSegment {
    pub kind: SkipSegmentKind,
    pub start_sec: f64,
    pub end_sec: f64,
}

/// Sentinel end timestamp (24h) used when IntroDB returns an open-ended outro (`end_sec: null`).
pub const OPEN_ENDED_OUTRO_END_SEC: f64 = 86_400.0;

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct IntroDbSegmentDto {
    #[serde(alias = "type", alias = "segment_type")]
    kind: Option<String>,
    #[serde(alias = "startSec", alias = "start")]
    start_sec: Option<f64>,
    #[serde(alias = "endSec", alias = "end")]
    end_sec: Option<f64>,
    #[serde(alias = "startMs")]
    start_ms: Option<i64>,
    #[serde(alias = "endMs")]
    end_ms: Option<i64>,
}

impl IntroDbSegmentDto {
    fn parse_kind(raw: &str) -> Option<SkipSegmentKind> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "intro" | "op" | "opening" => Some(SkipSegmentKind::Intro),
            "recap" => Some(SkipSegmentKind::Recap),
            "outro" | "ed" | "ending" | "credits" | "movie-credits" => Some(SkipSegmentKind::Outro),
            "post_credits" | "post-credits" | "postcredits" => Some(SkipSegmentKind::PostCredits),
            _ => None,
        }
    }

    fn into_segment(self, kind: SkipSegmentKind) -> Option<SkipSegment> {
        let raw_start = self
            .start_sec
            .or_else(|| self.start_ms.map(|ms| ms as f64 / 1000.0));
        let raw_end = self
            .end_sec
            .or_else(|| self.end_ms.map(|ms| ms as f64 / 1000.0));

        // Recaps frequently omit start_sec when they begin at 0:00.
        let start = match raw_start {
            Some(s) => s,
            None if kind == SkipSegmentKind::Recap && raw_end.is_some() => 0.0,
            None => return None,
        };
        // Outros may omit end_sec when they extend to EOF.
        let end = match raw_end {
            Some(e) => e,
            None if kind == SkipSegmentKind::Outro => OPEN_ENDED_OUTRO_END_SEC,
            None => return None,
        };

        if !start.is_finite() || !end.is_finite() || start < 0.0 || end <= start {
            return None;
        }
        Some(SkipSegment {
            kind,
            start_sec: start,
            end_sec: end,
        })
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct IntroDbSegmentsResponseDto {
    intro: Option<serde_json::Value>,
    recap: Option<serde_json::Value>,
    outro: Option<serde_json::Value>,
    #[serde(alias = "postCredits")]
    post_credits: Option<serde_json::Value>,
    segments: Option<Vec<serde_json::Value>>,
}

fn parse_optional_segment_value(
    value: Option<serde_json::Value>,
    kind: SkipSegmentKind,
) -> Option<SkipSegment> {
    let val = value?;
    if val.is_null() {
        return None;
    }
    let dto: IntroDbSegmentDto = serde_json::from_value(val).ok()?;
    dto.into_segment(kind)
}

fn ingest_segment_array(
    items: Vec<serde_json::Value>,
    intro: &mut Option<SkipSegment>,
    recap: &mut Option<SkipSegment>,
    outro: &mut Option<SkipSegment>,
    post_credits: &mut Option<SkipSegment>,
) {
    for item in items {
        let Ok(dto) = serde_json::from_value::<IntroDbSegmentDto>(item) else {
            continue;
        };
        let Some(kind) = dto.kind.as_deref().and_then(IntroDbSegmentDto::parse_kind) else {
            continue;
        };
        let Some(seg) = dto.into_segment(kind) else {
            continue;
        };
        match kind {
            SkipSegmentKind::Intro if intro.is_none() => *intro = Some(seg),
            SkipSegmentKind::Recap if recap.is_none() => *recap = Some(seg),
            SkipSegmentKind::Outro if outro.is_none() => *outro = Some(seg),
            SkipSegmentKind::PostCredits if post_credits.is_none() => *post_credits = Some(seg),
            _ => {}
        }
    }
}

/// Parses IntroDB JSON into normalized `SkipSegment` entries, tolerating partial/null fields,
/// camelCase aliases, array-based responses, and trimming overlapping movie credits before
/// `post_credits` per `docs/SPEC_NOTES.md`.
pub fn parse_introdb_segments_json(raw_json: &str, is_movie: bool) -> Vec<SkipSegment> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(raw_json) else {
        return Vec::new();
    };

    let mut intro: Option<SkipSegment> = None;
    let mut recap: Option<SkipSegment> = None;
    let mut outro: Option<SkipSegment> = None;
    let mut post_credits: Option<SkipSegment> = None;

    if let Some(arr) = root.as_array() {
        ingest_segment_array(
            arr.clone(),
            &mut intro,
            &mut recap,
            &mut outro,
            &mut post_credits,
        );
    } else if let Ok(dto) = serde_json::from_value::<IntroDbSegmentsResponseDto>(root) {
        intro = parse_optional_segment_value(dto.intro, SkipSegmentKind::Intro);
        recap = parse_optional_segment_value(dto.recap, SkipSegmentKind::Recap);
        outro = parse_optional_segment_value(dto.outro, SkipSegmentKind::Outro);
        post_credits = parse_optional_segment_value(dto.post_credits, SkipSegmentKind::PostCredits);
        if let Some(arr) = dto.segments {
            ingest_segment_array(
                arr,
                &mut intro,
                &mut recap,
                &mut outro,
                &mut post_credits,
            );
        }
    } else {
        return Vec::new();
    }

    if is_movie {
        let mut credits = outro;
        if let (Some(ref mut c), Some(ref pc)) = (&mut credits, &post_credits) {
            if pc.start_sec < c.end_sec && pc.end_sec > c.start_sec {
                if pc.start_sec > c.start_sec {
                    c.end_sec = pc.start_sec;
                } else {
                    credits = None;
                }
            }
        }
        return [credits, post_credits].into_iter().flatten().collect();
    }

    [recap, intro, outro, post_credits]
        .into_iter()
        .flatten()
        .collect()
}

/// Parses an episode identifier of the form `tt1234567:1:2` into `(imdb_id, season, episode)`.
pub fn parse_episode_video_id(video_id: &str) -> Option<(String, i32, i32)> {
    let trimmed = video_id.trim();
    let mut parts = trimmed.split(':');
    let id = parts.next()?.trim();
    let season_str = parts.next()?.trim();
    let episode_str = parts.next()?.trim();
    if id.is_empty() || !id.starts_with("tt") {
        return None;
    }
    let season = season_str.parse::<i32>().ok()?;
    let episode = episode_str.parse::<i32>().ok()?;
    if season < 0 || episode < 0 {
        return None;
    }
    Some((id.to_string(), season, episode))
}

/// Async IntroDB client with a 5s timeout and graceful empty fallback on failure.
#[derive(Debug, Clone)]
pub struct IntroDbClient {
    http: Client,
    base_url: String,
}

impl Default for IntroDbClient {
    fn default() -> Self {
        Self::new()
    }
}

impl IntroDbClient {
    /// Creates an IntroDB client using `NUVIO_INTRODB_URL` or `DEFAULT_INTRODB_BASE_URL`.
    pub fn new() -> Self {
        let base_url = std::env::var("NUVIO_INTRODB_URL")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_INTRODB_BASE_URL.to_string());
        Self::with_base_url(base_url)
    }

    /// Creates an IntroDB client targeting a custom base URL (useful for testing).
    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            http: build_hardened_client(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    /// Fetches skip segments from IntroDB with a 5s timeout, returning `Vec::new()` on any error.
    pub async fn fetch_skip_segments(
        &self,
        imdb_id: &str,
        season: Option<i32>,
        episode: Option<i32>,
        is_movie: bool,
    ) -> Vec<SkipSegment> {
        let clean_imdb = imdb_id.trim();
        if clean_imdb.is_empty()
            || !clean_imdb.starts_with("tt")
            || clean_imdb.len() <= 2
            || !clean_imdb[2..].chars().all(|c| c.is_ascii_digit())
            || self.base_url.is_empty()
        {
            return Vec::new();
        }

        let url = if is_movie {
            format!("{}/segments?imdb_id={clean_imdb}&is_movie=true", self.base_url)
        } else {
            let (Some(s), Some(e)) = (season, episode) else {
                return Vec::new();
            };
            format!(
                "{}/segments?imdb_id={clean_imdb}&season={s}&episode={e}",
                self.base_url
            )
        };

        let Ok(resp) = self.http.get(&url).timeout(INTRODB_TIMEOUT).send().await else {
            return Vec::new();
        };
        if !resp.status().is_success() {
            return Vec::new();
        }
        let Ok(bytes) = read_limited_bytes(resp, METADATA_API_MAX_RESPONSE_BYTES, &url).await else {
            return Vec::new();
        };
        let Ok(body) = std::str::from_utf8(&bytes) else {
            return Vec::new();
        };
        parse_introdb_segments_json(body, is_movie)
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_introdb_segments_json, SkipSegmentKind};

    #[test]
    fn parses_episode_segments_with_sec_and_ms_fallbacks() {
        let raw = r#"{
            "imdb_id": "tt0944947",
            "season": 1,
            "episode": 1,
            "intro": { "start_sec": 12.5, "end_sec": 88.0 },
            "recap": { "start_ms": 0, "end_ms": 11500 },
            "outro": { "start_sec": 3000.0, "end_sec": 2950.0 }
        }"#;

        let segments = parse_introdb_segments_json(raw, false);
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].kind, SkipSegmentKind::Recap);
        assert_eq!(segments[0].start_sec, 0.0);
        assert_eq!(segments[0].end_sec, 11.5);
        assert_eq!(segments[1].kind, SkipSegmentKind::Intro);
        assert_eq!(segments[1].start_sec, 12.5);
        assert_eq!(segments[1].end_sec, 88.0);
    }

    #[test]
    fn parses_all_three_segment_types_with_partial_and_null_fields() {
        let raw = r#"{
            "imdb_id": "tt0944947",
            "season": 2,
            "episode": 1,
            "recap": { "start_sec": null, "end_sec": 42.0 },
            "intro": { "start_sec": 45.0, "end_sec": 135.0 },
            "outro": { "start_sec": 3100.0, "end_sec": null },
            "post_credits": null
        }"#;

        let segments = parse_introdb_segments_json(raw, false);
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].kind, SkipSegmentKind::Recap);
        assert_eq!(segments[0].start_sec, 0.0);
        assert_eq!(segments[0].end_sec, 42.0);
        assert_eq!(segments[1].kind, SkipSegmentKind::Intro);
        assert_eq!(segments[1].start_sec, 45.0);
        assert_eq!(segments[1].end_sec, 135.0);
        assert_eq!(segments[2].kind, SkipSegmentKind::Outro);
        assert_eq!(segments[2].start_sec, 3100.0);
        assert_eq!(segments[2].end_sec, super::OPEN_ENDED_OUTRO_END_SEC);
    }

    #[test]
    fn parses_array_based_introdb_response() {
        let raw = r#"{
            "segments": [
                { "type": "recap", "startSec": 0, "endSec": 30 },
                { "type": "intro", "startSec": 35, "endSec": 95 },
                { "type": "outro", "startMs": 2400000, "endMs": 2490000 }
            ]
        }"#;

        let segments = parse_introdb_segments_json(raw, false);
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].kind, SkipSegmentKind::Recap);
        assert_eq!(segments[1].kind, SkipSegmentKind::Intro);
        assert_eq!(segments[2].kind, SkipSegmentKind::Outro);
        assert_eq!(segments[2].start_sec, 2400.0);
        assert_eq!(segments[2].end_sec, 2490.0);
    }

    #[test]
    fn parses_episode_video_id_into_imdb_season_episode() {
        assert_eq!(
            super::parse_episode_video_id("tt0944947:1:10"),
            Some(("tt0944947".to_string(), 1, 10))
        );
        assert_eq!(
            super::parse_episode_video_id(" tt0944947:2:1 "),
            Some(("tt0944947".to_string(), 2, 1))
        );
        assert_eq!(super::parse_episode_video_id("tt0944947"), None);
        assert_eq!(super::parse_episode_video_id("tmdb:12345:1:2"), None);
    }

    #[test]
    fn trims_movie_outro_before_post_credits() {
        let raw = r#"{
            "imdb_id": "tt0133093",
            "outro": { "start_sec": 7200.0, "end_sec": 7500.0 },
            "post_credits": { "start_sec": 7400.0, "end_sec": 7460.0 }
        }"#;

        let segments = parse_introdb_segments_json(raw, true);
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].kind, SkipSegmentKind::Outro);
        assert_eq!(segments[0].end_sec, 7400.0);
        assert_eq!(segments[1].kind, SkipSegmentKind::PostCredits);
    }

    #[test]
    fn returns_empty_on_invalid_json() {
        assert!(parse_introdb_segments_json("not-json", false).is_empty());
    }
}
