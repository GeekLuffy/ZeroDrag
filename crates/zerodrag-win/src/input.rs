use async_trait::async_trait;
use std::sync::Arc;
use std::time::Duration;
use zerodrag_core::{ActionCommand, InputInjector, MediaAction, SnapDirection};

use crate::hooks::{SafetyHookState, ZERODRAG_EXTRA_INFO};
use zerodrag_core::fast_path::{FastPathStep, LocalGuard};

/// Chunk size for batched Unicode `SendInput` typing (UTF-16 code units per call).
const TYPE_BATCH_UNITS: usize = 32;

/// Target pixel spacing between interpolated drag waypoints.
const DRAG_STEP_PX: f64 = 14.0;
/// Maximum interpolated steps for a single drag segment.
const MAX_DRAG_STEPS_PER_SEGMENT: usize = 48;
/// Maximum total interpolated steps across an entire multi-point drag path.
const MAX_DRAG_TOTAL_STEPS: usize = 240;
/// Maximum allowed vertices in a `DragPath` action.
const MAX_DRAG_PATH_POINTS: usize = 64;

/// Trims trailing horizontal whitespace and strips a trailing enter sequence
/// (`\r\n`, `\n`, `\\r\\n`, `\\n`, or case-insensitive `{enter}`).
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

/// Standard Windows mouse wheel notch delta.
const WHEEL_DELTA: i32 = 120;

/// Parses a `+`-separated key combination (e.g. `"ctrl+l"`, `"win+r"`, `"enter"`)
/// into a sequence of Windows Virtual-Key (`VK_*`) codes.
pub fn parse_key_combo(combo: &str) -> Result<Vec<u16>, String> {
    let trimmed = combo
        .trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == '`');
    if trimmed.is_empty() {
        return Err("empty key combo".into());
    }

    let mut vks = Vec::new();
    for raw in trimmed.split('+') {
        let token = raw
            .trim()
            .trim_matches(|c| matches!(c, '"' | '\'' | '`' | '{' | '}'))
            .to_ascii_lowercase();
        if token.is_empty() {
            return Err(format!("empty key token in combo: {combo}"));
        }
        let vk = match token.as_str() {
            "ctrl" | "control" => 0x11,
            "shift" => 0x10,
            "alt" | "menu" => 0x12,
            "win" | "super" | "cmd" => 0x5B,
            "enter" | "return" => 0x0D,
            "tab" => 0x09,
            "esc" | "escape" => 0x1B,
            "space" => 0x20,
            "backspace" => 0x08,
            "delete" | "del" => 0x2E,
            "up" => 0x26,
            "down" => 0x28,
            "left" => 0x25,
            "right" => 0x27,
            "home" => 0x24,
            "end" => 0x23,
            "pageup" | "page_up" | "pgup" => 0x21,
            "pagedown" | "page_down" | "pgdn" => 0x22,
            "equal" | "equals" | "=" | "plus" => 0xBB,
            "minus" | "hyphen" | "-" => 0xBD,
            "period" | "dot" | "." => 0xBE,
            "printscreen" | "prtsc" => 0x2C,
            "volume_up" | "vol_up" | "volumeup" => 0xAF,
            "volume_down" | "vol_down" | "volumedown" => 0xAE,
            "volume_mute" | "vol_mute" | "volumemute" | "mute" => 0xAD,
            "media_play_pause" | "play_pause" => 0xB3,
            "media_stop" | "stop_media" => 0xB2,
            "media_next" | "next_track" => 0xB0,
            "media_prev" | "prev_track" | "previous_track" => 0xB1,
            _ if token.len() == 1 => {
                let b = token.as_bytes()[0];
                if b.is_ascii_lowercase() {
                    b.to_ascii_uppercase() as u16
                } else if b.is_ascii_digit() {
                    b as u16
                } else {
                    return Err(format!("unknown key in combo: {token}"));
                }
            }
            _ if token.starts_with('f') => {
                let num: u16 = token[1..]
                    .parse()
                    .map_err(|_| format!("unknown key in combo: {token}"))?;
                if (1..=12).contains(&num) {
                    0x70 + (num - 1)
                } else {
                    return Err(format!("unknown key in combo: {token}"));
                }
            }
            _ => return Err(format!("unknown key in combo: {token}")),
        };
        vks.push(vk);
    }

    Ok(vks)
}

/// Normalizes a virtual-desktop pixel coordinate `(x, y)` into the Win32
/// `MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK` range `[0, 65535]`.
/// Uses `(vw - 1).max(1)` / `(vh - 1).max(1)` so the rightmost/bottommost pixel
/// maps cleanly across 1366x768, 1080p, 4K, ultrawide, and multi-monitor layouts.
pub fn normalize_virtual_coord(x: i32, y: i32, vx: i32, vy: i32, vw: i32, vh: i32) -> (i32, i32) {
    let denom_x = (vw as i64 - 1).max(1);
    let denom_y = (vh as i64 - 1).max(1);
    let num_x = (x as i64 - vx as i64) * 65535 + denom_x / 2;
    let num_y = (y as i64 - vy as i64) * 65535 + denom_y / 2;
    let norm_x = (num_x / denom_x).clamp(0, 65535) as i32;
    let norm_y = (num_y / denom_y).clamp(0, 65535) as i32;
    (norm_x, norm_y)
}

fn search_label(name: &str) -> bool {
    let name = name.to_lowercase();
    name.contains("search") || name.contains("what do you want to")
}

fn renderer_ready(elements: &[zerodrag_core::UiElement]) -> bool {
    elements.iter().any(|e| {
        e.is_enabled
            && !e.is_password
            && matches!(
                e.control_type.as_str(),
                "Edit" | "ComboBox" | "Button" | "Hyperlink"
            )
            && (search_label(&e.name)
                || matches!(
                    e.name.to_ascii_lowercase().as_str(),
                    "home" | "your library"
                ))
    })
}

fn result_visible(elements: &[zerodrag_core::UiElement], query: &str) -> bool {
    let needle = query.to_lowercase();
    elements.iter().any(|e| {
        e.is_enabled
            && !e.is_password
            && matches!(e.control_type.as_str(), "ListItem" | "Hyperlink" | "Button")
            && !search_label(&e.name)
            && e.name.to_lowercase().contains(&needle)
    })
}

fn search_matches(name: &str, value: Option<&str>, query: &str) -> bool {
    search_label(name)
        && value.is_some_and(|v| v.trim().to_lowercase() == query.trim().to_lowercase())
}

/// Windows `SendInput` executor with self-injection tagging (`ZERODRAG_EXTRA_INFO`)
/// and abort/takeover checks before every character or click.
pub struct WinInputInjector {
    safety: Arc<SafetyHookState>,
    smooth_cursor: bool,
    background_mode: bool,
    pinned: Option<isize>,
    /// Tracks `(button_mask, press_x, press_y)` while ZeroDrag holds a mouse button
    /// so `release_all_modifiers()` can release-where-pressed on abort/takeover.
    active_mouse_press: std::sync::Mutex<Option<(u8, i32, i32)>>,
}

impl WinInputInjector {
    pub fn new(safety: Arc<SafetyHookState>) -> Self {
        Self {
            safety,
            smooth_cursor: true,
            background_mode: false,
            pinned: None,
            active_mouse_press: std::sync::Mutex::new(None),
        }
    }

    /// Records the start of a ZeroDrag-initiated mouse press/drag so aborting releases
    /// at the press origin rather than dropping at an arbitrary midpoint.
    pub fn record_mouse_press(&self, button_mask: u8, x: i32, y: i32) {
        if let Ok(mut g) = self.active_mouse_press.lock() {
            *g = Some((button_mask, x, y));
        }
    }

