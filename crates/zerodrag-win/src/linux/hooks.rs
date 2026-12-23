//! Global emergency stop / push-to-talk. Poll current state only, never collect
//! or persist a keyboard event stream. Only physical evdev devices can approve.
use super::{AbortReason, InputOrigin, SafetyHookState, now_epoch_ms};
use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

#[derive(Default, Clone, Copy)]
struct Keys {
    esc: bool,
    ptt: bool,
    f8: bool,
}

fn key(bits: &[u8], code: usize) -> bool {
    bits[code / 8] & (1 << (code % 8)) != 0
}

fn keyboard_devices() -> Vec<File> {
    let Ok(entries) = fs::read_dir("/sys/class/input") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let id = name.to_str()?.strip_prefix("event")?.parse::<u32>().ok()?;
            let physical = entry.path().canonicalize().ok()?;
            if physical.starts_with("/sys/devices/virtual") {
                return None;
            }
            let capabilities = fs::read_to_string(physical.join("device/capabilities/key")).ok()?;
            // sysfs prints most significant machine word first. Require Esc,
            // A and Enter so media-only devices do not mask unavailable hooks.
            let low = u64::from_str_radix(capabilities.split_whitespace().last()?, 16).ok()?;
            let mask = (1 << 1) | (1 << 30) | (1 << 28);
            if low & mask != mask {
                return None;
            }
            File::open(format!("/dev/input/event{id}")).ok()
        })
        .collect()
}

fn device_keys(file: &File) -> Option<Keys> {
    // EVIOCGKEY(16), Linux x86_64. Read only the bitmap containing our keys.
    const GET_KEYS: libc::c_ulong = 0x80104518;
    let mut bits = [0u8; 16];
    // SAFETY: request specifies the exact size of bits; file owns the fd.
    if unsafe { libc::ioctl(file.as_raw_fd(), GET_KEYS, bits.as_mut_ptr()) } < 0 {
        return None;
    }
    Some(Keys {
        esc: key(&bits, 1),
        ptt: key(&bits, 97),
        f8: key(&bits, 66),
    })
}

#[repr(C)]
struct Cookie {
    sequence: libc::c_uint,
}

#[repr(C)]
struct KeymapReply {
    response: u8,
    pad: u8,
    sequence: u16,
    length: u32,
    keys: [u8; 32],
}

type Connection = *mut libc::c_void;

#[link(name = "xcb")]
unsafe extern "C" {
    fn xcb_connect(display: *const libc::c_char, screen: *mut libc::c_int) -> Connection;
    fn xcb_connection_has_error(c: Connection) -> libc::c_int;
    fn xcb_query_keymap(c: Connection) -> Cookie;
    fn xcb_query_keymap_reply(
        c: Connection,
        cookie: Cookie,
        error: *mut *mut libc::c_void,
    ) -> *mut KeymapReply;
    fn xcb_disconnect(c: Connection);
}

struct X11(Connection);

impl Drop for X11 {
    fn drop(&mut self) {
        // SAFETY: owns the only handle to a non-null XCB connection.
        unsafe { xcb_disconnect(self.0) };
    }
}

impl X11 {
    fn connect() -> Option<Self> {
        if std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("wayland"))
            || std::env::var_os("DISPLAY").is_none()
        {
            return None;
        }
        // SAFETY: both arguments are optional. XCB reads DISPLAY itself.
        let conn = unsafe { xcb_connect(std::ptr::null(), std::ptr::null_mut()) };
        if conn.is_null() {
            return None;
        }
        let display = Self(conn);
        // SAFETY: the connection lives until display is dropped.
        (unsafe { xcb_connection_has_error(conn) } == 0).then_some(display)
    }

    fn keys(&self) -> Option<Keys> {
        // SAFETY: checked request and reply on the same live connection;
        // the result belongs to this call and is freed exactly once.
        unsafe {
            let reply =
                xcb_query_keymap_reply(self.0, xcb_query_keymap(self.0), std::ptr::null_mut());
            if reply.is_null() {
                return None;
            }
            let bits = (*reply).keys;
            libc::free(reply.cast());
            // Standard Xorg evdev keycode offset is 8. XTest and real keys
            // cannot be distinguished here, so never grant approvals via X11.
            Some(Keys {
                esc: key(&bits, 1 + 8),
                ptt: key(&bits, 97 + 8),
                f8: false,
            })
        }
    }
}

