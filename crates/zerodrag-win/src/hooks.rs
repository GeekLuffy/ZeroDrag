use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Unique tag stamped into `dwExtraInfo` on every synthetic `SendInput` call
/// so low-level hooks can distinguish ZeroDrag's own input from physical user input.
pub const ZERODRAG_EXTRA_INFO: usize = 0x5A44_5247; // "ZDRG"

/// Maximum gap (ms) between two physical `Esc` presses to trip the kill switch.
pub const DOUBLE_ESC_WINDOW_MS: u64 = 400;

/// Grace window (ms) after arming Drive mode so releasing the Run button click
/// does not immediately trigger a false-positive user takeover.
pub const TAKEOVER_GRACE_MS: u64 = 450;

/// Lock-free safety state shared between the dedicated `WH_KEYBOARD_LL` / `WH_MOUSE_LL`
/// hook thread and the async agent loop.
#[derive(Debug, Default)]
pub struct SafetyHookState {
    pub aborted: AtomicBool,
    pub user_takeover: AtomicBool,
    pub agent_driving: AtomicBool,
    pub ptt_held: AtomicBool,
    driving_armed_ms: AtomicU64,
    last_esc_ms: AtomicU64,
}

impl SafetyHookState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn is_aborted(&self) -> bool {
        self.aborted.load(Ordering::SeqCst)
    }

    pub fn is_ptt_held(&self) -> bool {
        self.ptt_held.load(Ordering::SeqCst)
    }

    pub fn record_ptt_key(&self, down: bool) {
        self.ptt_held.store(down, Ordering::SeqCst);
    }

    pub fn reset(&self) {
        self.aborted.store(false, Ordering::SeqCst);
        self.user_takeover.store(false, Ordering::SeqCst);
        self.ptt_held.store(false, Ordering::SeqCst);
        self.last_esc_ms.store(0, Ordering::SeqCst);
    }

    /// Arms or disarms Drive mode, recording the timestamp for the takeover grace window.
    pub fn set_driving(&self, driving: bool) {
        if driving {
            self.driving_armed_ms
                .store(now_epoch_ms(), Ordering::SeqCst);
        }
        self.agent_driving.store(driving, Ordering::SeqCst);
    }

    /// Processes a physical `Esc` key-down timestamp (ms). Returns `true` if double-`Esc` tripped.
    pub fn record_physical_esc(&self, now_ms: u64) -> bool {
        let prev = self.last_esc_ms.swap(now_ms, Ordering::SeqCst);
        if prev != 0 && now_ms.saturating_sub(prev) <= DOUBLE_ESC_WINDOW_MS {
            self.aborted.store(true, Ordering::SeqCst);
            return true;
        }
        false
    }

    /// Marks physical user takeover if the agent is currently driving outside the grace window.
    pub fn record_physical_input(&self) -> bool {
        if self.agent_driving.load(Ordering::SeqCst) {
            let armed_at = self.driving_armed_ms.load(Ordering::SeqCst);
            if armed_at != 0 && now_epoch_ms().saturating_sub(armed_at) < TAKEOVER_GRACE_MS {
                return false;
            }
            self.user_takeover.store(true, Ordering::SeqCst);
            return true;
        }
        false
    }
}

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::sync::OnceLock;
    use std::thread::{self, JoinHandle};
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RCONTROL};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_INJECTED,
        LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, PostThreadMessageW, SetWindowsHookExW,
        TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP,
        WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_QUIT, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    static HOOK_STATE: OnceLock<Arc<SafetyHookState>> = OnceLock::new();

    unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 {
            let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            let injected =
                (kb.flags.0 & LLKHF_INJECTED.0) != 0 || kb.dwExtraInfo == ZERODRAG_EXTRA_INFO;

            if !injected && let Some(state) = HOOK_STATE.get() {
                let msg = wparam.0 as u32;
                if kb.vkCode == VK_RCONTROL.0 as u32 {
                    match msg {
                        WM_KEYDOWN | WM_SYSKEYDOWN => state.record_ptt_key(true),
                        WM_KEYUP | WM_SYSKEYUP => state.record_ptt_key(false),
                        _ => {}
                    }
                } else if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                    if kb.vkCode == VK_ESCAPE.0 as u32 {
                        state.record_physical_esc(now_epoch_ms());
                    } else {
                        state.record_physical_input();
                    }
                }
            }
        }
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 {
            let ms = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            let injected =
                (ms.flags & LLMHF_INJECTED) != 0 || ms.dwExtraInfo == ZERODRAG_EXTRA_INFO;

            if !injected {
                let msg = wparam.0 as u32;
                if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN)
                    && let Some(state) = HOOK_STATE.get()
                {
                    state.record_physical_input();
                }
            }
        }
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    pub struct HookHandle {
        thread_id: u32,
        join: Option<JoinHandle<()>>,
    }

    impl HookHandle {
        pub fn spawn(state: Arc<SafetyHookState>) -> Result<Self, String> {
            let _ = HOOK_STATE.set(state);
            let (tx, rx) = std::sync::mpsc::channel::<Result<u32, String>>();

            let join = thread::Builder::new()
                .name("zerodrag-ll-hooks".into())
                .spawn(move || unsafe {
                    let tid = GetCurrentThreadId();
                    let kb_hook =
                        match SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), None, 0) {
                            Ok(h) => h,
                            Err(e) => {
                                let _ = tx.send(Err(e.to_string()));
                                return;
                            }
                        };
                    let ms_hook = match SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0) {
                        Ok(h) => h,
                        Err(e) => {
                            let _ = UnhookWindowsHookEx(kb_hook);
                            let _ = tx.send(Err(e.to_string()));
                            return;
                        }
                    };

                    let _ = tx.send(Ok(tid));
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    let _ = UnhookWindowsHookEx(ms_hook);
                    let _ = UnhookWindowsHookEx(kb_hook);
                })
                .map_err(|e| e.to_string())?;

            let thread_id = rx.recv().map_err(|e| e.to_string())??;
            Ok(Self {
                thread_id,
                join: Some(join),
            })
        }
    }

    impl Drop for HookHandle {
        fn drop(&mut self) {
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
        }
    }
}

