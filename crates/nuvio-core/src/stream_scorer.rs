//! Deterministic quality/codec/HDR badge parsing and sort scoring for addon streams.

use serde::{Deserialize, Serialize};

use crate::addon::StreamItem;

/// Parsed stream badges and deterministic sort score.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StreamScore {
    pub badges: Vec<String>,
    pub score: i32,
    pub resolution: Option<String>,
    pub is_direct: bool,
    pub is_cached: bool,
    pub is_p2p: bool,
}

/// Parses stream `name`/`title`/`description`/`filename` and computes badges + deterministic score.
pub fn score_stream(stream: &StreamItem) -> StreamScore {
    let mut combined = String::new();
    for part in [
        stream.name.as_deref(),
        stream.title.as_deref(),
        stream.description.as_deref(),
        stream
            .behavior_hints
            .as_ref()
            .and_then(|h| h.filename.as_deref()),
    ]
    .into_iter()
    .flatten()
    {
        if !combined.is_empty() {
            combined.push(' ');
        }
        combined.push_str(part);
    }
    let lower = combined.to_lowercase();

    let raw_url = stream.url.as_deref().map(str::trim).unwrap_or("");
    let lower_url = raw_url.to_lowercase();
    let is_p2p_uri = lower_url.starts_with("magnet:") || lower_url.starts_with("torrent://");
    let is_direct =
        !is_p2p_uri && (lower_url.starts_with("http://") || lower_url.starts_with("https://"));
    let is_p2p =
        is_p2p_uri || stream.info_hash.as_deref().is_some_and(|h| !h.trim().is_empty());

    let explicitly_uncached =
        lower.contains("uncached") || lower.contains("un-cached") || lower.contains("not cached");
    let is_cached = stream
        .client_resolve
        .as_ref()
        .and_then(|c| c.is_cached)
        .unwrap_or(false)
        || combined.contains("⚡")
        || lower.contains("[rd+]")
        || lower.contains("[ad+]")
        || lower.contains("[pm+]")
        || lower.contains("[tb+]")
        || lower.contains("[dl+]")
        || (!explicitly_uncached && contains_token(&lower, "cached"));

    let mut badges = Vec::new();
    let mut score = 0i32;

    if is_direct {
        badges.push("Direct".to_string());
        score += 120;
    } else if is_cached {
        badges.push("Cached".to_string());
        score += 100;
    } else if is_p2p {
        badges.push("P2P".to_string());
        score += 20;
    }

    let stripped_audio_hd = lower
        .replace("dts-hd", " ")
        .replace("dts:hd", " ")
        .replace("true-hd", " ")
        .replace("hd-audio", " ")
        .replace("master-hd", " ");

    // Resolution detection (4K/2160p > 1080p > 720p > 480p)
    let resolution = if contains_token(&lower, "2160p") || contains_token(&lower, "4k") || contains_token(&lower, "uhd") {
        score += 400;
        badges.push("4K".to_string());
        Some("4K".to_string())
    } else if contains_token(&lower, "1080p") || contains_token(&lower, "fhd") {
        score += 300;
        badges.push("1080p".to_string());
        Some("1080p".to_string())
    } else if contains_token(&lower, "720p") || contains_token(&stripped_audio_hd, "hd") {
        score += 200;
        badges.push("720p".to_string());
        Some("720p".to_string())
    } else if contains_token(&lower, "480p") {
        score += 100;
        badges.push("480p".to_string());
        Some("480p".to_string())
    } else {
        None
    };

    // HDR / Dolby Vision
    if contains_token(&lower, "dolby vision")
        || contains_token(&lower, "dovi")
        || contains_token(&lower, "dv")
    {
        badges.push("DV".to_string());
        score += 45;
    }
    if lower.contains("hdr10+") {
        badges.push("HDR10+".to_string());
        score += 35;
    } else if contains_token(&lower, "hdr10") || contains_token(&lower, "hdr") {
        badges.push("HDR".to_string());
        score += 25;
    }

    // Audio formats
    if lower.contains("atmos") {
        badges.push("Atmos".to_string());
        score += 30;
    }
    if lower.contains("truehd") {
        badges.push("TrueHD".to_string());
        score += 25;
    }
    if lower.contains("dts-hd") || lower.contains("dts:x") || lower.contains("dts-x") {
        badges.push("DTS-HD".to_string());
        score += 20;
    }
    if contains_token(&lower, "5.1") || lower.contains("ddp5.1") || lower.contains("eac3") {
        badges.push("5.1".to_string());
        score += 10;
    }

    // Penalize non-web-ready streams slightly when tie-breaking identical quality
    if stream
        .behavior_hints
        .as_ref()
        .is_some_and(|h| h.not_web_ready)
    {
        score -= 5;
    }

    StreamScore {
        badges,
        score,
        resolution,
        is_direct,
        is_cached,
        is_p2p,
    }
}

