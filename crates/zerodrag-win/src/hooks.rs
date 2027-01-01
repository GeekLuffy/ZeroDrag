use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

/// Unique tag stamped into `dwExtraInfo` on every synthetic `SendInput` call
/// so low-level hooks can distinguish ZeroDrag's own input from physical user input.
pub const ZERODRAG_EXTRA_INFO: usize = 0x5A44_5247; // "ZDRG"

/// Maximum gap (ms) between two physical `Esc` presses to trip the kill switch.
pub const DOUBLE_ESC_WINDOW_MS: u64 = 400;

/// Grace window (ms) after arming Drive mode so releasing the Run button click
/// does not immediately trigger a false-positive user takeover.
pub const TAKEOVER_GRACE_MS: u64 = 450;

/// Reason why `SafetyHookState::aborted` was set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum AbortReason {
    None = 0,
    DoubleEsc = 1,
    StopRequested = 2,
    BargeIn = 3,
}

impl AbortReason {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::DoubleEsc,
            2 => Self::StopRequested,
            3 => Self::BargeIn,
            _ => Self::None,
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::DoubleEsc => "aborted by double-Esc kill switch",
            Self::StopRequested => "aborted by stop request",
            Self::BargeIn => "aborted by voice barge-in",
            Self::None => "aborted",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum InputOrigin {
    Physical,
    ZeroDrag,
    OtherInjected,
}

pub fn input_origin(injected: bool, extra: usize) -> InputOrigin {
    if extra == ZERODRAG_EXTRA_INFO {
        InputOrigin::ZeroDrag
    } else if injected {
        InputOrigin::OtherInjected
    } else {
        InputOrigin::Physical
    }
}

/// Lock-free safety state shared between the dedicated `WH_KEYBOARD_LL` / `WH_MOUSE_LL`
/// hook thread and the async agent loop.
#[derive(Debug, Default)]
pub struct SafetyHookState {
    pub aborted: Arc<AtomicBool>,
    pub user_takeover: AtomicBool,
    pub agent_driving: AtomicBool,
    pub pause_requested: AtomicBool,
    pub ptt_held: AtomicBool,
    pub ptt_seen_by_audio: AtomicBool,
    abort_reason: AtomicU8,
    abort_gen: AtomicU64,
    approval_down: AtomicBool,
    approval_armed: AtomicBool,
    swallow_f8: AtomicBool,
    approval_seq: AtomicU64,
    esc_down: AtomicBool,
    driving_armed_ms: AtomicU64,
    last_esc_ms: AtomicU64,
}

impl SafetyHookState {
    pub fn approval_sequence(&self) -> u64 {
        self.approval_seq.load(Ordering::SeqCst)
    }

    pub fn arm_approval(&self) -> Result<u64, String> {
        let seq = self.approval_sequence();
        self.approval_armed
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| "Another approval is already waiting")?;
        Ok(seq)
    }

    pub fn disarm_approval(&self) {
        self.approval_armed.store(false, Ordering::SeqCst);
    }

    fn approval_key(&self, origin: InputOrigin, down: bool) -> bool {
        if origin != InputOrigin::Physical {
            return false;
        }
        let held = self.approval_down.swap(down, Ordering::SeqCst);
        if !down {
            return self.swallow_f8.swap(false, Ordering::SeqCst);
        }
        if !held && self.approval_armed.load(Ordering::SeqCst) {
            self.swallow_f8.store(true, Ordering::SeqCst);
            self.approval_seq.fetch_add(1, Ordering::SeqCst);
        }
        self.swallow_f8.load(Ordering::SeqCst)
    }

    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn is_aborted(&self) -> bool {
        self.aborted.load(Ordering::SeqCst)
    }

    pub fn abort_with(&self, reason: AbortReason) {
        self.abort_reason.store(reason as u8, Ordering::SeqCst);
        self.abort_gen.fetch_add(1, Ordering::SeqCst);
        self.aborted.store(true, Ordering::SeqCst);
    }

