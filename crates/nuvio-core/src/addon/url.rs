//! Stremio URL normalization, path-segment percent-encoding, and resource URL builders.

use url::Url;

use crate::error::{CoreError, CoreResult};

/// Characters allowed unencoded in Stremio addon path segments (RFC 3986 unreserved).
const fn is_unreserved(byte: u8) -> bool {
    matches!(
        byte,
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~'
    )
}

/// Characters considered unsafe in raw HTTP URL strings per Nuvio URL encoding rules.
const fn is_unsafe_http_char(byte: u8) -> bool {
    byte <= 0x1F
        || byte == 0x7F
        || matches!(
            byte,
            b' ' | b'"' | b'<' | b'>' | b'\\' | b'^' | b'`' | b'{' | b'|' | b'}'
        )
}

fn push_pct_upper(out: &mut String, byte: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push('%');
    out.push(HEX[(byte >> 4) as usize] as char);
    out.push(HEX[(byte & 0x0F) as usize] as char);
}

/// Encodes unsafe HTTP URL characters without double-encoding existing `%XX` sequences.
pub fn encode_unsafe_http_chars(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            out.push('%');
            out.push((bytes[i + 1] as char).to_ascii_uppercase());
            out.push((bytes[i + 2] as char).to_ascii_uppercase());
            i += 3;
            continue;
        }
        if b >= 0x80 || is_unsafe_http_char(b) {
            push_pct_upper(&mut out, b);
        } else {
            out.push(b as char);
        }
        i += 1;
    }
    out
}

/// RFC 3986 UTF-8 percent-encoder for Stremio path segments (`id`, `catalogId`, `search`, `genre`, etc.).
pub fn encode_addon_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for &b in segment.as_bytes() {
        if is_unreserved(b) {
            out.push(b as char);
        } else {
            push_pct_upper(&mut out, b);
        }
    }
    out
}

/// Returns `true` when the authority host (with optional `:port`) is loopback or RFC 1918 private LAN.
fn is_local_or_private_host(rest: &str) -> bool {
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let authority = authority
        .rsplit_once('@')
        .map(|(_, host_part)| host_part)
        .unwrap_or(authority);
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or(bracketed)
    } else {
        authority.split(':').next().unwrap_or(authority)
    };
    let lower = host.trim().to_ascii_lowercase();
    if lower == "localhost" || lower == "::1" {
        return true;
    }
    if let Ok(ip) = lower.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
            std::net::IpAddr::V6(v6) => v6.is_loopback(),
        };
    }
    false
}

/// Normalizes a Stremio addon manifest URL:
/// - trims whitespace and strips `#fragment`
/// - converts `stremio://` to `http://` for loopback/private LAN hosts and `https://` for public hosts
/// - ensures `/manifest.json` appears before any `?query`
/// - preserves `?query` and encodes unsafe HTTP characters
pub fn normalize_manifest_url(raw: &str) -> CoreResult<Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Protocol("manifest URL cannot be empty".into()));
    }
    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed).trim();

    let with_scheme = if let Some(rest) = strip_prefix_ignore_case(without_fragment, "stremio://") {
        let scheme = if is_local_or_private_host(rest) {
            "http"
        } else {
            "https"
        };
        format!("{scheme}://{rest}")
    } else if strip_prefix_ignore_case(without_fragment, "http://").is_some()
        || strip_prefix_ignore_case(without_fragment, "https://").is_some()
    {
        without_fragment.to_string()
    } else if without_fragment.contains("://") {
        return Err(CoreError::Protocol(format!(
            "unsupported manifest URL scheme: {without_fragment}"
        )));
    } else {
        let bare = without_fragment.trim_start_matches('/');
        let scheme = if is_local_or_private_host(bare) {
            "http"
        } else {
            "https"
        };
        format!("{scheme}://{bare}")
    };

    let (base_part, query_part) = match with_scheme.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (with_scheme.as_str(), None),
    };

    let clean_base = base_part.trim_end_matches('/');
    let manifest_base = if clean_base.ends_with("/manifest.json") {
        clean_base.to_string()
    } else {
        format!("{clean_base}/manifest.json")
    };

    let combined = match query_part {
        Some(q) if !q.trim().is_empty() => format!("{manifest_base}?{q}"),
        _ => manifest_base,
    };

    let encoded = encode_unsafe_http_chars(&combined);
    Ok(Url::parse(&encoded)?)
}

