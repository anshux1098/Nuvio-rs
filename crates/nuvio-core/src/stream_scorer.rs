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
    #[serde(default)]
    pub size_bytes: Option<u64>,
}

/// Configurable profile rules for automatic stream selection ("One-Click Play").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoSelectRules {
    pub max_resolution: String,
    pub prefer_cached: bool,
    pub allow_p2p: bool,
    pub exclude_dv: bool,
    pub exclude_hdr: bool,
    pub max_size_gb: Option<f64>,
}

impl Default for AutoSelectRules {
    fn default() -> Self {
        Self {
            max_resolution: "any".to_string(),
            prefer_cached: true,
            allow_p2p: true,
            exclude_dv: false,
            exclude_hdr: false,
            max_size_gb: None,
        }
    }
}

fn resolution_rank(res: Option<&str>) -> u8 {
    match res.map(str::to_ascii_lowercase).as_deref() {
        Some("4k" | "2160p" | "uhd") => 4,
        Some("1080p" | "fhd") => 3,
        Some("720p" | "hd") => 2,
        Some("480p" | "sd") => 1,
        _ => 0,
    }
}

fn max_resolution_cap(max_res: &str) -> u8 {
    match max_res.trim().to_ascii_lowercase().as_str() {
        "2160p" | "4k" | "uhd" => 4,
        "1080p" | "fhd" => 3,
        "720p" | "hd" => 2,
        "480p" | "sd" => 1,
        _ => 5,
    }
}

/// Selects the best playable stream index strictly matching `rules`, or `None` if no stream qualifies.
pub fn select_best_stream_index(streams: &[StreamItem], rules: &AutoSelectRules) -> Option<usize> {
    let cap = max_resolution_cap(&rules.max_resolution);
    let max_bytes = rules
        .max_size_gb
        .filter(|g| g.is_finite() && *g > 0.0)
        .map(|g| (g * 1024.0 * 1024.0 * 1024.0) as u64);

    let mut ranked: Vec<(usize, i32)> = streams
        .iter()
        .enumerate()
        .filter_map(|(idx, s)| {
            let sc = score_stream(s);
            if !(sc.is_direct || (rules.allow_p2p && sc.is_p2p)) {
                return None;
            }
            if resolution_rank(sc.resolution.as_deref()) > cap {
                return None;
            }
            if rules.exclude_dv && sc.badges.iter().any(|b| b == "DV") {
                return None;
            }
            if rules.exclude_hdr && sc.badges.iter().any(|b| b == "HDR" || b == "HDR10+") {
                return None;
            }
            if let (Some(limit), Some(sz)) = (max_bytes, sc.size_bytes) {
                if sz > limit {
                    return None;
                }
            }
            let mut effective = sc.score;
            if rules.prefer_cached && (sc.is_direct || sc.is_cached) {
                effective += 500;
            }
            Some((idx, effective))
        })
        .collect();

    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked.first().map(|(idx, _)| *idx)
}