    pub fn abort_gen(&self) -> u64 {
        self.abort_gen.load(Ordering::SeqCst)
    }

    pub fn abort_reason(&self) -> AbortReason {
        AbortReason::from_u8(self.abort_reason.load(Ordering::SeqCst))
    }

    pub fn abort_message(&self) -> &'static str {
        self.abort_reason().message()
    }

    pub fn is_ptt_held(&self) -> bool {
        self.ptt_held.load(Ordering::SeqCst)
    }

    pub fn record_ptt_key(&self, down: bool) {
        self.ptt_held.store(down, Ordering::SeqCst);
    }

    pub fn reset(&self) {
        self.disarm_approval();
        self.approval_down.store(false, Ordering::SeqCst);
        self.aborted.store(false, Ordering::SeqCst);
        self.abort_reason
            .store(AbortReason::None as u8, Ordering::SeqCst);
        self.user_takeover.store(false, Ordering::SeqCst);
        self.ptt_held.store(false, Ordering::SeqCst);
        self.ptt_seen_by_audio.store(false, Ordering::SeqCst);
        self.esc_down.store(false, Ordering::SeqCst);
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
        // Ignore Windows auto-repeat while Esc is already held down.
        if self.esc_down.swap(true, Ordering::SeqCst) {
            return false;
        }
        let prev = self.last_esc_ms.swap(now_ms, Ordering::SeqCst);
        if prev != 0 && now_ms.saturating_sub(prev) <= DOUBLE_ESC_WINDOW_MS {
            self.abort_with(AbortReason::DoubleEsc);
            return true;
        }
        false
    }

    pub fn record_physical_esc_up(&self) {
        self.esc_down.store(false, Ordering::SeqCst);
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
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let start = START.get_or_init(std::time::Instant::now);
    // Offset by 1 so timestamps are always non-zero (0 denotes "unset").
    start.elapsed().as_millis() as u64 + 1
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::sync::OnceLock;
    use std::thread::{self, JoinHandle};
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_F8, VK_RCONTROL};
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
            let origin = input_origin(kb.flags.0 & LLKHF_INJECTED.0 != 0, kb.dwExtraInfo);
            if origin == InputOrigin::Physical
                && let Some(state) = HOOK_STATE.get()
            {
                let msg = wparam.0 as u32;
                if kb.vkCode == VK_F8.0 as u32
                    && state.approval_key(origin, matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN))
                {
                    return LRESULT(1);
                }
                if kb.vkCode == VK_RCONTROL.0 as u32 {
                    match msg {
                        WM_KEYDOWN | WM_SYSKEYDOWN => state.record_ptt_key(true),
                        WM_KEYUP | WM_SYSKEYUP => state.record_ptt_key(false),
                        _ => {}
                    }
                } else if kb.vkCode == VK_ESCAPE.0 as u32 {
                    match msg {
                        WM_KEYDOWN | WM_SYSKEYDOWN => {
                            state.record_physical_esc(now_epoch_ms());
                        }
                        WM_KEYUP | WM_SYSKEYUP => state.record_physical_esc_up(),
                        _ => {}
                    }
                } else if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                    state.record_physical_input();
                }
            }
        }
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 {
            let ms = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            let origin = input_origin(ms.flags & LLMHF_INJECTED != 0, ms.dwExtraInfo);
            if origin == InputOrigin::Physical {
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

    pub fn is_rctrl_down() -> bool {
        unsafe {
            (windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(VK_RCONTROL.0 as i32)
                as u16)
                & 0x8000
                != 0
        }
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
pub use win_impl::{HookHandle, is_rctrl_down};

#[cfg(target_os = "linux")]
#[path = "linux/hooks.rs"]
mod linux_impl;
#[cfg(target_os = "linux")]
pub use linux_impl::{HookHandle, global_hook_status};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_esc_within_window_trips_abort() {
        let state = SafetyHookState::new();
        assert!(!state.record_physical_esc(1000));
        assert!(!state.is_aborted());
        state.record_physical_esc_up();
        assert!(state.record_physical_esc(1250));
        assert!(state.is_aborted());
    }

    #[test]
    fn slow_esc_does_not_trip_abort() {
        let state = SafetyHookState::new();
        assert!(!state.record_physical_esc(1000));
        state.record_physical_esc_up();
        assert!(!state.record_physical_esc(1600));
        assert!(!state.is_aborted());
        assert_eq!(state.abort_reason(), AbortReason::None);
    }

    #[test]
    fn esc_auto_repeat_does_not_trip_double_esc() {
        let state = SafetyHookState::new();
        assert!(!state.record_physical_esc(1000));
        // Repeated keydown without keyup (Windows auto-repeat) must be ignored.
        assert!(!state.record_physical_esc(1100));
        assert!(!state.record_physical_esc(1200));
        assert!(!state.is_aborted());
        // After keyup, a real second press within the window trips DoubleEsc.
        state.record_physical_esc_up();
        assert!(state.record_physical_esc(1300));
        assert_eq!(state.abort_reason(), AbortReason::DoubleEsc);
        assert_eq!(state.abort_message(), "aborted by double-Esc kill switch");
    }

    #[test]
    fn abort_reason_reports_accurate_message_and_resets() {
        let state = SafetyHookState::new();
        assert_eq!(state.abort_gen(), 0);
        state.abort_with(AbortReason::BargeIn);
        assert!(state.is_aborted());
        assert_eq!(state.abort_gen(), 1);
        assert_eq!(state.abort_reason(), AbortReason::BargeIn);
        assert_eq!(state.abort_message(), "aborted by voice barge-in");

        state.abort_with(AbortReason::StopRequested);
        assert_eq!(state.abort_gen(), 2);
        assert_eq!(state.abort_reason(), AbortReason::StopRequested);
        assert_eq!(state.abort_message(), "aborted by stop request");

        state.reset();
        assert!(!state.is_aborted());
        assert_eq!(state.abort_reason(), AbortReason::None);
        assert_eq!(state.abort_gen(), 2);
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

#[test]
fn approval_requires_a_new_physical_edge() {
    let state = SafetyHookState::new();
    assert_eq!(
        input_origin(true, ZERODRAG_EXTRA_INFO),
        InputOrigin::ZeroDrag
    );
    assert_eq!(input_origin(true, 0), InputOrigin::OtherInjected);
    for source in [
        input_origin(true, 0),
        input_origin(false, ZERODRAG_EXTRA_INFO),
    ] {
        state.approval_key(source, true);
    }
    assert_eq!(state.arm_approval().unwrap(), 0);
    state.approval_key(input_origin(false, 0), true);
    state.approval_key(InputOrigin::OtherInjected, false);
    state.approval_key(InputOrigin::Physical, true);
    assert_eq!(state.approval_sequence(), 1);
    state.approval_key(InputOrigin::Physical, false);
    state.approval_key(InputOrigin::Physical, true);
    assert_eq!(state.approval_sequence(), 2);
}

#[test]
fn f8_is_consumed_only_for_an_armed_approval() {
    let state = SafetyHookState::new();
    assert!(!state.approval_key(InputOrigin::Physical, true));
    state.reset();
    assert_eq!(state.arm_approval().unwrap(), 0);
    assert!(!state.approval_key(InputOrigin::OtherInjected, true));
    assert_eq!(state.approval_sequence(), 0);
    assert!(state.approval_key(InputOrigin::Physical, true));
    state.disarm_approval();
    assert!(state.approval_key(InputOrigin::Physical, false));
    assert!(!state.approval_key(InputOrigin::Physical, true));
    assert_eq!(state.approval_sequence(), 1);
}