enum Source {
    Physical(Vec<File>),
    X11(X11),
}

impl Source {
    fn open() -> Result<Self, String> {
        let devices: Vec<_> = keyboard_devices()
            .into_iter()
            .filter(|f| device_keys(f).is_some())
            .collect();
        if !devices.is_empty() {
            return Ok(Self::Physical(devices));
        }
        if let Some(x) = X11::connect()
            && x.keys().is_some()
        {
            return Ok(Self::X11(x));
        }
        Err("Global double-Esc, Right Ctrl and physical F8 unavailable. Wayland requires permission to read a physical keyboard under /dev/input. Use the Stop button.".into())
    }

    fn description(&self) -> &'static str {
        match self {
            Self::Physical(_) => "physical evdev keyboard",
            Self::X11(_) => {
                "X11 double-Esc and Right Ctrl available. Physical F8 requires permission to read the keyboard under /dev/input."
            }
        }
    }

    fn keys(&self) -> Option<Keys> {
        match self {
            Self::X11(x) => x.keys(),
            Self::Physical(devices) => devices.iter().filter_map(device_keys).reduce(|a, b| Keys {
                esc: a.esc || b.esc,
                ptt: a.ptt || b.ptt,
                f8: a.f8 || b.f8,
            }),
        }
    }
}

pub fn global_hook_status() -> Result<&'static str, String> {
    Source::open().map(|source| source.description())
}

fn transition(state: &SafetyHookState, prev: Keys, keys: Keys) {
    if prev.esc != keys.esc {
        if keys.esc {
            state.record_physical_esc(now_epoch_ms());
        } else {
            state.record_physical_esc_up();
        }
    }
    if prev.ptt != keys.ptt {
        state.record_ptt_key(keys.ptt);
    }
    if prev.f8 != keys.f8 {
        state.approval_key(InputOrigin::Physical, keys.f8);
    }
}

pub struct HookHandle {
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl HookHandle {
    pub fn spawn(state: Arc<SafetyHookState>) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("zerodrag-hotkeys".into())
            .spawn(move || {
                let source = match Source::open() {
                    Ok(source) => source,
                    Err(err) => {
                        let _ = tx.send(Err(err));
                        return;
                    }
                };
                let Some(mut prev) = source.keys() else {
                    let _ = tx.send(Err("Keyboard unavailable".to_string()));
                    return;
                };
                if tx.send(Ok(())).is_err() {
                    return;
                }
                while !flag.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(10));
                    let Some(keys) = source.keys() else {
                        state.abort_with(AbortReason::StopRequested);
                        state.record_ptt_key(false);
                        tracing::warn!(
                            "Keyboard disconnected. Restart ZeroDrag to restore global hooks."
                        );
                        break;
                    };
                    transition(&state, prev, keys);
                    prev = keys;
                }
            })
            .map_err(|e| e.to_string())?;
        rx.recv_timeout(Duration::from_secs(2))
            .map_err(|_| "Unable to start global keyboard hooks")??;
        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }
}

impl Drop for HookHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[test]
fn held_keys_do_not_repeat_or_approve() {
    let state = SafetyHookState::new();
    let held = Keys {
        esc: true,
        ptt: true,
        f8: true,
    };
    transition(&state, Keys::default(), held);
    state.arm_approval().unwrap();
    transition(&state, held, held);
    assert!(state.is_ptt_held());
    assert_eq!(state.approval_sequence(), 0);
    assert!(!state.is_aborted());
    transition(&state, held, Keys::default());
    assert!(!state.is_ptt_held());
    transition(&state, Keys::default(), held);
    assert_eq!(state.approval_sequence(), 1);
}