/// Checks if `haystack` contains `needle` bounded by non-alphanumeric delimiters.
fn contains_token(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let nlen = needle.len();
    if nlen == 0 || bytes.len() < nlen {
        return false;
    }
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs = start + pos;
        let left_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let right_idx = abs + nlen;
        let right_ok = right_idx == bytes.len() || !bytes[right_idx].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::score_stream;
    use crate::addon::StreamItem;

    #[test]
    fn parses_4k_dv_atmos_direct_stream_higher_than_720p_p2p() {
        let high = StreamItem {
            name: Some("Torrentio 4K".into()),
            title: Some("Movie.2025.2160p.WEB-DL.DV.HDR10+.TrueHD.Atmos.5.1.mkv".into()),
            url: Some("https://cdn.example.com/movie.mkv".into()),
            ..Default::default()
        };
        let low = StreamItem {
            name: Some("P2P".into()),
            title: Some("Movie.2025.720p.WEB.x264".into()),
            info_hash: Some("0123456789abcdef0123456789abcdef01234567".into()),
            ..Default::default()
        };

        let s_high = score_stream(&high);
        let s_low = score_stream(&low);

        assert!(s_high.is_direct);
        assert_eq!(s_high.resolution.as_deref(), Some("4K"));
        assert!(s_high.badges.contains(&"Direct".to_string()));
        assert!(s_high.badges.contains(&"4K".to_string()));
        assert!(s_high.badges.contains(&"DV".to_string()));
        assert!(s_high.badges.contains(&"HDR10+".to_string()));
        assert!(s_high.badges.contains(&"Atmos".to_string()));
        assert!(s_high.badges.contains(&"TrueHD".to_string()));
        assert!(s_high.badges.contains(&"5.1".to_string()));

        assert!(s_low.is_p2p);
        assert_eq!(s_low.resolution.as_deref(), Some("720p"));
        assert!(s_high.score > s_low.score);
    }

    #[test]
    fn detects_cached_status_and_dts_hd() {
        let cached = StreamItem {
            name: Some("[RD+] MediaFusion".into()),
            title: Some("Show.S01E01.1080p.BluRay.HDR.DTS-HD.MA".into()),
            url: Some("magnet:?xt=urn:btih:abc".into()),
            ..Default::default()
        };

        let s = score_stream(&cached);
        assert!(s.is_cached);
        assert!(!s.is_direct);
        assert!(s.badges.contains(&"Cached".to_string()));
        assert!(s.badges.contains(&"1080p".to_string()));
        assert!(s.badges.contains(&"HDR".to_string()));
        assert!(s.badges.contains(&"DTS-HD".to_string()));
    }

    #[test]
    fn avoids_uncached_and_dtshd_false_positives() {
        let stream = StreamItem {
            name: Some("Un-cached P2P".into()),
            title: Some("Movie.2025.480p.WEB.DTS-HD.MA.5.1-GRP [Not Cached]".into()),
            info_hash: Some("0123456789abcdef0123456789abcdef01234567".into()),
            ..Default::default()
        };
        let scored = score_stream(&stream);
        assert!(!scored.is_cached);
        assert_eq!(scored.resolution.as_deref(), Some("480p"));
        assert!(scored.badges.contains(&"DTS-HD".to_string()));
        assert!(!scored.badges.contains(&"720p".to_string()));
    }
}
