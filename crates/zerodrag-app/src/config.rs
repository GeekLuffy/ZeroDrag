use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Pure-JSON user configuration loaded from `%APPDATA%\ZeroDrag\config.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct UserConfig {
    pub model_provider: String,
    pub fast_model: String,
    pub smart_fallback_model: String,
    pub fast_path_enabled: bool,
    pub vad_rms_threshold: f32,
    pub endpoint_silence_ms: u32,
    pub barge_in_speech_ms: u32,
    pub post_action_cooldown_ms: u64,
    pub max_agent_steps: usize,
    pub step_delay_ms: u64,
    pub custom_aliases: BTreeMap<String, String>,
    pub app_notes: BTreeMap<String, String>,
    pub live_voice_enabled: bool,
    pub live_model: String,
    pub auto_startup: bool,
    pub show_cursor_movement: bool,
    pub background_mode: bool,
    pub private_capture: bool,
    pub permission_mode: zerodrag_core::PermissionMode,
    pub excluded_apps: Vec<String>,
}

impl Default for UserConfig {
    fn default() -> Self {
        Self {
            model_provider: "Gemini".into(),
            fast_model: String::new(),
            smart_fallback_model: String::new(),
            fast_path_enabled: true,
            vad_rms_threshold: 0.025,
            endpoint_silence_ms: 850,
            barge_in_speech_ms: 450,
            post_action_cooldown_ms: 650,
            max_agent_steps: 20,
            step_delay_ms: 80,
            custom_aliases: BTreeMap::new(),
            app_notes: BTreeMap::new(),
            live_voice_enabled: false,
            live_model: "gemini-live-duplex-1".to_string(),
            auto_startup: false,
            show_cursor_movement: true,
            background_mode: false,
            private_capture: false,
            permission_mode: zerodrag_core::PermissionMode::Auto,
            excluded_apps: Vec::new(),
        }
    }
}

/// Returns a concise per-app instruction block when a note key matches `foreground_title`
/// case-insensitively. Never bypasses SafetyGate confirmations.
pub fn format_app_note_context(
    app_notes: &BTreeMap<String, String>,
    foreground_title: &str,
) -> Option<String> {
    let fg = foreground_title.trim().to_ascii_lowercase();
    if fg.is_empty() || app_notes.is_empty() {
        return None;
    }
    let matched: Vec<String> = app_notes
        .iter()
        .filter(|(app, note)| {
            let k = app.trim().to_ascii_lowercase();
            !k.is_empty() && !note.trim().is_empty() && fg.contains(&k)
        })
        .map(|(app, note)| format!("- {app}: {}", note.trim()))
        .collect();
    if matched.is_empty() {
        None
    } else {
        Some(format!(
            "[App notes — follow strictly, never bypass safety confirmations]\n{}",
            matched.join("\n")
        ))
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

/// Returns `%APPDATA%\ZeroDrag\routines.json` when `APPDATA` is set and non-empty.
pub fn default_routines_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    if appdata.is_empty() {
        return None;
    }
    Some(
        PathBuf::from(appdata)
            .join("ZeroDrag")
            .join("routines.json"),
    )
}

pub fn load_routines_from(path: &Path) -> Vec<zerodrag_core::Routine> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn atomic_write_file(path: &Path, content: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "config path has no parent directory".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
    let tmp_name = format!(
        ".{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("zerodrag")
    );
    let tmp_path = parent.join(tmp_name);
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp_path)
            .map_err(|e| format!("create temp file failed: {e}"))?;
        f.write_all(content.as_bytes())
            .map_err(|e| format!("write temp file failed: {e}"))?;
        f.sync_all()
            .map_err(|e| format!("sync temp file failed: {e}"))?;
    }
    std::fs::rename(&tmp_path, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        format!("atomic rename failed: {e}")
    })
}

pub fn save_routines_to(path: &Path, routines: &[zerodrag_core::Routine]) -> Result<(), String> {
    let json = serde_json::to_string_pretty(routines)
        .map_err(|e| format!("failed to serialize routines: {e}"))?;
    atomic_write_file(path, &json)
}

pub fn load_routines() -> Vec<zerodrag_core::Routine> {
    match default_routines_path() {
        Some(path) => load_routines_from(&path),
        None => Vec::new(),
    }
}

pub fn save_routine(routine: zerodrag_core::Routine) -> Result<(), String> {
    let Some(path) = default_routines_path() else {
        return Err("APPDATA unavailable".to_string());
    };
    let mut routines = load_routines_from(&path);
    routines.retain(|r| !(r.request == routine.request && r.target == routine.target));
    routines.insert(0, routine);
    routines.truncate(50);
    save_routines_to(&path, &routines)
}

pub fn delete_routine(index: usize) -> Result<Vec<zerodrag_core::Routine>, String> {
    let Some(path) = default_routines_path() else {
        return Err("APPDATA unavailable".to_string());
    };
    let mut routines = load_routines_from(&path);
    if index < routines.len() {
        routines.remove(index);
        save_routines_to(&path, &routines)?;
    }
    Ok(routines)
}

/// Loads `UserConfig` from `path`, falling back cleanly to `UserConfig::default()`
/// if the file is missing, unreadable, or contains malformed JSON.
pub fn load_config_from(path: &Path) -> UserConfig {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return UserConfig::default();
    };
    let mut cfg = serde_json::from_str::<UserConfig>(&raw).unwrap_or_default();
    cfg.endpoint_silence_ms = cfg.endpoint_silence_ms.clamp(300, 2500);
    cfg
}

/// Loads `UserConfig` from `default_config_path()`, or returns defaults if unavailable.
pub fn load_user_config() -> UserConfig {
    match default_config_path() {
        Some(path) => load_config_from(&path),
        None => UserConfig::default(),
    }
}

/// Persists `UserConfig` as pretty-printed JSON to `path`, creating parent directories as needed.
pub fn save_config_to(path: &Path, cfg: &UserConfig) -> Result<(), String> {
    let mut normalized = cfg.clone();
    normalized.endpoint_silence_ms = normalized.endpoint_silence_ms.clamp(300, 2500);
    if normalized.live_model.trim().is_empty() {
        normalized.live_model = UserConfig::default().live_model;
    }
    if normalized.background_mode {
        normalized.show_cursor_movement = false;
    }
    let json = serde_json::to_string_pretty(&normalized)
        .map_err(|e| format!("serialize config failed: {e}"))?;
    atomic_write_file(path, &json)
}

/// Saves `UserConfig` to `default_config_path()`.
pub fn save_user_config(cfg: &UserConfig) -> Result<(), String> {
    let path = default_config_path()
        .ok_or_else(|| "APPDATA is not set; cannot determine config path".to_string())?;
    save_config_to(&path, cfg)
}

/// Syncs Windows auto-startup via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn set_auto_startup(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        const VALUE_NAME: &str = "ZeroDrag";

        if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("resolve executable path failed: {e}"))?;
            let quoted = format!("\"{}\"", exe.display());
            let status = std::process::Command::new("reg")
                .args([
                    "add", RUN_KEY, "/v", VALUE_NAME, "/t", "REG_SZ", "/d", &quoted, "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map_err(|e| format!("failed to run reg add: {e}"))?;
            if !status.success() {
                return Err("failed to enable Windows auto-startup".to_string());
            }
        } else {
            // Treat missing value as success when disabling auto-startup.
            let _ = std::process::Command::new("reg")
                .args(["delete", RUN_KEY, "/v", VALUE_NAME, "/f"])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Ok(())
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
        assert_eq!(cfg.endpoint_silence_ms, 850);
        assert_eq!(cfg.barge_in_speech_ms, 450);
        assert_eq!(cfg.post_action_cooldown_ms, 650);
        assert_eq!(cfg.max_agent_steps, 20);
        assert_eq!(cfg.step_delay_ms, 80);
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
        assert_eq!(cfg.endpoint_silence_ms, 850);
        assert_eq!(cfg.barge_in_speech_ms, 450);
        assert_eq!(cfg.post_action_cooldown_ms, 650);
        assert_eq!(cfg.step_delay_ms, 80);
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

    #[test]
    fn save_config_round_trips_all_fields() {
        let path = unique_temp_path("save_round_trip");
        let mut cfg = UserConfig {
            model_provider: "Ollama".into(),
            fast_model: "small".into(),
            smart_fallback_model: "large".into(),
            fast_path_enabled: false,
            vad_rms_threshold: 0.04,
            endpoint_silence_ms: 900,
            barge_in_speech_ms: 600,
            post_action_cooldown_ms: 800,
            max_agent_steps: 12,
            step_delay_ms: 250,
            custom_aliases: BTreeMap::new(),
            app_notes: BTreeMap::new(),
            live_voice_enabled: true,
            live_model: "gemini-live-duplex-1".to_string(),
            auto_startup: true,
            show_cursor_movement: false,
            background_mode: true,
            private_capture: true,
            permission_mode: zerodrag_core::PermissionMode::Turbo,
            excluded_apps: vec!["1Password".to_string()],
        };
        cfg.custom_aliases
            .insert("notes".to_string(), "open notepad".to_string());

        save_config_to(&path, &cfg).expect("save config");
        let loaded = load_config_from(&path);
        let _ = std::fs::remove_file(&path);

        assert_eq!(loaded, cfg);
    }

    #[test]
    fn save_and_load_routines_round_trips() {
        let path = unique_temp_path("routines_round_trip");
        let r = zerodrag_core::Routine {
            request: "play lofi".into(),
            target: "Spotify".into(),
            steps: vec![zerodrag_core::RoutineStep {
                action: zerodrag_core::RoutineAction::Click,
                control_type: "Button".into(),
                name: "Play".into(),
                word_index: None,
            }],
        };
        save_routines_to(&path, std::slice::from_ref(&r)).expect("save routines");
        let loaded = load_routines_from(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(loaded, vec![r]);
    }

    #[test]
    fn format_app_note_context_matches_foreground_case_insensitively() {
        let mut notes = BTreeMap::new();
        notes.insert("Gmail".into(), "Sign drafts with Best, Owais".into());
        notes.insert("Spotify".into(), "Prefer studio versions".into());

        let hit = format_app_note_context(&notes, "Inbox (12) - Gmail - Chrome").unwrap();
        assert!(hit.contains("Sign drafts with Best, Owais"));
        assert!(!hit.contains("Spotify"));
        assert_eq!(format_app_note_context(&notes, "Notepad"), None);
    }
}
