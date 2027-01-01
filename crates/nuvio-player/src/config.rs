//! libmpv launch configuration matching Nuvio desktop playback defaults.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Multi-GPU video and memory profile presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphicsProfile {
    #[default]
    LowMemory,
    Balanced,
    HighQuality,
}

/// Hardware decoding mode selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HwdecMode {
    #[default]
    AutoSafe,
    Software,
}

impl HwdecMode {
    pub const fn as_mpv_hwdec(self) -> &'static str {
        match self {
            Self::AutoSafe => "auto-safe",
            Self::Software => "no",
        }
    }
}

/// Serializable libmpv startup options applied before `mpv_initialize`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MpvLaunchConfig {
    pub graphics_profile: GraphicsProfile,
    pub hwdec_mode: HwdecMode,
    pub low_memory_mode: bool,
    pub osc: String,
    pub keep_open: String,
    pub sub_ass_override: String,
    pub vo: String,
    pub gpu_api: String,
    pub hwdec: String,
    pub hwdec_extra_frames: u8,
    pub vd_lavc_threads: u8,
    pub scale: String,
    pub dscale: String,
    pub cscale: String,
    pub linear_downscaling: String,
    pub hdr_compute_peak: String,
    pub fbo_format: String,
    pub dither_depth: String,
    pub icc_profile_auto: String,
    pub tone_mapping: String,
    pub volume_max: u16,
    pub demuxer_max_bytes: String,
    pub demuxer_max_back_bytes: String,
    pub demuxer_readahead_secs: u32,
    pub cache_secs: u32,
    pub demuxer_seekable_cache: String,
    pub map_dv7_to_hevc: bool,
    pub nvidia_rtx_super_resolution_enabled: bool,
    pub nvidia_rtx_hdr_enabled: bool,
}

impl Default for MpvLaunchConfig {
    fn default() -> Self {
        Self {
            graphics_profile: GraphicsProfile::LowMemory,
            hwdec_mode: HwdecMode::AutoSafe,
            low_memory_mode: true,
            osc: "no".to_string(),
            keep_open: "yes".to_string(),
            sub_ass_override: "no".to_string(),
            vo: "gpu".to_string(),
            gpu_api: "d3d11".to_string(),
            hwdec: "auto-safe".to_string(),
            hwdec_extra_frames: 2,
            vd_lavc_threads: 4,
            scale: "bilinear".to_string(),
            dscale: "bilinear".to_string(),
            cscale: "bilinear".to_string(),
            linear_downscaling: "no".to_string(),
            hdr_compute_peak: "no".to_string(),
            fbo_format: "rgb10_a2".to_string(),
            dither_depth: "no".to_string(),
            icc_profile_auto: "no".to_string(),
            tone_mapping: "bt.2390".to_string(),
            volume_max: 200,
            demuxer_max_bytes: "32MiB".to_string(),
            demuxer_max_back_bytes: "8MiB".to_string(),
            demuxer_readahead_secs: 10,
            cache_secs: 10,
            demuxer_seekable_cache: "yes".to_string(),
            map_dv7_to_hevc: false,
            nvidia_rtx_super_resolution_enabled: false,
            nvidia_rtx_hdr_enabled: false,
        }
    }
}

/// Threshold (`10 GiB`) above which playback automatically bumps demuxer cache buffers for 4K Remuxes.
pub const LARGE_FILE_BUFFER_THRESHOLD_BYTES: u64 = 10 * 1024 * 1024 * 1024;

/// Compact demuxer cache used when a local proxy (`veloce-4k` or `nuvio-engine` Range ring)
/// already buffers ahead in RAM — eliminates duplicate buffering without risking stalls.
pub const PROXY_MPV_MAX_BYTES: &str = "24MiB";
pub const PROXY_MPV_BACK_BYTES: &str = "8MiB";
pub const PROXY_MPV_READAHEAD_SECS: u32 = 10;
pub const PROXY_MPV_CACHE_SECS: u32 = 10;

