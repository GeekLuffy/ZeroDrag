//! Linux desktop automation. Commands receive separate argv entries, except
//! the dedicated user-confirmed run_sh operation.
use crate::{hooks::SafetyHookState, uia};
use async_trait::async_trait;
use std::{
    process::Stdio,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use tokio::{io::AsyncWriteExt, process::Command};
use zerodrag_core::{
    ActionCommand, InputInjector, MediaAction, SnapDirection,
    fast_path::{FastPathStep, LocalGuard},
};

fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland")
}

fn installed(tool: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|v| std::env::split_paths(&v).any(|dir| dir.join(tool).is_file()))
}

// XKB key name, Linux evdev code
fn key(token: &str) -> Result<(&str, u16), String> {
    Ok(match token {
        "ctrl" | "control" => ("Control_L", 29),
        "alt" => ("Alt_L", 56),
        "win" | "cmd" | "super" => ("Super_L", 125),
        "shift" => ("Shift_L", 42),
        "enter" | "return" => ("Return", 28),
        "space" => ("space", 57),
        "backspace" => ("BackSpace", 14),
        "escape" | "esc" => ("Escape", 1),
        "delete" | "del" => ("Delete", 111),
        "tab" => ("Tab", 15),
        "up" => ("Up", 103),
        "down" => ("Down", 108),
        "left" => ("Left", 105),
        "right" => ("Right", 106),
        "home" => ("Home", 102),
        "end" => ("End", 107),
        "pageup" | "pgup" | "page_up" => ("Page_Up", 104),
        "pagedown" | "pgdn" | "page_down" => ("Page_Down", 109),
        "equal" | "equals" | "=" | "plus" => ("equal", 13),
        "minus" | "hyphen" | "-" => ("minus", 12),
        "period" | "dot" | "." => ("period", 52),
        "printscreen" | "prtsc" => ("Print", 99),
        "volume_up" | "vol_up" | "volumeup" => ("XF86AudioRaiseVolume", 115),
        "volume_down" | "vol_down" | "volumedown" => ("XF86AudioLowerVolume", 114),
        "volume_mute" | "vol_mute" | "volumemute" | "mute" => ("XF86AudioMute", 113),
        "media_play_pause" | "play_pause" => ("XF86AudioPlay", 164),
        "media_stop" | "stop_media" => ("XF86AudioStop", 166),
        "media_next" | "next_track" => ("XF86AudioNext", 163),
        "media_prev" | "prev_track" | "previous_track" => ("XF86AudioPrev", 165),
        _ if token.len() == 1 => {
            for (row, offset) in [
                ("1234567890", 2),
                ("qwertyuiop", 16),
                ("asdfghjkl", 30),
                ("zxcvbnm", 44),
            ] {
                if let Some(n) = row.find(token) {
                    return Ok((token, offset + n as u16));
                }
            }
            return Err("Invalid key".into());
        }
        _ => {
            let n = token
                .strip_prefix('f')
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|n| (1..=12).contains(n))
                .ok_or("Invalid key name")?;
            let name = [
                "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
            ][n - 1];
            if n == 8 {
                return Err("F8 is reserved for physical approval".into());
            }
            (name, if n < 11 { 58 + n as u16 } else { 76 + n as u16 })
        }
    })
}

fn combo_args(combo: &str, tool: &str) -> Result<Vec<String>, String> {
    let normalized = combo.to_ascii_lowercase();
    let keys = normalized
        .split('+')
        .map(|s| key(s.trim()))
        .collect::<Result<Vec<_>, _>>()?;
    if keys.len() > 6 {
        return Err("Too many keys".into());
    }
    let mut args = Vec::new();
    match tool {
        "xdotool" => args.extend([
            "key".into(),
            keys.iter().map(|k| k.0).collect::<Vec<_>>().join("+"),
        ]),
        "ydotool" => {
            args.push("key".into());
            args.extend(keys.iter().map(|k| format!("{}:1", k.1)));
            args.extend(keys.iter().rev().map(|k| format!("{}:0", k.1)));
        }
        _ => {
            for k in &keys {
                args.extend(["-P".into(), k.0.into()])
            }
            for k in keys.iter().rev() {
                args.extend(["-p".into(), k.0.into()])
            }
        }
    }
    Ok(args)
}

