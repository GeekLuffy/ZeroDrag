use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Pure-JSON user configuration loaded from `%APPDATA%\ZeroDrag\config.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct UserConfig {
    pub fast_path_enabled: bool,
    pub vad_rms_threshold: f32,
    pub barge_in_speech_ms: u32,
    pub post_action_cooldown_ms: u64,
    pub max_agent_steps: usize,
    pub step_delay_ms: u64,
    pub custom_aliases: BTreeMap<String, String>,
    pub live_voice_enabled: bool,
    pub live_model: String,
}

impl Default for UserConfig {
    fn default() -> Self {
        Self {
            fast_path_enabled: true,
            vad_rms_threshold: 0.025,
            barge_in_speech_ms: 450,
            post_action_cooldown_ms: 650,
            max_agent_steps: 20,
            step_delay_ms: 180,
            custom_aliases: BTreeMap::new(),
            live_voice_enabled: false,
            live_model: "gemini-live-duplex-1".to_string(),
        }
    }
}

/// Returns `%APPDATA%\ZeroDrag\config.json` when `APPDATA` is set and non-empty.
pub fn default_config_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    if appdata.is_empty() {
        return None;
    }
    Some(PathBuf::from(appdata).join("ZeroDrag").join("config.json"))
}

/// Loads `UserConfig` from `path`, falling back cleanly to `UserConfig::default()`
/// if the file is missing, unreadable, or contains malformed JSON.
pub fn load_config_from(path: &Path) -> UserConfig {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return UserConfig::default();
    };
    serde_json::from_str::<UserConfig>(&raw).unwrap_or_default()
}

/// Loads `UserConfig` from `default_config_path()`, or returns defaults if unavailable.
pub fn load_user_config() -> UserConfig {
    match default_config_path() {
        Some(path) => load_config_from(&path),
        None => UserConfig::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "zerodrag_config_test_{label}_{}_{nanos}.json",
            std::process::id()
        ))
    }

    #[test]
    fn defaults_match_expected_values() {
        let cfg = UserConfig::default();
        assert!(cfg.fast_path_enabled);
        assert!((cfg.vad_rms_threshold - 0.025).abs() < f32::EPSILON);
        assert_eq!(cfg.barge_in_speech_ms, 450);
        assert_eq!(cfg.post_action_cooldown_ms, 650);
        assert_eq!(cfg.max_agent_steps, 20);
        assert_eq!(cfg.step_delay_ms, 180);
        assert!(cfg.custom_aliases.is_empty());
        assert!(!cfg.live_voice_enabled);
        assert_eq!(cfg.live_model, "gemini-live-duplex-1");
    }

    #[test]
    fn partial_json_merges_with_defaults() {
        let path = unique_temp_path("partial");
        let raw = r#"{
            "fast_path_enabled": false,
            "max_agent_steps": 10,
            "custom_aliases": {
                "mail": "open outlook"
            }
        }"#;
        std::fs::write(&path, raw).expect("write partial config");

        let cfg = load_config_from(&path);
        let _ = std::fs::remove_file(&path);

        assert!(!cfg.fast_path_enabled);
        assert_eq!(cfg.max_agent_steps, 10);
        assert_eq!(
            cfg.custom_aliases.get("mail").map(String::as_str),
            Some("open outlook")
        );
        // Unspecified fields retain defaults.
        assert!((cfg.vad_rms_threshold - 0.025).abs() < f32::EPSILON);
        assert_eq!(cfg.barge_in_speech_ms, 450);
        assert_eq!(cfg.post_action_cooldown_ms, 650);
        assert_eq!(cfg.step_delay_ms, 180);
        assert!(!cfg.live_voice_enabled);
        assert_eq!(cfg.live_model, "gemini-live-duplex-1");
    }

    #[test]
    fn malformed_json_falls_back_to_default() {
        let path = unique_temp_path("malformed");
        std::fs::write(&path, "{ not valid json :::").expect("write malformed config");

        let cfg = load_config_from(&path);
        let _ = std::fs::remove_file(&path);

        assert_eq!(cfg, UserConfig::default());
    }

    #[test]
    fn missing_file_falls_back_to_default() {
        let path = unique_temp_path("missing");
        let _ = std::fs::remove_file(&path);

        assert_eq!(load_config_from(&path), UserConfig::default());
    }
}