    /// Clears tracked mouse press state after normal completion.
    pub fn clear_mouse_press(&self) {
        if let Ok(mut g) = self.active_mouse_press.lock() {
            *g = None;
        }
    }

    pub fn with_smooth_cursor(mut self, enabled: bool) -> Self {
        self.smooth_cursor = enabled;
        self
    }

    pub fn with_background_mode(mut self, enabled: bool) -> Self {
        self.background_mode = enabled;
        self
    }

    fn ensure_safe(&self) -> Result<(), String> {
        if self
            .pinned
            .is_some_and(|hwnd| !crate::uia::still_foreground(hwnd))
        {
            return Err("Target lost foreground. Bring the app to the front and retry.".into());
        }
        if self.safety.is_aborted() {
            return Err(self.safety.abort_message().into());
        }
        if self
            .safety
            .user_takeover
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err("paused due to physical user takeover".into());
        }
        Ok(())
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

    async fn wait_for(
        &self,
        seconds: u64,
        reason: &str,
        mut probe: impl AsyncFnMut() -> Result<bool, String>,
    ) -> Result<(), String> {
        self.interruptible(async {
            tokio::time::timeout(Duration::from_secs(seconds), async {
                loop {
                    if probe().await? {
                        return Ok(());
                    }
                    tokio::time::sleep(Duration::from_millis(125)).await;
                }
            })
            .await
            .map_err(|_| reason.to_owned())?
        })
        .await
    }

    async fn wait_search(&self, seconds: u64, query: Option<&str>) -> Result<(), String> {
        let reason = if query.is_some() {
            "Spotify did not show the requested text. Check Quick Search and retry."
        } else {
            "Spotify Quick Search did not open. Sign in, close any dialog and retry."
        };
        self.wait_for(seconds, reason, async || {
            let Some((name, value)) = crate::uia::focused_edit().await? else {
                return Ok(false);
            };
            Ok(match query {
                Some(q) => search_matches(&name, value.as_deref(), q),
                None => search_label(&name),
            })
        })
        .await
    }

    async fn wait_results(&self, query: &str) -> Result<(), String> {
        // Confirm the query is in Quick Search (via ValuePattern/TextPattern), or —
        // when Spotify's CEF search box omits a value — confirm matching results
        // are visibly rendered right below the focused search box.
        let mut confirmed_by_results = false;
        let mut last_seen: Option<(String, Option<String>)> = None;
        let wait_res = self
            .wait_for(
                4,
                "Spotify did not show the requested text. Check Quick Search and retry.",
                async || {
                    let Some((name, value)) = crate::uia::focused_edit().await? else {
                        last_seen = None;
                        return Ok(false);
                    };
                    if search_matches(&name, value.as_deref(), query) {
                        last_seen = Some((name, value));
                        return Ok(true);
                    }
                    let is_search_no_value =
                        search_label(&name) && value.as_deref().is_none_or(|v| v.trim().is_empty());
                    last_seen = Some((name, value));
                    if is_search_no_value
                        && let Ok(items) = crate::uia::local_controls().await
                        && result_visible(&items, query)
                    {
                        confirmed_by_results = true;
                        return Ok(true);
                    }
                    Ok(false)
                },
            )
            .await;
        if let Err(err) = wait_res {
            let detail = match last_seen {
                Some((n, Some(v))) => format!(" (saw field \"{n}\" with value \"{v}\")"),
                Some((n, None)) => format!(" (saw field \"{n}\" with no value)"),
                None => " (no focused search field)".to_string(),
            };
            return Err(format!("{err}{detail}"));
        }
        if confirmed_by_results {
            // Results are already visible; brief beat before Shift+Enter.
            return self.safe_delay(150).await;
        }
        // CEF exposes the edit value before publishing the result list.
        self.safe_delay(500).await?;
        let visible = self
            .interruptible(async {
                Ok(
                    tokio::time::timeout(Duration::from_millis(650), crate::uia::local_controls())
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .is_some_and(|items| result_visible(&items, query)),
                )
            })
            .await?;
        if visible {
            return Ok(());
        }
        // Virtualized list still hydrating: wait once more, then proceed without
        // re-demanding focused ValuePattern (Spotify may shift internal focus on load).
        self.safe_delay(700).await
    }

    // Retain a foreground guard only across the dependent part of a local sequence.
    pub async fn execute_local_step(&mut self, step: &FastPathStep) -> Result<(), String> {
        use crate::uia;
        self.ensure_safe()?;
        match &step.guard {
            LocalGuard::None => self.pinned = None,
            LocalGuard::SpotifyRenderer => {
                // A splash HWND may disappear while the renderer builds its first tree.
                // Bind only after a snapshot starts and ends on the same Spotify HWND.
                let mut ready = None;
                self.wait_for(
                    18,
                    "Spotify controls unavailable. Bring Spotify to the front, sign in and retry.",
                    async || {
                        let Some(window) = uia::enumerate_visible_windows()
                            .into_iter()
                            .find(|w| w.is_foreground && uia::spotify_process(&w.process_name))
                        else {
                            return Ok(false);
                        };
                        let Ok(controls) = uia::local_controls().await else {
                            return Ok(false);
                        };
                        if !uia::still_foreground(window.hwnd) || !renderer_ready(&controls) {
                            return Ok(false);
                        }
                        ready = Some(window.hwnd);
                        Ok(true)
                    },
                )
                .await?;
                self.pinned = ready;
            }
            LocalGuard::Calculator | LocalGuard::CopyStart => {
                let window = uia::enumerate_visible_windows()
                    .into_iter()
                    .find(|w| w.is_foreground)
                    .ok_or("No foreground window. Focus the target and retry.")?;
                let process = window.process_name.to_ascii_lowercase();
                match step.guard {
                    LocalGuard::Calculator
                        if !matches!(
                            process.as_str(),
                            "calculatorapp.exe" | "calculator.exe" | "calc.exe"
                        ) && !(process == "applicationframehost.exe"
                            && window.title.eq_ignore_ascii_case("calculator")) =>
                    {
                        return Err(
                            "Calculator is not foreground. Open Calculator and retry.".into()
                        );
                    }
                    LocalGuard::CopyStart
                        if matches!(&step.command,ActionCommand::Press{combo} if combo=="ctrl+l")
                            && !matches!(
                                process.as_str(),
                                "chrome.exe"
                                    | "msedge.exe"
                                    | "firefox.exe"
                                    | "brave.exe"
                                    | "opera.exe"
                                    | "vivaldi.exe"
                                    | "arc.exe"
                                    | "zen.exe"
                            ) =>
                    {
                        return Err("Focus a browser window before copying its URL.".into());
                    }
                    _ => {}
                }
                self.pinned = Some(window.hwnd);
            }
            LocalGuard::SpotifySearch => {
                if self.pinned.is_none() {
                    return Err("Missing Spotify foreground guard".into());
                }
                if self.wait_search(2, None).await.is_err() {
                    self.ensure_safe()?;
                    self.wait_for(
                        3,
                        "Spotify search controls disappeared. Reopen Spotify and retry.",
                        async || Ok(renderer_ready(&uia::local_controls().await?)),
                    )
                    .await?;
                    self.send_vk_combo(&parse_key_combo("ctrl+k")?).await?;
                    self.wait_search(5, None).await?;
                }
                self.send_vk_combo(&parse_key_combo("ctrl+a")?).await?;
                self.wait_search(1, None).await?;
            }
            LocalGuard::SpotifyResults(query) => {
                if self.pinned.is_none() {
                    return Err("Missing Spotify foreground guard".into());
                }
                self.wait_results(query).await?;
            }
            LocalGuard::CopyFinish => {
                if self.pinned.is_none() {
                    return Err("Missing copy target".into());
                }
                self.safe_delay(120).await?;
            }
        }
        let result = self.execute(&step.command).await;
        if result.is_err()
            || matches!(
                step.guard,
                LocalGuard::SpotifyResults(_) | LocalGuard::Calculator | LocalGuard::CopyFinish
            )
        {
            self.pinned = None;
        }
        result
    }