#[cfg(windows)]
pub use win_impl::HookHandle;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_esc_within_window_trips_abort() {
        let state = SafetyHookState::new();
        assert!(!state.record_physical_esc(1000));
        assert!(!state.is_aborted());
        assert!(state.record_physical_esc(1250));
        assert!(state.is_aborted());
    }

    #[test]
    fn slow_esc_does_not_trip_abort() {
        let state = SafetyHookState::new();
        assert!(!state.record_physical_esc(1000));
        assert!(!state.record_physical_esc(1600));
        assert!(!state.is_aborted());
    }

    #[test]
    fn physical_input_triggers_takeover_only_when_driving() {
        let state = SafetyHookState::new();
        assert!(!state.record_physical_input());
        state.agent_driving.store(true, Ordering::SeqCst);
        assert!(state.record_physical_input());
        assert!(state.user_takeover.load(Ordering::SeqCst));
    }

    #[test]
    fn ptt_key_tracks_hold_without_abort_or_takeover() {
        let state = SafetyHookState::new();
        assert!(!state.is_ptt_held());

        state.agent_driving.store(true, Ordering::SeqCst);
        state.record_ptt_key(true);
        assert!(state.is_ptt_held());
        assert!(!state.is_aborted());
        assert!(!state.user_takeover.load(Ordering::SeqCst));

        state.record_ptt_key(false);
        assert!(!state.is_ptt_held());
    }

    #[test]
    fn reset_clears_ptt_held() {
        let state = SafetyHookState::new();
        state.record_ptt_key(true);
        assert!(state.is_ptt_held());
        state.reset();
        assert!(!state.is_ptt_held());
    }
}
