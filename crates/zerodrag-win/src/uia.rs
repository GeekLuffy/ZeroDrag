use async_trait::async_trait;
use std::sync::mpsc;
use tokio::sync::oneshot;
use zerodrag_core::{UiElement, UiaProvider, WindowInfo};

/// Maximum number of UI Automation elements collected per foreground snapshot.
const MAX_UIA_ELEMENTS: usize = 512;

/// Maximum tree traversal depth when walking cached UI Automation children.
const MAX_UIA_DEPTH: usize = 24;

/// Sanitizes a single UI Automation element, replacing password names/values
/// with `"[REDACTED]"`.
pub fn sanitize_ui_element(mut element: UiElement) -> UiElement {
    if element.is_password {
        element.name = "[REDACTED]".to_string();
    }
    element
}

/// Sanitizes a list of UI Automation elements in place of raw password strings.
pub fn sanitize_ui_elements(elements: Vec<UiElement>) -> Vec<UiElement> {
    elements.into_iter().map(sanitize_ui_element).collect()
}

/// Outcome of invoking a foreground UI Automation element by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvokeOutcome {
    Invoked(String),
    ClickAt { name: String, x: i32, y: i32 },
}

enum UiaCommand {
    FocusedEdit(oneshot::Sender<Option<(String, Option<String>)>>),
    SnapshotForeground(oneshot::Sender<Result<Vec<UiElement>, String>>),
    FindElementBounds {
        name: String,
        control_type: String,
        expected_bounds: Option<[i32; 4]>,
        reply: oneshot::Sender<Result<Option<[i32; 4]>, String>>,
    },
    InvokeByName {
        query: String,
        needle: String,
        reply: mpsc::SyncSender<Result<InvokeOutcome, String>>,
    },
}

fn spawn_uia_sta_thread() -> Result<mpsc::Sender<UiaCommand>, String> {
    let (tx, rx) = mpsc::channel::<UiaCommand>();
    let (init_tx, init_rx) = mpsc::sync_channel::<Result<(), String>>(1);

    std::thread::Builder::new()
        .name("zerodrag-uia-sta".to_string())
        .spawn(move || {
            #[cfg(windows)]
            run_uia_sta_loop(rx, init_tx);

            #[cfg(not(windows))]
            {
                let _ = init_tx.send(Ok(()));
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        UiaCommand::FocusedEdit(reply) => {
                            let _ = reply.send(None);
                        }
                        UiaCommand::SnapshotForeground(reply) => {
                            let _ = reply.send(Err(
                                "UI Automation is only supported on Windows".to_string()
                            ));
                        }
                        UiaCommand::FindElementBounds { reply, .. } => {
                            let _ = reply.send(Err(
                                "UI Automation is only supported on Windows".to_string()
                            ));
                        }
                        UiaCommand::InvokeByName { reply, .. } => {
                            let _ = reply
                                .send(Err("UI Automation invoke requires Windows".to_string()));
                        }
                    }
                }
            }
        })
        .map_err(|e| format!("failed to spawn UIA STA thread: {e}"))?;

    init_rx
        .recv()
        .map_err(|_| "UIA STA thread exited during initialization".to_string())??;

    Ok(tx)
}

fn shared_uia_tx() -> Result<&'static std::sync::Mutex<mpsc::Sender<UiaCommand>>, String> {
    static SHARED_UIA_TX: std::sync::OnceLock<
        Result<std::sync::Mutex<mpsc::Sender<UiaCommand>>, String>,
    > = std::sync::OnceLock::new();

    match SHARED_UIA_TX.get_or_init(|| spawn_uia_sta_thread().map(std::sync::Mutex::new)) {
        Ok(tx) => Ok(tx),
        Err(err) => Err(err.clone()),
    }
}

/// Windows UI Automation provider backed by a dedicated STA (`COINIT_APARTMENTTHREADED`)
/// thread and `IUIAutomationCacheRequest` batching.
pub struct WinUiaProvider {
    tx: mpsc::Sender<UiaCommand>,
}

impl WinUiaProvider {
    /// Reuses the process-wide STA worker.
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            tx: shared_uia_tx()?
                .lock()
                .map_err(|_| "UIA queue unavailable")?
                .clone(),
        })
    }
}

#[async_trait]
impl UiaProvider for WinUiaProvider {
    async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
        #[cfg(windows)]
        if SUPERVISED_UIA_ENABLED.load(std::sync::atomic::Ordering::SeqCst) {
            let elements = tokio::task::spawn_blocking(|| {
                supervised_snapshot_foreground(std::time::Duration::from_millis(1100))
            })
            .await
            .map_err(|_| "Supervised UIA join failed".to_string())??;
            return Ok(sanitize_ui_elements(elements));
        }

        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(UiaCommand::SnapshotForeground(reply_tx))
            .map_err(|_| "UIA STA thread is no longer running".to_string())?;

        let elements = reply_rx
            .await
            .map_err(|_| "UIA STA thread dropped snapshot response".to_string())??;

