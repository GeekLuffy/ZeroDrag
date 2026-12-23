//! Linux-only desktop environment and XDG policy.
use std::path::{Path, PathBuf};

fn xdg(value: Option<PathBuf>, home: Option<PathBuf>, fallback: &str) -> Option<PathBuf> {
    value
        .filter(|p| p.is_absolute())
        .or_else(|| home.filter(|p| p.is_absolute()).map(|p| p.join(fallback)))
}

fn config_home() -> Option<PathBuf> {
    xdg(
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
        std::env::home_dir(),
        ".config",
    )
}

pub fn config_dir() -> Option<PathBuf> {
    config_home().map(|root| root.join("zerodrag"))
}

pub fn log_dir() -> PathBuf {
    xdg(
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        std::env::home_dir(),
        ".local/share",
    )
    .map(|root| root.join("zerodrag/logs"))
    // Refuse to place private logs in a shared temp directory.
    .unwrap_or_else(|| PathBuf::from("/dev/null/zerodrag"))
}

pub fn client_path(target: &str, home: &Path) -> Result<PathBuf, String> {
    match target {
        "claude-code" => Ok(std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .unwrap_or_else(|| home.to_owned())
            .join(".claude.json")),
        "codex" => Ok(std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .unwrap_or_else(|| home.join(".codex"))
            .join("config.toml")),
        "cursor" => Ok(home.join(".cursor/mcp.json")),
        "antigravity" => Ok(home.join(".gemini/antigravity/mcp_config.json")),
        "opencode" => Ok(config_home()
            .ok_or("Missing XDG config directory")?
            .join("opencode/opencode.json")),
        _ => Err("Unsupported file-based MCP client".into()),
    }
}

// After atomic replacement /proc/self/exe can end in " (deleted)".
// Keep the verified install destination for relaunch.
pub static UPDATED_EXE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn autostart_path() -> Option<PathBuf> {
    config_home().map(|root| root.join("autostart/zerodrag.desktop"))
}

pub fn autostart_entry(exe: &Path) -> Result<String, String> {
    let name = exe.to_str().ok_or("Autostart needs a UTF-8 path")?;
    if !exe.is_absolute()
        || name
            .chars()
            .any(|c| c.is_control() || matches!(c, '"' | '$' | '%' | '\x60' | '\\'))
    {
        return Err("Executable path contains unsupported desktop entry characters".into());
    }
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=ZeroDrag\nExec=\"{name}\"\n"
    ))
}

pub fn diagnostics(problems: &mut Vec<String>) {
    match zerodrag_win::hooks::global_hook_status() {
        Err(e) => problems.push(format!(
            "Global Esc x2 and Right Ctrl unavailable: {e}. Use the on-screen Stop button."
        )),
        Ok(note) if note.contains("F8 requires") => problems.push(note.into()),
        Ok(_) => {}
    }
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland");
    if !wayland && std::env::var_os("DISPLAY").is_none() {
        problems.push("No graphical session. Start ZeroDrag from a desktop session.".into());
    }
    let mut required = vec![
        "python3",
        "timeout",
        "gtk-launch",
        "xdg-open",
        "secret-tool",
    ];
    if wayland {
        required.extend(["grim", "ydotool"]);
        if !(installed("swaymsg") && std::env::var_os("SWAYSOCK").is_some()
            || installed("hyprctl") && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some())
        {
            problems.push(
                "Wayland window identity unavailable. Capture requires Sway or Hyprland.".into(),
            );
        }
    } else {
        required.push("xdotool");
    }
    for tool in required {
        if !installed(tool) {
            problems.push(format!("Missing Linux desktop tool: {tool}"));
        }
    }
    if !installed("wpctl") && !installed("pactl") {
        problems.push("Install wpctl or pactl for volume control.".into());
    }
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        problems.push(
            "Session D-Bus address missing. AT-SPI and Secret Service may be unavailable.".into(),
        );
    }
    let probe = if wayland {
        "import gi, PIL; from gi.repository import Atspi"
    } else {
        "import gi, PIL, Xlib; from gi.repository import Atspi"
    };
    if !std::process::Command::new("/usr/bin/timeout")
        .args(["3", "/usr/bin/python3", "-I", "-c", probe])
        .output()
        .is_ok_and(|o| o.status.success())
    {
        problems
            .push("Check python3-gi, gir1.2-atspi-2.0, python3-pil and python3-xlib (X11).".into());
    }
}
fn installed(tool: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(tool).is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn xdg_requires_absolute_paths() {
        let home = Some(PathBuf::from("/home/test"));
        assert_eq!(
            xdg(Some("relative".into()), home.clone(), ".config").unwrap(),
            Path::new("/home/test/.config")
        );
        assert_eq!(
            xdg(None, home, ".local/share").unwrap(),
            Path::new("/home/test/.local/share")
        );
        assert_eq!(
            xdg(Some("/custom".into()), None, ".config").unwrap(),
            Path::new("/custom")
        );
        assert_eq!(xdg(None, None, ".config"), None);
    }
    #[test]
    fn startup_quotes_paths_and_rejects_field_codes() {
        assert!(
            autostart_entry(Path::new("/home/user/My Tools/zerodrag"))
                .unwrap()
                .contains("Exec=\"/home/user/My Tools/zerodrag\"")
        );
        for name in ["relative", "/tmp/%u", "/tmp/agent\nExec=bad", "/tmp/$(x)"] {
            assert!(autostart_entry(Path::new(name)).is_err());
        }
    }
    #[test]
    fn known_clients_only() {
        let home = Path::new("/home/test");
        assert_eq!(
            client_path("cursor", home).unwrap(),
            home.join(".cursor/mcp.json")
        );
        assert_eq!(
            client_path("antigravity", home).unwrap(),
            home.join(".gemini/antigravity/mcp_config.json")
        );
        assert!(
            client_path("opencode", home)
                .unwrap()
                .ends_with("opencode/opencode.json")
        );
        assert!(client_path("codex", home).unwrap().ends_with("config.toml"));
        assert!(
            client_path("claude-code", home)
                .unwrap()
                .ends_with(".claude.json")
        );
        assert!(client_path("../other", home).is_err());
    }
}
