use std::path::{Path, PathBuf};

use crate::uia::focus_window_by_query;

/// Resolves and launches a Windows 11 application by friendly name, executable, URI scheme,
/// or Start Menu shortcut. If a matching window is already open, focuses it first.
pub fn launch_app<F>(target: &str, shell_open: F) -> Result<(), String>
where
    F: Fn(&str) -> Result<(), String>,
{
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err("application target cannot be empty".into());
    }

    let lower = trimmed.to_ascii_lowercase();
    if allowed_system_target(&lower) {
        return shell_open(&lower);
    }
    if let Some(folder_path) = resolve_user_folder(&lower) {
        return shell_open(&folder_path);
    }
    if lower.len() > 120
        || !lower.starts_with(|c: char| c.is_ascii_alphanumeric())
        || (!lower
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            && known_app_candidates(&lower).is_none())
    {
        return Err("Unsupported application target".into());
    }
    // 1. If a visible window already matches (e.g. Telegram or Spotify already running), focus it.
    let base_query = trimmed.strip_suffix(".exe").unwrap_or(trimmed);
    if focus_window_by_query(base_query).is_ok() {
        return Ok(());
    }

    // 2. Well-known Windows 11 aliases, install paths, and protocol URIs.
    if let Some(candidates) = known_app_candidates(&lower) {
        for candidate in candidates {
            if (!candidate.contains('\\') || Path::new(&candidate).exists())
                && shell_open(&candidate).is_ok()
            {
                return Ok(());
            }
        }
    }

    // 3. Start Menu `.lnk` shortcut lookup.
    if let Some(shortcut) = find_start_menu_shortcut(&lower)
        && shell_open(&shortcut.to_string_lossy()).is_ok()
    {
        return Ok(());
    }

    Err("No registered application matched this target".into())
}

fn allowed_system_target(name: &str) -> bool {
    name.strip_prefix("ms-settings:")
        .is_some_and(|page| page.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
        || matches!(
            name,
            "ms-screenclip:"
                | "windowsdefender:"
                | "excel.exe"
                | "winword.exe"
                | "powerpnt.exe"
                | "control.exe"
                | "devmgmt.msc"
                | "diskmgmt.msc"
                | "services.msc"
                | "msinfo32.exe"
                | "cleanmgr.exe"
                | "resmon.exe"
        )
}

fn resolve_user_folder(lower: &str) -> Option<String> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
            FOLDERID_Pictures, FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
        };

        let folder_id = match lower {
            "downloads" => &FOLDERID_Downloads,
            "documents" => &FOLDERID_Documents,
            "desktop" => &FOLDERID_Desktop,
            "pictures" => &FOLDERID_Pictures,
            "videos" => &FOLDERID_Videos,
            "music" => &FOLDERID_Music,
            _ => return None,
        };
        if let Ok(pwstr) = unsafe { SHGetKnownFolderPath(folder_id, KF_FLAG_DEFAULT, None) } {
            let resolved = unsafe { pwstr.to_string().ok() };
            unsafe { CoTaskMemFree(Some(pwstr.0 as *const _)) };
            if let Some(path) = resolved.filter(|p| !p.is_empty() && Path::new(p).exists()) {
                return Some(path);
            }
        }
    }

    let subdir = match lower {
        "downloads" => "Downloads",
        "documents" => "Documents",
        "desktop" => "Desktop",
        "pictures" => "Pictures",
        "videos" => "Videos",
        "music" => "Music",
        _ => return None,
    };
    for env_key in ["OneDrive", "USERPROFILE"] {
        if let Ok(base) = std::env::var(env_key) {
            let candidate = PathBuf::from(base).join(subdir);
            if candidate.exists() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }
    None
}

