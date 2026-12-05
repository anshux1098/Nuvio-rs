//! Application update checks via Tauri updater (when configured) and GitHub Releases fallback.

use std::cmp::Ordering;
use std::time::Duration;

use serde::{Deserialize, Serialize};

const DEFAULT_RELEASES_REPO: &str = "anshux1098/Nuvio-rs";
const UPDATE_HTTP_TIMEOUT: Duration = Duration::from_secs(10);

/// Update check result returned to Settings UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub download_url: Option<String>,
    pub asset_name: Option<String>,
    #[serde(default)]
    pub portable_url: Option<String>,
    #[serde(default)]
    pub portable_asset_name: Option<String>,
    pub notes: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemverTriple {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub is_prerelease: bool,
}

/// Parses `v?major.minor.patch(-pre)?(+meta)?` into comparable components.
pub fn parse_semver(raw: &str) -> Option<SemverTriple> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    if trimmed.is_empty() {
        return None;
    }
    let without_build = trimmed.split('+').next()?.trim();
    let (core, is_prerelease) = match without_build.split_once('-') {
        Some((left, _)) => (left, true),
        None => (without_build, false),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemverTriple {
        major,
        minor,
        patch,
        is_prerelease,
    })
}

/// Compares two semantic version strings; returns `true` when `candidate` is strictly newer than `current`.
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let Some(cur) = parse_semver(current) else {
        return false;
    };
    let Some(cand) = parse_semver(candidate) else {
        return false;
    };

    match (cand.major, cand.minor, cand.patch).cmp(&(cur.major, cur.minor, cur.patch)) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => cur.is_prerelease && !cand.is_prerelease,
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct GitHubReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubLatestRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubReleaseAsset>,
}

fn matches_target_arch_token(asset_lower: &str, want_arm64: bool) -> bool {
    if want_arm64 {
        asset_lower.contains("arm64") || asset_lower.contains("aarch64")
    } else {
        asset_lower.contains("x64") || asset_lower.contains("x86_64") || asset_lower.contains("amd64")
    }
}

/// Picks the Windows NSIS `.exe` asset matching `target_arch` (`aarch64` vs `x86_64`).
pub fn select_installer_asset<'a>(
    assets: &'a [GitHubReleaseAsset],
    target_arch: &str,
) -> Option<&'a GitHubReleaseAsset> {
    let want_arm64 = target_arch.eq_ignore_ascii_case("aarch64")
        || target_arch.eq_ignore_ascii_case("arm64");

    assets.iter().find(|asset| {
        let lower = asset.name.to_ascii_lowercase();
        lower.ends_with(".exe") && matches_target_arch_token(&lower, want_arm64)
    })
}

/// Picks the Windows portable `.zip` asset matching `target_arch` (`aarch64` vs `x86_64`).
pub fn select_portable_asset<'a>(
    assets: &'a [GitHubReleaseAsset],
    target_arch: &str,
) -> Option<&'a GitHubReleaseAsset> {
    let want_arm64 = target_arch.eq_ignore_ascii_case("aarch64")
        || target_arch.eq_ignore_ascii_case("arm64");

    assets.iter().find(|asset| {
        let lower = asset.name.to_ascii_lowercase();
        lower.ends_with(".zip")
            && lower.contains("portable")
            && matches_target_arch_token(&lower, want_arm64)
    })
}

/// Checks GitHub Releases API (`/releases/latest`) for a newer version matching the host architecture.
pub async fn check_github_release_update(
    current_version: &str,
    target_arch: &str,
) -> Result<UpdateCheckResult, String> {
    let repo = std::env::var("NUVIO_UPDATE_REPO")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_RELEASES_REPO.to_string());

    let api_url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let client = reqwest::Client::builder()
        .timeout(UPDATE_HTTP_TIMEOUT)
        .user_agent(format!("nuvio-desktop/{current_version}"))
        .build()
        .map_err(|e| format!("failed to build update HTTP client: {e}"))?;

    let resp = client
        .get(&api_url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("failed to contact update server: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "Update check returned HTTP {} from {api_url}",
            resp.status().as_u16()
        ));
    }

    let release: GitHubLatestRelease = resp
        .json()
        .await
        .map_err(|e| format!("failed to parse update release metadata: {e}"))?;

    let latest_clean = release.tag_name.trim().trim_start_matches(['v', 'V']);
    let update_available = is_newer_version(current_version, &release.tag_name);
    let matched_asset = select_installer_asset(&release.assets, target_arch);
    let matched_portable = select_portable_asset(&release.assets, target_arch);

    Ok(UpdateCheckResult {
        current_version: current_version.to_string(),
        latest_version: latest_clean.to_string(),
        update_available,
        release_url: release.html_url,
        download_url: matched_asset.map(|a| a.browser_download_url.clone()),
        asset_name: matched_asset.map(|a| a.name.clone()),
        portable_url: matched_portable.map(|a| a.browser_download_url.clone()),
        portable_asset_name: matched_portable.map(|a| a.name.clone()),
        notes: release.body,
        source: "github_releases".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::{
        is_newer_version, parse_semver, select_installer_asset, select_portable_asset,
        GitHubReleaseAsset,
    };

    #[test]
    fn semver_parsing_and_comparison_handles_prefixes_and_prereleases() {
        let v = parse_semver("v1.2.3").expect("semver");
        assert_eq!((v.major, v.minor, v.patch, v.is_prerelease), (1, 2, 3, false));

        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.1.0", "0.1.1"));
        assert!(is_newer_version("0.2.0-rc.1", "v0.2.0"));
        assert!(!is_newer_version("0.2.0", "0.2.0"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));
        assert!(!is_newer_version("0.2.0", "0.2.0-beta.1"));
        assert!(!is_newer_version("0.1.0", "invalid"));
    }

    #[test]
    fn selects_architecture_matched_nsis_installer() {
        let assets = vec![
            GitHubReleaseAsset {
                name: "Nuvio_0.2.0_x64-setup.exe.sig".into(),
                browser_download_url: "https://example.com/x64.exe.sig".into(),
            },
            GitHubReleaseAsset {
                name: "Nuvio_0.2.0_x64-setup.exe".into(),
                browser_download_url: "https://example.com/x64.exe".into(),
            },
            GitHubReleaseAsset {
                name: "Nuvio_0.2.0_arm64-setup.exe".into(),
                browser_download_url: "https://example.com/arm64.exe".into(),
            },
            GitHubReleaseAsset {
                name: "Nuvio_0.2.0_x64-portable.zip".into(),
                browser_download_url: "https://example.com/x64-portable.zip".into(),
            },
            GitHubReleaseAsset {
                name: "Nuvio_0.2.0_arm64-portable.zip".into(),
                browser_download_url: "https://example.com/arm64-portable.zip".into(),
            },
        ];

        assert_eq!(
            select_installer_asset(&assets, "aarch64").map(|a| a.name.as_str()),
            Some("Nuvio_0.2.0_arm64-setup.exe")
        );
        assert_eq!(
            select_installer_asset(&assets, "x86_64").map(|a| a.name.as_str()),
            Some("Nuvio_0.2.0_x64-setup.exe")
        );
        assert_eq!(
            select_portable_asset(&assets, "aarch64").map(|a| a.name.as_str()),
            Some("Nuvio_0.2.0_arm64-portable.zip")
        );
        assert_eq!(
            select_portable_asset(&assets, "x86_64").map(|a| a.name.as_str()),
            Some("Nuvio_0.2.0_x64-portable.zip")
        );
    }
}