fn strip_trailing_enter(text: &str) -> (&str, bool) {
    let trimmed = text.trim_end_matches([' ', '\t']);
    for suffix in ["\r\n", "\n", "\\r\\n", "\\n"] {
        if let Some(stripped) = trimmed.strip_suffix(suffix) {
            return (stripped, true);
        }
    }
    const ENTER_TAG: &str = "{enter}";
    if trimmed.len() >= ENTER_TAG.len() {
        let split = trimmed.len() - ENTER_TAG.len();
        if trimmed.is_char_boundary(split) && trimmed[split..].eq_ignore_ascii_case(ENTER_TAG) {
            return (trimmed[..split].trim_end_matches([' ', '\t']), true);
        }
    }
    (trimmed, false)
}

use zerodrag_core::safety::validate_open_url;

pub struct WinInputInjector {
    safety: Arc<SafetyHookState>,
    background: bool,
    pinned: Option<isize>,
}

impl WinInputInjector {
    pub fn new(safety: Arc<SafetyHookState>) -> Self {
        Self {
            safety,
            background: false,
            pinned: None,
        }
    }
    pub fn with_smooth_cursor(self, _: bool) -> Self {
        self
    }
    pub fn with_background_mode(mut self, enabled: bool) -> Self {
        self.background = enabled;
        self
    }
    fn ensure_safe(&self) -> Result<(), String> {
        if self.safety.is_aborted() {
            return Err(self.safety.abort_message().into());
        }
        if self.safety.user_takeover.load(Ordering::SeqCst) {
            return Err("paused due to physical user takeover".into());
        }
        Ok(())
    }
    fn guard_foreground(&self) -> Result<(), String> {
        self.ensure_safe()?;
        if self.pinned.is_some_and(|id| !uia::still_foreground(id)) {
            return Err("Target lost foreground. Refusing input.".into());
        }
        self.ensure_safe()
    }
    pub async fn safe_delay(&self, ms: u64) -> Result<(), String> {
        self.interruptible(async {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            Ok(())
        })
        .await
    }

    async fn interruptible<T>(
        &self,
        work: impl std::future::Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        tokio::pin!(work);
        loop {
            self.ensure_safe()?;
            tokio::select! {
                result=&mut work => {self.ensure_safe()?; return result;}
                _=tokio::time::sleep(Duration::from_millis(30))=>{}
            }
        }
    }