        Ok(sanitize_ui_elements(elements))
    }

    async fn list_windows(&self) -> Result<Vec<WindowInfo>, String> {
        Ok(enumerate_visible_windows())
    }

    async fn foreground_window(&self) -> Result<Option<WindowInfo>, String> {
        Ok(foreground_window_info())
    }

    async fn verify_element_bounds(
        &self,
        name: &str,
        control_type: &str,
        expected_bounds: Option<[i32; 4]>,
    ) -> Result<Option<[i32; 4]>, String> {
        let trimmed = name.trim();
        let is_unnamed_edit =
            trimmed.is_empty() && control_type.trim().eq_ignore_ascii_case("edit");
        if trimmed == "[REDACTED]" || (trimmed.is_empty() && !is_unnamed_edit) {
            return Ok(None);
        }
        // Unnamed Edit controls have no accessible Name to query by; confirm the
        // expected bounds are still valid on screen rather than rejecting 100%.
        if is_unnamed_edit {
            let Some(b) = expected_bounds else {
                return Ok(None);
            };
            return if b[2] > b[0] && b[3] > b[1] {
                Ok(Some(b))
            } else {
                Ok(None)
            };
        }
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(UiaCommand::FindElementBounds {
                name: trimmed.to_string(),
                control_type: control_type.trim().to_string(),
                expected_bounds,
                reply: reply_tx,
            })
            .map_err(|_| "UIA STA thread is no longer running".to_string())?;
        reply_rx
            .await
            .map_err(|_| "UIA STA thread dropped bounds response".to_string())?
    }
}

#[cfg(windows)]
const MAX_FOREGROUND_OWNER_HOPS: usize = 6;

// Visible untitled captionless popups/menus (e.g. ribbon dropdowns) can hold
// foreground focus without appearing as captioned top-level windows. Walk
// visible same-PID owners without bypassing titled or cross-process windows.
#[cfg(windows)]
pub(crate) unsafe fn resolve_foreground_owner(
    fg: windows::Win32::Foundation::HWND,
) -> windows::Win32::Foundation::HWND {
    use windows::Win32::UI::WindowsAndMessaging::{
        GW_OWNER, GWL_STYLE, GetWindow, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsWindowVisible, WS_CAPTION,
    };

    if fg.is_invalid() || !unsafe { IsWindowVisible(fg).as_bool() } {
        return fg;
    }
    let mut fg_pid = 0u32;
    unsafe { GetWindowThreadProcessId(fg, Some(&mut fg_pid)) };
    if fg_pid == 0 {
        return fg;
    }

    let mut cur = fg;
    for _ in 0..MAX_FOREGROUND_OWNER_HOPS {
        let style = unsafe { GetWindowLongW(cur, GWL_STYLE) } as u32;
        if (style & WS_CAPTION.0) == WS_CAPTION.0 {
            break;
        }
        let title_len = unsafe { GetWindowTextLengthW(cur) };
        if title_len > 0 {
            let mut buf = vec![0u16; (title_len as usize) + 1];
            let copied = unsafe { GetWindowTextW(cur, &mut buf) };
            if copied > 0 {
                let title = String::from_utf16_lossy(&buf[..copied as usize]);
                if !title.trim().is_empty() {
                    break;
                }
            }
        }
        let owner = match unsafe { GetWindow(cur, GW_OWNER) } {
            Ok(owner) => owner,
            Err(_) => break,
        };
        if owner.is_invalid()
            || owner == cur
            || owner == fg
            || !unsafe { IsWindowVisible(owner).as_bool() }
        {
            break;
        }
        let mut owner_pid = 0u32;
        unsafe { GetWindowThreadProcessId(owner, Some(&mut owner_pid)) };
        if owner_pid != fg_pid {
            return fg;
        }
        cur = owner;
    }
    cur
}