    async fn execute_drag_path(&self, points: &[(i32, i32)]) -> Result<(), String> {
        if points.len() < 2 {
            return Err("drag_path requires at least 2 points".into());
        }
        if points.len() > MAX_DRAG_PATH_POINTS {
            return Err(format!(
                "drag_path exceeds maximum of {MAX_DRAG_PATH_POINTS} points"
            ));
        }
        if self.background_mode {
            return Err("drag requires foreground Drive mode".into());
        }
        self.ensure_safe()?;

        #[cfg(windows)]
        {
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
                MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT,
                SendInput,
            };
            use windows::Win32::UI::WindowsAndMessaging::{
                GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
                SM_YVIRTUALSCREEN,
            };

            struct DragReleaseGuard<'a> {
                injector: &'a WinInputInjector,
                armed: bool,
                press_nx: i32,
                press_ny: i32,
            }

            impl Drop for DragReleaseGuard<'_> {
                fn drop(&mut self) {
                    if !self.armed {
                        return;
                    }
                    self.injector.clear_mouse_press();
                    let release = [
                        INPUT {
                            r#type: INPUT_MOUSE,
                            Anonymous: INPUT_0 {
                                mi: MOUSEINPUT {
                                    dx: self.press_nx,
                                    dy: self.press_ny,
                                    mouseData: 0,
                                    dwFlags: MOUSEEVENTF_MOVE
                                        | MOUSEEVENTF_ABSOLUTE
                                        | MOUSEEVENTF_VIRTUALDESK,
                                    time: 0,
                                    dwExtraInfo: ZERODRAG_EXTRA_INFO,
                                },
                            },
                        },
                        INPUT {
                            r#type: INPUT_MOUSE,
                            Anonymous: INPUT_0 {
                                mi: MOUSEINPUT {
                                    dx: self.press_nx,
                                    dy: self.press_ny,
                                    mouseData: 0,
                                    dwFlags: MOUSEEVENTF_LEFTUP
                                        | MOUSEEVENTF_ABSOLUTE
                                        | MOUSEEVENTF_VIRTUALDESK,
                                    time: 0,
                                    dwExtraInfo: ZERODRAG_EXTRA_INFO,
                                },
                            },
                        },
                    ];
                    unsafe {
                        let _ = SendInput(&release, std::mem::size_of::<INPUT>() as i32);
                    }
                }
            }

            let (vx, vy, vw, vh) = unsafe {
                (
                    GetSystemMetrics(SM_XVIRTUALSCREEN),
                    GetSystemMetrics(SM_YVIRTUALSCREEN),
                    GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
                    GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
                )
            };

            let make_mouse_at = |dx: i32, dy: i32, flags| INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx,
                        dy,
                        mouseData: 0,
                        dwFlags: flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                        time: 0,
                        dwExtraInfo: ZERODRAG_EXTRA_INFO,
                    },
                },
            };

            let waypoints = interpolate_drag_path(points);
            #[link(name = "winmm")]
            unsafe extern "system" {
                fn timeBeginPeriod(period: u32) -> u32;
                fn timeEndPeriod(period: u32) -> u32;
            }
            struct TimerPeriodGuard;
            impl TimerPeriodGuard {
                fn new() -> Self {
                    unsafe {
                        let _ = timeBeginPeriod(1);
                    }
                    Self
                }
            }
            impl Drop for TimerPeriodGuard {
                fn drop(&mut self) {
                    unsafe {
                        let _ = timeEndPeriod(1);
                    }
                }
            }

            let _timer_guard = TimerPeriodGuard::new();
            let (start_x, start_y) = waypoints[0];
            let (start_nx, start_ny) = normalize_virtual_coord(start_x, start_y, vx, vy, vw, vh);

            // Position cursor at drag start before pressing left button.
            let mv_start = [make_mouse_at(start_nx, start_ny, MOUSEEVENTF_MOVE)];
            let sent = unsafe { SendInput(&mv_start, std::mem::size_of::<INPUT>() as i32) };
            if sent as usize != mv_start.len() {
                return Err("SendInput drag move blocked (UIPI/elevation)".into());
            }
            tokio::time::sleep(Duration::from_millis(8)).await;
            self.ensure_safe()?;

            let down = [make_mouse_at(start_nx, start_ny, MOUSEEVENTF_LEFTDOWN)];
            let sent = unsafe { SendInput(&down, std::mem::size_of::<INPUT>() as i32) };
            if sent as usize != down.len() {
                return Err("SendInput drag mousedown blocked (UIPI/elevation)".into());
            }
            self.record_mouse_press(1, start_x, start_y);
            let mut guard = DragReleaseGuard {
                injector: self,
                armed: true,
                press_nx: start_nx,
                press_ny: start_ny,
            };
            tokio::time::sleep(Duration::from_millis(10)).await;

            let step_delay = Duration::from_millis(if waypoints.len() > 100 { 3 } else { 5 });
            let mut prev_norm = (start_nx, start_ny);
            for &(wx, wy) in &waypoints[1..] {
                if let Err(err) = self.ensure_safe() {
                    guard.armed = false;
                    let _ = self.release_all_modifiers().await;
                    return Err(err);
                }
                let (nx, ny) = normalize_virtual_coord(wx, wy, vx, vy, vw, vh);
                if (nx, ny) == prev_norm {
                    continue;
                }
                prev_norm = (nx, ny);
                let step = [make_mouse_at(nx, ny, MOUSEEVENTF_MOVE)];
                let sent = unsafe { SendInput(&step, std::mem::size_of::<INPUT>() as i32) };
                if sent as usize != step.len() {
                    guard.armed = false;
                    let _ = self.release_all_modifiers().await;
                    return Err("SendInput drag move blocked (UIPI/elevation)".into());
                }
                tokio::time::sleep(step_delay).await;
            }

            if let Err(err) = self.ensure_safe() {
                guard.armed = false;
                let _ = self.release_all_modifiers().await;
                return Err(err);
            }

            let &(end_x, end_y) = waypoints.last().unwrap();
            let (end_nx, end_ny) = normalize_virtual_coord(end_x, end_y, vx, vy, vw, vh);
            tokio::time::sleep(Duration::from_millis(10)).await;
            let up = [make_mouse_at(end_nx, end_ny, MOUSEEVENTF_LEFTUP)];
            let sent = unsafe { SendInput(&up, std::mem::size_of::<INPUT>() as i32) };
            if sent as usize != up.len() {
                guard.armed = false;
                let _ = self.release_all_modifiers().await;
                return Err("SendInput drag mouseup blocked (UIPI/elevation)".into());
            }
            guard.armed = false;
            self.clear_mouse_press();
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = points;
            Err("SendInput requires Windows".into())
        }
    }

    async fn send_vk_combo(&self, vks: &[u16]) -> Result<(), String> {
        self.ensure_safe()?;
        #[cfg(windows)]
        {
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY,
            };

            let make_key = |vk: u16, up: bool| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(vk),
                        wScan: 0,
                        dwFlags: if up {
                            KEYEVENTF_KEYUP
                        } else {
                            Default::default()
                        },
                        time: 0,
                        dwExtraInfo: ZERODRAG_EXTRA_INFO,
                    },
                },
            };

            let mut inputs = Vec::with_capacity(vks.len() * 2);
            for &vk in vks {
                inputs.push(make_key(vk, false));
            }
            for &vk in vks.iter().rev() {
                inputs.push(make_key(vk, true));
            }

            let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
            if sent == 0 {
                let _ = self.release_all_modifiers().await;
                return Err(
                    "SendInput key combo failed (target window may be elevated / UIPI)".into(),
                );
            }
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = vks;
            Err("SendInput requires Windows".into())
        }
    }
}

