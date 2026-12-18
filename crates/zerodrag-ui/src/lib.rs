//! ZeroDrag Windows 11 native glass UI and DirectComposition click-through overlay crate.

pub mod backdrop;
pub mod dashboard;
pub mod overlay;

pub use backdrop::{
    BackdropError, BackdropKind, ColorRgba, CornerPreference, ThemeMode, ThemeTokens,
};
pub use gpui;
pub use overlay::{HitTestRegion, HitTestResult, OverlayError, OverlayHighlight, ScreenRect};

#[cfg(windows)]
pub use backdrop::{
    apply_backdrop, apply_corner_preference, apply_dark_mode, apply_glass_window_style,
    extend_frame_into_client,
};

#[cfg(windows)]
pub use overlay::{DirectCompositionOverlay, exclude_from_capture, handle_wm_nchittest};
