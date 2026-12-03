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

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct IntroDbSegmentDto {
    start_sec: Option<f64>,
    end_sec: Option<f64>,
    start_ms: Option<i64>,
    end_ms: Option<i64>,
}

impl IntroDbSegmentDto {
    fn into_segment(self, kind: SkipSegmentKind) -> Option<SkipSegment> {
        let start = self
            .start_sec
            .or_else(|| self.start_ms.map(|ms| ms as f64 / 1000.0))?;
        let end = self
            .end_sec
            .or_else(|| self.end_ms.map(|ms| ms as f64 / 1000.0))?;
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
    intro: Option<IntroDbSegmentDto>,
    recap: Option<IntroDbSegmentDto>,
    outro: Option<IntroDbSegmentDto>,
    post_credits: Option<IntroDbSegmentDto>,
}

/// Parses IntroDB JSON into normalized `SkipSegment` entries, trimming overlapping movie credits
/// before `post_credits` per `docs/SPEC_NOTES.md`.
pub fn parse_introdb_segments_json(raw_json: &str, is_movie: bool) -> Vec<SkipSegment> {
    let Ok(dto) = serde_json::from_str::<IntroDbSegmentsResponseDto>(raw_json) else {
        return Vec::new();
    };

    if is_movie {
        let mut credits = dto
            .outro
            .and_then(|s| s.into_segment(SkipSegmentKind::Outro));
        let post_credits = dto
            .post_credits
            .and_then(|s| s.into_segment(SkipSegmentKind::PostCredits));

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

    [
        dto.intro.and_then(|s| s.into_segment(SkipSegmentKind::Intro)),
        dto.recap.and_then(|s| s.into_segment(SkipSegmentKind::Recap)),
        dto.outro.and_then(|s| s.into_segment(SkipSegmentKind::Outro)),
        dto.post_credits
            .and_then(|s| s.into_segment(SkipSegmentKind::PostCredits)),
    ]
    .into_iter()
    .flatten()
    .collect()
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
        if clean_imdb.is_empty() || self.base_url.is_empty() {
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
        assert_eq!(segments[0].kind, SkipSegmentKind::Intro);
        assert_eq!(segments[0].start_sec, 12.5);
        assert_eq!(segments[0].end_sec, 88.0);
        assert_eq!(segments[1].kind, SkipSegmentKind::Recap);
        assert_eq!(segments[1].start_sec, 0.0);
        assert_eq!(segments[1].end_sec, 11.5);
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