/// Enumerates visible top-level application windows on Windows 11.
pub fn enumerate_visible_windows() -> Vec<WindowInfo> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{HWND, LPARAM, RECT};
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetForegroundWindow, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
            GetWindowThreadProcessId, IsWindowVisible,
        };
        use windows::core::{BOOL, PWSTR};

        struct EnumCtx {
            fg: HWND,
            list: Vec<WindowInfo>,
        }

        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            unsafe {
                if !IsWindowVisible(hwnd).as_bool() {
                    return BOOL(1);
                }
                let len = GetWindowTextLengthW(hwnd);
                let title = if len > 0 {
                    let mut buf = vec![0u16; (len as usize) + 1];
                    let copied = GetWindowTextW(hwnd, &mut buf);
                    if copied > 0 {
                        String::from_utf16_lossy(&buf[..copied as usize])
                            .trim()
                            .to_string()
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                };
                if title == "Program Manager" {
                    return BOOL(1);
                }

                let mut rect = RECT::default();
                if GetWindowRect(hwnd, &mut rect).is_err() {
                    return BOOL(1);
                }
                if rect.right - rect.left <= 0 || rect.bottom - rect.top <= 0 {
                    return BOOL(1);
                }

                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                let mut process_name = String::new();
                if pid != 0
                    && let Ok(proc_handle) =
                        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
                {
                    let mut pbuf = [0u16; 260];
                    let mut plen = pbuf.len() as u32;
                    if QueryFullProcessImageNameW(
                        proc_handle,
                        PROCESS_NAME_WIN32,
                        PWSTR(pbuf.as_mut_ptr()),
                        &mut plen,
                    )
                    .is_ok()
                    {
                        let full = String::from_utf16_lossy(&pbuf[..plen as usize]);
                        process_name = full.rsplit('\\').next().unwrap_or(&full).to_string();
                    }
                    let _ = windows::Win32::Foundation::CloseHandle(proc_handle);
                }
                if title.is_empty() && process_name.is_empty() {
                    return BOOL(1);
                }

                let ctx = &mut *(lparam.0 as *mut EnumCtx);
                ctx.list.push(WindowInfo {
                    hwnd: hwnd.0 as isize,
                    title,
                    process_name,
                    bounds: [rect.left, rect.top, rect.right, rect.bottom],
                    is_foreground: hwnd == ctx.fg,
                });
                BOOL(1)
            }
        }

        let fg = unsafe { resolve_foreground_owner(GetForegroundWindow()) };
        let mut ctx = EnumCtx {
            fg,
            list: Vec::new(),
        };
        unsafe {
            let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut EnumCtx as isize));
        }
        ctx.list
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Fast single-window lookup for the active foreground window (avoids enumerating all desktop windows).
pub fn foreground_window_info() -> Option<WindowInfo> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
            GetWindowThreadProcessId,
        };
        use windows::core::PWSTR;

        unsafe {
            let hwnd = resolve_foreground_owner(GetForegroundWindow());
            if hwnd.is_invalid() {
                return None;
            }
            let len = GetWindowTextLengthW(hwnd);
            let title = if len > 0 {
                let mut buf = vec![0u16; (len as usize) + 1];
                let copied = GetWindowTextW(hwnd, &mut buf);
                if copied > 0 {
                    String::from_utf16_lossy(&buf[..copied as usize])
                        .trim()
                        .to_string()
                } else {
                    String::new()
                }
            } else {
                String::new()
            };
            let mut rect = RECT::default();
            let _ = GetWindowRect(hwnd, &mut rect);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let mut process_name = String::new();
            if pid != 0
                && let Ok(proc_handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
            {
                let mut pbuf = [0u16; 260];
                let mut plen = pbuf.len() as u32;
                if QueryFullProcessImageNameW(
                    proc_handle,
                    PROCESS_NAME_WIN32,
                    PWSTR(pbuf.as_mut_ptr()),
                    &mut plen,
                )
                .is_ok()
                {
                    let full = String::from_utf16_lossy(&pbuf[..plen as usize]);
                    process_name = full.rsplit('\\').next().unwrap_or(&full).to_string();
                }
                let _ = windows::Win32::Foundation::CloseHandle(proc_handle);
            }
            Some(WindowInfo {
                hwnd: hwnd.0 as isize,
                title,
                process_name,
                bounds: [rect.left, rect.top, rect.right, rect.bottom],
                is_foreground: true,
            })
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub(crate) fn spotify_process(name: &str) -> bool {
    name.eq_ignore_ascii_case("spotify.exe") || name.eq_ignore_ascii_case("spotify")
}

pub(crate) fn still_foreground(expected: isize) -> bool {
    #[cfg(windows)]
    {
        expected != 0
            && unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 as isize }
                == expected
    }
    #[cfg(not(windows))]
    {
        let _ = expected;
        false
    }
}

pub(crate) async fn local_controls() -> Result<Vec<UiElement>, String> {
    let (reply, rx) = oneshot::channel();
    shared_uia_tx()?
        .lock()
        .map_err(|_| "UIA queue unavailable")?
        .send(UiaCommand::SnapshotForeground(reply))
        .map_err(|_| "UIA worker stopped")?;
    rx.await
        .map_err(|_| "UIA snapshot unavailable".to_owned())?
}

pub(crate) async fn focused_edit() -> Result<Option<(String, Option<String>)>, String> {
    let (reply, rx) = oneshot::channel();
    shared_uia_tx()?
        .lock()
        .map_err(|_| "UIA queue unavailable")?
        .send(UiaCommand::FocusedEdit(reply))
        .map_err(|_| "UIA worker stopped")?;
    rx.await.map_err(|_| "UIA focus check failed".into())
}

#[cfg(windows)]
fn focused_edit_info(
    automation: &windows::Win32::UI::Accessibility::IUIAutomation,
) -> Option<(String, Option<String>)> {
    use windows::Win32::UI::Accessibility::*;
    use windows::core::Interface;
    unsafe {
        let el = automation.GetFocusedElement().ok()?;
        let kind = el.CurrentControlType().ok()?;
        if (kind != UIA_EditControlTypeId && kind != UIA_ComboBoxControlTypeId)
            || el.CurrentIsPassword().ok()?.as_bool()
            || !el.CurrentIsEnabled().ok()?.as_bool()
            || !el.CurrentHasKeyboardFocus().ok()?.as_bool()
        {
            return None;
        }
        let mut name = el.CurrentName().ok()?.to_string();
        if name.trim().is_empty() {
            name = el
                .CurrentHelpText()
                .map(|v| v.to_string())
                .unwrap_or_default();
        }
        if el.CurrentAriaRole().is_ok_and(|role| role == "searchbox") {
            name.push_str(" searchbox");
        }
        let value = el
            .GetCurrentPattern(UIA_ValuePatternId)
            .ok()
            .and_then(|p| p.cast::<IUIAutomationValuePattern>().ok())
            .and_then(|p| p.CurrentValue().ok())
            .map(|v| v.to_string())
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                el.GetCurrentPattern(UIA_TextPatternId)
                    .ok()
                    .and_then(|p| p.cast::<IUIAutomationTextPattern>().ok())
                    .and_then(|p| p.DocumentRange().ok())
                    .and_then(|r| r.GetText(-1).ok())
                    .map(|v| v.to_string())
                    .filter(|v| !v.trim().is_empty())
            });
        Some((name, value))
    }
}

