//! DirectComposition + Direct2D click-through screen overlay with selective hit-testing.

use crate::backdrop::ColorRgba;
use thiserror::Error;

/// Errors returned by overlay initialization, rendering, or window affinity calls.
#[derive(Debug, Error)]
pub enum OverlayError {
    /// A Win32, DXGI, Direct3D11, Direct2D, or DirectComposition API call failed.
    #[error("overlay operation `{operation}` failed: {source}")]
    Win32 {
        /// Name of the graphics or windowing operation that failed.
        operation: &'static str,
        /// Underlying Windows error.
        #[source]
        source: windows_core::Error,
    },
    /// Overlay dimensions must be strictly positive.
    #[error("invalid overlay dimensions: {width}x{height}")]
    InvalidDimensions {
        /// Width in physical pixels.
        width: u32,
        /// Height in physical pixels.
        height: u32,
    },
}

/// Axis-aligned rectangle in client/screen pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    /// Left edge in pixels.
    pub x: i32,
    /// Top edge in pixels.
    pub y: i32,
    /// Width in pixels.
    pub width: i32,
    /// Height in pixels.
    pub height: i32,
}

impl ScreenRect {
    /// Creates a new rectangle from origin and size.
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns `true` when `(px, py)` lies within `[x, x + width) x [y, y + height)`.
    pub const fn contains(&self, px: i32, py: i32) -> bool {
        if self.width <= 0 || self.height <= 0 {
            return false;
        }
        px >= self.x && px < self.x + self.width && py >= self.y && py < self.y + self.height
    }
}

/// Result of selective `WM_NCHITTEST` evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTestResult {
    /// Interactive region (`HTCLIENT` = 1): receives mouse clicks.
    Client,
    /// Non-interactive region (`HTTRANSPARENT` = -1): passes input through to underlying windows.
    Transparent,
}

impl HitTestResult {
    /// Win32 `HTCLIENT` constant (`1`).
    pub const HTCLIENT_VALUE: isize = 1;
    /// Win32 `HTTRANSPARENT` constant (`-1`).
    pub const HTTRANSPARENT_VALUE: isize = -1;

    /// Converts this hit-test result to the Win32 `LRESULT` expected by `WM_NCHITTEST`.
    pub const fn to_lresult_value(self) -> isize {
        match self {
            Self::Client => Self::HTCLIENT_VALUE,
            Self::Transparent => Self::HTTRANSPARENT_VALUE,
        }
    }
}

/// Interactive hit-test regions on the otherwise click-through overlay.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HitTestRegion {
    /// Bounding rectangle for the Stop / Abort pill button.
    pub stop_rect: Option<ScreenRect>,
    /// Bounding rectangle for the Confirm / Approve pill button.
    pub confirm_rect: Option<ScreenRect>,
    /// Additional interactive rectangles if needed.
    pub extra_client_rects: Vec<ScreenRect>,
}

impl HitTestRegion {
    /// Creates an empty hit-test region where every coordinate is click-through.
    pub const fn new() -> Self {
        Self {
            stop_rect: None,
            confirm_rect: None,
            extra_client_rects: Vec::new(),
        }
    }

    /// Sets the Stop button hit-test rectangle.
    pub fn with_stop_rect(mut self, rect: ScreenRect) -> Self {
        self.stop_rect = Some(rect);
        self
    }

    /// Sets the Confirm button hit-test rectangle.
    pub fn with_confirm_rect(mut self, rect: ScreenRect) -> Self {
        self.confirm_rect = Some(rect);
        self
    }

    /// Evaluates `WM_NCHITTEST` at client-local `(x, y)` coordinates.
    ///
    /// Returns `HitTestResult::Client` (`HTCLIENT`) over Stop, Confirm, or extra interactive
    /// rectangles, and `HitTestResult::Transparent` (`HTTRANSPARENT`) everywhere else.
    pub fn hit_test(&self, x: i32, y: i32) -> HitTestResult {
        if self.stop_rect.is_some_and(|r| r.contains(x, y))
            || self.confirm_rect.is_some_and(|r| r.contains(x, y))
            || self.extra_client_rects.iter().any(|r| r.contains(x, y))
        {
            HitTestResult::Client
        } else {
            HitTestResult::Transparent
        }
    }
}

/// Visual highlight box drawn on the DirectComposition overlay.
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayHighlight {
    /// Target bounding box in client pixels.
    pub rect: ScreenRect,
    /// Corner radius in pixels.
    pub corner_radius: f32,
    /// Optional fill override; falls back to `ThemeTokens::overlay_highlight_fill`.
    pub fill: Option<ColorRgba>,
    /// Optional stroke override; falls back to `ThemeTokens::overlay_highlight_stroke`.
    pub stroke: Option<ColorRgba>,
    /// Stroke width in pixels.
    pub stroke_width: f32,
}