fn strip_prefix_ignore_case<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    if value.len() >= prefix.len() && value[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&value[prefix.len()..])
    } else {
        None
    }
}

/// Extracts `(transport_base_url, query_suffix)` from a manifest URL.
pub fn addon_transport_base(manifest_url: &str) -> CoreResult<(String, String)> {
    let normalized = normalize_manifest_url(manifest_url)?;
    let full = normalized.as_str();
    let (without_query, query_suffix) = match full.split_once('?') {
        Some((base, q)) if !q.trim().is_empty() => (base, format!("?{q}")),
        Some((base, _)) => (base, String::new()),
        None => (full, String::new()),
    };
    let transport_base = without_query
        .strip_suffix("/manifest.json")
        .unwrap_or(without_query)
        .trim_end_matches('/')
        .to_string();
    Ok((transport_base, query_suffix))
}

/// Resolves an addon manifest logo URL relative to `manifest_url`.
pub fn resolve_manifest_logo_url(manifest_url: &str, raw_logo: Option<&str>) -> Option<String> {
    let logo = raw_logo.map(str::trim).filter(|s| !s.is_empty())?;
    if strip_prefix_ignore_case(logo, "http://").is_some()
        || strip_prefix_ignore_case(logo, "https://").is_some()
        || strip_prefix_ignore_case(logo, "data:").is_some()
    {
        return Some(logo.to_string());
    }
    if logo.starts_with("//") {
        return Some(format!("https:{logo}"));
    }
    let parsed_manifest = normalize_manifest_url(manifest_url).ok()?;
    parsed_manifest.join(logo).ok().map(|u| u.to_string())
}

/// Builds a generic Stremio addon resource URL:
/// `<base>/<resource>/<type>/<encodedId>[/<extra>].json[?query]`
pub fn build_addon_resource_url(
    manifest_url: &str,
    resource: &str,
    media_type: &str,
    id: &str,
    extra_path_segment: Option<&str>,
) -> CoreResult<Url> {
    let (base, query_suffix) = addon_transport_base(manifest_url)?;
    let encoded_type = encode_addon_path_segment(media_type.trim());
    let encoded_id = encode_addon_path_segment(id.trim());

    let raw_url = match extra_path_segment.map(str::trim).filter(|s| !s.is_empty()) {
        Some(extra) => format!("{base}/{resource}/{encoded_type}/{encoded_id}/{extra}.json{query_suffix}"),
        None => format!("{base}/{resource}/{encoded_type}/{encoded_id}.json{query_suffix}"),
    };

    Ok(Url::parse(&encode_unsafe_http_chars(&raw_url))?)
}

/// Builds a Stremio catalog URL with `search`, `genre`, and `skip` encoded in fixed order.
pub fn build_catalog_url(
    manifest_url: &str,
    media_type: &str,
    catalog_id: &str,
    search: Option<&str>,
    genre: Option<&str>,
    skip: Option<usize>,
) -> CoreResult<Url> {
    let mut extra_parts = Vec::new();
    if let Some(s) = search.map(str::trim).filter(|s| !s.is_empty()) {
        extra_parts.push(format!("search={}", encode_addon_path_segment(s)));
    }
    if let Some(g) = genre.map(str::trim).filter(|g| !g.is_empty()) {
        extra_parts.push(format!("genre={}", encode_addon_path_segment(g)));
    }
    if let Some(sk) = skip.filter(|&n| n > 0) {
        extra_parts.push(format!("skip={sk}"));
    }
    let extra = if extra_parts.is_empty() {
        None
    } else {
        Some(extra_parts.join("&"))
    };

    build_addon_resource_url(
        manifest_url,
        "catalog",
        media_type,
        catalog_id,
        extra.as_deref(),
    )
}

/// Constructs an episode video ID (`<contentId>:<season>:<episode>`, or `<prefix>:<id>:<episode>`
/// for 2-part `kitsu:` / `mal:` / `anilist:` anime IDs).
pub fn build_episode_video_id(
    content_id: &str,
    season: Option<u32>,
    episode: Option<u32>,
) -> String {
    let trimmed = content_id.trim();
    let lower = trimmed.to_ascii_lowercase();
    if (lower.starts_with("kitsu:") || lower.starts_with("mal:") || lower.starts_with("anilist:"))
        && trimmed.split(':').count() == 2
    {
        return match episode {
            Some(e) => format!("{trimmed}:{e}"),
            None => trimmed.to_string(),
        };
    }
    match (season, episode) {
        (Some(s), Some(e)) => format!("{trimmed}:{s}:{e}"),
        _ => trimmed.to_string(),
    }
}