/// Focuses the first visible window whose title or process name matches `query` (case-insensitive).
pub fn focus_window_by_query(query: &str) -> Result<WindowInfo, String> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return Err("window focus query cannot be empty".into());
    }
    let windows = enumerate_visible_windows();
    let mut matches: Vec<WindowInfo> = windows
        .into_iter()
        .filter(|w| {
            if spotify_process(&needle) {
                return spotify_process(&w.process_name);
            }
            w.title.to_ascii_lowercase().contains(&needle)
                || w.process_name.to_ascii_lowercase().contains(&needle)
        })
        .collect();
    if matches.is_empty() {
        return Err(format!("no visible window matching \"{query}\""));
    }
    // Prefer largest matching window (avoids small hidden/helper windows) and exact process match.
    matches.sort_by_key(|w| {
        let proc_lower = w.process_name.to_ascii_lowercase();
        let exact_proc = proc_lower == needle || proc_lower == format!("{needle}.exe");
        let area = ((w.bounds[2] - w.bounds[0]).max(0) as i64)
            * ((w.bounds[3] - w.bounds[1]).max(0) as i64);
        (
            std::cmp::Reverse(u8::from(exact_proc)),
            std::cmp::Reverse(area),
        )
    });
    let mut target = matches.remove(0);

    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        use windows::Win32::UI::WindowsAndMessaging::{
            BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, SW_RESTORE,
            SW_SHOW, SetForegroundWindow, ShowWindow,
        };
        let hwnd = HWND(target.hwnd as *mut std::ffi::c_void);
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() != hwnd {
            let fg = GetForegroundWindow();
            let fg_thread = GetWindowThreadProcessId(fg, None);
            let cur_thread = GetCurrentThreadId();
            let attached = if fg_thread != 0 && fg_thread != cur_thread {
                AttachThreadInput(cur_thread, fg_thread, true).as_bool()
            } else {
                false
            };
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            if attached {
                let _ = AttachThreadInput(cur_thread, fg_thread, false);
            }
        }
        target.is_foreground = GetForegroundWindow() == hwnd;
    }

    Ok(target)
}

/// Finds an enabled UI Automation element in the foreground window whose `Name`
/// matches `query` (case-insensitive exact match first, then substring) and
/// invokes it via `InvokePattern`, `TogglePattern`, or `SelectionItemPattern`,
/// returning center screen bounds as a click fallback when no pattern applies.
pub fn invoke_or_locate_element_by_name(query: &str) -> Result<InvokeOutcome, String> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return Err("invoke element query cannot be empty".into());
    }

    let (reply_tx, reply_rx) = mpsc::sync_channel::<Result<InvokeOutcome, String>>(1);
    {
        let tx = shared_uia_tx()?
            .lock()
            .map_err(|_| "UIA STA sender lock poisoned".to_string())?;
        tx.send(UiaCommand::InvokeByName {
            query: query.to_string(),
            needle,
            reply: reply_tx,
        })
        .map_err(|_| "UIA STA thread is no longer running".to_string())?;
    }

    reply_rx
        .recv()
        .map_err(|_| "UIA STA thread dropped invoke response".to_string())?
}

/// invokes its `IUIAutomationInvokePattern` (or compatible toggle/selection pattern)
/// without moving the physical cursor.
pub fn invoke_element_by_name(query: &str) -> Result<String, String> {
    match invoke_or_locate_element_by_name(query)? {
        InvokeOutcome::Invoked(name) => Ok(name),
        InvokeOutcome::ClickAt { name, .. } => Err(format!(
            "element \"{name}\" does not support Invoke/Toggle/Selection pattern"
        )),
    }
}

#[cfg(windows)]
fn invoke_foreground_element_by_name(
    automation: &windows::Win32::UI::Accessibility::IUIAutomation,
    cache_req: &windows::Win32::UI::Accessibility::IUIAutomationCacheRequest,
    query: &str,
    needle: &str,
) -> Result<InvokeOutcome, String> {
    use windows::Win32::UI::Accessibility::{
        IUIAutomationElement, IUIAutomationInvokePattern, IUIAutomationSelectionItemPattern,
        IUIAutomationTogglePattern, UIA_InvokePatternId, UIA_SelectionItemPatternId,
        UIA_TogglePatternId,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    use windows::core::Interface;

    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return Err("no foreground window".into());
    }

    let root = unsafe { automation.ElementFromHandleBuildCache(hwnd, cache_req) }
        .map_err(|e| format!("ElementFromHandleBuildCache failed: {e}"))?;

    struct MatchState {
        needle: String,
        exact: Option<(IUIAutomationElement, String)>,
        substring: Option<(IUIAutomationElement, String)>,
        visited: usize,
    }

    unsafe fn search_subtree(element: &IUIAutomationElement, depth: usize, state: &mut MatchState) {
        if depth > MAX_UIA_DEPTH || state.exact.is_some() || state.visited >= MAX_UIA_ELEMENTS * 8 {
            return;
        }
        state.visited += 1;

        let is_enabled = unsafe { element.CachedIsEnabled() }
            .map(|b| b.as_bool())
            .unwrap_or(false);
        let is_password = unsafe { element.CachedIsPassword() }
            .map(|b| b.as_bool())
            .unwrap_or(false);

        if is_enabled && !is_password {
            let raw_name = unsafe { element.CachedName() }
                .map(|b| b.to_string())
                .unwrap_or_default();
            let lower = raw_name.trim().to_ascii_lowercase();
            if !lower.is_empty() {
                if lower == state.needle {
                    state.exact = Some((element.clone(), raw_name));
                    return;
                } else if state.substring.is_none()
                    && lower.contains(&state.needle)
                    && !zerodrag_core::safety::is_irreversible_control(&raw_name)
                {
                    state.substring = Some((element.clone(), raw_name));
                }
            }
        }

        if let Ok(children) = unsafe { element.GetCachedChildren() } {
            let len = unsafe { children.Length() }.unwrap_or(0);
            for i in 0..len {
                if state.exact.is_some() || state.visited >= MAX_UIA_ELEMENTS * 8 {
                    break;
                }
                if let Ok(child) = unsafe { children.GetElement(i) } {
                    unsafe { search_subtree(&child, depth + 1, state) };
                }
            }
        }
    }

    let mut state = MatchState {
        needle: needle.to_string(),
        exact: None,
        substring: None,
        visited: 0,
    };
    unsafe { search_subtree(&root, 0, &mut state) };

    let (target, matched_name) = state
        .exact
        .or(state.substring)
        .ok_or_else(|| format!("no enabled UI element matching \"{query}\""))?;

    if let Ok(pattern) = unsafe { target.GetCurrentPattern(UIA_InvokePatternId) }
        && let Ok(invoke) = pattern.cast::<IUIAutomationInvokePattern>()
        && unsafe { invoke.Invoke() }.is_ok()
    {
        return Ok(InvokeOutcome::Invoked(matched_name));
    }

    if let Ok(pattern) = unsafe { target.GetCurrentPattern(UIA_TogglePatternId) }
        && let Ok(toggle) = pattern.cast::<IUIAutomationTogglePattern>()
        && unsafe { toggle.Toggle() }.is_ok()
    {
        return Ok(InvokeOutcome::Invoked(matched_name));
    }

    if let Ok(pattern) = unsafe { target.GetCurrentPattern(UIA_SelectionItemPatternId) }
        && let Ok(sel) = pattern.cast::<IUIAutomationSelectionItemPattern>()
        && unsafe { sel.Select() }.is_ok()
    {
        return Ok(InvokeOutcome::Invoked(matched_name));
    }

    if let Ok(rect) = unsafe { target.CurrentBoundingRectangle() } {
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        if w > 0 && h > 0 {
            return Ok(InvokeOutcome::ClickAt {
                name: matched_name,
                x: rect.left + w / 2,
                y: rect.top + h / 2,
            });
        }
    }

    Err(format!(
        "element \"{matched_name}\" does not support Invoke/Toggle/Selection pattern and has no clickable bounds"
    ))
}