#[async_trait]
impl InputInjector for WinInputInjector {
    async fn execute(&self, cmd: &ActionCommand) -> Result<(), String> {
        self.ensure_safe()?;

        match cmd {
            ActionCommand::Wait { ms } => self.safe_delay(*ms).await,
            ActionCommand::Type { text } => {
                #[cfg(windows)]
                {
                    use windows::Win32::UI::Input::KeyboardAndMouse::{
                        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
                        KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY,
                    };

                    let (lines, press_enter_after) = split_type_lines(text);
                    let use_shift_enter = lines.len() > 1
                        && crate::uia::foreground_window_info().is_some_and(|w| {
                            is_chat_window(&w.title) || is_chat_window(&w.process_name)
                        });
                    let mut batch = Vec::with_capacity(TYPE_BATCH_UNITS * 2);

                    for (line_idx, line) in lines.iter().enumerate() {
                        let units: Vec<u16> = line.encode_utf16().collect();
                        for chunk in units.chunks(TYPE_BATCH_UNITS) {
                            self.ensure_safe()?;
                            batch.clear();
                            for &unit in chunk {
                                batch.push(INPUT {
                                    r#type: INPUT_KEYBOARD,
                                    Anonymous: INPUT_0 {
                                        ki: KEYBDINPUT {
                                            wVk: Default::default(),
                                            wScan: unit,
                                            dwFlags: KEYEVENTF_UNICODE,
                                            time: 0,
                                            dwExtraInfo: ZERODRAG_EXTRA_INFO,
                                        },
                                    },
                                });
                                batch.push(INPUT {
                                    r#type: INPUT_KEYBOARD,
                                    Anonymous: INPUT_0 {
                                        ki: KEYBDINPUT {
                                            wVk: Default::default(),
                                            wScan: unit,
                                            dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                                            time: 0,
                                            dwExtraInfo: ZERODRAG_EXTRA_INFO,
                                        },
                                    },
                                });
                            }
                            let sent =
                                unsafe { SendInput(&batch, std::mem::size_of::<INPUT>() as i32) };
                            if sent == 0 {
                                let _ = self.release_all_modifiers().await;
                                return Err(
                                    "SendInput failed (target window may be elevated / UIPI)"
                                        .into(),
                                );
                            }
                            if chunk.len() == TYPE_BATCH_UNITS {
                                tokio::time::sleep(Duration::from_millis(2)).await;
                            }
                        }

                        if line_idx + 1 < lines.len() {
                            self.ensure_safe()?;
                            let nl_vks: &[u16] = if use_shift_enter {
                                &[0x10, 0x0D] // Shift+Enter avoids sending chat messages early
                            } else {
                                &[0x0D]
                            };
                            self.send_vk_combo(nl_vks).await?;
                            tokio::time::sleep(Duration::from_millis(4)).await;
                        }
                    }

                    if press_enter_after {
                        self.ensure_safe()?;
                        let enter_seq = [
                            INPUT {
                                r#type: INPUT_KEYBOARD,
                                Anonymous: INPUT_0 {
                                    ki: KEYBDINPUT {
                                        wVk: VIRTUAL_KEY(0x0D),
                                        wScan: 0,
                                        dwFlags: Default::default(),
                                        time: 0,
                                        dwExtraInfo: ZERODRAG_EXTRA_INFO,
                                    },
                                },
                            },
                            INPUT {
                                r#type: INPUT_KEYBOARD,
                                Anonymous: INPUT_0 {
                                    ki: KEYBDINPUT {
                                        wVk: VIRTUAL_KEY(0x0D),
                                        wScan: 0,
                                        dwFlags: KEYEVENTF_KEYUP,
                                        time: 0,
                                        dwExtraInfo: ZERODRAG_EXTRA_INFO,
                                    },
                                },
                            },
                        ];
                        let sent =
                            unsafe { SendInput(&enter_seq, std::mem::size_of::<INPUT>() as i32) };
                        if sent == 0 {
                            return Err("SendInput failed for trailing Enter".into());
                        }
                    }
                    Ok(())
                }
                #[cfg(not(windows))]
                {
                    let _ = text;
                    Err("SendInput requires Windows".into())
                }
            }
            ActionCommand::Drag { x1, y1, x2, y2 } => {
                self.execute_drag_path(&[(*x1, *y1), (*x2, *y2)]).await
            }
            ActionCommand::DragPath { points } => self.execute_drag_path(points).await,
            ActionCommand::Click { x, y } if self.background_mode => {
                post_click_at_screen_point(*x, *y)
            }
            ActionCommand::Click { x, y }
            | ActionCommand::DoubleClick { x, y }
            | ActionCommand::RightClick { x, y }
            | ActionCommand::Move { x, y } => {
                #[cfg(windows)]
                {
                    use windows::Win32::UI::Input::KeyboardAndMouse::{
                        INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
                        MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
                        MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput,
                    };
                    use windows::Win32::UI::WindowsAndMessaging::{
                        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
                        SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
                    };

                    let (vx, vy, vw, vh) = unsafe {
                        (
                            GetSystemMetrics(SM_XVIRTUALSCREEN),
                            GetSystemMetrics(SM_YVIRTUALSCREEN),
                            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
                            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
                        )
                    };
                    let (norm_x, norm_y) = normalize_virtual_coord(*x, *y, vx, vy, vw, vh);

                    let make_mouse_at = |dx: i32, dy: i32, flags| INPUT {
                        r#type: INPUT_MOUSE,
                        Anonymous: INPUT_0 {
                            mi: MOUSEINPUT {
                                dx,
                                dy,
                                mouseData: 0,
                                dwFlags: flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                                time: 0,
                                dwExtraInfo: ZERODRAG_EXTRA_INFO,
                            },
                        },
                    };
                    let make_mouse = |flags| make_mouse_at(norm_x, norm_y, flags);

                    if self.smooth_cursor {
                        use windows::Win32::Foundation::POINT;
                        use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

                        let mut start = POINT::default();
                        if unsafe { GetCursorPos(&mut start) }.is_ok()
                            && ((start.x - *x).abs() > 2 || (start.y - *y).abs() > 2)
                        {
                            const STEPS: i32 = 7;
                            for step in 1..STEPS {
                                self.ensure_safe()?;
                                let t = (step as f64) / (STEPS as f64);
                                let eased = 1.0 - (1.0 - t) * (1.0 - t);
                                let ix = start.x + ((*x - start.x) as f64 * eased).round() as i32;
                                let iy = start.y + ((*y - start.y) as f64 * eased).round() as i32;
                                let (inx, iny) = normalize_virtual_coord(ix, iy, vx, vy, vw, vh);
                                let mv = [make_mouse_at(inx, iny, MOUSEEVENTF_MOVE)];
                                let sent =
                                    unsafe { SendInput(&mv, std::mem::size_of::<INPUT>() as i32) };
                                if sent == 0 {
                                    break;
                                }
                                tokio::time::sleep(Duration::from_millis(8)).await;
                            }
                        }
                    }

                    let mut seq = vec![make_mouse(MOUSEEVENTF_MOVE)];
                    match cmd {
                        ActionCommand::Click { .. } => {
                            seq.push(make_mouse(MOUSEEVENTF_LEFTDOWN));
                            seq.push(make_mouse(MOUSEEVENTF_LEFTUP));
                        }
                        ActionCommand::DoubleClick { .. } => {
                            seq.push(make_mouse(MOUSEEVENTF_LEFTDOWN));
                            seq.push(make_mouse(MOUSEEVENTF_LEFTUP));
                            seq.push(make_mouse(MOUSEEVENTF_LEFTDOWN));
                            seq.push(make_mouse(MOUSEEVENTF_LEFTUP));
                        }
                        ActionCommand::RightClick { .. } => {
                            seq.push(make_mouse(MOUSEEVENTF_RIGHTDOWN));
                            seq.push(make_mouse(MOUSEEVENTF_RIGHTUP));
                        }
                        _ => {}
                    }

                    let btn_mask = match cmd {
                        ActionCommand::Click { .. } | ActionCommand::DoubleClick { .. } => 1u8,
                        ActionCommand::RightClick { .. } => 2u8,
                        _ => 0u8,
                    };
                    if btn_mask != 0 {
                        self.record_mouse_press(btn_mask, *x, *y);
                    }
                    let sent = unsafe { SendInput(&seq, std::mem::size_of::<INPUT>() as i32) };
                    if btn_mask != 0 {
                        self.clear_mouse_press();
                    }
                    if sent == 0 {
                        return Err("SendInput mouse action blocked (UIPI/elevation)".into());
                    }
                    Ok(())
                }
                #[cfg(not(windows))]
                {
                    let _ = (x, y);
                    Err("SendInput requires Windows".into())
                }
            }
            ActionCommand::Press { combo } => {
                let vks = parse_key_combo(combo)?;
                self.send_vk_combo(&vks).await
            }
            ActionCommand::Scroll { dx, dy } => {
                #[cfg(windows)]
                {
                    use windows::Win32::UI::Input::KeyboardAndMouse::{
                        INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_WHEEL,
                        MOUSEINPUT, SendInput,
                    };

                    let mut inputs = Vec::new();
                    if *dy != 0 {
                        inputs.push(INPUT {
                            r#type: INPUT_MOUSE,
                            Anonymous: INPUT_0 {
                                mi: MOUSEINPUT {
                                    dx: 0,
                                    dy: 0,
                                    mouseData: (*dy).saturating_mul(WHEEL_DELTA) as u32,
                                    dwFlags: MOUSEEVENTF_WHEEL,
                                    time: 0,
                                    dwExtraInfo: ZERODRAG_EXTRA_INFO,
                                },
                            },
                        });
                    }
                    if *dx != 0 {
                        inputs.push(INPUT {
                            r#type: INPUT_MOUSE,
                            Anonymous: INPUT_0 {
                                mi: MOUSEINPUT {
                                    dx: 0,
                                    dy: 0,
                                    mouseData: (*dx).saturating_mul(WHEEL_DELTA) as u32,
                                    dwFlags: MOUSEEVENTF_HWHEEL,
                                    time: 0,
                                    dwExtraInfo: ZERODRAG_EXTRA_INFO,
                                },
                            },
                        });
                    }
                    if !inputs.is_empty() {
                        let sent =
                            unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
                        if sent == 0 {
                            return Err("SendInput scroll action blocked (UIPI/elevation)".into());
                        }
                    }
                    Ok(())
                }
                #[cfg(not(windows))]
                {
                    let _ = (dx, dy);
                    Err("SendInput requires Windows".into())
                }
            }
            ActionCommand::FocusWindow { title } => {
                let window = crate::uia::focus_window_by_query(title)?;
                if !window.is_foreground || !crate::uia::still_foreground(window.hwnd) {
                    return Err(format!(
                        "Could not focus {title}. Bring it to the front and retry."
                    ));
                }
                Ok(())
            }
            ActionCommand::CloseWindow { title } => {
                let info = crate::uia::focus_window_by_query(title)?;
                if !info.is_foreground {
                    return Err(format!("could not focus \"{title}\" before closing"));
                }
                self.send_vk_combo(&[0x12, 0x73]).await // VK_MENU + VK_F4
            }
            ActionCommand::InvokeElement { name } => {
                match crate::uia::invoke_or_locate_element_by_name(name)? {
                    crate::uia::InvokeOutcome::Invoked(_) => Ok(()),
                    crate::uia::InvokeOutcome::ClickAt { x, y, .. } => {
                        Box::pin(self.execute(&ActionCommand::Click { x, y })).await
                    }
                }
            }
            ActionCommand::OpenUrl { url } => {
                validate_open_url(url)?;
                shell_open(url)
            }
            ActionCommand::LaunchApp { target } => {
                let spotify = crate::uia::spotify_process(target);
                if spotify
                    && crate::uia::focus_window_by_query(target).is_ok_and(|w| w.is_foreground)
                {
                    return Ok(());
                }
                crate::app_resolver::launch_app(target, shell_open)?;
                let deadline =
                    std::time::Instant::now() + Duration::from_secs(if spotify { 20 } else { 4 });
                loop {
                    self.ensure_safe()?;
                    if crate::uia::focus_window_by_query(target).is_ok_and(|w| w.is_foreground) {
                        break;
                    }
                    if std::time::Instant::now() >= deadline {
                        if spotify {
                            return Err("Spotify did not reach the foreground. Open Spotify, sign in and retry.".into());
                        }
                        break;
                    }
                    self.safe_delay(40).await?;
                }
                Ok(())
            }
            ActionCommand::ClipboardRead => read_clipboard_text().map(|_| ()),
            ActionCommand::ClipboardWrite { text } => write_clipboard_text(text),
            ActionCommand::ToggleMute => self.send_vk_combo(&[0xAD]).await, // VK_VOLUME_MUTE
            ActionCommand::SetVolume { percent } => {
                let clamped = (*percent).min(100);
                #[cfg(windows)]
                {
                    if set_system_volume_percent(clamped).is_ok() {
                        return Ok(());
                    }
                }
                // Fallback if Core Audio endpoint is unavailable.
                for _ in 0..50 {
                    self.ensure_safe()?;
                    self.send_vk_combo(&[0xAE]).await?; // VK_VOLUME_DOWN
                }
                let up_steps = (clamped as usize).div_ceil(2);
                for _ in 0..up_steps {
                    self.ensure_safe()?;
                    self.send_vk_combo(&[0xAF]).await?; // VK_VOLUME_UP
                }
                Ok(())
            }
            ActionCommand::MediaKey { action } => {
                let vk = match action {
                    MediaAction::PlayPause => 0xB3, // VK_MEDIA_PLAY_PAUSE
                    MediaAction::Stop => 0xB2,      // VK_MEDIA_STOP
                    MediaAction::Next => 0xB0,      // VK_MEDIA_NEXT_TRACK
                    MediaAction::Prev => 0xB1,      // VK_MEDIA_PREV_TRACK
                };
                self.send_vk_combo(&[vk]).await
            }
            ActionCommand::WindowSnap { direction } => {
                let dir_vk = match direction {
                    SnapDirection::Left => 0x25,     // VK_LEFT
                    SnapDirection::Right => 0x27,    // VK_RIGHT
                    SnapDirection::Maximize => 0x26, // VK_UP
                    SnapDirection::Minimize => 0x28, // VK_DOWN
                };
                self.send_vk_combo(&[0x5B, dir_vk]).await // VK_LWIN + arrow
            }
            ActionCommand::RunPowershellSafe { script } => {
                let root = std::env::var_os("SystemRoot")
                    .map(std::path::PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .ok_or("Invalid SystemRoot")?;
                let mut command = tokio::process::Command::new(
                    root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
                );
                command.kill_on_drop(true);
                #[cfg(windows)]
                command.creation_flags(0x08000000); // CREATE_NO_WINDOW
                command.args(["-NoProfile", "-NonInteractive", "-Command", script]);
                match tokio::time::timeout(Duration::from_secs(5), command.output()).await {
                    Ok(Ok(output)) => {
                        if output.status.success() {
                            Ok(())
                        } else {
                            let stderr = String::from_utf8_lossy(&output.stderr);
                            Err(format!(
                                "PowerShell exited with {}: {}",
                                output.status,
                                stderr.trim()
                            ))
                        }
                    }
                    Ok(Err(e)) => Err(format!("failed to spawn powershell.exe: {e}")),
                    Err(_) => Err("PowerShell command timed out after 5s".into()),
                }
            }
            _ => Err(format!(
                "command not supported in WinInputInjector: {cmd:?}"
            )),
        }
    }

    async fn release_all_modifiers(&self) -> Result<(), String> {
        #[cfg(windows)]
        {
            use windows::Win32::UI::Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_CONTROL,
                VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
            };

            let vks = [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN];
            let inputs: Vec<INPUT> = vks
                .into_iter()
                .map(|vk| INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: vk,
                            wScan: 0,
                            dwFlags: KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: ZERODRAG_EXTRA_INFO,
                        },
                    },
                })
                .collect();

            unsafe {
                let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
            }

            // Release-where-pressed if an abort interrupted an active mouse press/drag.
            if let Some((btn_mask, px, py)) = self
                .active_mouse_press
                .lock()
                .ok()
                .and_then(|mut g| g.take())
            {
                use windows::Win32::UI::Input::KeyboardAndMouse::{
                    INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE,
                    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT,
                };
                use windows::Win32::UI::WindowsAndMessaging::{
                    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
                    SM_YVIRTUALSCREEN,
                };
                let (vx, vy, vw, vh) = unsafe {
                    (
                        GetSystemMetrics(SM_XVIRTUALSCREEN),
                        GetSystemMetrics(SM_YVIRTUALSCREEN),
                        GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
                        GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
                    )
                };
                let (nx, ny) = normalize_virtual_coord(px, py, vx, vy, vw, vh);
                let mut mouse_up = vec![INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx: nx,
                            dy: ny,
                            mouseData: 0,
                            dwFlags: MOUSEEVENTF_MOVE
                                | MOUSEEVENTF_ABSOLUTE
                                | MOUSEEVENTF_VIRTUALDESK,
                            time: 0,
                            dwExtraInfo: ZERODRAG_EXTRA_INFO,
                        },
                    },
                }];
                if (btn_mask & 1) != 0 {
                    mouse_up.push(INPUT {
                        r#type: INPUT_MOUSE,
                        Anonymous: INPUT_0 {
                            mi: MOUSEINPUT {
                                dx: nx,
                                dy: ny,
                                mouseData: 0,
                                dwFlags: MOUSEEVENTF_LEFTUP
                                    | MOUSEEVENTF_ABSOLUTE
                                    | MOUSEEVENTF_VIRTUALDESK,
                                time: 0,
                                dwExtraInfo: ZERODRAG_EXTRA_INFO,
                            },
                        },
                    });
                }
                if (btn_mask & 2) != 0 {
                    mouse_up.push(INPUT {
                        r#type: INPUT_MOUSE,
                        Anonymous: INPUT_0 {
                            mi: MOUSEINPUT {
                                dx: nx,
                                dy: ny,
                                mouseData: 0,
                                dwFlags: MOUSEEVENTF_RIGHTUP
                                    | MOUSEEVENTF_ABSOLUTE
                                    | MOUSEEVENTF_VIRTUALDESK,
                                time: 0,
                                dwExtraInfo: ZERODRAG_EXTRA_INFO,
                            },
                        },
                    });
                }
                unsafe {
                    let _ = SendInput(&mouse_up, std::mem::size_of::<INPUT>() as i32);
                }
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
fn set_system_volume_percent(percent: u8) -> Result<(), String> {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    };

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _guard = ComGuard(hr.is_ok());
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("MMDeviceEnumerator failed: {e}"))?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| format!("GetDefaultAudioEndpoint failed: {e}"))?;
        let endpoint: IAudioEndpointVolume = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| format!("Activate IAudioEndpointVolume failed: {e}"))?;
        let scalar = (percent.min(100) as f32) / 100.0;
        endpoint
            .SetMasterVolumeLevelScalar(scalar, std::ptr::null())
            .map_err(|e| format!("SetMasterVolumeLevelScalar failed: {e}"))?;
    }
    Ok(())
}

