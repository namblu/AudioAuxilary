//! Persistent application settings.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{APP_SLUG, DEFAULT_PORT};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    #[default]
    System,
    Microphone,
}

impl SourceKind {
    pub fn label(self) -> &'static str {
        match self {
            SourceKind::System => "System Audio",
            SourceKind::Microphone => "Microphone",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            SourceKind::System => "system",
            SourceKind::Microphone => "microphone",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            SourceKind::System => "\u{1F50A}",
            SourceKind::Microphone => "\u{1F3A4}",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// HTTP + WebSocket port.
    pub port: u16,
    /// Opus target bitrate in kilobits per second.
    pub bitrate_kbps: u32,
    /// What to capture.
    pub source: SourceKind,
    /// Endpoint ID. `None` follows the current Windows default device.
    pub device_id: Option<String>,
    /// Advertise the server on the local network with mDNS.
    pub mdns: bool,
    /// Also speak the original PCstream Android app's UDP protocol
    /// (announce on 4052, raw PCM out on 4051, NEXT/PREV commands on 4053).
    pub legacy_udp: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            bitrate_kbps: 128,
            source: SourceKind::System,
            device_id: None,
            mdns: true,
            legacy_udp: false,
        }
    }
}

impl Settings {
    /// Clamp values into ranges the engine can cope with.
    pub fn sanitized(mut self) -> Self {
        if self.port == 0 {
            self.port = DEFAULT_PORT;
        }
        self.bitrate_kbps = self.bitrate_kbps.clamp(16, 256);
        self
    }
}

pub fn config_dir() -> Option<PathBuf> {
    if let Ok(appdata) = std::env::var("APPDATA") {
        return Some(PathBuf::from(appdata).join("AudioAuxilary"));
    }
    if let Ok(home) = std::env::var("HOME") {
        return Some(PathBuf::from(home).join(".config").join(APP_SLUG));
    }
    None
}

pub fn config_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("config.json"))
}

pub fn load_settings() -> Settings {
    let Some(path) = config_path() else {
        return Settings::default();
    };
    let Ok(text) = fs::read_to_string(path) else {
        return Settings::default();
    };
    serde_json::from_str::<Settings>(&text)
        .map(Settings::sanitized)
        .unwrap_or_default()
}

pub fn save_settings(settings: &Settings) -> Result<(), String> {
    let Some(path) = config_path() else {
        return Err("could not resolve a config directory".into());
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("could not create config folder: {e}"))?;
    }
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(&path, text).map_err(|e| format!("could not write config: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sensible() {
        let s = Settings::default();
        assert_eq!(s.port, 8765);
        assert_eq!(s.bitrate_kbps, 128);
        assert_eq!(s.source, SourceKind::System);
        assert!(!s.legacy_udp, "legacy UDP bridge stays opt-in");
    }

    #[test]
    fn older_configs_without_bridge_flag_still_load() {
        let legacy_json =
            r#"{"port":8765,"bitrate_kbps":160,"source":"system","device_id":null,"mdns":true}"#;
        let parsed: Settings = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(parsed.bitrate_kbps, 160);
        assert!(!parsed.legacy_udp);
    }

    #[test]
    fn sanitize_clamps_values() {
        let s = Settings {
            port: 0,
            bitrate_kbps: 999,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.port, DEFAULT_PORT);
        assert_eq!(s.bitrate_kbps, 256);
    }
}