static SUPERVISED_UIA_ENABLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Enables the out-of-process supervised UIA worker (`zerodrag.exe --uia-worker`)
/// attached to a Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) so buggy
/// third-party COM/UIA trees can be killed and restarted without deadlocking ZeroDrag.
pub fn enable_supervised_uia_worker() {
    SUPERVISED_UIA_ENABLED.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Entry point for the out-of-process UIA worker (`zerodrag.exe --uia-worker`).
/// Reads 1-line commands from stdin and writes 1-line JSON `Result<Vec<UiElement>, String>`
/// responses to stdout. Exits cleanly on stdin EOF.
pub fn run_uia_worker_stdio() -> ! {
    #[cfg(windows)]
    {
        use std::io::{BufRead, Write};
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        };
        use windows::Win32::UI::Accessibility::{
            CUIAutomation, IUIAutomation, TreeScope_Subtree, UIA_BoundingRectanglePropertyId,
            UIA_ControlTypePropertyId, UIA_IsEnabledPropertyId, UIA_IsOffscreenPropertyId,
            UIA_IsPasswordPropertyId, UIA_NamePropertyId,
        };

        unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
                std::process::exit(2);
            }
            let Ok(automation) =
                CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
            else {
                CoUninitialize();
                std::process::exit(3);
            };
            let Ok(cache_req) = automation.CreateCacheRequest() else {
                CoUninitialize();
                std::process::exit(4);
            };
            let setup_ok = (|| -> windows::core::Result<()> {
                cache_req.AddProperty(UIA_NamePropertyId)?;
                cache_req.AddProperty(UIA_ControlTypePropertyId)?;
                cache_req.AddProperty(UIA_BoundingRectanglePropertyId)?;
                cache_req.AddProperty(UIA_IsEnabledPropertyId)?;
                cache_req.AddProperty(UIA_IsOffscreenPropertyId)?;
                cache_req.AddProperty(UIA_IsPasswordPropertyId)?;
                cache_req.SetTreeScope(TreeScope_Subtree)?;
                Ok(())
            })()
            .is_ok();
            if !setup_ok {
                CoUninitialize();
                std::process::exit(5);
            }

            let stdin = std::io::stdin();
            let mut stdout = std::io::stdout().lock();
            for line in stdin.lock().lines() {
                let Ok(cmd) = line else {
                    break;
                };
                if cmd.trim() != "snapshot" {
                    continue;
                }
                let res: Result<Vec<UiElement>, String> =
                    capture_foreground_tree(&automation, &cache_req);
                let json = serde_json::to_string(&res)
                    .unwrap_or_else(|e| format!("{{\"Err\":\"serialize failed: {e}\"}}"));
                if writeln!(stdout, "{json}").is_err() || stdout.flush().is_err() {
                    break;
                }
            }
            CoUninitialize();
        }
    }
    std::process::exit(0);
}

#[cfg(windows)]
struct SupervisedWorker {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    line_rx: mpsc::Receiver<Result<String, String>>,
    _job_handle: isize,
}

#[cfg(windows)]
impl Drop for SupervisedWorker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if self._job_handle != 0 {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(
                    windows::Win32::Foundation::HANDLE(self._job_handle as *mut std::ffi::c_void),
                );
            }
        }
    }
}

#[cfg(windows)]
fn create_kill_on_close_job() -> Option<isize> {
    use windows::Win32::System::JobObjects::{
        CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };

    unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
        .is_err()
        {
            let _ = windows::Win32::Foundation::CloseHandle(job);
            return None;
        }
        Some(job.0 as isize)
    }
}

#[cfg(windows)]
fn spawn_supervised_worker() -> Result<SupervisedWorker, String> {
    use std::io::BufRead;
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::AssignProcessToJobObject;

    let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    let job_handle = create_kill_on_close_job().unwrap_or(0);
    let mut child = Command::new(exe)
        .arg("--uia-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .spawn()
        .map_err(|e| format!("failed to spawn UIA worker: {e}"))?;

    if job_handle != 0 {
        unsafe {
            let _ = AssignProcessToJobObject(
                HANDLE(job_handle as *mut std::ffi::c_void),
                HANDLE(child.as_raw_handle()),
            );
        }
    }

    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| "UIA worker stdin unavailable".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "UIA worker stdout unavailable".to_string())?;
    let (line_tx, line_rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("zerodrag-uia-reader".into())
        .spawn(move || {
            let reader = std::io::BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(l) => {
                        if line_tx.send(Ok(l)).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = line_tx.send(Err(format!("UIA worker read error: {e}")));
                        break;
                    }
                }
            }
        });

    Ok(SupervisedWorker {
        child,
        stdin,
        line_rx,
        _job_handle: job_handle,
    })
}

