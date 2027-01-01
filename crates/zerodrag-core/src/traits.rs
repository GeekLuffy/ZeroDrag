use async_trait::async_trait;
use bytes::Bytes;
use serde::{Deserialize, Serialize};

/// A captured desktop frame with metadata (already redacted for password fields).
#[derive(Debug, Clone)]
pub struct CapturedFrame {
    /// Physical desktop pixel at the upper left of the captured output.
    pub origin: [i32; 2],
    pub width: u32,
    pub height: u32,
    pub jpeg_bytes: Bytes,
    pub secure_desktop_active: bool,
}

/// Sanitized UI Automation element metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiElement {
    pub name: String,
    pub control_type: String,
    pub bounds: [i32; 4],
    pub is_enabled: bool,
    pub is_password: bool,
}

/// Top-level visible Windows window metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub process_name: String,
    pub bounds: [i32; 4],
    pub is_foreground: bool,
}

#[async_trait]
pub trait ScreenSource: Send + Sync {
    async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String>;
    fn watch_progress(&mut self, _bounds: Option<[i32; 4]>) {}
    fn take_progress(&mut self) -> Option<bool> {
        None
    }
    fn requires_privacy_preflight(&self) -> bool {
        false
    }
    fn excluded_apps(&self) -> &[String] {
        &[]
    }
    fn private_capture(&self) -> bool {
        false
    }
    fn set_excluded_rects(&mut self, _rects: Vec<[i32; 4]>) {}
    fn set_password_rects(&self, _rects: Vec<[i32; 4]>) {}
}

#[async_trait]
pub trait UiaProvider: Send + Sync {
    async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String>;
    async fn list_windows(&self) -> Result<Vec<WindowInfo>, String> {
        Ok(Vec::new())
    }
    /// Returns the resolved foreground window even when filtered out of `list_windows`
    /// (for example desktop shell or elevated/untitled windows). Defaults to `Ok(None)`.
    async fn foreground_window(&self) -> Result<Option<WindowInfo>, String> {
        Ok(None)
    }
    async fn verify_element_bounds(
        &self,
        _name: &str,
        _control_type: &str,
        _expected_bounds: Option<[i32; 4]>,
    ) -> Result<Option<[i32; 4]>, String> {
        Ok(None)
    }
}

#[async_trait]
pub trait InputInjector: Send + Sync {
    async fn execute(&self, cmd: &crate::ActionCommand) -> Result<(), String>;
    async fn release_all_modifiers(&self) -> Result<(), String>;
}