/// Normalizes subtitle media type (`"tv"` -> `"series"`).
pub fn canonical_subtitle_type(media_type: &str) -> String {
    let lower = media_type.trim().to_lowercase();
    if lower == "tv" {
        "series".to_string()
    } else {
        lower
    }
}

/// Builds a Stremio subtitles request URL using `videoHash`, `videoSize`, and `filename` extras.
pub fn build_subtitles_url(
    manifest_url: &str,
    media_type: &str,
    video_id: &str,
    video_hash: Option<&str>,
    video_size: Option<u64>,
    filename: Option<&str>,
) -> CoreResult<Url> {
    let canonical_type = canonical_subtitle_type(media_type);
    let mut extra_parts = Vec::new();
    if let Some(hash) = video_hash.map(str::trim).filter(|s| !s.is_empty()) {
        extra_parts.push(format!("videoHash={}", encode_addon_path_segment(hash)));
    }
    if let Some(size) = video_size.filter(|&s| s > 0) {
        extra_parts.push(format!("videoSize={size}"));
    }
    if let Some(name) = filename.map(str::trim).filter(|s| !s.is_empty()) {
        extra_parts.push(format!("filename={}", encode_addon_path_segment(name)));
    }
    let extra = if extra_parts.is_empty() {
        None
    } else {
        Some(extra_parts.join("&"))
    };

    build_addon_resource_url(
        manifest_url,
        "subtitles",
        &canonical_type,
        video_id,
        extra.as_deref(),
    )
}

#[cfg(test)]
mod tests {
    use super::normalize_manifest_url;

    #[test]
    fn stremio_scheme_uses_http_for_loopback_and_rfc1918_and_https_for_public() {
        // Loopback
        assert_eq!(
            normalize_manifest_url("stremio://127.0.0.1:7000/manifest.json")
                .unwrap()
                .as_str(),
            "http://127.0.0.1:7000/manifest.json"
        );
        assert_eq!(
            normalize_manifest_url("stremio://localhost:7000")
                .unwrap()
                .as_str(),
            "http://localhost:7000/manifest.json"
        );
        assert_eq!(
            normalize_manifest_url("stremio://[::1]:7000/manifest.json")
                .unwrap()
                .as_str(),
            "http://[::1]:7000/manifest.json"
        );

        // RFC 1918 private LAN
        assert_eq!(
            normalize_manifest_url("stremio://10.0.0.5:7000/manifest.json")
                .unwrap()
                .as_str(),
            "http://10.0.0.5:7000/manifest.json"
        );
        assert_eq!(
            normalize_manifest_url("stremio://192.168.1.42:7000/manifest.json")
                .unwrap()
                .as_str(),
            "http://192.168.1.42:7000/manifest.json"
        );
        assert_eq!(
            normalize_manifest_url("stremio://172.16.0.1:7000/manifest.json")
                .unwrap()
                .as_str(),
            "http://172.16.0.1:7000/manifest.json"
        );
        assert_eq!(
            normalize_manifest_url("stremio://172.31.255.254:7000/manifest.json")
                .unwrap()
                .as_str(),
            "http://172.31.255.254:7000/manifest.json"
        );

        // Boundary non-RFC1918 addresses must stay https://
        assert_eq!(
            normalize_manifest_url("stremio://172.15.255.255:7000/manifest.json")
                .unwrap()
                .as_str(),
            "https://172.15.255.255:7000/manifest.json"
        );
        assert_eq!(
            normalize_manifest_url("stremio://172.32.0.1:7000/manifest.json")
                .unwrap()
                .as_str(),
            "https://172.32.0.1:7000/manifest.json"
        );
        assert_eq!(
            normalize_manifest_url("stremio://v3-cinemeta.strem.io/manifest.json")
                .unwrap()
                .as_str(),
            "https://v3-cinemeta.strem.io/manifest.json"
        );
    }
}
