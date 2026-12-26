use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Pure-JSON user configuration loaded from `%APPDATA%\ZeroDrag\config.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct UserConfig {
    pub model_provider: String,
    #[serde(default, deserialize_with = "deserialize_endpoint")]
    pub base_url: Option<String>,
    pub fast_model: String,
    pub smart_fallback_model: String,
    pub fast_path_enabled: bool,
    pub vad_rms_threshold: f32,
    pub endpoint_silence_ms: u32,
    pub barge_in_speech_ms: u32,
    pub post_action_cooldown_ms: u64,
    pub max_agent_steps: usize,
    pub step_delay_ms: u64,
    /// Idle LLM timeout in seconds (`0` = auto: 30s cloud, 180s local; `10..=3600` = custom).
    #[serde(default)]
    pub llm_timeout_secs: u64,
    /// Dynamic Island anchor position (`top_center` | `top_right` | `bottom_center` | `off`).
    #[serde(default = "default_island_position")]
    pub island_position: String,
    /// Dynamic Island pill size (`standard` | `compact` | `mini`).
    #[serde(default = "default_island_size")]
    pub island_size: String,
    pub custom_aliases: BTreeMap<String, String>,
    pub app_notes: BTreeMap<String, String>,
    pub live_voice_enabled: bool,
    pub live_model: String,
    pub auto_startup: bool,
    pub show_cursor_movement: bool,
    pub background_mode: bool,
    /// Optional explicit MCP execution mode ("drive" | "background" | "guide").
    /// Empty/unset = derive from background_mode (upstream behavior).
    /// Env var ZERODRAG_MCP_MODE takes precedence over this field.
    #[serde(default)]
    pub mcp_mode: String,
    pub private_capture: bool,
    pub permission_mode: zerodrag_core::PermissionMode,
    pub excluded_apps: Vec<String>,
}

fn default_island_position() -> String {
    "top_center".to_string()
}

fn default_island_size() -> String {
    "standard".to_string()
}

impl Default for UserConfig {
    fn default() -> Self {
        Self {
            model_provider: "Gemini".into(),
            base_url: None,
            fast_model: String::new(),
            smart_fallback_model: String::new(),
            fast_path_enabled: true,
            vad_rms_threshold: 0.025,
            endpoint_silence_ms: 550,
            barge_in_speech_ms: 450,
            post_action_cooldown_ms: 650,
            max_agent_steps: 20,
            step_delay_ms: 80,
            llm_timeout_secs: 0,
            island_position: default_island_position(),
            island_size: default_island_size(),
            custom_aliases: BTreeMap::new(),
            app_notes: BTreeMap::new(),
            live_voice_enabled: false,
            live_model: "gemini-live-duplex-1".to_string(),
            auto_startup: false,
            show_cursor_movement: true,
            background_mode: false,
            mcp_mode: String::new(),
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
#[cfg(not(target_os = "linux"))]
pub fn default_config_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    if appdata.is_empty() {
        return None;
    }
    Some(PathBuf::from(appdata).join("ZeroDrag").join("config.json"))
}
#[cfg(target_os = "linux")]
pub fn default_config_path() -> Option<PathBuf> {
    crate::linux::config_dir().map(|p| p.join("config.json"))
}

/// Returns `%APPDATA%\ZeroDrag\routines.json` when `APPDATA` is set and non-empty.
#[cfg(not(target_os = "linux"))]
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
#[cfg(target_os = "linux")]
pub fn default_routines_path() -> Option<PathBuf> {
    crate::linux::config_dir().map(|p| p.join("routines.json"))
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
        ".{}.tmp.{}.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("zerodrag"),
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    let tmp_path = parent.join(tmp_name);
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts
            .open(&tmp_path)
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
        #[cfg(target_os = "linux")]
        return Err("Missing XDG configuration directory".into());
        #[cfg(not(target_os = "linux"))]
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
        #[cfg(target_os = "linux")]
        return Err("Missing XDG configuration directory".into());
        #[cfg(not(target_os = "linux"))]
        return Err("APPDATA unavailable".to_string());
    };
    let mut routines = load_routines_from(&path);
    if index < routines.len() {
        routines.remove(index);
        save_routines_to(&path, &routines)?;
    }
    Ok(routines)
}

static CONFIG_WARNING: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn config_warning() -> Option<String> {
    CONFIG_WARNING.lock().ok()?.clone()
}

fn warn(msg: String) {
    eprintln!("{msg}");
    if let Ok(mut warning) = CONFIG_WARNING.lock() {
        *warning = Some(msg);
    }
}

pub fn validated_endpoint(base: Option<String>) -> Result<Option<String>, String> {
    let base_url = base
        .map(|url| url.trim().trim_end_matches('/').to_string())
        .filter(|url| !url.is_empty());
    if let Some(endpoint) = &base_url {
        let url = reqwest::Url::parse(endpoint).map_err(|_| "Invalid base URL")?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if !(url.scheme() == "https" || local && url.scheme() == "http")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("Use HTTPS or a loopback HTTP server without embedded credentials or query parameters.".into());
        }
    }
    Ok(base_url)
}

fn deserialize_endpoint<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<String>, D::Error> {
    validated_endpoint(Option::<String>::deserialize(d)?).map_err(serde::de::Error::custom)
}

fn normalize(mut cfg: UserConfig) -> UserConfig {
    cfg.endpoint_silence_ms = cfg.endpoint_silence_ms.clamp(300, 2500);
    cfg.vad_rms_threshold = cfg.vad_rms_threshold.clamp(0.001, 0.5);
    cfg.barge_in_speech_ms = cfg.barge_in_speech_ms.clamp(100, 3000);
    cfg.max_agent_steps = cfg.max_agent_steps.clamp(1, 100);
    cfg.step_delay_ms = cfg.step_delay_ms.min(5000);
    if cfg.llm_timeout_secs != 0 {
        cfg.llm_timeout_secs = cfg.llm_timeout_secs.clamp(10, 3600);
    }
    cfg.island_position = match cfg.island_position.trim().to_ascii_lowercase().as_str() {
        "top_right" | "bottom_center" | "off" => cfg.island_position.trim().to_ascii_lowercase(),
        _ => default_island_position(),
    };
    cfg.island_size = match cfg.island_size.trim().to_ascii_lowercase().as_str() {
        "compact" => "compact".to_string(),
        "mini" => "mini".to_string(),
        _ => default_island_size(),
    };
    cfg.post_action_cooldown_ms = cfg.post_action_cooldown_ms.min(10000);
    if cfg.live_model.trim().is_empty() {
        cfg.live_model = UserConfig::default().live_model;
    }
    if cfg.background_mode {
        cfg.show_cursor_movement = false;
    }
    cfg.base_url = cfg
        .base_url
        .map(|s| s.trim().trim_end_matches('/').to_owned())
        .filter(|s| !s.is_empty());
    cfg
}

fn backup_invalid(path: &Path, raw: &[u8]) -> Result<PathBuf, String> {
    use std::io::Write;
    let mut backup = path.as_os_str().to_os_string();
    backup.push(".invalid.bak");
    let mut dest = PathBuf::from(backup);
    if std::fs::read(&dest).is_ok_and(|data| data != raw) {
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        dest.set_extension(format!("{time}.bak"));
    }
    if std::fs::read(&dest).is_ok_and(|data| data == raw) {
        return Ok(dest);
    }
    let mut out = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&dest)
        .map_err(|e| e.to_string())?;
    out.write_all(raw)
        .and_then(|_| out.sync_all())
        .map_err(|e| e.to_string())?;
    Ok(dest)
}

pub fn load_config_from(path: &Path) -> UserConfig {
    let raw = match std::fs::read(path) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return UserConfig::default(),
        Err(e) => {
            warn(format!("Cannot read settings: {e}"));
            return UserConfig::default();
        }
    };
    if let Ok(cfg) = serde_json::from_slice::<UserConfig>(&raw) {
        return normalize(cfg);
    }
    let mut recovered = serde_json::Map::new();
    if let Ok(serde_json::Value::Object(fields)) = serde_json::from_slice(&raw) {
        for (key, value) in fields {
            let mut field = serde_json::Map::new();
            field.insert(key.clone(), value.clone());
            if serde_json::from_value::<UserConfig>(field.into()).is_ok() {
                recovered.insert(key, value);
            }
        }
    }
    match backup_invalid(path, &raw) {
        Ok(dest) => warn(format!(
            "Invalid settings detected. Restored readable fields. Original saved to {}",
            dest.display()
        )),
        Err(e) => warn(format!(
            "Could not back up damaged settings: {e}. Saving is blocked."
        )),
    }
    normalize(serde_json::from_value(recovered.into()).expect("individually validated settings"))
}

fn cache() -> &'static std::sync::Mutex<UserConfig> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<UserConfig>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        std::sync::Mutex::new(
            default_config_path()
                .map(|path| load_config_from(&path))
                .unwrap_or_default(),
        )
    })
}

pub fn load_user_config() -> UserConfig {
    cache().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn save_config_to(path: &Path, cfg: &UserConfig) -> Result<(), String> {
    match std::fs::read(path) {
        Ok(raw) if serde_json::from_slice::<UserConfig>(&raw).is_err() => {
            backup_invalid(path, &raw)?;
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => {}
    }
    let json = serde_json::to_string_pretty(&normalize(cfg.clone())).map_err(|e| e.to_string())?;
    atomic_write_file(path, &json)
}

// Serialize read-modify-write operations so a settings change cannot undo model selection.
pub fn update_config(edit: impl FnOnce(&mut UserConfig)) -> Result<(), String> {
    let mut guard = cache().lock().map_err(|_| "Settings unavailable")?;
    let mut next = guard.clone();
    edit(&mut next);
    #[cfg(target_os = "linux")]
    let path = default_config_path().ok_or("Missing XDG configuration directory")?;
    #[cfg(not(target_os = "linux"))]
    let path = default_config_path().ok_or("APPDATA is not set")?;
    save_config_to(&path, &next)?;
    *guard = normalize(next);
    Ok(())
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
    #[cfg(target_os = "linux")]
    {
        let path = crate::linux::autostart_path().ok_or("Missing XDG config directory")?;
        if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            atomic_write_file(&path, &crate::linux::autostart_entry(&exe)?)
        } else {
            match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            }
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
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
        assert_eq!(cfg.endpoint_silence_ms, 550);
        assert_eq!(cfg.barge_in_speech_ms, 450);
        assert_eq!(cfg.post_action_cooldown_ms, 650);
        assert_eq!(cfg.max_agent_steps, 20);
        assert_eq!(cfg.step_delay_ms, 80);
        assert_eq!(cfg.llm_timeout_secs, 0);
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
        assert_eq!(cfg.endpoint_silence_ms, 550);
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

        std::fs::remove_file(format!("{}.invalid.bak", path.display())).unwrap();
        assert_eq!(cfg, UserConfig::default());
    }

    #[test]
    fn unsafe_saved_endpoint_is_recovered_without_losing_privacy_settings() {
        let path = unique_temp_path("unsafe_endpoint");
        std::fs::write(
            &path,
            r#"{"base_url":"http://example.org/v1","private_capture":true}"#,
        )
        .unwrap();
        let cfg = load_config_from(&path);
        assert_eq!(cfg.base_url, None);
        assert!(cfg.private_capture);
        std::fs::remove_file(format!("{}.invalid.bak", path.display())).unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn invalid_field_preserves_other_fields_and_raw_backup() {
        let path = unique_temp_path("salvage");
        let raw = r#"{"vad_rms_threshold":"broken","max_agent_steps":999,"private_capture":true,"base_url":" http://localhost:1234/v1/ "}"#;
        std::fs::write(&path, raw).unwrap();
        let cfg = load_config_from(&path);
        assert!(cfg.private_capture);
        assert_eq!(cfg.max_agent_steps, 100);
        assert_eq!(cfg.base_url.as_deref(), Some("http://localhost:1234/v1"));
        let backup = PathBuf::from(format!("{}.invalid.bak", path.display()));
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), raw);
        std::fs::remove_file(backup).unwrap();
        std::fs::remove_file(path).unwrap();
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
            base_url: Some("http://localhost:2234/v1".into()),
            fast_model: "small".into(),
            smart_fallback_model: "large".into(),
            fast_path_enabled: false,
            vad_rms_threshold: 0.04,
            endpoint_silence_ms: 900,
            barge_in_speech_ms: 600,
            post_action_cooldown_ms: 800,
            max_agent_steps: 12,
            step_delay_ms: 250,
            llm_timeout_secs: 300,
            island_position: "top_right".to_string(),
            island_size: "compact".to_string(),
            custom_aliases: BTreeMap::new(),
            app_notes: BTreeMap::new(),
            live_voice_enabled: true,
            live_model: "gemini-live-duplex-1".to_string(),
            auto_startup: true,
            show_cursor_movement: false,
            background_mode: true,
            mcp_mode: "drive".to_string(),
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

    #[test]
    fn llm_timeout_secs_normalizes_auto_and_clamps_custom_bounds() {
        let low = normalize(UserConfig {
            llm_timeout_secs: 3,
            ..UserConfig::default()
        });
        assert_eq!(low.llm_timeout_secs, 10);

        let high = normalize(UserConfig {
            llm_timeout_secs: 99_999,
            ..UserConfig::default()
        });
        assert_eq!(high.llm_timeout_secs, 3600);

        let auto = normalize(UserConfig {
            llm_timeout_secs: 0,
            ..UserConfig::default()
        });
        assert_eq!(auto.llm_timeout_secs, 0);
    }

    #[test]
    fn island_position_and_size_normalize_to_allowed_values() {
        let valid = normalize(UserConfig {
            island_position: "BOTTOM_CENTER".into(),
            island_size: "COMPACT".into(),
            ..UserConfig::default()
        });
        assert_eq!(valid.island_position, "bottom_center");
        assert_eq!(valid.island_size, "compact");

        let off = normalize(UserConfig {
            island_position: "off".into(),
            island_size: "MINI".into(),
            ..UserConfig::default()
        });
        assert_eq!(off.island_position, "off");
        assert_eq!(off.island_size, "mini");

        let invalid = normalize(UserConfig {
            island_position: "floating_left".into(),
            island_size: "giant".into(),
            ..UserConfig::default()
        });
        assert_eq!(invalid.island_position, "top_center");
        assert_eq!(invalid.island_size, "standard");
    }
}