#[cfg(windows)]
fn supervised_snapshot_foreground(timeout: std::time::Duration) -> Result<Vec<UiElement>, String> {
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};

    static WORKER: OnceLock<Mutex<Option<SupervisedWorker>>> = OnceLock::new();
    let mut guard = WORKER
        .get_or_init(|| Mutex::new(None))
        .lock()
        .map_err(|_| "Supervised UIA lock poisoned".to_string())?;

    let mut res = Err("Supervised UIA worker not started".to_string());
    for attempt in 0..2 {
        let cold_start = guard.is_none();
        if cold_start {
            *guard = Some(spawn_supervised_worker()?);
        }
        // Allow extra headroom on cold process launch + COM initialization.
        let effective_timeout = if cold_start {
            timeout.max(std::time::Duration::from_millis(2500))
        } else {
            timeout
        };
        res = {
            let worker = guard.as_mut().unwrap();
            if writeln!(worker.stdin, "snapshot").is_err() || worker.stdin.flush().is_err() {
                Err("UIA worker stdin closed".to_string())
            } else {
                match worker.line_rx.recv_timeout(effective_timeout) {
                    Ok(Ok(json_line)) => {
                        serde_json::from_str::<Result<Vec<UiElement>, String>>(&json_line)
                            .map_err(|e| format!("UIA worker JSON parse failed: {e}"))
                            .and_then(|inner| inner)
                    }
                    Ok(Err(err)) => Err(err),
                    Err(_) => Err("Supervised UIA worker timed out; restarting child".to_string()),
                }
            }
        };
        if res.is_ok() {
            break;
        }
        // Kill & drop stalled or crashed worker so the retry/next turn gets a clean process.
        *guard = None;
        let retryable = !cold_start && attempt == 0;
        if !retryable {
            break;
        }
    }
    res
}

#[cfg(windows)]
fn run_uia_sta_loop(rx: mpsc::Receiver<UiaCommand>, init_tx: mpsc::SyncSender<Result<(), String>>) {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationCacheRequest, TreeScope_Element,
        TreeScope_Subtree, UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId,
        UIA_IsEnabledPropertyId, UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId,
        UIA_NamePropertyId,
    };

    unsafe {
        let coinit = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if coinit.is_err() {
            let _ = init_tx.send(Err(format!("CoInitializeEx(STA) failed: {coinit:?}")));
            return;
        }

        let automation: IUIAutomation =
            match CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) {
                Ok(a) => a,
                Err(e) => {
                    let _ =
                        init_tx.send(Err(format!("CoCreateInstance(CUIAutomation) failed: {e}")));
                    CoUninitialize();
                    return;
                }
            };

        let cache_req: IUIAutomationCacheRequest = match automation.CreateCacheRequest() {
            Ok(req) => req,
            Err(e) => {
                let _ = init_tx.send(Err(format!("CreateCacheRequest failed: {e}")));
                CoUninitialize();
                return;
            }
        };

        let setup_res = (|| -> windows::core::Result<()> {
            cache_req.AddProperty(UIA_NamePropertyId)?;
            cache_req.AddProperty(UIA_ControlTypePropertyId)?;
            cache_req.AddProperty(UIA_BoundingRectanglePropertyId)?;
            cache_req.AddProperty(UIA_IsEnabledPropertyId)?;
            cache_req.AddProperty(UIA_IsOffscreenPropertyId)?;
            cache_req.AddProperty(UIA_IsPasswordPropertyId)?;
            cache_req.SetTreeScope(TreeScope_Subtree)?;
            Ok(())
        })();

        if let Err(e) = setup_res {
            let _ = init_tx.send(Err(format!("IUIAutomationCacheRequest setup failed: {e}")));
            CoUninitialize();
            return;
        }

        let bounds_cache_req: IUIAutomationCacheRequest = match automation.CreateCacheRequest() {
            Ok(req) => req,
            Err(e) => {
                let _ = init_tx.send(Err(format!("CreateCacheRequest(bounds) failed: {e}")));
                CoUninitialize();
                return;
            }
        };

        let bounds_setup_res = (|| -> windows::core::Result<()> {
            bounds_cache_req.AddProperty(UIA_ControlTypePropertyId)?;
            bounds_cache_req.AddProperty(UIA_BoundingRectanglePropertyId)?;
            bounds_cache_req.SetTreeScope(TreeScope_Element)?;
            Ok(())
        })();

        if let Err(e) = bounds_setup_res {
            let _ = init_tx.send(Err(format!(
                "IUIAutomationCacheRequest(bounds) setup failed: {e}"
            )));
            CoUninitialize();
            return;
        }

        let _ = init_tx.send(Ok(()));

        while let Ok(cmd) = rx.recv() {
            match cmd {
                UiaCommand::FocusedEdit(reply) => {
                    if !reply.is_closed() {
                        let _ = reply.send(focused_edit_info(&automation));
                    }
                }
                UiaCommand::SnapshotForeground(reply) => {
                    if reply.is_closed() {
                        continue;
                    }
                    let res = capture_foreground_tree(&automation, &cache_req);
                    let _ = reply.send(res);
                }
                UiaCommand::FindElementBounds {
                    name,
                    control_type,
                    expected_bounds,
                    reply,
                } => {
                    if reply.is_closed() {
                        continue;
                    }
                    let res = find_foreground_element_bounds(
                        &automation,
                        &bounds_cache_req,
                        &name,
                        &control_type,
                        expected_bounds,
                    );
                    let _ = reply.send(res);
                }
                UiaCommand::InvokeByName {
                    query,
                    needle,
                    reply,
                } => {
                    let res =
                        invoke_foreground_element_by_name(&automation, &cache_req, &query, &needle);
                    let _ = reply.send(res);
                }
            }
        }

        CoUninitialize();
    }
}

