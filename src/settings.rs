//! Built-in defaults, and reading settings.toml. Fails with a clear message if anything is wrong.

use serde::Deserialize;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Colors {
    pub wash: String,
    pub line: String,
    pub label: String,
    pub highlight: String,
    pub wash_opacity: f64,
    pub draw_opacity: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub hotkeys: Vec<String>,
    pub hotkey_vks: Vec<u32>,
    pub log: bool,
    pub colors: Colors,
}

// What the file may contain. Every key is optional; unknown keys are an error.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSettings {
    hotkeys: Option<Vec<String>>,
    log: Option<bool>,
    colors: Option<RawColors>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawColors {
    wash: Option<String>,
    line: Option<String>,
    label: Option<String>,
    highlight: Option<String>,
    wash_opacity: Option<f64>,
    draw_opacity: Option<f64>,
}

/// The Windows virtual-key code for a key name. Names are the pynput Key names.
pub fn vk_code(name: &str) -> Option<u32> {
    match name {
        "alt_l" => Some(0xA4),
        "alt_r" => Some(0xA5),
        "ctrl_l" => Some(0xA2),
        "ctrl_r" => Some(0xA3),
        "shift_l" => Some(0xA0),
        "shift_r" => Some(0xA1),
        "cmd_l" => Some(0x5B),
        "cmd_r" => Some(0x5C),
        "menu" => Some(0x5D),
        "caps_lock" => Some(0x14),
        "scroll_lock" => Some(0x91),
        "pause" => Some(0x13),
        "insert" => Some(0x2D),
        "f1" => Some(0x70),
        "f2" => Some(0x71),
        "f3" => Some(0x72),
        "f4" => Some(0x73),
        "f5" => Some(0x74),
        "f6" => Some(0x75),
        "f7" => Some(0x76),
        "f8" => Some(0x77),
        "f9" => Some(0x78),
        "f10" => Some(0x79),
        "f11" => Some(0x7A),
        "f12" => Some(0x7B),
        _ => None,
    }
}

pub fn default_colors() -> Colors {
    Colors {
        wash: "#ffffff".to_string(),
        line: "#c8c8c8".to_string(),
        label: "#d8d8d8".to_string(),
        highlight: "#4da3ff".to_string(),
        wash_opacity: 0.12,
        draw_opacity: 0.6,
    }
}

pub fn default_settings() -> Settings {
    Settings {
        hotkeys: vec!["alt_r".to_string()],
        hotkey_vks: vec![0xA5],
        log: false,
        colors: default_colors(),
    }
}

fn read_color(name: &str, value: &str) -> Result<String, String> {
    let digits = value.strip_prefix('#').unwrap_or("");
    let looks_right = digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit());
    if !looks_right {
        return Err(format!(
            "settings.toml: colors.{name} must look like #rrggbb, got {value:?}"
        ));
    }
    Ok(value.to_string())
}

fn read_opacity(name: &str, value: f64) -> Result<f64, String> {
    if !(0.0..=1.0).contains(&value) {
        return Err(format!(
            "settings.toml: colors.{name} must be from 0 to 1, got {value}"
        ));
    }
    Ok(value)
}

fn read_hotkeys(names: &[String]) -> Result<Vec<u32>, String> {
    if names.is_empty() {
        return Err("settings.toml: hotkeys must be a list with at least one key".to_string());
    }
    let mut codes = Vec::new();
    for name in names {
        match vk_code(name) {
            Some(code) => codes.push(code),
            None => {
                return Err(format!(
                    "settings.toml: hotkey '{name}' is not a known key name"
                ))
            }
        }
    }
    Ok(codes)
}

fn read_colors(raw: RawColors) -> Result<Colors, String> {
    let defaults = default_colors();
    Ok(Colors {
        wash: read_color("wash", &raw.wash.unwrap_or(defaults.wash))?,
        line: read_color("line", &raw.line.unwrap_or(defaults.line))?,
        label: read_color("label", &raw.label.unwrap_or(defaults.label))?,
        highlight: read_color("highlight", &raw.highlight.unwrap_or(defaults.highlight))?,
        wash_opacity: read_opacity(
            "wash_opacity",
            raw.wash_opacity.unwrap_or(defaults.wash_opacity),
        )?,
        draw_opacity: read_opacity(
            "draw_opacity",
            raw.draw_opacity.unwrap_or(defaults.draw_opacity),
        )?,
    })
}

/// Read settings from toml text. Missing keys take the defaults.
pub fn parse_settings(text: &str) -> Result<Settings, String> {
    let raw: RawSettings =
        toml::from_str(text).map_err(|error| format!("settings.toml: {error}"))?;
    let defaults = default_settings();
    let hotkeys = raw.hotkeys.unwrap_or(defaults.hotkeys);
    let hotkey_vks = read_hotkeys(&hotkeys)?;
    let colors = match raw.colors {
        Some(raw_colors) => read_colors(raw_colors)?,
        None => defaults.colors,
    };
    Ok(Settings {
        hotkeys,
        hotkey_vks,
        log: raw.log.unwrap_or(defaults.log),
        colors,
    })
}

/// If the file does not exist, the defaults. If it exists, it must be right.
pub fn load_settings(path: &Path) -> Result<Settings, String> {
    if !path.exists() {
        return Ok(default_settings());
    }
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("settings.toml: cannot read {}: {error}", path.display()))?;
    parse_settings(&text)
}
