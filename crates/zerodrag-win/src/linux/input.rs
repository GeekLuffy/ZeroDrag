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

/// Target pixel spacing between interpolated drag waypoints.
const DRAG_STEP_PX: f64 = 14.0;
/// Maximum interpolated steps for a single drag segment.
const MAX_DRAG_STEPS_PER_SEGMENT: usize = 48;
/// Maximum total interpolated steps across an entire multi-point drag path.
const MAX_DRAG_TOTAL_STEPS: usize = 240;
/// Maximum allowed vertices in a `DragPath` action.
const MAX_DRAG_PATH_POINTS: usize = 64;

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

/// Splits text into line segments for typing and reports whether a trailing
/// submit `Enter` should be sent after the final line.
pub fn split_type_lines(text: &str) -> (Vec<&str>, bool) {
    let (body, press_enter_after) = strip_trailing_enter(text);
    if body.is_empty() {
        return (Vec::new(), press_enter_after);
    }
    let lines = body
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    (lines, press_enter_after)
}

fn contains_word_ci(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(offset) = haystack[start..].find(needle) {
        let idx = start + offset;
        let end = idx + needle.len();
        let left_ok = haystack[..idx]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let right_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if left_ok && right_ok {
            return true;
        }
        start = end;
    }
    false
}

/// Returns `true` when a window title or process name identifies a chat app or
/// tab where raw `Enter` submits a message instead of inserting a newline.
pub fn is_chat_window(title_or_proc: &str) -> bool {
    let lower = title_or_proc.to_ascii_lowercase();
    for marker in [
        "slack",
        "discord",
        "whatsapp",
        "telegram",
        "microsoft teams",
        "chatgpt",
        "messenger",
    ] {
        if lower.contains(marker) {
            return true;
        }
    }
    contains_word_ci(&lower, "teams") || contains_word_ci(&lower, "signal")
}

/// Expands a polyline of `(x, y)` coordinates into smoothly interpolated drag
/// waypoints (~14 px per step), preserving every vertex and capping step counts
/// so long drags and multi-segment paths remain responsive.
pub fn interpolate_drag_path(points: &[(i32, i32)]) -> Vec<(i32, i32)> {
    if points.len() < 2 {
        return points.to_vec();
    }
    let raw_steps: Vec<usize> = points
        .windows(2)
        .map(|w| {
            let dx = (w[1].0 as f64) - (w[0].0 as f64);
            let dy = (w[1].1 as f64) - (w[0].1 as f64);
            let dist = dx.hypot(dy);
            if dist < 1.0 {
                0
            } else {
                ((dist / DRAG_STEP_PX).ceil() as usize).clamp(1, MAX_DRAG_STEPS_PER_SEGMENT)
            }
        })
        .collect();

    let total_raw: usize = raw_steps.iter().sum();
    let scale = if total_raw > MAX_DRAG_TOTAL_STEPS {
        MAX_DRAG_TOTAL_STEPS as f64 / total_raw as f64
    } else {
        1.0
    };

    let mut out = Vec::with_capacity(total_raw.min(MAX_DRAG_TOTAL_STEPS) + 1);
    out.push(points[0]);
    for (w, &raw) in points.windows(2).zip(&raw_steps) {
        if raw == 0 {
            continue;
        }
        let steps = ((raw as f64 * scale).round() as usize).max(1);
        let (x1, y1) = (w[0].0 as f64, w[0].1 as f64);
        let (x2, y2) = (w[1].0 as f64, w[1].1 as f64);
        for s in 1..=steps {
            let t = s as f64 / steps as f64;
            let ix = (x1 + (x2 - x1) * t).round() as i32;
            let iy = (y1 + (y2 - y1) * t).round() as i32;
            if out.last().copied() != Some((ix, iy)) {
                out.push((ix, iy));
            }
        }
    }
    if let Some(&last) = points.last()
        && out.last().copied() != Some(last)
    {
        out.push(last);
    }
    out
}

use zerodrag_core::safety::validate_open_url;

pub struct WinInputInjector {
    safety: Arc<SafetyHookState>,
    background: bool,
    pinned: Option<isize>,
    mouse_down: std::sync::atomic::AtomicBool,
}