impl OverlayHighlight {
    /// Creates a highlight box with default theme colors and a 2px border.
    pub const fn new(rect: ScreenRect) -> Self {
        Self {
            rect,
            corner_radius: 8.0,
            fill: None,
            stroke: None,
            stroke_width: 2.0,
        }
    }
}

#[cfg(windows)]
mod win32 {
    use super::{HitTestRegion, OverlayError, OverlayHighlight, ScreenRect};
    use crate::backdrop::{ColorRgba, ThemeTokens};
    use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, POINT, RECT};
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
        D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_ROUNDED_RECT,
        D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
        ID2D1SolidColorBrush,
    };
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    };
    use windows::Win32::Graphics::DirectComposition::{
        DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Graphics::Dxgi::{
        DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
        DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter,
        IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
    };
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetWindowDisplayAffinity, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
    };
    use windows_core::Interface;

    fn map_err(operation: &'static str) -> impl FnOnce(windows_core::Error) -> OverlayError {
        move |source| OverlayError::Win32 { operation, source }
    }

    /// Excludes `hwnd` from screen capture (`WDA_EXCLUDEFROMCAPTURE`) and reads back
    /// `GetWindowDisplayAffinity` so virtual adapters that silently ignore affinity are caught.
    pub fn exclude_from_capture(hwnd: HWND) -> Result<bool, OverlayError> {
        // SAFETY: `hwnd` is a valid window handle and `WDA_EXCLUDEFROMCAPTURE` is a valid affinity flag.
        unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) }
            .map_err(map_err("SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)"))?;
        let mut actual = 0u32;
        unsafe { GetWindowDisplayAffinity(hwnd, &mut actual) }
            .map_err(map_err("GetWindowDisplayAffinity"))?;
        Ok(actual == WDA_EXCLUDEFROMCAPTURE.0)
    }

    /// Handles `WM_NCHITTEST` for an overlay window by converting screen coordinates in `lparam`
    /// to client coordinates and returning `HTCLIENT` or `HTTRANSPARENT`.
    pub fn handle_wm_nchittest(hit_regions: &HitTestRegion, hwnd: HWND, lparam: LPARAM) -> LRESULT {
        let raw = lparam.0 as u32;
        let screen_x = (raw & 0xFFFF) as i16 as i32;
        let screen_y = ((raw >> 16) & 0xFFFF) as i16 as i32;
        let mut pt = POINT {
            x: screen_x,
            y: screen_y,
        };
        // SAFETY: `pt` points to a valid `POINT` struct and `hwnd` is the target window.
        let ok = unsafe { ScreenToClient(hwnd, &mut pt) };
        if !ok.as_bool() {
            return LRESULT(super::HitTestResult::HTTRANSPARENT_VALUE);
        }
        LRESULT(hit_regions.hit_test(pt.x, pt.y).to_lresult_value())
    }

    /// DirectComposition + Direct2D alpha-premultiplied overlay renderer bound to an `HWND`.
    pub struct DirectCompositionOverlay {
        hwnd: HWND,
        width: u32,
        height: u32,
        _d3d_device: ID3D11Device,
        d2d_context: ID2D1DeviceContext,
        swap_chain: IDXGISwapChain1,
        target_bitmap: ID2D1Bitmap1,
        dcomp_device: IDCompositionDevice,
        _dcomp_target: IDCompositionTarget,
        _dcomp_visual: IDCompositionVisual,
    }

    impl DirectCompositionOverlay {
        /// Initializes Direct3D11, Direct2D, a premultiplied-alpha DXGI swap chain, and
        /// DirectComposition visual tree for `hwnd`.
        pub fn new(hwnd: HWND, width: u32, height: u32) -> Result<Self, OverlayError> {
            if width == 0 || height == 0 {
                return Err(OverlayError::InvalidDimensions { width, height });
            }

            let mut d3d_device: Option<ID3D11Device> = None;
            let feature_levels = [D3D_FEATURE_LEVEL_11_0];
            // SAFETY: Output device pointer is valid; hardware BGRA device is created for D2D/DComp interop.
            unsafe {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device),
                    None,
                    None,
                )
            }
            .map_err(map_err("D3D11CreateDevice"))?;
            let d3d_device = d3d_device.expect("D3D11CreateDevice succeeded with None device");

            let dxgi_device: IDXGIDevice =
                d3d_device.cast().map_err(map_err("cast IDXGIDevice"))?;
            let dxgi_adapter: IDXGIAdapter =
                unsafe { dxgi_device.GetAdapter() }.map_err(map_err("IDXGIDevice::GetAdapter"))?;
            let dxgi_factory: IDXGIFactory2 =
                unsafe { dxgi_adapter.GetParent() }.map_err(map_err("IDXGIAdapter::GetParent"))?;

            let swap_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };

            let swap_chain = unsafe {
                dxgi_factory.CreateSwapChainForComposition(&dxgi_device, &swap_desc, None)
            }
            .map_err(map_err("CreateSwapChainForComposition"))?;

            let d2d_factory: ID2D1Factory1 =
                unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }
                    .map_err(map_err("D2D1CreateFactory"))?;
            let d2d_device: ID2D1Device = unsafe { d2d_factory.CreateDevice(&dxgi_device) }
                .map_err(map_err("ID2D1Factory1::CreateDevice"))?;
            let d2d_context: ID2D1DeviceContext =
                unsafe { d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE) }
                    .map_err(map_err("ID2D1Device::CreateDeviceContext"))?;

            let target_bitmap = Self::create_target_bitmap(&d2d_context, &swap_chain)?;
            unsafe { d2d_context.SetTarget(&target_bitmap) };

            let dcomp_device: IDCompositionDevice =
                unsafe { DCompositionCreateDevice(&dxgi_device) }
                    .map_err(map_err("DCompositionCreateDevice"))?;
            let dcomp_target = unsafe { dcomp_device.CreateTargetForHwnd(hwnd, true) }
                .map_err(map_err("IDCompositionDevice::CreateTargetForHwnd"))?;
            let dcomp_visual = unsafe { dcomp_device.CreateVisual() }
                .map_err(map_err("IDCompositionDevice::CreateVisual"))?;

            unsafe { dcomp_visual.SetContent(&swap_chain) }
                .map_err(map_err("IDCompositionVisual::SetContent"))?;
            unsafe { dcomp_target.SetRoot(&dcomp_visual) }
                .map_err(map_err("IDCompositionTarget::SetRoot"))?;
            unsafe { dcomp_device.Commit() }.map_err(map_err("IDCompositionDevice::Commit"))?;

            Ok(Self {
                hwnd,
                width,
                height,
                _d3d_device: d3d_device,
                d2d_context,
                swap_chain,
                target_bitmap,
                dcomp_device,
                _dcomp_target: dcomp_target,
                _dcomp_visual: dcomp_visual,
            })
        }

        /// Creates a DirectComposition overlay sized to `hwnd`'s current client rectangle.
        pub fn from_hwnd(hwnd: HWND) -> Result<Self, OverlayError> {
            let mut rect = RECT::default();
            unsafe { GetClientRect(hwnd, &mut rect) }.map_err(map_err("GetClientRect"))?;
            let width = (rect.right - rect.left).max(1) as u32;
            let height = (rect.bottom - rect.top).max(1) as u32;
            Self::new(hwnd, width, height)
        }

        fn create_target_bitmap(
            d2d_context: &ID2D1DeviceContext,
            swap_chain: &IDXGISwapChain1,
        ) -> Result<ID2D1Bitmap1, OverlayError> {
            let surface: IDXGISurface = unsafe { swap_chain.GetBuffer(0) }
                .map_err(map_err("IDXGISwapChain1::GetBuffer"))?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            unsafe { d2d_context.CreateBitmapFromDxgiSurface(&surface, Some(&props)) }
                .map_err(map_err("CreateBitmapFromDxgiSurface"))
        }

        /// Resizes the swap chain and updates the Direct2D target bitmap when dimensions change.
        pub fn resize(&mut self, width: u32, height: u32) -> Result<(), OverlayError> {
            if width == 0 || height == 0 {
                return Err(OverlayError::InvalidDimensions { width, height });
            }
            if self.width == width && self.height == height {
                return Ok(());
            }

            unsafe { self.d2d_context.SetTarget(None) };
            unsafe {
                self.swap_chain.ResizeBuffers(
                    0,
                    width,
                    height,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    Default::default(),
                )
            }
            .map_err(map_err("IDXGISwapChain1::ResizeBuffers"))?;

            self.target_bitmap = Self::create_target_bitmap(&self.d2d_context, &self.swap_chain)?;
            unsafe { self.d2d_context.SetTarget(&self.target_bitmap) };
            self.width = width;
            self.height = height;
            Ok(())
        }

        fn draw_rounded_box(
            &self,
            rect: ScreenRect,
            radius: f32,
            fill: Option<ColorRgba>,
            stroke: Option<(ColorRgba, f32)>,
        ) -> Result<(), OverlayError> {
            let rounded = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: rect.x as f32,
                    top: rect.y as f32,
                    right: (rect.x + rect.width) as f32,
                    bottom: (rect.y + rect.height) as f32,
                },
                radiusX: radius,
                radiusY: radius,
            };

            if let Some(fill_color) = fill {
                let brush: ID2D1SolidColorBrush = unsafe {
                    self.d2d_context
                        .CreateSolidColorBrush(&fill_color.to_d2d_color_f(), None)
                }
                .map_err(map_err("CreateSolidColorBrush(fill)"))?;
                unsafe { self.d2d_context.FillRoundedRectangle(&rounded, &brush) };
            }

            if let Some((stroke_color, stroke_width)) = stroke {
                let brush: ID2D1SolidColorBrush = unsafe {
                    self.d2d_context
                        .CreateSolidColorBrush(&stroke_color.to_d2d_color_f(), None)
                }
                .map_err(map_err("CreateSolidColorBrush(stroke)"))?;
                unsafe {
                    self.d2d_context
                        .DrawRoundedRectangle(&rounded, &brush, stroke_width, None)
                };
            }

            Ok(())
        }

        /// Renders target highlights and Stop/Confirm interactive pills onto the transparent
        /// DirectComposition surface, then presents and commits.
        pub fn render(
            &mut self,
            highlights: &[OverlayHighlight],
            hit_regions: &HitTestRegion,
            tokens: &ThemeTokens,
        ) -> Result<(), OverlayError> {
            unsafe { self.d2d_context.BeginDraw() };
            let clear_color = D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            };
            unsafe { self.d2d_context.Clear(Some(&clear_color)) };

            for item in highlights {
                let fill = item.fill.unwrap_or(tokens.overlay_highlight_fill);
                let stroke = item.stroke.unwrap_or(tokens.overlay_highlight_stroke);
                self.draw_rounded_box(
                    item.rect,
                    item.corner_radius,
                    Some(fill),
                    Some((stroke, item.stroke_width)),
                )?;
            }

            if let Some(stop_rect) = hit_regions.stop_rect {
                self.draw_rounded_box(
                    stop_rect,
                    tokens.corner_radius_px,
                    Some(tokens.danger),
                    Some((tokens.border_subtle, 1.0)),
                )?;
            }

            if let Some(confirm_rect) = hit_regions.confirm_rect {
                self.draw_rounded_box(
                    confirm_rect,
                    tokens.corner_radius_px,
                    Some(tokens.confirm),
                    Some((tokens.border_subtle, 1.0)),
                )?;
            }

            unsafe { self.d2d_context.EndDraw(None, None) }
                .map_err(map_err("ID2D1DeviceContext::EndDraw"))?;

            unsafe { self.swap_chain.Present(1, DXGI_PRESENT(0)) }
                .ok()
                .map_err(map_err("IDXGISwapChain1::Present"))?;
            unsafe { self.dcomp_device.Commit() }
                .map_err(map_err("IDCompositionDevice::Commit"))?;

            Ok(())
        }

        /// Returns the bound `HWND`.
        pub fn hwnd(&self) -> HWND {
            self.hwnd
        }
    }
}