fn known_app_candidates(lower: &str) -> Option<Vec<String>> {
    let appdata = || std::env::var("APPDATA").unwrap_or_default();
    let localappdata = || std::env::var("LOCALAPPDATA").unwrap_or_default();
    let programfiles =
        || std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let programfiles_x86 =
        || std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());

    match lower {
        "calculator" | "calc" | "calc.exe" => Some(vec!["calc.exe".into()]),
        "notepad" | "notepad.exe" => Some(vec!["notepad.exe".into()]),
        "paint" | "mspaint" | "mspaint.exe" => Some(vec!["mspaint.exe".into()]),
        "terminal" | "windows terminal" | "wt" | "wt.exe" => Some(vec!["wt.exe".into()]),
        "explorer" | "file explorer" | "explorer.exe" => Some(vec!["explorer.exe".into()]),
        "settings" | "windows settings" => Some(vec!["ms-settings:".into()]),
        "task manager" | "taskmgr" | "taskmgr.exe" => Some(vec!["taskmgr.exe".into()]),
        "snipping tool" | "snip" | "snippingtool" => Some(vec!["snippingtool.exe".into()]),
        "steam" | "steam.exe" => Some(vec![
            format!(r"{}\Steam\steam.exe", programfiles_x86()),
            format!(r"{}\Steam\steam.exe", programfiles()),
            "steam://".into(),
        ]),
        "spotify" | "spotify.exe" => Some(vec![
            format!(r"{}\Spotify\Spotify.exe", appdata()),
            "spotify:".into(),
        ]),
        "telegram" | "telegram desktop" | "telegram.exe" => Some(vec![
            format!(r"{}\Telegram Desktop\Telegram.exe", appdata()),
            "tg:".into(),
        ]),
        "discord" | "discord.exe" => Some(vec![
            format!(r"{}\Discord\Update.exe", localappdata()),
            "discord:".into(),
        ]),
        "whatsapp" | "whatsapp.exe" => Some(vec!["whatsapp:".into()]),
        "chrome" | "google chrome" | "chrome.exe" => Some(vec![
            "chrome.exe".into(),
            format!(r"{}\Google\Chrome\Application\chrome.exe", programfiles()),
        ]),
        "edge" | "microsoft edge" | "msedge" | "msedge.exe" => Some(vec!["msedge.exe".into()]),
        "firefox" | "mozilla firefox" | "firefox.exe" => Some(vec![
            "firefox.exe".into(),
            format!(r"{}\Mozilla Firefox\firefox.exe", programfiles()),
        ]),
        "brave" | "brave.exe" => Some(vec![
            "brave.exe".into(),
            format!(
                r"{}\BraveSoftware\Brave-Browser\Application\brave.exe",
                programfiles()
            ),
        ]),
        "code" | "vscode" | "vs code" | "visual studio code" => Some(vec![
            format!(r"{}\Programs\Microsoft VS Code\Code.exe", localappdata()),
            "code".into(),
        ]),
        "cursor" | "cursor.exe" => Some(vec![
            format!(r"{}\Programs\cursor\Cursor.exe", localappdata()),
            "cursor".into(),
        ]),
        "windsurf" | "windsurf.exe" => Some(vec![
            format!(r"{}\Programs\Windsurf\Windsurf.exe", localappdata()),
            "windsurf".into(),
        ]),
        "antigravity" | "antigravity.exe" => Some(vec![
            format!(r"{}\Programs\Antigravity\Antigravity.exe", localappdata()),
            format!(r"{}\Programs\antigravity\Antigravity.exe", localappdata()),
            "antigravity".into(),
        ]),
        "claude" | "claude desktop" | "claude.exe" => Some(vec![
            format!(r"{}\AnthropicClaude\claude.exe", localappdata()),
            "claude".into(),
        ]),
        "codex" | "codex desktop" | "codex.exe" => Some(vec![
            format!(r"{}\Programs\Codex\Codex.exe", localappdata()),
            format!(r"{}\Programs\OpenAI Codex\Codex.exe", localappdata()),
            "codex".into(),
        ]),
        _ => None,
    }
}

fn find_start_menu_shortcut(needle_lower: &str) -> Option<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        roots.push(PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Ok(progdata) = std::env::var("ProgramData") {
        roots.push(PathBuf::from(progdata).join(r"Microsoft\Windows\Start Menu\Programs"));
    }

    for root in roots {
        if let Some(found) = walk_for_lnk(&root, needle_lower, 0) {
            return Some(found);
        }
    }
    None
}

fn walk_for_lnk(dir: &Path, needle_lower: &str, depth: usize) -> Option<PathBuf> {
    if depth > 4 || !dir.is_dir() {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = walk_for_lnk(&path, needle_lower, depth + 1) {
                return Some(found);
            }
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            && path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case(needle_lower))
        {
            return Some(path);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_known_calculator_and_spotify_candidates() {
        let calc = known_app_candidates("calculator").unwrap();
        assert!(calc.iter().any(|c| c == "calc.exe"));

        let spotify = known_app_candidates("spotify").unwrap();
        assert!(spotify.iter().any(|c| c == "spotify:"));

        let steam = known_app_candidates("steam").unwrap();
        assert!(steam.iter().any(|c| c == "steam://"));

        let settings = known_app_candidates("settings").unwrap();
        assert!(settings.iter().any(|c| c == "ms-settings:"));

        let cursor = known_app_candidates("cursor").unwrap();
        assert!(cursor.iter().any(|c| c == "cursor"));
        assert!(known_app_candidates("windsurf").is_some());
        assert!(known_app_candidates("antigravity").is_some());
        assert!(known_app_candidates("claude").is_some());
        assert!(known_app_candidates("codex").is_some());
    }

    #[cfg(windows)]
    #[test]
    fn resolves_user_folders_via_known_folder_api() {
        for folder in [
            "downloads",
            "documents",
            "desktop",
            "pictures",
            "videos",
            "music",
        ] {
            let resolved = resolve_user_folder(folder)
                .unwrap_or_else(|| panic!("expected known folder path for {folder}"));
            assert!(
                Path::new(&resolved).is_dir(),
                "resolved {folder} path does not exist: {resolved}"
            );
        }
        assert!(resolve_user_folder("not_a_folder").is_none());
    }
}

#[test]
fn arbitrary_targets_never_reach_shell() {
    for bad in [
        "file:///c:/a",
        "ms-msdt:",
        "bad.bat",
        "bad.ps1",
        "bad.exe",
        r"\\server\a",
        "ms-settings:foo?x",
    ] {
        assert!(launch_app(bad, |_| panic!("unexpected launch")).is_err());
    }
}
