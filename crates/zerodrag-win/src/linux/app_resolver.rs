//! Resolve only installed XDG desktop application IDs. Never evaluate Exec ourselves.
use std::{env, fs, path::PathBuf};

fn data_dirs() -> Vec<PathBuf> {
    let absolute = |key: &str| {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let user =
        absolute("XDG_DATA_HOME").or_else(|| absolute("HOME").map(|h| h.join(".local/share")));
    let dirs = env::var_os("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    user.into_iter()
        .chain(env::split_paths(&dirs).filter(|p| p.is_absolute()))
        .map(|p| p.join("applications"))
        .collect()
}

fn safe_id(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && !s.contains("..")
}

fn aliases(target: &str) -> &'static [&'static str] {
    match target {
        "calculator" | "calc" => &[
            "org.gnome.calculator",
            "org.kde.kcalc",
            "galculator",
            "mate-calc",
        ],
        "spotify" => &["com.spotify.client", "spotify_spotify"],
        "notepad" | "text editor" => &[
            "org.gnome.texteditor",
            "org.gnome.gedit",
            "org.kde.kate",
            "mousepad",
        ],
        "file explorer" | "files" | "explorer" => {
            &["org.gnome.nautilus", "org.kde.dolphin", "thunar"]
        }
        "terminal" | "wt" => &[
            "org.gnome.terminal",
            "org.gnome.console",
            "org.kde.konsole",
            "xfce4-terminal",
        ],
        "chrome" => &["google-chrome", "chromium", "org.chromium.chromium"],
        "firefox" => &["org.mozilla.firefox", "firefox_firefox"],
        "word" | "winword.exe" => &["libreoffice-writer"],
        "excel" | "excel.exe" => &["libreoffice-calc"],
        "powerpoint" | "powerpnt.exe" => &["libreoffice-impress"],
        "taskmgr.exe" => &["org.gnome.systemmonitor", "org.kde.plasma-systemmonitor"],
        "control.exe" | "settings" => &["org.gnome.settings", "systemsettings"],
        _ => &[],
    }
}

fn resolve(target: &str, roots: &[PathBuf]) -> Result<String, String> {
    let target = target.trim().trim_end_matches(".desktop").to_lowercase();
    if target.is_empty()
        || target.len() > 128
        || !target.starts_with(char::is_alphanumeric)
        || target.contains("..")
        || !target
            .chars()
            .all(|c| c.is_alphanumeric() || " .-_+".contains(c))
    {
        return Err("Expected an installed desktop app name or ID".into());
    }
    let mut candidates = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for root in roots {
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let Some(id) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.strip_suffix(".desktop"))
                .map(str::to_owned)
            else {
                continue;
            };
            if !safe_id(&id)
                || !seen.insert(id.clone())
                || !entry.path().is_file()
                || !entry.metadata().is_ok_and(|m| m.len() <= 1024 * 1024)
            {
                continue;
            }
            let Ok(text) = fs::read_to_string(entry.path()) else {
                continue;
            };
            let mut fields = text
                .lines()
                .map(str::trim)
                .skip_while(|l| *l != "[Desktop Entry]")
                .skip(1)
                .take_while(|l| !l.starts_with('['));
            if !fields.clone().any(|l| l == "Type=Application")
                || fields.clone().any(|l| l == "Hidden=true")
            {
                continue;
            }
            let lower = id.to_lowercase();
            if lower == target {
                return Ok(id);
            }
            let names = aliases(&target);
            if let Some(rank) = names.iter().position(|n| *n == lower) {
                candidates.push((rank, id));
            } else if fields.any(|l| {
                l.strip_prefix("Name=")
                    .is_some_and(|n| n.to_lowercase() == target)
            }) {
                candidates.push((names.len(), id));
            }
        }
    }
    candidates.sort();
    candidates
        .into_iter()
        .next()
        .map(|(_, id)| id)
        .ok_or_else(|| {
            "No matching installed desktop application. Check its name or desktop ID.".into()
        })
}

pub(crate) async fn desktop_id(target: &str) -> Result<String, String> {
    let target = target.to_owned();
    tokio::task::spawn_blocking(move || resolve(&target, &data_dirs()))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_installed_apps() {
        let dir = env::temp_dir().join(format!("zd-app-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let roots = std::slice::from_ref(&dir);
        let path = dir.join("org.gnome.Calculator.desktop");
        fs::write(
            &path,
            "[Desktop Entry]\nType=Application\nName=My Calc\nExec=ignored\n",
        )
        .unwrap();
        for name in ["Calculator", "my calc", "org.gnome.Calculator.desktop"] {
            assert_eq!(resolve(name, roots).unwrap(), "org.gnome.Calculator");
        }
        for bad in [
            "/bin/sh",
            "../Calculator",
            "-h",
            "Calculator;echo",
            "https://example.com",
            "file:///tmp/foo",
            "",
        ] {
            assert!(resolve(bad, roots).is_err())
        }
        fs::write(&path, "[Desktop Entry]\nType=Application\nHidden=true\n").unwrap();
        assert!(resolve("Calculator", roots).is_err());
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