fn shell_open(target: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::PCWSTR;

        let op: Vec<u16> = "open\0".encode_utf16().collect();
        let file: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
        let res = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (res.0 as isize) <= 32 {
            return Err(format!(
                "ShellExecuteW failed for \"{target}\" (code {})",
                res.0 as isize
            ));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = target;
        Err("ShellExecuteW requires Windows".into())
    }
}

/// Reads Unicode text from the Windows clipboard.
pub fn read_clipboard_text() -> Result<String, String> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::DataExchange::{
            CloseClipboard, GetClipboardData, OpenClipboard,
        };
        use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};

        const CF_UNICODETEXT: u32 = 13;
        unsafe {
            OpenClipboard(None).map_err(|e| format!("OpenClipboard failed: {e}"))?;
            let result = (|| -> Result<String, String> {
                let handle: HANDLE = GetClipboardData(CF_UNICODETEXT)
                    .map_err(|_| "Clipboard does not contain Unicode text".to_string())?;
                let hglobal = windows::Win32::Foundation::HGLOBAL(handle.0);
                let ptr = GlobalLock(hglobal) as *const u16;
                if ptr.is_null() {
                    return Err("GlobalLock failed on clipboard handle".into());
                }
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                }
                let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
                let _ = GlobalUnlock(hglobal);
                Ok(text)
            })();
            let _ = CloseClipboard();
            result
        }
    }
    #[cfg(not(windows))]
    {
        Err("Clipboard requires Windows".into())
    }
}

