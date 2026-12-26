//! Flutter `PcEngineSettings` preferences. Only fields that have a confirmed
//! consumer are editable; the remaining source rows stay explicitly
//! unsupported in the UI instead of storing inert values.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PcEngineSettings {
    pub launch_path: String,
    pub language: String,
    pub environment: String,
    pub launch_arguments: String,
    pub auto_orientation: bool,
    pub desktop_width: i32,
    pub desktop_height: i32,
    pub direct_x_mode: String,
    pub dxvk_version: String,
    pub vkd3d_version: String,
    pub fps_limit: i32,
    pub backup_path: String,
    pub last_backup_iso: Option<String>,
    pub component_states: BTreeMap<String, String>,
    pub wine_debug_channels: String,
    pub preset: String,
}

impl Default for PcEngineSettings {
    fn default() -> Self {
        Self {
            launch_path: String::new(),
            language: "system".into(),
            environment: String::new(),
            launch_arguments: String::new(),
            auto_orientation: true,
            desktop_width: 1280,
            desktop_height: 720,
            direct_x_mode: "wined3d".into(),
            dxvk_version: "default".into(),
            vkd3d_version: "default".into(),
            fps_limit: 0,
            backup_path: String::new(),
            last_backup_iso: None,
            component_states: BTreeMap::new(),
            wine_debug_channels: String::new(),
            preset: "balanced".into(),
        }
    }
}

impl PcEngineSettings {
    pub fn normalize(&mut self) {
        if !matches!(
            self.language.as_str(),
            "system" | "zh_CN" | "ja_JP" | "en_US"
        ) {
            self.language = "system".into();
        }
        self.desktop_width = self.desktop_width.clamp(320, 7680);
        self.desktop_height = self.desktop_height.clamp(240, 4320);
        if !matches!(self.direct_x_mode.as_str(), "wined3d" | "dxvk" | "vkd3d") {
            self.direct_x_mode = "wined3d".into();
        }
        if !matches!(self.dxvk_version.as_str(), "default" | "2.6.2" | "3.0.1") {
            self.dxvk_version = "default".into();
        }
        if !matches!(self.vkd3d_version.as_str(), "default" | "2.14.1" | "3.0.1") {
            self.vkd3d_version = "default".into();
        }
        self.fps_limit = self.fps_limit.clamp(0, 360);
        if self.direct_x_mode == "wined3d" {
            self.fps_limit = 0;
        }
        if !matches!(
            self.preset.as_str(),
            "balanced" | "compatibility" | "performance" | "battery_saver"
        ) {
            self.preset = "balanced".into();
        }
        for state in self.component_states.values_mut() {
            if !matches!(state.as_str(), "missing" | "desired" | "installed") {
                *state = "missing".into();
            }
        }
    }

    pub fn resolution_label(&self) -> String {
        format!("{}×{} · 96 dpi", self.desktop_width, self.desktop_height)
    }

    pub fn resolution_value(&self) -> String {
        format!("{}x{}", self.desktop_width, self.desktop_height)
    }

    pub fn performance_summary(&self) -> String {
        let limit = self.effective_fps_limit();
        let frame = if limit == 0 {
            "不限帧".to_owned()
        } else {
            format!("{limit} FPS")
        };
        format!("{} · WineAndroid 系统驱动 · {frame}", self.direct_x_mode)
    }

    pub fn effective_fps_limit(&self) -> i32 {
        if matches!(self.direct_x_mode.as_str(), "dxvk" | "vkd3d") {
            self.fps_limit
        } else {
            0
        }
    }

    pub fn environment_map(&self) -> BTreeMap<String, String> {
        let mut result = BTreeMap::new();
        for raw_line in self.environment.split(['\r', '\n']) {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim();
            if valid_env_key(key) && !value.contains('\0') {
                result.insert(key.into(), value.into());
                if result.len() >= 64 {
                    break;
                }
            }
        }
        if !self.wine_debug_channels.trim().is_empty() {
            result.insert("WINEDEBUG".into(), self.wine_debug_channels.trim().into());
        }
        if self.language != "system" {
            result.insert("LANG".into(), format!("{}.UTF-8", self.language));
            result.insert("LC_ALL".into(), format!("{}.UTF-8", self.language));
        }
        result
    }

    pub fn apply_preset(&mut self, preset: &str) -> bool {
        if !matches!(
            preset,
            "balanced" | "compatibility" | "performance" | "battery_saver"
        ) {
            return false;
        }
        self.preset = preset.into();
        match preset {
            "performance" => {
                self.direct_x_mode = "dxvk".into();
                self.fps_limit = 120;
            }
            "compatibility" => {
                self.direct_x_mode = "wined3d".into();
                self.fps_limit = 0;
            }
            _ => {
                self.direct_x_mode = "wined3d".into();
                self.fps_limit = 0;
            }
        }
        self.normalize();
        true
    }
}

pub fn valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    chars
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

pub fn parse_launch_arguments(source: &str) -> Result<Vec<String>, &'static str> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut quote = '\0';
    let mut token_started = false;
    let mut characters = source.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\\' {
            let next = characters.peek().copied();
            if matches!(next, Some('\\' | '"' | '\'')) {
                current.push(characters.next().unwrap_or('\\'));
            } else {
                current.push(character);
            }
            token_started = true;
            continue;
        }
        if character == '"' || character == '\'' {
            if !quoted {
                quoted = true;
                quote = character;
                token_started = true;
                continue;
            }
            if quote == character {
                quoted = false;
                continue;
            }
        }
        if !quoted && character.is_whitespace() {
            if token_started {
                result.push(std::mem::take(&mut current));
                token_started = false;
            }
            continue;
        }
        current.push(character);
        token_started = true;
    }
    if quoted {
        return Err("启动参数包含未闭合的引号");
    }
    if token_started {
        result.push(current);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_presets_and_launch_argument_rules_match_source() {
        let mut settings = PcEngineSettings {
            language: "zh_CN".into(),
            environment: "FOO=bar\n# comment\nBAD-KEY=x\nHAS_NULL=a\0b\n\nOK=2".into(),
            wine_debug_channels: "+seh".into(),
            ..PcEngineSettings::default()
        };
        let env = settings.environment_map();
        assert_eq!(env.get("FOO").map(String::as_str), Some("bar"));
        assert_eq!(env.get("OK").map(String::as_str), Some("2"));
        assert!(!env.contains_key("BAD-KEY"));
        assert!(!env.contains_key("HAS_NULL"));
        assert_eq!(env.get("LANG").map(String::as_str), Some("zh_CN.UTF-8"));
        assert_eq!(env.get("WINEDEBUG").map(String::as_str), Some("+seh"));
        assert!(settings.apply_preset("performance"));
        assert_eq!(settings.direct_x_mode, "dxvk");
        assert_eq!(settings.effective_fps_limit(), 120);
        settings.apply_preset("compatibility");
        assert_eq!(settings.effective_fps_limit(), 0);
        assert_eq!(
            parse_launch_arguments(r#"--window "two words" 'x y'"#).unwrap(),
            ["--window", "two words", "x y"]
        );
        assert!(parse_launch_arguments(r#""unclosed"#).is_err());
    }
}