impl WinInputInjector {
    pub fn new(safety: Arc<SafetyHookState>) -> Self {
        Self {
            safety,
            background: false,
            pinned: None,
            mouse_down: std::sync::atomic::AtomicBool::new(false),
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

    async fn force_mouse_up(&self, wl: bool) {
        let (tool, args): (&str, &[&str]) = if wl {
            ("ydotool", &["click", "0x80"])
        } else {
            ("xdotool", &["mouseup", "1"])
        };
        let released = match Command::new(tool)
            .args(args)
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(mut child) => tokio::time::timeout(Duration::from_secs(2), child.wait())
                .await
                .is_ok_and(|res| res.is_ok_and(|status| status.success())),
            Err(_) => false,
        };
        if released {
            self.mouse_down.store(false, Ordering::SeqCst);
        }
    }

    async fn drag_path(&self, points: &[(i32, i32)]) -> Result<(), String> {
        struct LinuxMouseGuard<'a> {
            injector: &'a WinInputInjector,
            wl: bool,
            armed: bool,
        }
        impl Drop for LinuxMouseGuard<'_> {
            fn drop(&mut self) {
                if !self.armed {
                    return;
                }
                let (tool, args): (&str, &[&str]) = if self.wl {
                    ("ydotool", &["click", "0x80"])
                } else {
                    ("xdotool", &["mouseup", "1"])
                };
                if std::process::Command::new(tool)
                    .args(args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
                {
                    self.injector.mouse_down.store(false, Ordering::SeqCst);
                }
            }
        }

        if points.len() < 2 {
            return Err("drag_path requires at least 2 points".into());
        }
        if points.len() > MAX_DRAG_PATH_POINTS {
            return Err(format!(
                "drag_path exceeds maximum of {MAX_DRAG_PATH_POINTS} points"
            ));
        }
        self.guard_foreground()?;

        let wl = wayland();
        let waypoints = interpolate_drag_path(points);
        let (sx, sy) = (waypoints[0].0.to_string(), waypoints[0].1.to_string());
        if wl {
            self.run(
                "ydotool",
                &["mousemove", "--absolute", "--", "-x", &sx, "-y", &sy],
                None,
            )
            .await?;
            self.run("ydotool", &["click", "0x40"], None).await?;
        } else {
            self.run("xdotool", &["mousemove", "--", &sx, &sy], None)
                .await?;
            self.run("xdotool", &["mousedown", "1"], None).await?;
        }
        self.mouse_down.store(true, Ordering::SeqCst);
        let mut guard = LinuxMouseGuard {
            injector: self,
            wl,
            armed: true,
        };
        let _ = self.safe_delay(8).await;

        let delay_ms = if waypoints.len() > 100 { 3 } else { 5 };
        if wl {
            for &(wx, wy) in &waypoints[1..] {
                let (xs, ys) = (wx.to_string(), wy.to_string());
                if let Err(err) = self
                    .run(
                        "ydotool",
                        &["mousemove", "--absolute", "--", "-x", &xs, "-y", &ys],
                        None,
                    )
                    .await
                {
                    guard.armed = false;
                    self.force_mouse_up(true).await;
                    return Err(err);
                }
                if let Err(err) = self.safe_delay(delay_ms).await {
                    guard.armed = false;
                    self.force_mouse_up(true).await;
                    return Err(err);
                }
            }
        } else {
            // Batch X11 moves into small chunks to cut subprocess spawn overhead while staying abort-responsive.
            for chunk in waypoints[1..].chunks(10) {
                let mut args: Vec<String> = Vec::with_capacity(chunk.len() * 4);
                for &(wx, wy) in chunk {
                    args.push("mousemove".into());
                    args.push("--".into());
                    args.push(wx.to_string());
                    args.push(wy.to_string());
                }
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                if let Err(err) = self.run("xdotool", &refs, None).await {
                    guard.armed = false;
                    self.force_mouse_up(false).await;
                    return Err(err);
                }
                if let Err(err) = self.safe_delay(delay_ms).await {
                    guard.armed = false;
                    self.force_mouse_up(false).await;
                    return Err(err);
                }
            }
        }

        let _ = self.safe_delay(8).await;
        let up_res = if wl {
            self.run("ydotool", &["click", "0x80"], None).await
        } else {
            self.run("xdotool", &["mouseup", "1"], None).await
        };
        guard.armed = false;
        if up_res.is_ok() {
            self.mouse_down.store(false, Ordering::SeqCst);
            Ok(())
        } else {
            self.force_mouse_up(wl).await;
            up_res
        }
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
                    | Drag { .. }
                    | DragPath { .. }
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
                let (lines, enter) = split_type_lines(text);
                let use_shift_enter = lines.len() > 1
                    && uia::foreground_window_info().is_some_and(|w| {
                        is_chat_window(&w.title) || is_chat_window(&w.process_name)
                    });
                for (idx, line) in lines.iter().enumerate() {
                    if !line.is_empty() {
                        if !wayland() {
                            self.run("xdotool", &["type", "--delay", "3", "--", line], None)
                                .await?
                        } else if installed("wtype") {
                            self.run("wtype", &["-"], Some(line)).await?
                        } else {
                            self.run("ydotool", &["type", "--", line], None).await?
                        }
                    }
                    if idx + 1 < lines.len() {
                        self.press(if use_shift_enter {
                            "shift+enter"
                        } else {
                            "enter"
                        })
                        .await?;
                    }
                }
                if enter {
                    self.press("enter").await?
                }
                Ok(())
            }
            Drag { x1, y1, x2, y2 } => self.drag_path(&[(*x1, *y1), (*x2, *y2)]).await,
            DragPath { points } => self.drag_path(points).await,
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
        let wl = wayland();
        if self.mouse_down.load(Ordering::SeqCst) {
            self.force_mouse_up(wl).await;
        }
        if !wl && installed("xdotool") {
            let _ = Command::new("xdotool")
                .args(["keyup", "Control_L", "Shift_L", "Alt_L", "Super_L"])
                .kill_on_drop(true)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await;
        }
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