/// Writes Unicode text to the Windows clipboard.
pub fn write_clipboard_text(text: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
        };
        use windows::Win32::System::Memory::{
            GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
        };

        const CF_UNICODETEXT: u32 = 13;
        let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = utf16.len() * std::mem::size_of::<u16>();

        unsafe {
            OpenClipboard(None).map_err(|e| format!("OpenClipboard failed: {e}"))?;
            let result = (|| -> Result<(), String> {
                EmptyClipboard().map_err(|e| format!("EmptyClipboard failed: {e}"))?;
                let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len)
                    .map_err(|e| format!("GlobalAlloc failed: {e}"))?;
                let dst = GlobalLock(hmem) as *mut u16;
                if dst.is_null() {
                    return Err("GlobalLock failed".into());
                }
                std::ptr::copy_nonoverlapping(utf16.as_ptr(), dst, utf16.len());
                let _ = GlobalUnlock(hmem);
                SetClipboardData(CF_UNICODETEXT, Some(HANDLE(hmem.0)))
                    .map_err(|e| format!("SetClipboardData failed: {e}"))?;
                Ok(())
            })();
            let _ = CloseClipboard();
            result
        }
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        Err("Clipboard requires Windows".into())
    }
}

/// Packs `(x, y)` client coordinates into a Win32 `LPARAM` (`MAKELPARAM`).
pub fn pack_lparam(x: i32, y: i32) -> isize {
    (((y as u16 as usize) << 16) | (x as u16 as usize)) as isize
}

