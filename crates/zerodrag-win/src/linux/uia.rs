use async_trait::async_trait;
use std::io::Write;
use std::process::{Command, Stdio};
use zerodrag_core::{UiElement, UiaProvider, WindowInfo};

const DESKTOP: &str = concat!(
    include_str!("desktop.py"),
    "\n",
    include_str!("atspi.py"),
    "\n",
    include_str!("frame.py")
);

/// Fixed embedded code, never interpolate user text into code or process arguments.
/// GNU timeout bounds even a wedged D-Bus call and its child processes.
pub(crate) fn desktop(op: &str, argument: &str, input: &[u8]) -> Result<Vec<u8>, String> {
    let duration = if op == "capture" { "4" } else { "1" };
    let mut child = Command::new("/usr/bin/timeout")
        .args([
            "-k",
            "0.1",
            duration,
            "/usr/bin/python3",
            "-I",
            "-c",
            DESKTOP,
            op,
            argument,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Linux desktop bridge: {e}"))?;
    let send = child.stdin.take().unwrap().write_all(input);
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() || send.is_err() {
        return Err(format!(
            "Linux {op} unavailable or timed out. Check desktop permissions and dependencies with --doctor."
        ));
    }
    Ok(out.stdout)
}

pub fn enumerate_visible_windows_checked() -> Result<Vec<WindowInfo>, String> {
    let bytes = desktop("windows", "", &[])?;
    serde_json::from_slice(&bytes).map_err(|e| format!("Failed to parse Linux window list: {e}"))
}

pub fn enumerate_visible_windows() -> Vec<WindowInfo> {
    enumerate_visible_windows_checked().unwrap_or_default()
}

pub fn foreground_window_info() -> Option<WindowInfo> {
    enumerate_visible_windows()
        .into_iter()
        .find(|w| w.is_foreground)
}

pub fn enable_supervised_uia_worker() {}

pub fn run_uia_worker_stdio() -> ! {
    std::process::exit(0)
}

pub fn spotify_process(name: &str) -> bool {
    name.eq_ignore_ascii_case("spotify") || name.eq_ignore_ascii_case("spotify.exe")
}

pub fn still_foreground(expected: isize) -> bool {
    expected != 0
        && enumerate_visible_windows()
            .iter()
            .any(|w| w.is_foreground && w.hwnd == expected)
}

fn choose_window(query: &str, windows: &[WindowInfo]) -> Result<isize, String> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Err("Window name is empty".into());
    }
    let mut matched = windows.iter().filter(|w| {
        if spotify_process(&needle) {
            spotify_process(&w.process_name)
        } else {
            w.title.to_lowercase().contains(&needle) || w.process_name.to_lowercase() == needle
        }
    });
    let first = matched.next().ok_or("Window not found")?;
    if matched.next().is_some() {
        return Err("Ambiguous window title".into());
    }
    Ok(first.hwnd)
}

pub fn focus_window_by_query(query: &str) -> Result<WindowInfo, String> {
    let handle = choose_window(query, &enumerate_visible_windows())?;
    let out = desktop("focus", &handle.to_string(), &[])?;
    serde_json::from_slice(&out).map_err(|e| e.to_string())
}

pub fn invoke_element_by_name(query: &str) -> Result<String, String> {
    let out = desktop("invoke", "", query.as_bytes())?;
    serde_json::from_slice(&out).map_err(|e| e.to_string())
}

pub async fn focused_edit() -> Result<Option<(String, Option<String>)>, String> {
    tokio::task::spawn_blocking(|| {
        serde_json::from_slice(&desktop("edit", "", &[])?).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub async fn local_controls() -> Result<Vec<UiElement>, String> {
    tokio::task::spawn_blocking(|| {
        serde_json::from_slice(&desktop("snapshot", "", &[])?).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub struct WinUiaProvider {
    strict: bool,
}

impl WinUiaProvider {
    pub fn new() -> Result<Self, String> {
        Ok(Self { strict: false })
    }
    /// A missing accessibility bus must never authorize a screenshot.
    pub fn for_capture() -> Result<Self, String> {
        Ok(Self { strict: true })
    }
}

#[async_trait]
impl UiaProvider for WinUiaProvider {
    async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
        match local_controls().await {
            Err(_) if !self.strict => Ok(vec![]),
            other => other,
        }
    }

    async fn list_windows(&self) -> Result<Vec<WindowInfo>, String> {
        tokio::task::spawn_blocking(enumerate_visible_windows_checked)
            .await
            .map_err(|e| e.to_string())?
    }

    async fn verify_element_bounds(
        &self,
        name: &str,
        control_type: &str,
        expected: Option<[i32; 4]>,
    ) -> Result<Option<[i32; 4]>, String> {
        let snapshot = local_controls().await?;
        let mut matches = snapshot.iter().filter(|e| {
            e.is_enabled
                && !e.is_password
                && e.name == name
                && e.control_type == control_type
                && expected.is_none_or(|b| b == e.bounds)
        });
        let first = matches.next();
        Ok(if matches.next().is_none() {
            first.map(|e| e.bounds)
        } else {
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuse_ambiguous_windows_and_fake_spotify_titles() {
        let mut first = WindowInfo {
            hwnd: 1,
            title: "Spotify".into(),
            process_name: "browser".into(),
            bounds: [0, 0, 42, 42],
            is_foreground: true,
        };
        assert!(choose_window("Spotify", std::slice::from_ref(&first)).is_err());
        first.process_name = "spotify".into();
        assert_eq!(
            choose_window("Spotify", std::slice::from_ref(&first)),
            Ok(1)
        );
        assert!(choose_window("Spotify", &[first.clone(), first]).is_err());
    }
}
