//! libmpv launch configuration matching Nuvio desktop playback defaults.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Serializable libmpv startup options applied before `mpv_initialize`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MpvLaunchConfig {
    pub osc: String,
    pub keep_open: String,
    pub sub_ass_override: String,
    pub vo: String,
    pub hwdec: String,
    pub tone_mapping: String,
    pub volume_max: u16,
    pub demuxer_max_bytes: String,
    pub demuxer_max_back_bytes: String,
    pub demuxer_seekable_cache: String,
}

impl Default for MpvLaunchConfig {
    fn default() -> Self {
        Self {
            osc: "no".to_string(),
            keep_open: "yes".to_string(),
            sub_ass_override: "no".to_string(),
            vo: "gpu-next,gpu".to_string(),
            hwdec: "auto-safe".to_string(),
            tone_mapping: "bt.2390".to_string(),
            volume_max: 200,
            demuxer_max_bytes: "150MiB".to_string(),
            demuxer_max_back_bytes: "50MiB".to_string(),
            demuxer_seekable_cache: "yes".to_string(),
        }
    }
}

impl MpvLaunchConfig {
    /// Converts configuration fields to mpv kebab-case initial option pairs.
    pub fn to_mpv_options(&self) -> BTreeMap<String, Value> {
        let mut opts = BTreeMap::new();
        opts.insert("osc".to_string(), json!(self.osc));
        opts.insert("keep-open".to_string(), json!(self.keep_open));
        opts.insert("sub-ass-override".to_string(), json!(self.sub_ass_override));
        opts.insert("vo".to_string(), json!(self.vo));
        opts.insert("hwdec".to_string(), json!(self.hwdec));
        opts.insert("tone-mapping".to_string(), json!(self.tone_mapping));
        opts.insert("volume-max".to_string(), json!(self.volume_max));
        opts.insert("demuxer-max-bytes".to_string(), json!(self.demuxer_max_bytes));
        opts.insert(
            "demuxer-max-back-bytes".to_string(),
            json!(self.demuxer_max_back_bytes),
        );
        opts.insert(
            "demuxer-seekable-cache".to_string(),
            json!(self.demuxer_seekable_cache),
        );
        opts
    }
}

#[cfg(test)]
mod tests {
    use super::MpvLaunchConfig;

    #[test]
    fn default_config_matches_spec_values() {
        let cfg = MpvLaunchConfig::default();
        assert_eq!(cfg.osc, "no");
        assert_eq!(cfg.keep_open, "yes");
        assert_eq!(cfg.sub_ass_override, "no");
        assert_eq!(cfg.vo, "gpu-next,gpu");
        assert_eq!(cfg.hwdec, "auto-safe");
        assert_eq!(cfg.tone_mapping, "bt.2390");
        assert_eq!(cfg.volume_max, 200);
        assert_eq!(cfg.demuxer_max_bytes, "150MiB");
        assert_eq!(cfg.demuxer_max_back_bytes, "50MiB");
        assert_eq!(cfg.demuxer_seekable_cache, "yes");

        let opts = cfg.to_mpv_options();
        assert_eq!(opts.get("keep-open").and_then(|v| v.as_str()), Some("yes"));
        assert_eq!(opts.get("volume-max").and_then(|v| v.as_u64()), Some(200));
    }

    #[test]
    fn config_roundtrips_json_and_applies_defaults() {
        let cfg = MpvLaunchConfig::default();
        let json = serde_json::to_string(&cfg).expect("serialize config");
        let parsed: MpvLaunchConfig = serde_json::from_str(&json).expect("deserialize config");
        assert_eq!(parsed, cfg);

        let partial: MpvLaunchConfig =
            serde_json::from_str(r#"{"hwdec":"no"}"#).expect("partial config");
        assert_eq!(partial.hwdec, "no");
        assert_eq!(partial.vo, "gpu-next,gpu");
        assert_eq!(partial.volume_max, 200);
    }
}