/// Sends a background left-click via `PostMessageW` to the window at `(screen_x, screen_y)`
/// without moving the physical mouse cursor.
pub fn post_click_at_screen_point(screen_x: i32, screen_y: i32) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
        use windows::Win32::Graphics::Gdi::ScreenToClient;
        use windows::Win32::UI::WindowsAndMessaging::{
            PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WindowFromPoint,
        };

        let mut pt = POINT {
            x: screen_x,
            y: screen_y,
        };
        unsafe {
            let hwnd = WindowFromPoint(pt);
            if hwnd.is_invalid() || hwnd.0.is_null() {
                return Err(format!(
                    "WindowFromPoint returned null at ({screen_x}, {screen_y})"
                ));
            }
            if !ScreenToClient(hwnd, &mut pt).as_bool() {
                return Err("ScreenToClient failed".into());
            }
            let lparam = LPARAM(pack_lparam(pt.x, pt.y));
            const MK_LBUTTON: usize = 0x0001;
            PostMessageW(Some(hwnd), WM_LBUTTONDOWN, WPARAM(MK_LBUTTON), lparam)
                .map_err(|e| format!("PostMessageW(WM_LBUTTONDOWN) failed: {e}"))?;
            PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), lparam)
                .map_err(|e| format!("PostMessageW(WM_LBUTTONUP) failed: {e}"))?;
            Ok(())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (screen_x, screen_y);
        Err("post_click_at_screen_point requires Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn aborted_injector_refuses_execution() {
        let state = SafetyHookState::new();
        state
            .aborted
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let injector = WinInputInjector::new(state);
        let err = injector
            .execute(&ActionCommand::Click { x: 100, y: 100 })
            .await
            .unwrap_err();
        assert!(err.contains("aborted"));
    }

    #[test]
    fn parse_key_combo_ctrl_l() {
        assert_eq!(parse_key_combo("ctrl+l").unwrap(), vec![0x11, 0x4C]);
    }

    #[test]
    fn parse_key_combo_win_r() {
        assert_eq!(parse_key_combo("win+r").unwrap(), vec![0x5B, 0x52]);
    }

    #[test]
    fn parse_key_combo_enter() {
        assert_eq!(parse_key_combo("enter").unwrap(), vec![0x0D]);
    }

    #[test]
    fn parse_key_combo_volume_and_media_keys() {
        assert_eq!(parse_key_combo("volume_up").unwrap(), vec![0xAF]);
        assert_eq!(parse_key_combo("volume_down").unwrap(), vec![0xAE]);
        assert_eq!(parse_key_combo("volume_mute").unwrap(), vec![0xAD]);
        assert_eq!(parse_key_combo("play_pause").unwrap(), vec![0xB3]);
        assert_eq!(parse_key_combo("next_track").unwrap(), vec![0xB0]);
        assert_eq!(parse_key_combo("prev_track").unwrap(), vec![0xB1]);
    }

    #[test]
    fn parse_key_combo_rejects_unknown_keys() {
        assert!(parse_key_combo("ctrl+unknownkey").is_err());
        assert!(parse_key_combo("").is_err());
        assert!(parse_key_combo("ctrl+").is_err());
        assert!(parse_key_combo("f13").is_err());
    }

    #[test]
    fn pack_lparam_positive_coords() {
        assert_eq!(pack_lparam(10, 20), (20 << 16) | 10);
        assert_eq!(pack_lparam(0x1234, 0x5678), 0x5678_1234);
    }

    #[test]
    fn pack_lparam_zero() {
        assert_eq!(pack_lparam(0, 0), 0);
    }

    #[test]
    fn pack_lparam_masks_negative_coords_to_16_bit() {
        assert_eq!(pack_lparam(-1, -1), 0xFFFF_FFFF);
        assert_eq!(pack_lparam(-10, 5), (5 << 16) | ((-10i16 as u16) as isize));
        assert_eq!(pack_lparam(5, -10), (((-10i16 as u16) as isize) << 16) | 5);
    }

    #[test]
    fn normalize_virtual_coord_maps_edges_across_resolutions() {
        // 1366x768 laptop
        assert_eq!(normalize_virtual_coord(0, 0, 0, 0, 1366, 768), (0, 0));
        assert_eq!(
            normalize_virtual_coord(1365, 767, 0, 0, 1366, 768),
            (65535, 65535)
        );
        // 1920x1080 desktop
        assert_eq!(
            normalize_virtual_coord(1919, 1079, 0, 0, 1920, 1080),
            (65535, 65535)
        );
        // 3840x2160 4K
        assert_eq!(
            normalize_virtual_coord(3839, 2159, 0, 0, 3840, 2160),
            (65535, 65535)
        );
        // Dual monitor with left monitor at negative origin (-1920, 0)
        assert_eq!(
            normalize_virtual_coord(-1920, 0, -1920, 0, 3840, 1080),
            (0, 0)
        );
        assert_eq!(
            normalize_virtual_coord(1919, 1079, -1920, 0, 3840, 1080),
            (65535, 65535)
        );
    }

    #[test]
    fn strip_trailing_enter_handles_case_and_whitespace() {
        assert_eq!(strip_trailing_enter("hello {ENTER}"), ("hello", true));
        assert_eq!(strip_trailing_enter("hello {Enter}  "), ("hello", true));
        assert_eq!(strip_trailing_enter("hello {enter}\t"), ("hello", true));
        assert_eq!(strip_trailing_enter("hello\r\n "), ("hello", true));
        assert_eq!(strip_trailing_enter("hello\n"), ("hello", true));
        assert_eq!(strip_trailing_enter("hello\\n"), ("hello", true));
        assert_eq!(strip_trailing_enter("hello   "), ("hello", false));
    }

    #[test]
    fn split_type_lines_preserves_embedded_newlines_and_trailing_enter() {
        assert_eq!(
            split_type_lines("line1\nline2 {ENTER}"),
            (vec!["line1", "line2"], true)
        );
        assert_eq!(
            split_type_lines("a\r\nb\r\nc"),
            (vec!["a", "b", "c"], false)
        );
        assert_eq!(split_type_lines("a\nb\n"), (vec!["a", "b"], true));
        assert_eq!(split_type_lines("{ENTER}"), (Vec::<&str>::new(), true));
        assert_eq!(split_type_lines(""), (Vec::<&str>::new(), false));
    }

    #[test]
    fn is_chat_window_matches_chat_apps_and_skips_editors() {
        for chat in [
            "Slack - #general",
            "slack.exe",
            "Discord",
            "WhatsApp Web - Google Chrome",
            "Telegram Desktop",
            "Microsoft Teams",
            "ms-teams.exe",
            "ChatGPT - Edge",
            "Messenger | Facebook",
            "Signal",
        ] {
            assert!(is_chat_window(chat), "expected chat window: {chat}");
        }
        for editor in [
            "Untitled - Notepad",
            "notepad.exe",
            "Visual Studio Code",
            "Windows PowerShell",
            "Outlook - Mail",
            "TeamSpeak 3",
            "SignalProc Studio",
        ] {
            assert!(
                !is_chat_window(editor),
                "expected non-chat window: {editor}"
            );
        }
    }

    #[test]
    fn interpolate_drag_path_preserves_endpoints_and_caps_long_drags() {
        let short = interpolate_drag_path(&[(100, 100), (170, 100)]);
        assert_eq!(short.first(), Some(&(100, 100)));
        assert_eq!(short.last(), Some(&(170, 100)));
        assert_eq!(short.len(), 6); // 70px / 14px = 5 steps + start

        let poly = interpolate_drag_path(&[(0, 0), (100, 0), (100, 100)]);
        assert_eq!(poly.first(), Some(&(0, 0)));
        assert!(poly.contains(&(100, 0)));
        assert_eq!(poly.last(), Some(&(100, 100)));

        let long_diag = interpolate_drag_path(&[(0, 0), (3000, 2000)]);
        assert_eq!(long_diag.first(), Some(&(0, 0)));
        assert_eq!(long_diag.last(), Some(&(3000, 2000)));
        assert!(long_diag.len() <= MAX_DRAG_STEPS_PER_SEGMENT + 1);

        let huge_poly: Vec<(i32, i32)> = (0..64).map(|i| (i * 50, (i % 2) * 800)).collect();
        let dense = interpolate_drag_path(&huge_poly);
        assert_eq!(dense.first(), huge_poly.first());
        assert_eq!(dense.last(), huge_poly.last());
        assert!(dense.len() <= MAX_DRAG_TOTAL_STEPS + 64);

        assert_eq!(interpolate_drag_path(&[(5, 5), (5, 5)]), vec![(5, 5)]);
    }

    #[tokio::test]
    async fn drag_rejects_short_path_and_background_mode() {
        let safety = SafetyHookState::new();
        let injector = WinInputInjector::new(safety.clone());
        assert!(
            injector
                .execute(&ActionCommand::DragPath {
                    points: vec![(10, 10)]
                })
                .await
                .unwrap_err()
                .contains("at least 2")
        );
        let bg = WinInputInjector::new(safety).with_background_mode(true);
        assert!(
            bg.execute(&ActionCommand::Drag {
                x1: 0,
                y1: 0,
                x2: 50,
                y2: 50
            })
            .await
            .unwrap_err()
            .contains("foreground")
        );
    }

    #[test]
    fn validate_open_url_rejects_unsafe_urls() {
        assert!(validate_open_url("https://github.com/rust-lang").is_ok());
        assert!(validate_open_url("https://www.youtube.com/@channel").is_ok());
        for url in [
            "http://example.com",
            "https://127.1",
            "https://[::1]",
            "https://localhost",
            "https://169.254.1.1",
            "https://x%40example.com",
            "https://0x7f000001",
            "https://x.localhost",
        ] {
            assert!(validate_open_url(url).is_err());
        }
        assert!(validate_open_url("ftp://example.com").is_err());
        assert!(validate_open_url("https://example.com/a b").is_err());
        assert!(validate_open_url("https://example.com\\path").is_err());
        assert!(validate_open_url("https://example.com\"x").is_err());
        assert!(validate_open_url("https://example.com<tag>").is_err());
        assert!(validate_open_url("https://example.com/\n").is_err());
        assert!(validate_open_url("https://good.com@evil.com/path").is_err());
        assert!(validate_open_url("https:///path").is_err());
    }
}