fn parse_size_bytes_from_text(text: &str) -> Option<u64> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            let mut has_dot = false;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || (!has_dot && bytes[i] == b'.')) {
                if bytes[i] == b'.' {
                    has_dot = true;
                }
                i += 1;
            }
            let num_str = &lower[start..i];
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let unit_rest = &lower[j..];
            let unit_len = if unit_rest.starts_with("gib") || unit_rest.starts_with("mib") || unit_rest.starts_with("tib") {
                3
            } else if unit_rest.starts_with("gb") || unit_rest.starts_with("mb") || unit_rest.starts_with("tb") {
                2
            } else {
                0
            };
            if unit_len > 0 {
                let after_idx = j + unit_len;
                let after_ok = after_idx == bytes.len()
                    || (!bytes[after_idx].is_ascii_alphanumeric() && bytes[after_idx] != b'/');
                if after_ok {
                    if let Ok(val) = num_str.parse::<f64>() {
                        if val.is_finite() && val > 0.0 {
                            let mult = match &unit_rest[..unit_len] {
                                "tb" | "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
                                "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
                                "mb" | "mib" => 1024.0 * 1024.0,
                                _ => 1.0,
                            };
                            let computed = val * mult;
                            if computed > 1024.0 && computed < (u64::MAX as f64) {
                                return Some(computed as u64);
                            }
                        }
                    }
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

const MOVIE_MIN_1080P_BYTES: u64 = 900 * 1024 * 1024;
const EP_MIN_1080P_BYTES: u64 = 300 * 1024 * 1024;
const MOVIE_MIN_2160P_BYTES: u64 = 2500 * 1024 * 1024;
const EP_MIN_2160P_BYTES: u64 = 800 * 1024 * 1024;

/// Returns `true` for CAM / Telesync / Telecine / Screener rips that should be dropped unless rare fallback triggers.
pub fn is_cam_or_ts_release(stream: &StreamItem) -> bool {
    let combined = stream_combined_text(stream).to_ascii_lowercase();
    [
        "cam", "hdcam", "camrip", "hdts", "telesync", "telecine", "screener", "scr", "r5",
    ]
    .iter()
    .any(|tok| contains_token(&combined, tok))
}

/// Returns `true` when explicit/parsed file size is suspiciously low for claimed 1080p or 4K resolution.
pub fn is_low_bitrate_fake(score: &StreamScore, is_movie: bool) -> bool {
    let Some(sz) = score.size_bytes else {
        return false;
    };
    match score.resolution.as_deref() {
        Some("4K") => sz < if is_movie { MOVIE_MIN_2160P_BYTES } else { EP_MIN_2160P_BYTES },
        Some("1080p") => sz < if is_movie { MOVIE_MIN_1080P_BYTES } else { EP_MIN_1080P_BYTES },
        _ => false,
    }
}

/// Produces a cross-addon deduplication key from normalized `infoHash` (+ `fileIdx`) or normalized HTTP URL.
pub fn canonical_stream_key(stream: &StreamItem) -> Option<String> {
    if let Some(hash) = stream
        .info_hash
        .as_deref()
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
    {
        return match stream.file_idx {
            Some(idx) => Some(format!("btih:{hash}:{idx}")),
            None => Some(format!("btih:{hash}")),
        };
    }
    let raw_url = stream.url.as_deref()?.trim();
    if raw_url.is_empty() {
        return None;
    }
    if let Ok(parsed) = url::Url::parse(raw_url) {
        let scheme = parsed.scheme().to_ascii_lowercase();
        if scheme == "http" || scheme == "https" {
            let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
            let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
            let path = parsed.path().trim_end_matches('/');
            return Some(format!("url:{scheme}://{host}{port}{path}"));
        }
        return Some(format!("uri:{}", raw_url.to_ascii_lowercase()));
    }
    Some(format!("raw:{}", raw_url.to_ascii_lowercase()))
}

/// Deduplicates scored items across addons (keeping highest score per canonical key) and drops
/// CAM/TS + fake low-bitrate encodes. Falls back to keeping all deduplicated streams on rare titles
/// where strict filtering would yield zero results.
pub fn deduplicate_and_filter_scored(
    items: Vec<(StreamItem, StreamScore)>,
    is_movie: bool,
) -> Vec<(StreamItem, StreamScore)> {
    use std::collections::HashMap;

    let mut deduped: Vec<(StreamItem, StreamScore)> = Vec::with_capacity(items.len());
    let mut index_by_key: HashMap<String, usize> = HashMap::new();

    for (stream, score) in items {
        if let Some(key) = canonical_stream_key(&stream) {
            if let Some(&pos) = index_by_key.get(&key) {
                if score.score > deduped[pos].1.score {
                    deduped[pos] = (stream, score);
                }
                continue;
            }
            index_by_key.insert(key, deduped.len());
        }
        deduped.push((stream, score));
    }

    let strict: Vec<(StreamItem, StreamScore)> = deduped
        .iter()
        .filter(|(s, sc)| !is_cam_or_ts_release(s) && !is_low_bitrate_fake(sc, is_movie))
        .cloned()
        .collect();

    let mut result = if strict.is_empty() { deduped } else { strict };
    result.sort_by_key(|b| std::cmp::Reverse(b.1.score));
    result
}

fn stream_combined_text(stream: &StreamItem) -> String {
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
    combined
}

/// Parses stream `name`/`title`/`description`/`filename` and computes badges + deterministic score.
pub fn score_stream(stream: &StreamItem) -> StreamScore {
    let combined = stream_combined_text(stream);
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
    let is_cached = match stream.client_resolve.as_ref().and_then(|c| c.is_cached) {
        Some(explicit) => explicit,
        None => {
            !explicitly_uncached
                && (combined.contains("⚡")
                    || lower.contains("[rd+]")
                    || lower.contains("[ad+]")
                    || lower.contains("[pm+]")
                    || lower.contains("[tb+]")
                    || lower.contains("[dl+]")
                    || contains_token(&lower, "cached"))
        }
    };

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

    // Resolution detection (4K/2160p > 1080p > 720p > 480p)
    let resolution = if contains_token(&lower, "2160p") || contains_token(&lower, "4k") || contains_token(&lower, "uhd") {
        score += 400;
        badges.push("4K".to_string());
        Some("4K".to_string())
    } else if contains_token(&lower, "1080p") || contains_token(&lower, "fhd") {
        score += 300;
        badges.push("1080p".to_string());
        Some("1080p".to_string())
    } else if contains_token(&lower, "720p") {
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

    // Video codec & source tier bonuses (desktop-first 4K Remux / zero 5 GB penalty)
    if lower.contains("remux") {
        badges.push("Remux".to_string());
        score += 90;
    } else if contains_token(&lower, "bluray") || contains_token(&lower, "blu-ray") || contains_token(&lower, "bdrip") {
        score += 40;
    } else if lower.contains("web-dl") || contains_token(&lower, "webdl") {
        score += 25;
    }
    if contains_token(&lower, "hevc") || contains_token(&lower, "x265") || contains_token(&lower, "h265") || lower.contains("h.265") {
        score += 18;
    } else if contains_token(&lower, "av1") {
        score += 15;
    }
    if lower_url.contains(".mkv") || lower.contains(".mkv") {
        score += 8;
    }

    // Penalize non-web-ready streams slightly when tie-breaking identical quality
    if stream
        .behavior_hints
        .as_ref()
        .is_some_and(|h| h.not_web_ready)
    {
        score -= 5;
    }

    let size_bytes = stream
        .behavior_hints
        .as_ref()
        .and_then(|h| h.video_size)
        .filter(|&s| s > 0)
        .or_else(|| parse_size_bytes_from_text(&combined));

    StreamScore {
        badges,
        score,
        resolution,
        is_direct,
        is_cached,
        is_p2p,
        size_bytes,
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

        let uncached_with_bolt = StreamItem {
            name: Some("[RD+] Uncached".into()),
            title: Some("⚡ Movie.2025.HD.WEB".into()),
            info_hash: Some("0123456789abcdef0123456789abcdef01234567".into()),
            ..Default::default()
        };
        let scored_bolt = score_stream(&uncached_with_bolt);
        assert!(!scored_bolt.is_cached);
        assert_eq!(scored_bolt.resolution, None);
    }

    #[test]
    fn parses_file_size_and_applies_auto_select_rules() {
        use super::{select_best_stream_index, AutoSelectRules};

        let dv_4k = StreamItem {
            name: Some("[RD+] 4K".into()),
            title: Some("Film.2025.2160p.DV.HDR.WEB-DL\n💾 24.5 GB".into()),
            url: Some("https://cdn.example.com/4k-dv.mkv".into()),
            ..Default::default()
        };
        let sdr_1080 = StreamItem {
            name: Some("[RD+] 1080p".into()),
            title: Some("Film.2025.1080p.WEB-DL.H264\n💾 4.2 GB".into()),
            url: Some("https://cdn.example.com/1080p.mkv".into()),
            ..Default::default()
        };

        assert_eq!(
            score_stream(&dv_4k).size_bytes,
            Some((24.5 * 1024.0 * 1024.0 * 1024.0) as u64)
        );
        let rules = AutoSelectRules {
            max_resolution: "1080p".to_string(),
            prefer_cached: true,
            allow_p2p: false,
            exclude_dv: true,
            exclude_hdr: false,
            max_size_gb: Some(10.0),
        };
        assert_eq!(select_best_stream_index(&[dv_4k, sdr_1080], &rules), Some(1));
    }

    #[test]
    fn deduplicates_filters_cam_and_fake_and_falls_back_on_rare_titles() {
        use super::{deduplicate_and_filter_scored, is_cam_or_ts_release, is_low_bitrate_fake};

        let remux = StreamItem {
            name: Some("Remux".into()),
            title: Some("Dune.2021.2160p.UHD.Remux.DV.TrueHD.Atmos.mkv 💾 69 GB".into()),
            info_hash: Some("ABCDEF0123456789ABCDEF0123456789ABCDEF01".into()),
            file_idx: Some(0),
            ..Default::default()
        };
        let dup_lower = StreamItem {
            name: Some("Dup".into()),
            title: Some("Dune.2021.2160p.WEB-DL.mkv 💾 20 GB".into()),
            info_hash: Some("abcdef0123456789abcdef0123456789abcdef01".into()),
            file_idx: Some(0),
            ..Default::default()
        };
        let fake_4k = StreamItem {
            name: Some("Fake".into()),
            title: Some("Dune.2021.2160p.WEB.x265.mkv 💾 900 MB".into()),
            url: Some("https://cdn.example.com/fake.mkv".into()),
            ..Default::default()
        };
        let cam = StreamItem {
            name: Some("CAM".into()),
            title: Some("Dune.2021.1080p.HDCAM.x264".into()),
            url: Some("https://cdn.example.com/cam.mkv".into()),
            ..Default::default()
        };

        assert!(is_cam_or_ts_release(&cam));
        assert!(is_low_bitrate_fake(&score_stream(&fake_4k), true));

        let ranked = deduplicate_and_filter_scored(
            vec![
                (dup_lower, score_stream(&StreamItem {
                    name: Some("Dup".into()),
                    title: Some("Dune.2021.2160p.WEB-DL.mkv 💾 20 GB".into()),
                    info_hash: Some("abcdef0123456789abcdef0123456789abcdef01".into()),
                    file_idx: Some(0),
                    ..Default::default()
                })),
                (fake_4k, score_stream(&StreamItem {
                    name: Some("Fake".into()),
                    title: Some("Dune.2021.2160p.WEB.x265.mkv 💾 900 MB".into()),
                    url: Some("https://cdn.example.com/fake.mkv".into()),
                    ..Default::default()
                })),
                (cam.clone(), score_stream(&cam)),
                (remux.clone(), score_stream(&remux)),
            ],
            true,
        );
        // Only the deduplicated Remux survives strict filtering (no 5 GB penalty).
        assert_eq!(ranked.len(), 1);
        assert!(ranked[0].1.badges.contains(&"Remux".to_string()));

        // Rare title fallback: if only a CAM rip exists, keep it so user isn't left empty-handed.
        let rare = deduplicate_and_filter_scored(vec![(cam.clone(), score_stream(&cam))], true);
        assert_eq!(rare.len(), 1);
    }
}
