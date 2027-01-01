//! Subtitle styling configuration and libmpv property mapping (`docs/SPEC_NOTES.md` Section 3.2).

use serde::{Deserialize, Serialize};

pub const MIN_FONT_SIZE: u8 = 6;
pub const MAX_FONT_SIZE: u8 = 40;
pub const MIN_OUTLINE_WIDTH: f32 = 0.0;
pub const MAX_OUTLINE_WIDTH: f32 = 8.0;
pub const MIN_BOTTOM_OFFSET: u8 = 0;
pub const MAX_BOTTOM_OFFSET: u8 = 100;

/// Controls how libass overrides apply to ASS/SSA subtitle tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssOverrideMode {
    #[default]
    No,
    Scale,
    Force,
}

impl AssOverrideMode {
    pub const fn as_mpv_str(self) -> &'static str {
        match self {
            Self::No => "no",
            Self::Scale => "scale",
            Self::Force => "force",
        }
    }
}

/// User-configurable subtitle rendering preferences mapped to libmpv properties.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleStyle {
    pub font_size: u8,
    pub bold: bool,
    pub text_color: String,
    pub background_color: String,
    pub outline_color: String,
    pub outline_width: f32,
    pub bottom_offset: u8,
    pub strip_sdh: bool,
    pub ass_override: AssOverrideMode,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            font_size: 22,
            bold: false,
            text_color: "#FFFFFFFF".to_string(),
            background_color: "#00000000".to_string(),
            outline_color: "#FF000000".to_string(),
            outline_width: 2.0,
            bottom_offset: 10,
            strip_sdh: false,
            ass_override: AssOverrideMode::No,
        }
    }
}

impl SubtitleStyle {
    /// Converts this style to libmpv `(property_name, value)` pairs.
    pub fn to_mpv_properties(&self) -> Vec<(&'static str, String)> {
        let clamped_font = self.font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        let mpv_font_size = (u32::from(clamped_font) * 3).clamp(18, 120);
        let outline = if self.outline_width.is_finite() {
            self.outline_width.clamp(MIN_OUTLINE_WIDTH, MAX_OUTLINE_WIDTH)
        } else {
            2.0
        };
        let bottom = self.bottom_offset.clamp(MIN_BOTTOM_OFFSET, MAX_BOTTOM_OFFSET);
        let sub_pos = 100u8.saturating_sub(bottom);

        let bg_transparent = is_transparent_hex(&self.background_color);
        let border_style = if bg_transparent {
            "outline-and-shadow"
        } else {
            "background-box"
        };
        let back_color = if self.background_color.trim().eq_ignore_ascii_case("transparent") {
            "#00000000".to_string()
        } else {
            self.background_color.clone()
        };
        let sdh = if self.strip_sdh { "yes" } else { "no" };

        vec![
            ("sub-font-size", mpv_font_size.to_string()),
            ("sub-bold", if self.bold { "yes" } else { "no" }.to_string()),
            ("sub-color", self.text_color.clone()),
            ("sub-back-color", back_color),
            ("sub-border-style", border_style.to_string()),
            ("sub-outline-color", self.outline_color.clone()),
            ("sub-outline-size", format!("{outline:.2}")),
            ("sub-pos", sub_pos.to_string()),
            ("sub-filter-sdh", sdh.to_string()),
            ("sub-filter-sdh-harder", sdh.to_string()),
            ("sub-ass-override", self.ass_override.as_mpv_str().to_string()),
        ]
    }
}

fn is_transparent_hex(color: &str) -> bool {
    let trimmed = color.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        if hex.len() == 8 && hex.starts_with("00") {
            return true;
        }
    }
    trimmed.eq_ignore_ascii_case("transparent")
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{AssOverrideMode, SubtitleStyle};

    #[test]
    fn maps_default_subtitle_style_to_mpv_properties() {
        let style = SubtitleStyle::default();
        let props: HashMap<&str, String> = style.to_mpv_properties().into_iter().collect();

        assert_eq!(props.get("sub-font-size").map(String::as_str), Some("66"));
        assert_eq!(props.get("sub-bold").map(String::as_str), Some("no"));
        assert_eq!(props.get("sub-color").map(String::as_str), Some("#FFFFFFFF"));
        assert_eq!(
            props.get("sub-border-style").map(String::as_str),
            Some("outline-and-shadow")
        );
        assert_eq!(props.get("sub-outline-size").map(String::as_str), Some("2.00"));
        assert_eq!(props.get("sub-pos").map(String::as_str), Some("90"));
        assert_eq!(props.get("sub-filter-sdh").map(String::as_str), Some("no"));
        assert_eq!(props.get("sub-ass-override").map(String::as_str), Some("no"));
    }

    #[test]
    fn clamps_bounds_and_handles_opaque_background_and_ass_override() {
        let style = SubtitleStyle {
            font_size: 99,
            bold: true,
            text_color: "#FFFFD700".into(),
            background_color: "#80000000".into(),
            outline_color: "#FF000000".into(),
            outline_width: 20.0,
            bottom_offset: 150,
            strip_sdh: true,
            ass_override: AssOverrideMode::Force,
        };
        let props: HashMap<&str, String> = style.to_mpv_properties().into_iter().collect();

        assert_eq!(props.get("sub-font-size").map(String::as_str), Some("120"));
        assert_eq!(props.get("sub-bold").map(String::as_str), Some("yes"));
        assert_eq!(
            props.get("sub-border-style").map(String::as_str),
            Some("background-box")
        );
        assert_eq!(props.get("sub-outline-size").map(String::as_str), Some("8.00"));
        assert_eq!(props.get("sub-pos").map(String::as_str), Some("0"));
        assert_eq!(props.get("sub-filter-sdh").map(String::as_str), Some("yes"));
        assert_eq!(props.get("sub-ass-override").map(String::as_str), Some("force"));
    }

    #[test]
    fn maps_transparent_keyword_to_mpv_hex_alpha() {
        let style = SubtitleStyle {
            background_color: "transparent".into(),
            ..SubtitleStyle::default()
        };
        let props: HashMap<&str, String> = style.to_mpv_properties().into_iter().collect();
        assert_eq!(
            props.get("sub-back-color").map(String::as_str),
            Some("#00000000")
        );
        assert_eq!(
            props.get("sub-border-style").map(String::as_str),
            Some("outline-and-shadow")
        );
    }
}