#[cfg(windows)]
pub use win32::{DirectCompositionOverlay, exclude_from_capture, handle_wm_nchittest};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_test_returns_htclient_over_stop_and_confirm_and_httransparent_elsewhere() {
        let stop = ScreenRect::new(100, 20, 96, 36);
        let confirm = ScreenRect::new(210, 20, 110, 36);
        let region = HitTestRegion::new()
            .with_stop_rect(stop)
            .with_confirm_rect(confirm);

        // Inside Stop button
        assert_eq!(region.hit_test(100, 20), HitTestResult::Client);
        assert_eq!(region.hit_test(150, 38), HitTestResult::Client);
        assert_eq!(
            region.hit_test(150, 38).to_lresult_value(),
            HitTestResult::HTCLIENT_VALUE
        );

        // Exclusive upper bound of Stop button
        assert_eq!(region.hit_test(196, 38), HitTestResult::Transparent);
        assert_eq!(region.hit_test(150, 56), HitTestResult::Transparent);

        // Inside Confirm button
        assert_eq!(region.hit_test(210, 20), HitTestResult::Client);
        assert_eq!(region.hit_test(319, 55), HitTestResult::Client);

        // Everywhere else on the overlay passes clicks through
        assert_eq!(region.hit_test(0, 0), HitTestResult::Transparent);
        assert_eq!(region.hit_test(200, 38), HitTestResult::Transparent);
        assert_eq!(
            region.hit_test(500, 500).to_lresult_value(),
            HitTestResult::HTTRANSPARENT_VALUE
        );
    }

    #[test]
    fn empty_hit_test_region_is_always_transparent() {
        let region = HitTestRegion::new();
        assert_eq!(region.hit_test(0, 0), HitTestResult::Transparent);
        assert_eq!(region.hit_test(120, 40), HitTestResult::Transparent);
    }

    #[test]
    fn zero_or_negative_rect_never_matches() {
        let empty_w = ScreenRect::new(10, 10, 0, 20);
        let neg_h = ScreenRect::new(10, 10, 20, -5);
        assert!(!empty_w.contains(10, 10));
        assert!(!neg_h.contains(10, 10));
    }
}