    async fn run(&self, tool: &str, args: &[&str], data: Option<&str>) -> Result<(), String> {
        self.guard_foreground()?;
        let task = async {
            let mut child = Command::new(tool)
                .args(args)
                .kill_on_drop(true)
                .stdin(if data.is_some() {
                    Stdio::piped()
                } else {
                    Stdio::null()
                })
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("Cannot start {tool}: {e}"))?;
            if let Some(text) = data {
                child
                    .stdin
                    .take()
                    .ok_or("Missing input pipe")?
                    .write_all(text.as_bytes())
                    .await
                    .map_err(|e| e.to_string())?;
            }
            let status = child.wait().await.map_err(|e| e.to_string())?;
            if status.success() {
                Ok(())
            } else {
                Err(format!(
                    "{tool} failed ({status}). Check session, permissions and daemon availability."
                ))
            }
        };
        self.interruptible(async {
            tokio::time::timeout(Duration::from_secs(5), task)
                .await
                .map_err(|_| format!("{tool} timed out"))?
        })
        .await
    }

    async fn press(&self, combo: &str) -> Result<(), String> {
        let tool = if !wayland() {
            "xdotool"
        } else if installed("wtype") {
            "wtype"
        } else {
            "ydotool"
        };
        let args = combo_args(combo, tool)?;
        self.run(
            tool,
            &args.iter().map(String::as_str).collect::<Vec<_>>(),
            None,
        )
        .await
    }

    async fn volume(&self, pct: Option<u8>) -> Result<(), String> {
        let tool = if installed("wpctl") { "wpctl" } else { "pactl" };
        let sink = if tool == "wpctl" {
            "@DEFAULT_AUDIO_SINK@"
        } else {
            "@DEFAULT_SINK@"
        };
        let action = match (tool, pct) {
            ("wpctl", Some(_)) => "set-volume",
            ("wpctl", None) => "set-mute",
            (_, Some(_)) => "set-sink-volume",
            (_, None) => "set-sink-mute",
        };
        let value = pct
            .map(|v| format!("{}%", v.min(100)))
            .unwrap_or_else(|| "toggle".into());
        self.run(tool, &[action, sink, &value], None).await
    }

    async fn search_ready(step: &FastPathStep) -> Result<bool, String> {
        let Some((name, value)) = uia::focused_edit().await? else {
            return Ok(false);
        };
        let label = name.to_lowercase();
        if !(label.contains("search") || label.contains("what do you want")) {
            return Ok(false);
        }
        if let LocalGuard::SpotifyResults(q) = &step.guard {
            return Ok(value.is_some_and(|v| v.eq_ignore_ascii_case(q))
                && uia::local_controls().await?.iter().any(|e| {
                    e.is_enabled
                        && !e.is_password
                        && matches!(e.control_type.as_str(), "ListItem" | "Hyperlink" | "Button")
                        && e.name.to_lowercase().contains(&q.to_lowercase())
                }));
        }
        Ok(true)
    }
    async fn target(step: &FastPathStep) -> Result<Option<isize>, String> {
        let Some(w) = uia::enumerate_visible_windows()
            .into_iter()
            .find(|w| w.is_foreground)
        else {
            return Ok(None);
        };
        let app = w.process_name.to_ascii_lowercase();
        let ok = match &step.guard {
            LocalGuard::Calculator => matches!(
                app.as_str(),
                "gnome-calculator"
                    | "gnome-calculato"
                    | "org.gnome.calculator"
                    | "kcalc"
                    | "galculator"
                    | "mate-calc"
            ),
            LocalGuard::SpotifyRenderer => {
                uia::spotify_process(&app)
                    && uia::local_controls().await?.iter().any(|e| {
                        e.is_enabled
                            && !e.is_password
                            && matches!(
                                e.name.to_lowercase().as_str(),
                                "home" | "search" | "your library"
                            )
                    })
            }
            _ => {
                !matches!(&step.command, ActionCommand::Press { combo } if combo == "ctrl+l")
                    || matches!(
                        app.as_str(),
                        "chrome"
                            | "google-chrome"
                            | "chromium"
                            | "firefox"
                            | "brave"
                            | "vivaldi"
                            | "zen"
                    )
            }
        };
        Ok(ok.then_some(w.hwnd))
    }
    pub async fn execute_local_step(&mut self, step: &FastPathStep) -> Result<(), String> {
        self.ensure_safe()?;
        match &step.guard {
            LocalGuard::None => self.pinned = None,
            LocalGuard::Calculator | LocalGuard::CopyStart | LocalGuard::SpotifyRenderer => {
                let spotify = matches!(step.guard, LocalGuard::SpotifyRenderer);
                let deadline =
                    tokio::time::Instant::now() + Duration::from_secs(if spotify { 18 } else { 4 });
                loop {
                    self.ensure_safe()?;
                    if let Some(id) = Self::target(step).await? {
                        self.pinned = Some(id);
                        break;
                    }
                    if tokio::time::Instant::now() >= deadline {
                        return Err("Target is not ready or cannot be verified".into());
                    }
                    self.safe_delay(125).await?;
                }
            }
            LocalGuard::CopyFinish | LocalGuard::SpotifySearch | LocalGuard::SpotifyResults(_) => {
                if self.pinned.is_none() {
                    return Err("Missing foreground guard".into());
                }
                self.guard_foreground()?;
                if matches!(step.guard, LocalGuard::CopyFinish) {
                    self.safe_delay(120).await?
                } else {
                    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
                    while !Self::search_ready(step).await? {
                        self.guard_foreground()?;
                        if tokio::time::Instant::now() >= deadline {
                            return Err("Spotify search not ready".into());
                        }
                        self.safe_delay(125).await?;
                    }
                    if matches!(step.guard, LocalGuard::SpotifySearch) {
                        self.press("ctrl+a").await?
                    }
                }
            }
        }
        let r = self.execute(&step.command).await;
        if r.is_err()
            || matches!(
                step.guard,
                LocalGuard::CopyFinish | LocalGuard::Calculator | LocalGuard::SpotifyResults(_)
            )
        {
            self.pinned = None
        }
        r
    }
}