fn pick_closest_bounds(
    candidates: &[[i32; 4]],
    expected_bounds: Option<[i32; 4]>,
) -> Option<[i32; 4]> {
    let mut valid = candidates
        .iter()
        .copied()
        .filter(|b| b[2] > b[0] && b[3] > b[1]);
    match expected_bounds {
        Some(exp) => valid.min_by_key(|b| {
            (b[0] - exp[0]).unsigned_abs() as u64 + (b[1] - exp[1]).unsigned_abs() as u64
        }),
        None => valid.next(),
    }
}

fn control_type_matches(actual: &str, expected: &str) -> bool {
    let expected = expected.trim();
    expected.is_empty() || actual.eq_ignore_ascii_case(expected)
}

#[cfg(windows)]
fn find_foreground_element_bounds(
    automation: &windows::Win32::UI::Accessibility::IUIAutomation,
    cache_req: &windows::Win32::UI::Accessibility::IUIAutomationCacheRequest,
    name: &str,
    control_type: &str,
    expected_bounds: Option<[i32; 4]>,
) -> Result<Option<[i32; 4]>, String> {
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{TreeScope_Subtree, UIA_NamePropertyId};
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() {
            return Ok(None);
        }
        let root = match automation.ElementFromHandle(hwnd) {
            Ok(r) => r,
            Err(_) => return Ok(None),
        };
        let cond = automation
            .CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(name))
            .map_err(|e| format!("CreatePropertyCondition failed: {e}"))?;
        let array = match root.FindAllBuildCache(TreeScope_Subtree, &cond, cache_req) {
            Ok(arr) => arr,
            Err(_) => return Ok(None),
        };
        let expected_ct = control_type.trim();
        let len = array.Length().unwrap_or(0);
        let mut candidates = Vec::new();
        for i in 0..len {
            if let Ok(el) = array.GetElement(i) {
                if !expected_ct.is_empty() {
                    let actual_ct = el
                        .CachedControlType()
                        .map(control_type_name)
                        .unwrap_or_default();
                    if !control_type_matches(&actual_ct, expected_ct) {
                        continue;
                    }
                }
                if let Ok(rect) = el.CachedBoundingRectangle()
                    && rect.right > rect.left
                    && rect.bottom > rect.top
                {
                    candidates.push([rect.left, rect.top, rect.right, rect.bottom]);
                }
            }
        }
        Ok(pick_closest_bounds(&candidates, expected_bounds))
    }
}

#[cfg(windows)]
unsafe fn capture_foreground_tree(
    automation: &windows::Win32::UI::Accessibility::IUIAutomation,
    cache_req: &windows::Win32::UI::Accessibility::IUIAutomationCacheRequest,
) -> Result<Vec<UiElement>, String> {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return Err("Foreground unavailable during privacy check".into());
    }

    let root = match unsafe { automation.ElementFromHandleBuildCache(hwnd, cache_req) } {
        Ok(el) => el,
        Err(e) if e.code().0 as u32 == 0x8004_0201 => {
            // Window closed or stopped accepting events while snapshot ran.
            return Err("Foreground unavailable during privacy check".into());
        }
        Err(e) => return Err(format!("ElementFromHandleBuildCache failed: {e}")),
    };

    let mut out = Vec::new();
    unsafe { collect_cached_subtree(&root, 0, &mut out) }?;
    if unsafe { GetForegroundWindow() } != hwnd {
        return Err("Foreground changed during privacy check".into());
    }
    Ok(out)
}

#[cfg(windows)]
unsafe fn collect_cached_subtree(
    element: &windows::Win32::UI::Accessibility::IUIAutomationElement,
    depth: usize,
    out: &mut Vec<UiElement>,
) -> Result<(), String> {
    // Keep the normal planner budget, but inspect password flags beyond it.
    // A separate recursion bound protects the STA thread on malformed trees.
    if depth > 128 {
        return Err("UIA depth exceeded privacy scan limit".into());
    }
    let in_budget = depth <= MAX_UIA_DEPTH && out.len() < MAX_UIA_ELEMENTS;
    let password_flag = unsafe { element.CachedIsPassword() }.map(|b| b.as_bool());
    if in_budget || !matches!(password_flag, Ok(false)) {
        let control_type = unsafe { element.CachedControlType() }
            .map(control_type_name)
            .unwrap_or_else(|_| "Unknown".to_string());

        // Unsupported password metadata on ordinary non-editable controls is common.
        let is_password =
            password_flag.unwrap_or(matches!(control_type.as_str(), "Edit" | "ComboBox"));

        let name = if is_password {
            "[REDACTED]".to_string()
        } else {
            unsafe { element.CachedName() }
                .map(|b| b.to_string())
                .unwrap_or_default()
        };

        let bounds = unsafe { element.CachedBoundingRectangle() }
            .map(|r| [r.left, r.top, r.right, r.bottom])
            .unwrap_or([0, 0, 0, 0]);

        let is_enabled = unsafe { element.CachedIsEnabled() }
            .map(|b| b.as_bool())
            .unwrap_or(false);
        let is_offscreen = unsafe { element.CachedIsOffscreen() }
            .map(|b| b.as_bool())
            .unwrap_or(false);

        let has_area = bounds[2] > bounds[0] && bounds[3] > bounds[1];
        let is_interactive = matches!(
            control_type.as_str(),
            "Button"
                | "Edit"
                | "ComboBox"
                | "CheckBox"
                | "RadioButton"
                | "MenuItem"
                | "TabItem"
                | "ListItem"
                | "TreeItem"
                | "Hyperlink"
                | "Document"
                | "Slider"
        );

        if is_password && !has_area {
            return Err("Password field has no reliable bounds".into());
        }
        if is_password
            || (in_budget
                && has_area
                && !is_offscreen
                && (is_interactive || !name.trim().is_empty()))
        {
            out.push(UiElement {
                name,
                control_type,
                bounds,
                is_enabled,
                is_password,
            });
        }
    }

    if let Ok(children) = unsafe { element.GetCachedChildren() } {
        let len = unsafe { children.Length() }
            .map_err(|_| "Cannot enumerate controls for privacy check")?;
        for i in 0..len {
            let child =
                unsafe { children.GetElement(i) }.map_err(|_| "UIA privacy scan interrupted")?;
            unsafe { collect_cached_subtree(&child, depth + 1, out) }?;
        }
    }
    Ok(())
}