/// Returns `true` if `url` points at a loopback address (`localhost`, `127.0.0.1`, `[::1]`).
pub fn is_loopback_stream_url(url: &str) -> bool {
    let trimmed = url.trim();
    let Some(rest) = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = if let Some(after_bracket) = authority.strip_prefix('[') {
        after_bracket.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

impl MpvLaunchConfig {
    /// Returns the recommended desktop default (`Balanced`: 64 MiB / 20s cache).
    pub fn desktop_default() -> Self {
        Self::from_profile(GraphicsProfile::Balanced, HwdecMode::AutoSafe)
    }

    /// Shrinks demuxer cache to `24 MiB / 8 MiB / 10s` when an upstream local proxy buffers ahead.
    pub fn for_local_proxy_mode(mut self) -> Self {
        self.demuxer_max_bytes = PROXY_MPV_MAX_BYTES.to_string();
        self.demuxer_max_back_bytes = PROXY_MPV_BACK_BYTES.to_string();
        self.demuxer_readahead_secs = PROXY_MPV_READAHEAD_SECS;
        self.cache_secs = PROXY_MPV_CACHE_SECS;
        self
    }

    /// Chooses runtime `(demuxer-max-bytes, demuxer-max-back-bytes, demuxer-readahead-secs, cache-secs)`
    /// for a specific `LoadUrl` target to avoid double-buffering behind local proxies while keeping
    /// large unproxied / P2P 4K Remuxes well-buffered.
    pub fn runtime_buffer_properties(
        &self,
        url: &str,
        video_size_bytes: Option<u64>,
        is_p2p_bridge: bool,
    ) -> (&str, &str, u32, u32) {
        if is_loopback_stream_url(url) && !is_p2p_bridge {
            return (
                PROXY_MPV_MAX_BYTES,
                PROXY_MPV_BACK_BYTES,
                PROXY_MPV_READAHEAD_SECS,
                PROXY_MPV_CACHE_SECS,
            );
        }
        if let Some(len) = video_size_bytes {
            if len >= LARGE_FILE_BUFFER_THRESHOLD_BYTES {
                // Respect explicit LowMemory profile instead of forcing 150/50 MiB.
                if self.graphics_profile == GraphicsProfile::LowMemory {
                    return ("64MiB", "16MiB", 15, 15);
                }
                return ("150MiB", "50MiB", 30, 30);
            }
        }
        (
            self.demuxer_max_bytes.as_str(),
            self.demuxer_max_back_bytes.as_str(),
            self.demuxer_readahead_secs,
            self.cache_secs,
        )
    }

    /// Auto-bumps demuxer buffer limits for files `>= 10 GiB`, respecting explicit `LowMemory`.
    pub fn with_large_file_buffer(mut self, file_len_bytes: Option<u64>) -> Self {
        if let Some(len) = file_len_bytes {
            if len >= LARGE_FILE_BUFFER_THRESHOLD_BYTES {
                if self.graphics_profile == GraphicsProfile::LowMemory {
                    if self.demuxer_max_bytes == "32MiB" {
                        self.demuxer_max_bytes = "64MiB".to_string();
                    }
                    if self.demuxer_max_back_bytes == "8MiB" {
                        self.demuxer_max_back_bytes = "16MiB".to_string();
                    }
                    self.demuxer_readahead_secs = self.demuxer_readahead_secs.max(15);
                    self.cache_secs = self.cache_secs.max(15);
                } else {
                    if matches!(self.demuxer_max_bytes.as_str(), "32MiB" | "64MiB") {
                        self.demuxer_max_bytes = "150MiB".to_string();
                    }
                    if matches!(self.demuxer_max_back_bytes.as_str(), "8MiB" | "16MiB") {
                        self.demuxer_max_back_bytes = "50MiB".to_string();
                    }
                    self.demuxer_readahead_secs = self.demuxer_readahead_secs.max(30);
                    self.cache_secs = self.cache_secs.max(30);
                }
            }
        }
        self
    }

    /// Builds an `MpvLaunchConfig` from a multi-GPU profile preset and hwdec mode.
    pub fn from_profile(profile: GraphicsProfile, hwdec_mode: HwdecMode) -> Self {
        let mut cfg = match profile {
            GraphicsProfile::LowMemory => Self::default(),
            GraphicsProfile::Balanced => Self {
                graphics_profile: GraphicsProfile::Balanced,
                low_memory_mode: true,
                vo: "gpu".to_string(),
                gpu_api: "d3d11".to_string(),
                hwdec_extra_frames: 4,
                scale: "spline36".to_string(),
                dscale: "mitchell".to_string(),
                cscale: "bilinear".to_string(),
                linear_downscaling: "yes".to_string(),
                hdr_compute_peak: "auto".to_string(),
                fbo_format: "auto".to_string(),
                dither_depth: "auto".to_string(),
                icc_profile_auto: "no".to_string(),
                demuxer_max_bytes: "64MiB".to_string(),
                demuxer_max_back_bytes: "16MiB".to_string(),
                demuxer_readahead_secs: 20,
                cache_secs: 20,
                ..Self::default()
            },
            GraphicsProfile::HighQuality => Self {
                graphics_profile: GraphicsProfile::HighQuality,
                low_memory_mode: false,
                vo: "gpu-next,gpu".to_string(),
                gpu_api: "d3d11".to_string(),
                hwdec_extra_frames: 4,
                scale: "spline36".to_string(),
                dscale: "mitchell".to_string(),
                cscale: "spline36".to_string(),
                linear_downscaling: "yes".to_string(),
                hdr_compute_peak: "auto".to_string(),
                fbo_format: "auto".to_string(),
                dither_depth: "auto".to_string(),
                icc_profile_auto: "yes".to_string(),
                demuxer_max_bytes: "150MiB".to_string(),
                demuxer_max_back_bytes: "50MiB".to_string(),
                demuxer_readahead_secs: 30,
                cache_secs: 30,
                ..Self::default()
            },
        };
        cfg.hwdec_mode = hwdec_mode;
        cfg.hwdec = hwdec_mode.as_mpv_hwdec().to_string();
        cfg
    }

    /// Returns the higher-memory `gpu-next` configuration (`low_memory_mode = false`).
    pub fn high_quality() -> Self {
        Self::from_profile(GraphicsProfile::HighQuality, HwdecMode::AutoSafe)
    }

    /// Returns a safe software-decoded `vo=gpu` fallback configuration.
    pub fn with_software_fallback(&self) -> Self {
        let fallback_profile = match self.graphics_profile {
            GraphicsProfile::HighQuality => GraphicsProfile::Balanced,
            other => other,
        };
        let mut cfg = Self::from_profile(fallback_profile, HwdecMode::Software);
        cfg.vo = "gpu".to_string();
        cfg.hwdec = "no".to_string();
        cfg.hwdec_mode = HwdecMode::Software;
        cfg
    }

    /// Converts configuration fields to mpv kebab-case initial option pairs.
    pub fn to_mpv_options(&self) -> BTreeMap<String, Value> {
        let mut opts = BTreeMap::new();
        opts.insert("osc".to_string(), json!(self.osc));
        opts.insert("keep-open".to_string(), json!(self.keep_open));
        opts.insert("sub-ass-override".to_string(), json!(self.sub_ass_override));
        opts.insert("tone-mapping".to_string(), json!(self.tone_mapping));
        opts.insert("volume-max".to_string(), json!(self.volume_max));
        opts.insert(
            "demuxer-seekable-cache".to_string(),
            json!(self.demuxer_seekable_cache),
        );
        // Fast startup & resilient HTTP stream reconnection
        opts.insert("cache-pause-initial".to_string(), json!("yes"));
        opts.insert("cache-pause-wait".to_string(), json!(1));
        opts.insert("network-timeout".to_string(), json!(15));
        opts.insert("demuxer-lavf-probesize".to_string(), json!(1_048_576));
        opts.insert("demuxer-lavf-analyzeduration".to_string(), json!(1.5));
        #[cfg(target_os = "windows")]
        opts.insert("d3d11-flip".to_string(), json!("yes"));
        opts.insert(
            "stream-lavf-o".to_string(),
            json!("reconnect=1,reconnect_streamed=1,reconnect_delay_max=3"),
        );

        let effective_hwdec = if self.hwdec_mode == HwdecMode::Software || self.hwdec == "no" {
            "no"
        } else {
            self.hwdec.as_str()
        };

        let is_high_quality =
            !self.low_memory_mode || self.graphics_profile == GraphicsProfile::HighQuality;

        if is_high_quality {
            let vo = if self.vo == "gpu" {
                "gpu-next,gpu"
            } else {
                self.vo.as_str()
            };
            let demuxer_max_bytes = if self.demuxer_max_bytes == "32MiB" {
                "150MiB"
            } else {
                self.demuxer_max_bytes.as_str()
            };
            let demuxer_max_back_bytes = if self.demuxer_max_back_bytes == "8MiB" {
                "50MiB"
            } else {
                self.demuxer_max_back_bytes.as_str()
            };
            opts.insert("vo".to_string(), json!(vo));
            opts.insert("gpu-api".to_string(), json!(self.gpu_api));
            opts.insert("hwdec".to_string(), json!(effective_hwdec));
            opts.insert(
                "hwdec-extra-frames".to_string(),
                json!(self.hwdec_extra_frames),
            );
            opts.insert("vd-lavc-threads".to_string(), json!(self.vd_lavc_threads));
            opts.insert("scale".to_string(), json!(self.scale));
            opts.insert("dscale".to_string(), json!(self.dscale));
            opts.insert("cscale".to_string(), json!(self.cscale));
            opts.insert(
                "linear-downscaling".to_string(),
                json!(self.linear_downscaling),
            );
            opts.insert("hdr-compute-peak".to_string(), json!(self.hdr_compute_peak));
            opts.insert("fbo-format".to_string(), json!(self.fbo_format));
            opts.insert("dither-depth".to_string(), json!(self.dither_depth));
            opts.insert("icc-profile-auto".to_string(), json!(self.icc_profile_auto));
            opts.insert("demuxer-max-bytes".to_string(), json!(demuxer_max_bytes));
            opts.insert(
                "demuxer-max-back-bytes".to_string(),
                json!(demuxer_max_back_bytes),
            );
            opts.insert(
                "demuxer-readahead-secs".to_string(),
                json!(self.demuxer_readahead_secs.max(30)),
            );
            opts.insert("cache-secs".to_string(), json!(self.cache_secs.max(30)));
        } else if self.graphics_profile == GraphicsProfile::Balanced {
            let max_bytes = if self.demuxer_max_bytes == "32MiB" {
                "64MiB"
            } else {
                self.demuxer_max_bytes.as_str()
            };
            let max_back = if self.demuxer_max_back_bytes == "8MiB" {
                "16MiB"
            } else {
                self.demuxer_max_back_bytes.as_str()
            };
            opts.insert("vo".to_string(), json!(self.vo));
            opts.insert("gpu-api".to_string(), json!(self.gpu_api));
            opts.insert("hwdec".to_string(), json!(effective_hwdec));
            opts.insert(
                "hwdec-extra-frames".to_string(),
                json!(self.hwdec_extra_frames),
            );
            opts.insert("vd-lavc-threads".to_string(), json!(self.vd_lavc_threads));
            opts.insert("scale".to_string(), json!(self.scale));
            opts.insert("dscale".to_string(), json!(self.dscale));
            opts.insert("cscale".to_string(), json!(self.cscale));
            opts.insert(
                "linear-downscaling".to_string(),
                json!(self.linear_downscaling),
            );
            opts.insert("hdr-compute-peak".to_string(), json!(self.hdr_compute_peak));
            opts.insert("fbo-format".to_string(), json!(self.fbo_format));
            opts.insert("dither-depth".to_string(), json!(self.dither_depth));
            opts.insert("icc-profile-auto".to_string(), json!(self.icc_profile_auto));
            opts.insert("demuxer-max-bytes".to_string(), json!(max_bytes));
            opts.insert("demuxer-max-back-bytes".to_string(), json!(max_back));
            opts.insert(
                "demuxer-readahead-secs".to_string(),
                json!(self.demuxer_readahead_secs.max(20)),
            );
            opts.insert("cache-secs".to_string(), json!(self.cache_secs.max(20)));
        } else {
            opts.insert("vo".to_string(), json!(self.vo));
            opts.insert("gpu-api".to_string(), json!(self.gpu_api));
            opts.insert("hwdec".to_string(), json!(effective_hwdec));
            opts.insert(
                "hwdec-extra-frames".to_string(),
                json!(self.hwdec_extra_frames),
            );
            opts.insert("vd-lavc-threads".to_string(), json!(self.vd_lavc_threads));
            opts.insert("scale".to_string(), json!(self.scale));
            opts.insert("dscale".to_string(), json!(self.dscale));
            opts.insert("cscale".to_string(), json!(self.cscale));
            opts.insert(
                "linear-downscaling".to_string(),
                json!(self.linear_downscaling),
            );
            opts.insert("hdr-compute-peak".to_string(), json!(self.hdr_compute_peak));
            opts.insert("fbo-format".to_string(), json!(self.fbo_format));
            opts.insert("dither-depth".to_string(), json!(self.dither_depth));
            opts.insert("icc-profile-auto".to_string(), json!(self.icc_profile_auto));
            opts.insert("demuxer-max-bytes".to_string(), json!(self.demuxer_max_bytes));
            opts.insert(
                "demuxer-max-back-bytes".to_string(),
                json!(self.demuxer_max_back_bytes),
            );
            opts.insert(
                "demuxer-readahead-secs".to_string(),
                json!(self.demuxer_readahead_secs),
            );
            opts.insert("cache-secs".to_string(), json!(self.cache_secs));
        }

        if self.map_dv7_to_hevc {
            opts.insert("vo".to_string(), json!("gpu-next,gpu"));
            opts.insert("target-colorspace-hint".to_string(), json!("yes"));
            if self.graphics_profile != GraphicsProfile::LowMemory {
                opts.insert("hdr-compute-peak".to_string(), json!("yes"));
            }
        }

        #[cfg(target_os = "windows")]
        {
            let rtx_sr = self.nvidia_rtx_super_resolution_enabled;
            let rtx_hdr = self.nvidia_rtx_hdr_enabled;
            if (rtx_sr || rtx_hdr) && effective_hwdec != "no" {
                if rtx_hdr && self.vo == "gpu" {
                    opts.insert("vo".to_string(), json!("gpu-next,gpu"));
                }
                opts.insert("gpu-api".to_string(), json!("d3d11"));
                opts.insert("hwdec".to_string(), json!("d3d11va"));
                opts.insert("d3d11-adapter".to_string(), json!("NVIDIA"));
                opts.insert("target-colorspace-hint".to_string(), json!("yes"));
                let vf = match (rtx_sr, rtx_hdr) {
                    (true, true) => {
                        "d3d11vpp=scale=2:scaling-mode=nvidia:format=x2bgr10:nvidia-true-hdr,format=x2bgr10:transfer=pq:primaries=bt.2020"
                    }
                    (true, false) => "d3d11vpp=scale=2:scaling-mode=nvidia",
                    (false, true) => {
                        "d3d11vpp=format=x2bgr10:nvidia-true-hdr,format=x2bgr10:transfer=pq:primaries=bt.2020"
                    }
                    (false, false) => "",
                };
                if !vf.is_empty() {
                    opts.insert("vf".to_string(), json!(vf));
                }
            }
        }
        opts
    }
}

#[cfg(test)]
mod tests {
    use super::MpvLaunchConfig;

    #[test]
    fn default_config_matches_spec_values() {
        let cfg = MpvLaunchConfig::default();
        assert!(cfg.low_memory_mode);
        assert_eq!(cfg.osc, "no");
        assert_eq!(cfg.keep_open, "yes");
        assert_eq!(cfg.sub_ass_override, "no");
        assert_eq!(cfg.vo, "gpu");
        assert_eq!(cfg.gpu_api, "d3d11");
        assert_eq!(cfg.hwdec, "auto-safe");
        assert_eq!(cfg.hwdec_extra_frames, 2);
        assert_eq!(cfg.vd_lavc_threads, 4);
        assert_eq!(cfg.scale, "bilinear");
        assert_eq!(cfg.dscale, "bilinear");
        assert_eq!(cfg.cscale, "bilinear");
        assert_eq!(cfg.linear_downscaling, "no");
        assert_eq!(cfg.hdr_compute_peak, "no");
        assert_eq!(cfg.fbo_format, "rgb10_a2");
        assert_eq!(cfg.dither_depth, "no");
        assert_eq!(cfg.icc_profile_auto, "no");
        assert_eq!(cfg.tone_mapping, "bt.2390");
        assert_eq!(cfg.volume_max, 200);
        assert_eq!(cfg.demuxer_max_bytes, "32MiB");
        assert_eq!(cfg.demuxer_max_back_bytes, "8MiB");
        assert_eq!(cfg.demuxer_readahead_secs, 10);
        assert_eq!(cfg.cache_secs, 10);
        assert_eq!(cfg.demuxer_seekable_cache, "yes");

        let opts = cfg.to_mpv_options();
        assert_eq!(opts.get("keep-open").and_then(|v| v.as_str()), Some("yes"));
        assert_eq!(opts.get("volume-max").and_then(|v| v.as_u64()), Some(200));
        assert_eq!(opts.get("vo").and_then(|v| v.as_str()), Some("gpu"));
        assert_eq!(opts.get("gpu-api").and_then(|v| v.as_str()), Some("d3d11"));
        assert_eq!(opts.get("hwdec").and_then(|v| v.as_str()), Some("auto-safe"));
        assert_eq!(
            opts.get("hwdec-extra-frames").and_then(|v| v.as_u64()),
            Some(2)
        );
        assert!(!opts.contains_key("d3d11va-zero-copy"));
        assert!(!opts.contains_key("swapchain-depth"));
        assert_eq!(
            opts.get("vd-lavc-threads").and_then(|v| v.as_u64()),
            Some(4)
        );
        assert_eq!(opts.get("scale").and_then(|v| v.as_str()), Some("bilinear"));
        assert_eq!(
            opts.get("dscale").and_then(|v| v.as_str()),
            Some("bilinear")
        );
        assert_eq!(
            opts.get("cscale").and_then(|v| v.as_str()),
            Some("bilinear")
        );
        assert_eq!(
            opts.get("linear-downscaling").and_then(|v| v.as_str()),
            Some("no")
        );
        assert_eq!(
            opts.get("hdr-compute-peak").and_then(|v| v.as_str()),
            Some("no")
        );
        assert_eq!(
            opts.get("fbo-format").and_then(|v| v.as_str()),
            Some("rgb10_a2")
        );
        assert_eq!(
            opts.get("dither-depth").and_then(|v| v.as_str()),
            Some("no")
        );
        assert_eq!(
            opts.get("icc-profile-auto").and_then(|v| v.as_str()),
            Some("no")
        );
        assert_eq!(
            opts.get("demuxer-max-bytes").and_then(|v| v.as_str()),
            Some("32MiB")
        );
        assert_eq!(
            opts.get("demuxer-max-back-bytes").and_then(|v| v.as_str()),
            Some("8MiB")
        );
        assert_eq!(
            opts.get("demuxer-readahead-secs").and_then(|v| v.as_u64()),
            Some(10)
        );
        assert_eq!(opts.get("cache-secs").and_then(|v| v.as_u64()), Some(10));
    }

    #[test]
    fn high_quality_mode_uses_gpu_next_and_larger_cache() {
        let cfg = MpvLaunchConfig::high_quality();
        assert!(!cfg.low_memory_mode);
        let opts = cfg.to_mpv_options();
        assert_eq!(
            opts.get("vo").and_then(|v| v.as_str()),
            Some("gpu-next,gpu")
        );
        assert_eq!(
            opts.get("demuxer-max-bytes").and_then(|v| v.as_str()),
            Some("150MiB")
        );
        assert_eq!(
            opts.get("demuxer-max-back-bytes").and_then(|v| v.as_str()),
            Some("50MiB")
        );

        let partial: MpvLaunchConfig =
            serde_json::from_str(r#"{"low_memory_mode":false}"#).expect("high quality flag");
        assert_eq!(
            partial.to_mpv_options().get("vo").and_then(|v| v.as_str()),
            Some("gpu-next,gpu")
        );
    }

    #[test]
    fn config_roundtrips_json_and_applies_defaults() {
        let cfg = MpvLaunchConfig::default();
        let json = serde_json::to_string(&cfg).expect("serialize config");
        let parsed: MpvLaunchConfig = serde_json::from_str(&json).expect("deserialize config");
        assert_eq!(parsed, cfg);

        let partial: MpvLaunchConfig =
            serde_json::from_str(r#"{"hwdec":"no"}"#).expect("partial config");
        assert!(partial.low_memory_mode);
        assert_eq!(partial.hwdec, "no");
        assert_eq!(partial.vo, "gpu");
        assert_eq!(partial.volume_max, 200);
    }

    #[test]
    fn desktop_default_and_large_file_buffer_auto_bump() {
        use super::LARGE_FILE_BUFFER_THRESHOLD_BYTES;

        let desktop = MpvLaunchConfig::desktop_default();
        assert_eq!(desktop.demuxer_max_bytes, "64MiB");
        assert_eq!(desktop.cache_secs, 20);

        let small = desktop.clone().with_large_file_buffer(Some(4 * 1024 * 1024 * 1024));
        assert_eq!(small.demuxer_max_bytes, "64MiB");
        assert_eq!(small.cache_secs, 20);

        let remux = desktop.clone().with_large_file_buffer(Some(LARGE_FILE_BUFFER_THRESHOLD_BYTES));
        assert_eq!(remux.demuxer_max_bytes, "150MiB");
        assert_eq!(remux.demuxer_max_back_bytes, "50MiB");
        assert_eq!(remux.demuxer_readahead_secs, 30);
        assert_eq!(remux.cache_secs, 30);
        let opts = remux.to_mpv_options();
        assert_eq!(opts.get("cache-pause-wait").and_then(|v| v.as_u64()), Some(1));

        // External loopback proxy (veloce-4k) or in-process /proxy/ shrinks mpv to 24/8 MiB.
        let (max_b, back_b, ra, cs) = desktop.runtime_buffer_properties(
            "http://127.0.0.1:7000/play/abc123",
            Some(90 * 1024 * 1024 * 1024),
            false,
        );
        assert_eq!((max_b, back_b, ra, cs), ("24MiB", "8MiB", 10, 10));

        // Loopback P2P bridge (>= 10 GiB) keeps 150/50 MiB buffer.
        let (max_p, back_p, ra_p, cs_p) = desktop.runtime_buffer_properties(
            "http://127.0.0.1:54321/stream/sess1",
            Some(90 * 1024 * 1024 * 1024),
            true,
        );
        assert_eq!((max_p, back_p, ra_p, cs_p), ("150MiB", "50MiB", 30, 30));

        // Unproxied remote HTTP (>= 10 GiB) also bumps to 150/50 MiB.
        let (max_r, back_r, ra_r, cs_r) = desktop.runtime_buffer_properties(
            "https://cdn.example.com/movie.mkv",
            Some(90 * 1024 * 1024 * 1024),
            false,
        );
        assert_eq!((max_r, back_r, ra_r, cs_r), ("150MiB", "50MiB", 30, 30));
    }

    #[test]
    fn generates_low_memory_balanced_high_quality_and_software_profiles() {
        use super::{GraphicsProfile, HwdecMode};

        let low = MpvLaunchConfig::from_profile(GraphicsProfile::LowMemory, HwdecMode::AutoSafe);
        let low_opts = low.to_mpv_options();
        assert_eq!(low_opts.get("vo").and_then(|v| v.as_str()), Some("gpu"));
        assert_eq!(low_opts.get("hwdec").and_then(|v| v.as_str()), Some("auto-safe"));
        assert_eq!(
            low_opts.get("demuxer-max-bytes").and_then(|v| v.as_str()),
            Some("32MiB")
        );
        assert_eq!(
            low_opts.get("fbo-format").and_then(|v| v.as_str()),
            Some("rgb10_a2")
        );
        assert_eq!(
            low_opts.get("dither-depth").and_then(|v| v.as_str()),
            Some("no")
        );

        let bal = MpvLaunchConfig::from_profile(GraphicsProfile::Balanced, HwdecMode::AutoSafe);
        let bal_opts = bal.to_mpv_options();
        assert_eq!(bal_opts.get("vo").and_then(|v| v.as_str()), Some("gpu"));
        assert_eq!(bal_opts.get("gpu-api").and_then(|v| v.as_str()), Some("d3d11"));
        assert_eq!(
            bal_opts.get("demuxer-max-bytes").and_then(|v| v.as_str()),
            Some("64MiB")
        );
        assert_eq!(
            bal_opts.get("demuxer-max-back-bytes").and_then(|v| v.as_str()),
            Some("16MiB")
        );
        assert_eq!(bal_opts.get("scale").and_then(|v| v.as_str()), Some("spline36"));
        assert_eq!(bal_opts.get("dscale").and_then(|v| v.as_str()), Some("mitchell"));
        assert_eq!(bal_opts.get("cscale").and_then(|v| v.as_str()), Some("bilinear"));
        assert_eq!(
            bal_opts.get("linear-downscaling").and_then(|v| v.as_str()),
            Some("yes")
        );
        assert_eq!(
            bal_opts.get("hwdec-extra-frames").and_then(|v| v.as_u64()),
            Some(4)
        );
        assert_eq!(
            bal_opts.get("fbo-format").and_then(|v| v.as_str()),
            Some("auto")
        );
        assert_eq!(
            bal_opts.get("dither-depth").and_then(|v| v.as_str()),
            Some("auto")
        );
        assert_eq!(
            bal_opts.get("hdr-compute-peak").and_then(|v| v.as_str()),
            Some("auto")
        );

        let hq = MpvLaunchConfig::from_profile(GraphicsProfile::HighQuality, HwdecMode::Software);
        let hq_opts = hq.to_mpv_options();
        assert_eq!(
            hq_opts.get("vo").and_then(|v| v.as_str()),
            Some("gpu-next,gpu")
        );
        assert_eq!(hq_opts.get("hwdec").and_then(|v| v.as_str()), Some("no"));
        assert_eq!(
            hq_opts.get("demuxer-max-bytes").and_then(|v| v.as_str()),
            Some("150MiB")
        );

        let fallback = MpvLaunchConfig::from_profile(GraphicsProfile::HighQuality, HwdecMode::AutoSafe)
            .with_software_fallback();
        let fb_opts = fallback.to_mpv_options();
        assert_eq!(fb_opts.get("vo").and_then(|v| v.as_str()), Some("gpu"));
        assert_eq!(fb_opts.get("hwdec").and_then(|v| v.as_str()), Some("no"));
    }

    #[test]
    fn maps_dv7_and_rtx_options_when_enabled() {
        let cfg = MpvLaunchConfig {
            map_dv7_to_hevc: true,
            nvidia_rtx_super_resolution_enabled: true,
            nvidia_rtx_hdr_enabled: true,
            ..MpvLaunchConfig::default()
        };
        let opts = cfg.to_mpv_options();
        assert_eq!(opts.get("vo").and_then(|v| v.as_str()), Some("gpu-next,gpu"));
        assert_eq!(
            opts.get("target-colorspace-hint").and_then(|v| v.as_str()),
            Some("yes")
        );
        #[cfg(target_os = "windows")]
        {
            assert_eq!(opts.get("hwdec").and_then(|v| v.as_str()), Some("d3d11va"));
            assert_eq!(
                opts.get("d3d11-adapter").and_then(|v| v.as_str()),
                Some("NVIDIA")
            );
            assert!(opts
                .get("vf")
                .and_then(|v| v.as_str())
                .unwrap()
                .contains("nvidia-true-hdr"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert!(!opts.contains_key("d3d11-adapter"));
            assert!(!opts.contains_key("vf"));
        }
    }
}