#[async_trait]
impl InputInjector for WinInputInjector {
    async fn execute(&self, cmd: &ActionCommand) -> Result<(), String> {
        use ActionCommand::*;
        self.ensure_safe()?;
        if self.background
            && matches!(
                cmd,
                Click { .. }
                    | DoubleClick { .. }
                    | Move { .. }
                    | RightClick { .. }
                    | Press { .. }
                    | Type { .. }
                    | Scroll { .. }
                    | CloseWindow { .. }
                    | FocusWindow { .. }
                    | WindowSnap { .. }
            )
        {
            return Err("Linux input requires foreground Drive mode".into());
        }
        match cmd {
            Wait { ms } => self.safe_delay(*ms).await,
            Press { combo } => self.press(combo).await,
            Type { text } => {
                let (body, enter) = strip_trailing_enter(text);
                if !body.is_empty() {
                    if !wayland() {
                        self.run("xdotool", &["type", "--delay", "3", "--", body], None)
                            .await?
                    } else if installed("wtype") {
                        self.run("wtype", &["-"], Some(body)).await?
                    } else {
                        self.run("ydotool", &["type", "--", body], None).await?
                    }
                }
                if enter {
                    self.press("enter").await?
                }
                Ok(())
            }
            Click { x, y } | DoubleClick { x, y } | RightClick { x, y } | Move { x, y } => {
                let (x, y) = (x.to_string(), y.to_string());
                let wl = wayland();
                if wl {
                    self.run(
                        "ydotool",
                        &["mousemove", "--absolute", "-x", &x, "-y", &y],
                        None,
                    )
                    .await?
                } else {
                    self.run("xdotool", &["mousemove", "--", &x, &y], None)
                        .await?
                }
                if matches!(cmd, Move { .. }) {
                    return Ok(());
                }
                let right = matches!(cmd, RightClick { .. });
                for _ in 0..if matches!(cmd, DoubleClick { .. }) {
                    2
                } else {
                    1
                } {
                    if wl {
                        self.run(
                            "ydotool",
                            &["click", if right { "0xC1" } else { "0xC0" }],
                            None,
                        )
                        .await?
                    } else {
                        self.run("xdotool", &["click", if right { "3" } else { "1" }], None)
                            .await?
                    }
                }
                Ok(())
            }
            Scroll { dx, dy } => {
                if dx.unsigned_abs() > 100 || dy.unsigned_abs() > 100 {
                    return Err("Scroll limit exceeded".into());
                }
                if wayland() {
                    return self
                        .run(
                            "ydotool",
                            &[
                                "mousemove",
                                "--wheel",
                                "-x",
                                &dx.to_string(),
                                "-y",
                                &dy.to_string(),
                            ],
                            None,
                        )
                        .await;
                }
                for (amount, button) in [
                    (dx, if *dx > 0 { "7" } else { "6" }),
                    (dy, if *dy > 0 { "4" } else { "5" }),
                ] {
                    if *amount != 0 {
                        self.run(
                            "xdotool",
                            &["click", "--repeat", &amount.abs().to_string(), button],
                            None,
                        )
                        .await?
                    }
                }
                Ok(())
            }
            LaunchApp { target } => {
                let spotify = uia::spotify_process(target);
                if spotify && uia::focus_window_by_query(target).is_ok_and(|w| w.is_foreground) {
                    return Ok(());
                }
                let id = crate::app_resolver::desktop_id(target).await?;
                self.run("gtk-launch", &[&id], None).await?;
                if spotify {
                    let deadline = tokio::time::Instant::now() + Duration::from_secs(18);
                    loop {
                        self.ensure_safe()?;
                        if uia::focus_window_by_query(target).is_ok_and(|w| w.is_foreground) {
                            break;
                        }
                        if tokio::time::Instant::now() >= deadline {
                            return Err("Spotify did not open".into());
                        }
                        self.safe_delay(180).await?;
                    }
                }
                Ok(())
            }
            OpenUrl { url } => {
                validate_open_url(url)?;
                self.run("xdg-open", &[url], None).await
            }
            FocusWindow { title } | CloseWindow { title } => {
                let w = uia::focus_window_by_query(title)?;
                if !w.is_foreground || !uia::still_foreground(w.hwnd) {
                    return Err("Cannot verify foreground".into());
                }
                if matches!(cmd, CloseWindow { .. }) {
                    self.press("alt+f4").await?
                }
                Ok(())
            }
            InvokeElement { name } => uia::invoke_element_by_name(name).map(|_| ()),
            ClipboardRead => {
                if wayland() {
                    self.run("wl-paste", &[], None).await
                } else {
                    self.run("xclip", &["-selection", "clipboard", "-o"], None)
                        .await
                }
            }
            ClipboardWrite { text } => {
                if wayland() {
                    self.run("wl-copy", &[], Some(text)).await
                } else {
                    self.run("xclip", &["-selection", "clipboard", "-i"], Some(text))
                        .await
                }
            }
            MediaKey { action } => {
                self.press(match action {
                    MediaAction::PlayPause => "play_pause",
                    MediaAction::Prev => "media_prev",
                    MediaAction::Next => "media_next",
                    MediaAction::Stop => "media_stop",
                })
                .await
            }
            WindowSnap { direction } => {
                self.press(match direction {
                    SnapDirection::Left => "super+left",
                    SnapDirection::Right => "super+right",
                    SnapDirection::Maximize => "super+up",
                    SnapDirection::Minimize => "super+down",
                })
                .await
            }
            ToggleMute => self.volume(None).await,
            SetVolume { percent } => self.volume(Some(*percent)).await,
            RunShell { script } => self.run("/bin/sh", &["-c", script], None).await,
            _ => Err("Unsupported Linux input action".into()),
        }
    }
    async fn release_all_modifiers(&self) -> Result<(), String> {
        // Key combinations always include matching release events.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zerodrag_core::{
        AgentMode, PermissionMode, RiskTier, SafetyDecision, SafetyGate, format_action_command,
        parse_action_line,
    };
    #[test]
    fn key_resolution() {
        assert_eq!(
            combo_args("ctrl+l", "xdotool").unwrap(),
            ["key", "Control_L+l"]
        );
        assert_eq!(
            combo_args("ctrl+l", "ydotool").unwrap(),
            ["key", "29:1", "38:1", "38:0", "29:0"]
        );
        assert_eq!(
            combo_args("ctrl+l", "wtype").unwrap(),
            ["-P", "Control_L", "-P", "l", "-p", "l", "-p", "Control_L"]
        );
        for key in ["F8", "--help", "a click 1", "ctrl++l", "ctrl+;"] {
            assert!(combo_args(key, "xdotool").is_err())
        }
    }
    #[test]
    fn shell_requires_approval() {
        let cmd = parse_action_line(r#"run_sh "date""#).unwrap();
        assert_eq!(
            parse_action_line(&format_action_command(&cmd)).unwrap(),
            cmd
        );
        for permission in [
            PermissionMode::Auto,
            PermissionMode::RequestReview,
            PermissionMode::Turbo,
        ] {
            assert!(matches!(
                SafetyGate.evaluate_with_permission(AgentMode::Drive, permission, &cmd),
                SafetyDecision::RequireConfirm {
                    tier: RiskTier::Tier3Critical,
                    ..
                }
            ));
        }
        assert!(matches!(
            SafetyGate.evaluate(AgentMode::Guide, &cmd),
            SafetyDecision::Block { .. }
        ));
        assert!(parse_action_line("run_sh").is_err());
    }
    #[tokio::test]
    async fn paused_input_never_reaches_the_desktop() {
        let state = Arc::new(SafetyHookState::default());
        let injector = WinInputInjector::new(state.clone()).with_background_mode(true);
        assert!(
            injector
                .execute(&ActionCommand::Press {
                    combo: "ctrl+l".into()
                })
                .await
                .unwrap_err()
                .contains("foreground")
        );
        state.aborted.store(true, Ordering::SeqCst);
        assert!(
            injector
                .execute(&ActionCommand::Wait { ms: 0 })
                .await
                .is_err()
        );
    }

    #[test]
    fn only_https_urls() {
        for url in [
            "file:///tmp/test",
            "http://example.org",
            "https://127.0.0.1",
            "https://bad%40example.org",
        ] {
            assert!(validate_open_url(url).is_err())
        }
        assert!(validate_open_url("https://example.org/path").is_ok());
    }
}