#[cfg(windows)]
#[allow(non_upper_case_globals)]
fn control_type_name(id: windows::Win32::UI::Accessibility::UIA_CONTROLTYPE_ID) -> String {
    use windows::Win32::UI::Accessibility::*;

    match id {
        UIA_ButtonControlTypeId => "Button",
        UIA_CheckBoxControlTypeId => "CheckBox",
        UIA_ComboBoxControlTypeId => "ComboBox",
        UIA_CustomControlTypeId => "Custom",
        UIA_DocumentControlTypeId => "Document",
        UIA_EditControlTypeId => "Edit",
        UIA_GroupControlTypeId => "Group",
        UIA_HyperlinkControlTypeId => "Hyperlink",
        UIA_ImageControlTypeId => "Image",
        UIA_ListControlTypeId => "List",
        UIA_ListItemControlTypeId => "ListItem",
        UIA_MenuControlTypeId => "Menu",
        UIA_MenuItemControlTypeId => "MenuItem",
        UIA_PaneControlTypeId => "Pane",
        UIA_RadioButtonControlTypeId => "RadioButton",
        UIA_ScrollBarControlTypeId => "ScrollBar",
        UIA_SliderControlTypeId => "Slider",
        UIA_TabControlTypeId => "Tab",
        UIA_TabItemControlTypeId => "TabItem",
        UIA_TextControlTypeId => "Text",
        UIA_ToolBarControlTypeId => "ToolBar",
        UIA_TreeControlTypeId => "Tree",
        UIA_TreeItemControlTypeId => "TreeItem",
        UIA_WindowControlTypeId => "Window",
        _ => return format!("ControlType({})", id.0),
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_ui_element_redacts_password_name() {
        let elem = UiElement {
            name: "s3cr3t-passw0rd".to_string(),
            control_type: "Edit".to_string(),
            bounds: [10, 20, 210, 50],
            is_enabled: true,
            is_password: true,
        };

        let sanitized = sanitize_ui_element(elem);
        assert!(sanitized.is_password);
        assert_eq!(sanitized.name, "[REDACTED]");
        assert_eq!(sanitized.control_type, "Edit");
        assert_eq!(sanitized.bounds, [10, 20, 210, 50]);
    }

    #[test]
    fn sanitize_ui_elements_preserves_non_password_and_redacts_password() {
        let input = vec![
            UiElement {
                name: "Username".to_string(),
                control_type: "Edit".to_string(),
                bounds: [0, 0, 100, 30],
                is_enabled: true,
                is_password: false,
            },
            UiElement {
                name: "hunter2".to_string(),
                control_type: "Edit".to_string(),
                bounds: [0, 40, 100, 70],
                is_enabled: true,
                is_password: true,
            },
        ];

        let out = sanitize_ui_elements(input);
        assert_eq!(out[0].name, "Username");
        assert_eq!(out[1].name, "[REDACTED]");
    }

    #[test]
    fn invoke_element_by_name_rejects_empty_query() {
        assert!(invoke_element_by_name("").is_err());
        assert!(invoke_element_by_name("   ").is_err());
    }

    #[test]
    fn pick_closest_bounds_handles_duplicates_and_ignores_zero_area() {
        let candidates = [
            [700, 1400, 740, 1440], // bottom bar "Play"
            [197, 226, 197, 226],   // zero-area bogus rect
            [200, 230, 240, 270],   // actual search-result "Play" (shifted by 3,4 px)
        ];
        let expected = [197, 226, 237, 266];
        assert_eq!(
            pick_closest_bounds(&candidates, Some(expected)),
            Some([200, 230, 240, 270])
        );
        assert_eq!(
            pick_closest_bounds(&[[10, 10, 10, 20]], Some(expected)),
            None
        );
    }

    #[test]
    fn control_type_matches_is_case_insensitive_and_allows_empty() {
        assert!(control_type_matches("Button", ""));
        assert!(control_type_matches("Button", "  "));
        assert!(control_type_matches("Button", "button"));
        assert!(control_type_matches("Button", "Button"));
        assert!(!control_type_matches("Text", "Button"));
    }
}

#[test]
fn spotify_process_is_exact_not_a_title_match() {
    assert!(spotify_process("SPOTIFY.exe"));
    assert!(!spotify_process("Spotify - Chrome"));
    assert!(!spotify_process("SpotifyHelper.exe"));
    assert!(!spotify_process(""));
}