#[cfg(test)]
mod local_readiness_tests {
    use super::*;
    use zerodrag_core::{UiElement, fast_path::try_resolve_local};

    #[test]
    fn renderer_requires_enabled_content_not_window_chrome() {
        let mut el = UiElement {
            name: "Minimize".into(),
            control_type: "Button".into(),
            is_enabled: true,
            is_password: false,
            bounds: [0, 0, 20, 20],
        };
        assert!(!renderer_ready(&[]));
        assert!(!renderer_ready(std::slice::from_ref(&el)));
        el.name = "Search".into();
        assert!(renderer_ready(std::slice::from_ref(&el)));
        el.is_enabled = false;
        assert!(!renderer_ready(std::slice::from_ref(&el)));
        el.is_enabled = true;
        el.control_type = "Edit".into();
        el.name = "Let Down".into();
        assert!(!result_visible(std::slice::from_ref(&el), "let down"));
        el.control_type = "ListItem".into();
        assert!(result_visible(std::slice::from_ref(&el), "let down"));
        assert!(!result_visible(&[el], "a different song"));
    }

    #[test]
    fn stale_wrong_or_missing_search_never_plays() {
        assert!(search_matches(
            "What do you want to play?",
            Some("Let Down"),
            "let down"
        ));
        assert!(!search_matches("Search", Some("yesterday"), "let down"));
        assert!(!search_matches("Search", None, "let down"));
        assert!(!search_matches("Username", Some("let down"), "let down"));
        assert!(!search_matches("Search", Some("let dow"), "let down"));
    }

    #[tokio::test]
    async fn readiness_checks_retry_only_until_ready() {
        let injector = WinInputInjector::new(SafetyHookState::new());
        for ready_at in [1, 3] {
            let mut calls = 0;
            injector
                .wait_for(2, "timeout", async || {
                    calls += 1;
                    Ok(calls == ready_at)
                })
                .await
                .unwrap();
            assert_eq!(calls, ready_at);
        }
    }

    #[tokio::test]
    async fn stop_interrupts_pending_automation() {
        let safety = SafetyHookState::new();
        let injector = WinInputInjector::new(safety.clone());
        let stop = async {
            tokio::time::sleep(Duration::from_millis(40)).await;
            safety.abort_with(crate::hooks::AbortReason::StopRequested);
        };
        let probe = injector.wait_for(15, "timeout", async || std::future::pending().await);
        let (err, ()) = tokio::join!(tokio::time::timeout(Duration::from_secs(1), probe), stop);
        assert!(err.unwrap().unwrap_err().contains("stop"));
    }

    #[tokio::test]
    async fn dependent_actions_refuse_missing_target() {
        for goal in [
            "play let down on spotify",
            "select all and copy",
            "copy page url",
        ] {
            let (steps, _) = try_resolve_local(goal).unwrap().into_steps();
            let mut injector = WinInputInjector::new(SafetyHookState::new());
            let err = injector
                .execute_local_step(steps.last().unwrap())
                .await
                .unwrap_err();
            assert!(err.contains("Missing"));
        }
    }

    #[test]
    fn shortcut_keys_are_supported_by_windows_injector() {
        for goal in [
            "play let down on spotify",
            "copy page url",
            "select all and copy",
            "paste without formatting",
            "find previous",
            "next virtual desktop",
            "switch to previous tab",
            "scroll to top",
            "go to last tab",
            "open windows settings",
            "show file explorer",
        ] {
            for step in try_resolve_local(goal).unwrap().into_steps().0 {
                if let ActionCommand::Press { combo } = step.command {
                    assert!(parse_key_combo(&combo).is_ok(), "{goal}: {combo}");
                }
            }
        }
    }
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "Opens Spotify and changes Quick Search. Run only on an interactive desktop."]
async fn spotify_desktop_search_smoke() {
    let safety = SafetyHookState::new();
    let _hooks = crate::hooks::HookHandle::spawn(safety.clone()).unwrap();
    let mut injector = WinInputInjector::new(safety);
    for attempt in 1..=2 {
        let (steps, _) = zerodrag_core::fast_path::try_resolve_local("play let down on spotify")
            .unwrap()
            .into_steps();
        let start = std::time::Instant::now();
        for (idx, step) in steps.iter().take(4).enumerate() {
            injector
                .execute_local_step(step)
                .await
                .unwrap_or_else(|e| panic!("step {}: {e}", idx + 1));
            eprintln!(
                "attempt {attempt} step {} at {:?}",
                idx + 1,
                start.elapsed()
            );
        }
        injector.wait_results("let down").await.unwrap();
        injector.send_vk_combo(&[0x1b]).await.unwrap();
        injector.safe_delay(400).await.unwrap();
    }
}
