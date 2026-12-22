use async_trait::async_trait;
use std::sync::Arc;
use std::time::Duration;
use zerodrag_core::{ActionCommand, InputInjector, MediaAction, SnapDirection};

use crate::hooks::{SafetyHookState, ZERODRAG_EXTRA_INFO};

/// Inter-keystroke pacing delay to prevent dropped characters in Electron/Win32 apps.
const TYPE_PACING_MS: u64 = 4;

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

/// Validates an `OpenUrl` target before passing it to `ShellExecuteW`.
fn validate_open_url(url: &str) -> Result<(), String> {
    let lower = url.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") {
        r
    } else if let Some(r) = lower.strip_prefix("http://") {
        r
    } else {
        return Err(format!("blocked non-HTTP URL scheme: {url}"));
    };
    if url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '"' | '<' | '>'))
    {
        return Err(format!("blocked malformed URL: {url}"));
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(format!("blocked unsafe URL authority: {url}"));
    }
    Ok(())
}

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
    let denom_x = (vw - 1).max(1) as i64;
    let denom_y = (vh - 1).max(1) as i64;
    let norm_x = (((x - vx) as i64 * 65535) / denom_x).clamp(0, 65535) as i32;
    let norm_y = (((y - vy) as i64 * 65535) / denom_y).clamp(0, 65535) as i32;
    (norm_x, norm_y)
}

/// Windows `SendInput` executor with self-injection tagging (`ZERODRAG_EXTRA_INFO`)
/// and abort/takeover checks before every character or click.
pub struct WinInputInjector {
    safety: Arc<SafetyHookState>,
    smooth_cursor: bool,
    background_mode: bool,
}

impl WinInputInjector {
    pub fn new(safety: Arc<SafetyHookState>) -> Self {
        Self {
            safety,
            smooth_cursor: true,
            background_mode: false,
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

    async fn send_vk_combo(&self, vks: &[u16]) -> Result<(), String> {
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
            ActionCommand::Wait { ms } => {
                tokio::time::sleep(Duration::from_millis(*ms)).await;
                Ok(())
            }
            ActionCommand::Type { text } => {
                #[cfg(windows)]
                {
                    use windows::Win32::UI::Input::KeyboardAndMouse::{
                        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
                        KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY,
                    };

                    let (clean_text, press_enter_after) = strip_trailing_enter(text);

                    for unit in clean_text.encode_utf16() {
                        self.ensure_safe()?;
                        let inputs = [
                            INPUT {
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
                            },
                            INPUT {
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
                            },
                        ];
                        let sent =
                            unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
                        if sent == 0 {
                            let _ = self.release_all_modifiers().await;
                            return Err(
                                "SendInput failed (target window may be elevated / UIPI)".into()
                            );
                        }
                        tokio::time::sleep(Duration::from_millis(TYPE_PACING_MS)).await;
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
                            const STEPS: i32 = 18;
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
                                tokio::time::sleep(Duration::from_millis(12)).await;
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

                    let sent = unsafe { SendInput(&seq, std::mem::size_of::<INPUT>() as i32) };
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
                crate::uia::focus_window_by_query(title).map(|_| ())
            }
            ActionCommand::CloseWindow { title } => {
                let info = crate::uia::focus_window_by_query(title)?;
                if !info.is_foreground {
                    return Err(format!("could not focus \"{title}\" before closing"));
                }
                self.send_vk_combo(&[0x12, 0x73]).await // VK_MENU + VK_F4
            }
            ActionCommand::InvokeElement { name } => {
                crate::uia::invoke_element_by_name(name).map(|_| ())
            }
            ActionCommand::OpenUrl { url } => {
                validate_open_url(url)?;
                shell_open(url)
            }
            ActionCommand::LaunchApp { target } => {
                crate::app_resolver::launch_app(target, shell_open)?;
                let deadline = std::time::Instant::now() + Duration::from_millis(4000);
                loop {
                    self.ensure_safe()?;
                    if crate::uia::focus_window_by_query(target).is_ok() {
                        break;
                    }
                    if std::time::Instant::now() >= deadline {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(150)).await;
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
                let mut command = tokio::process::Command::new("powershell.exe");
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
    fn validate_open_url_rejects_unsafe_urls() {
        assert!(validate_open_url("https://github.com/rust-lang").is_ok());
        assert!(validate_open_url("https://www.youtube.com/@channel").is_ok());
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