    #[test]
    fn split_type_lines_and_chat_window_detection() {
        assert_eq!(
            split_type_lines("hello\nworld {ENTER}"),
            (vec!["hello", "world"], true)
        );
        assert_eq!(split_type_lines("a\r\nb"), (vec!["a", "b"], false));
        assert!(is_chat_window("Slack - #eng"));
        assert!(is_chat_window("discord"));
        assert!(is_chat_window("Microsoft Teams"));
        assert!(is_chat_window("ChatGPT - Chromium"));
        assert!(!is_chat_window("gedit"));
        assert!(!is_chat_window("TeamSpeak"));
    }

    #[test]
    fn interpolate_drag_path_preserves_endpoints_and_caps_steps() {
        let short = interpolate_drag_path(&[(10, 20), (80, 20)]);
        assert_eq!(short.first(), Some(&(10, 20)));
        assert_eq!(short.last(), Some(&(80, 20)));
        assert_eq!(short.len(), 6);

        let long_diag = interpolate_drag_path(&[(0, 0), (3000, 2000)]);
        assert_eq!(long_diag.first(), Some(&(0, 0)));
        assert_eq!(long_diag.last(), Some(&(3000, 2000)));
        assert!(long_diag.len() <= MAX_DRAG_STEPS_PER_SEGMENT + 1);
    }

    #[tokio::test]
    async fn drag_rejects_short_path_and_background_mode() {
        let state = Arc::new(SafetyHookState::default());
        let fg = WinInputInjector::new(state.clone());
        assert!(
            fg.execute(&ActionCommand::DragPath {
                points: vec![(1, 2)]
            })
            .await
            .unwrap_err()
            .contains("at least 2")
        );
        let bg = WinInputInjector::new(state).with_background_mode(true);
        assert!(
            bg.execute(&ActionCommand::Drag {
                x1: 0,
                y1: 0,
                x2: 10,
                y2: 10
            })
            .await
            .unwrap_err()
            .contains("foreground")
        );
    }
}
