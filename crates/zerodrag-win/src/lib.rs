#[cfg_attr(target_os = "linux", path = "linux/app_resolver.rs")]
pub mod app_resolver;
pub mod audio;
#[cfg_attr(target_os = "linux", path = "linux/capture.rs")]
pub mod capture;
pub mod hooks;
#[cfg_attr(target_os = "linux", path = "linux/input.rs")]
pub mod input;
#[cfg_attr(target_os = "linux", path = "linux/uia.rs")]
pub mod uia;
pub mod vault;

/// Initializes Per-Monitor v2 DPI awareness on Windows before any window or D3D init.
pub fn init_dpi_awareness() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
        };
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

#[cfg(target_os = "linux")]
#[path = "linux/cpal_capture.rs"]
mod cpal_capture;
