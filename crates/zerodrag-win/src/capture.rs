use async_trait::async_trait;
use bytes::Bytes;
use std::sync::{Arc, RwLock};
use zerodrag_core::{CapturedFrame, ScreenSource};

/// Default inflation in pixels around each password bounding box before redaction.
const PASSWORD_REDACT_PADDING_PX: i64 = 4;

/// Default timeout in milliseconds when polling DXGI Desktop Duplication for a frame.
const DEFAULT_ACQUIRE_TIMEOUT_MS: u32 = 50;

/// Maximum width in pixels for captured screenshots before JPEG encoding.
const MAX_CAPTURE_WIDTH_PX: u32 = 1280;

/// Redacts password bounding rectangles in a BGRA8888 frame buffer in place.
///
/// Each `[left, top, right, bottom]` rectangle is inflated by 4 pixels on every side,
/// clamped to `(width, height)`, and filled with opaque black (`#000000`).
pub fn redact_password_rects(bgra: &mut [u8], width: u32, height: u32, rects: &[[i32; 4]]) {
    if width == 0 || height == 0 || rects.is_empty() {
        return;
    }

    let expected_len = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if bgra.len() < expected_len {
        return;
    }

    let w_i64 = width as i64;
    let h_i64 = height as i64;
    let row_bytes = (width as usize) * 4;

    for rect in rects {
        if rect[0] >= rect[2] || rect[1] >= rect[3] {
            continue;
        }

        let x0 = (rect[0] as i64 - PASSWORD_REDACT_PADDING_PX).clamp(0, w_i64) as usize;
        let y0 = (rect[1] as i64 - PASSWORD_REDACT_PADDING_PX).clamp(0, h_i64) as usize;
        let x1 = (rect[2] as i64 + PASSWORD_REDACT_PADDING_PX).clamp(0, w_i64) as usize;
        let y1 = (rect[3] as i64 + PASSWORD_REDACT_PADDING_PX).clamp(0, h_i64) as usize;

        if x0 >= x1 || y0 >= y1 {
            continue;
        }

        const BLACK_PX: [u8; 4] = [0x00, 0x00, 0x00, 0xFF];
        for y in y0..y1 {
            let start = y * row_bytes + x0 * 4;
            let end = y * row_bytes + x1 * 4;
            for px in bgra[start..end].as_chunks_mut::<4>().0 {
                *px = BLACK_PX;
            }
        }
    }
}

/// Masks all pixels outside `keep` (`[left, top, right, bottom]`) to opaque black (`#000000`)
/// so Private Capture only sends the active foreground window to cloud vision models.
pub fn mask_outside_rect(bgra: &mut [u8], width: u32, height: u32, keep: [i32; 4]) {
    if width == 0 || height == 0 {
        return;
    }
    let expected_len = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if bgra.len() < expected_len {
        return;
    }

    let w_i64 = width as i64;
    let h_i64 = height as i64;
    let x0 = (keep[0] as i64).clamp(0, w_i64) as usize;
    let y0 = (keep[1] as i64).clamp(0, h_i64) as usize;
    let x1 = (keep[2] as i64).clamp(0, w_i64) as usize;
    let y1 = (keep[3] as i64).clamp(0, h_i64) as usize;
    let row_bytes = (width as usize) * 4;

    const BLACK_PX: [u8; 4] = [0x00, 0x00, 0x00, 0xFF];
    for y in 0..(height as usize) {
        let row = &mut bgra[y * row_bytes..(y + 1) * row_bytes];
        if y >= y0 && y < y1 && x0 < x1 {
            for px in row[..x0 * 4].as_chunks_mut::<4>().0 {
                *px = BLACK_PX;
            }
            for px in row[x1 * 4..].as_chunks_mut::<4>().0 {
                *px = BLACK_PX;
            }
        } else {
            for px in row.as_chunks_mut::<4>().0 {
                *px = BLACK_PX;
            }
        }
    }
}

#[cfg(windows)]
fn foreground_window_rect() -> Option<[i32; 4]> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowRect};
    unsafe {
        let hwnd = crate::uia::resolve_foreground_owner(GetForegroundWindow());
        if hwnd.is_invalid() {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        if r.right > r.left && r.bottom > r.top {
            Some([r.left, r.top, r.right, r.bottom])
        } else {
            None
        }
    }
}

/// Returns `true` if a duplicated desktop frame should be read back and encoded.
///
/// Always emits when `force_emit` is `true` (e.g., initial capture or after
/// recovering from `DXGI_ERROR_ACCESS_LOST`). Otherwise, gates emission on at
/// least one non-empty dirty rect or desktop move rect.
pub fn should_emit_frame(
    dirty_rects: &[[i32; 4]],
    move_rect_count: usize,
    force_emit: bool,
) -> bool {
    if force_emit || move_rect_count > 0 {
        return true;
    }

    dirty_rects.iter().any(|r| r[2] > r[0] && r[3] > r[1])
}

/// Converts a BGRA8888 buffer into tightly packed BGR888 for WIC JPEG encoding,
/// reusing `out`'s heap capacity.
#[cfg(windows)]
fn bgra_to_bgr_into(bgra: &[u8], width: u32, height: u32, out: &mut Vec<u8>) {
    let pixel_count = (width as usize) * (height as usize);
    out.clear();
    out.reserve(pixel_count * 3);
    for px in bgra.as_chunks::<4>().0.iter().take(pixel_count) {
        out.push(px[0]);
        out.push(px[1]);
        out.push(px[2]);
    }
}

/// Converts a BGRA8888 buffer into tightly packed BGR888 for WIC JPEG encoding.
#[cfg(windows)]
#[allow(dead_code)]
fn bgra_to_bgr(bgra: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut bgr = Vec::new();
    bgra_to_bgr_into(bgra, width, height, &mut bgr);
    bgr
}

/// Downscales a BGRA8888 frame buffer into `out` using bilinear interpolation so
/// its width does not exceed `max_width`, preserving aspect ratio. Returns `None`
/// without modifying `out` when no scaling is needed.
fn downscale_bgra_bilinear_into(
    bgra: &[u8],
    width: u32,
    height: u32,
    max_width: u32,
    out: &mut Vec<u8>,
) -> Option<(u32, u32)> {
    let expected_len = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if width <= max_width
        || width == 0
        || height == 0
        || max_width == 0
        || bgra.len() < expected_len
    {
        return None;
    }

    let dst_w = max_width;
    let dst_h = ((height as u64 * dst_w as u64) / width as u64).max(1) as u32;
    let src_stride = (width as usize) * 4;
    let dst_stride = (dst_w as usize) * 4;
    out.resize(dst_stride * (dst_h as usize), 0);

    const FP_SHIFT: u32 = 8;
    const FP_ONE: u64 = 1 << FP_SHIFT;
    const FP_ONE_U32: u32 = 1 << FP_SHIFT;
    const FP_HALF: u64 = FP_ONE / 2;
    const FP_HALF_SQ: u32 = 1 << (FP_SHIFT * 2 - 1);

    let max_src_x_fp = ((width - 1) as u64) << FP_SHIFT;
    let max_src_y_fp = ((height - 1) as u64) << FP_SHIFT;

    let x_lut: Vec<(usize, usize, u32)> = (0..dst_w)
        .map(|dx| {
            let num = (2 * dx as u64 + 1) * (width as u64) * FP_HALF;
            let src_x_fp = (num / dst_w as u64)
                .saturating_sub(FP_HALF)
                .min(max_src_x_fp);
            let x0 = (src_x_fp >> FP_SHIFT) as usize;
            let x1 = (x0 + 1).min(width as usize - 1);
            let fx = (src_x_fp & (FP_ONE - 1)) as u32;
            (x0 * 4, x1 * 4, fx)
        })
        .collect();

    for dy in 0..(dst_h as usize) {
        let num = (2 * dy as u64 + 1) * (height as u64) * FP_HALF;
        let src_y_fp = (num / dst_h as u64)
            .saturating_sub(FP_HALF)
            .min(max_src_y_fp);
        let y0 = (src_y_fp >> FP_SHIFT) as usize;
        let y1 = (y0 + 1).min(height as usize - 1);
        let fy = (src_y_fp & (FP_ONE - 1)) as u32;
        let inv_fy = FP_ONE_U32 - fy;

        let row0 = &bgra[y0 * src_stride..(y0 + 1) * src_stride];
        let row1 = &bgra[y1 * src_stride..(y1 + 1) * src_stride];
        let dst_row = &mut out[dy * dst_stride..(dy + 1) * dst_stride];

        for (dx, &(x0_off, x1_off, fx)) in x_lut.iter().enumerate() {
            let inv_fx = FP_ONE_U32 - fx;
            let w00 = inv_fx * inv_fy;
            let w10 = fx * inv_fy;
            let w01 = inv_fx * fy;
            let w11 = fx * fy;
            let dst_off = dx * 4;

            for c in 0..4 {
                let v = (row0[x0_off + c] as u32) * w00
                    + (row0[x1_off + c] as u32) * w10
                    + (row1[x0_off + c] as u32) * w01
                    + (row1[x1_off + c] as u32) * w11;
                dst_row[dst_off + c] = ((v + FP_HALF_SQ) >> (FP_SHIFT * 2)) as u8;
            }
        }
    }

    Some((dst_w, dst_h))
}

/// Downscales a BGRA8888 frame buffer using bilinear interpolation so its width
/// does not exceed `max_width`, preserving aspect ratio.
pub fn downscale_bgra_bilinear(
    bgra: &[u8],
    width: u32,
    height: u32,
    max_width: u32,
) -> (Vec<u8>, u32, u32) {
    let mut out = Vec::new();
    match downscale_bgra_bilinear_into(bgra, width, height, max_width, &mut out) {
        Some((dst_w, dst_h)) => (out, dst_w, dst_h),
        None => (bgra.to_vec(), width, height),
    }
}

// Keep only a sparse redacted RGB grid. A watched region is consumed once,
// including when desktop duplication reports no changed pixels.
#[derive(Default)]
struct PixelWatch {
    size: (u32, u32),
    grid: Vec<[u8; 3]>,
    region: Option<[i32; 4]>,
    region_armed_at: Option<std::time::Instant>,
    result: Option<bool>,
}

impl PixelWatch {
    fn arm(&mut self, rect: [i32; 4]) {
        self.region = Some(match self.region {
            Some(prev) => [
                prev[0].min(rect[0]),
                prev[1].min(rect[1]),
                prev[2].max(rect[2]),
                prev[3].max(rect[3]),
            ],
            None => rect,
        });
        self.region_armed_at = Some(std::time::Instant::now());
    }

    fn update(&mut self, pixels: &[u8], width: u32, height: u32) {
        let region = self.region.take();
        self.region_armed_at = None;
        let resized = self.size != (width, height);
        self.size = (width, height);
        let stride = width.div_ceil(4) as usize;
        let needed = stride * height.div_ceil(4) as usize;
        if resized {
            self.grid.clear();
            self.grid.resize(needed, [0; 3]);
        } else if self.grid.len() != needed {
            self.grid.resize(needed, [0; 3]);
        }
        let [left, top, right, bottom] = region.unwrap_or_default();
        let mut count = 0usize;
        let mut changed = 0usize;
        for y in (0..height as usize).step_by(4) {
            let row = &pixels[y * width as usize * 4..][..width as usize * 4];
            for (x, pixel) in row.chunks(16).enumerate() {
                let cell = &mut self.grid[y / 4 * stride + x];
                let rgb = [pixel[0], pixel[1], pixel[2]];
                if region.is_some()
                    && (top..bottom).contains(&(y as i32))
                    && (left..right).contains(&((4 * x) as i32))
                {
                    count += 1;
                    // Also check a diagonal sub-pixel inside the 4x4 cell so 1px H/V/diag strokes are caught.
                    let mut hit = (0..3).any(|i| rgb[i].abs_diff(cell[i]) >= 18);
                    if !hit && y + 1 < height as usize && x * 4 + 1 < width as usize {
                        let diag_idx = ((y + 1) * width as usize + x * 4 + 1) * 4;
                        if diag_idx + 2 < pixels.len() {
                            let drgb =
                                [pixels[diag_idx], pixels[diag_idx + 1], pixels[diag_idx + 2]];
                            hit = (0..3).any(|i| drgb[i].abs_diff(cell[i]) >= 18);
                        }
                    }
                    if hit {
                        changed += 1;
                    }
                }
                *cell = rgb;
            }
        }
        // A 1px Paint stroke or full-screen Ctrl+Z undo can change only a handful
        // of sampled cells, whereas a truly dead click changes none.
        self.result = region.and_then(|_| {
            (count > 0 || resized)
                .then_some(resized || changed >= 2 || (count < 600 && changed * 200 >= count))
        });
    }
    fn unchanged(&mut self) {
        if let Some(armed) = self.region_armed_at
            && armed.elapsed() < std::time::Duration::from_millis(220)
        {
            return;
        }
        self.region_armed_at = None;
        self.result = self.region.take().map(|_| false);
    }
}

#[test]
fn progress_is_scoped_to_the_clicked_area() {
    let mut watch = PixelWatch::default();
    let mut pixels = vec![0; 64 * 64 * 4];
    watch.update(&pixels, 64, 64);
    watch.region = Some([16, 16, 32, 32]);
    pixels[0] = 255;
    watch.update(&pixels, 64, 64);
    assert_eq!(watch.result, Some(false));
    watch.region = Some([16, 16, 32, 32]);
    pixels[(16 * 64 + 16) * 4] = 255;
    watch.update(&pixels, 64, 64);
    assert_eq!(watch.result, Some(true));
    watch.unchanged();
    assert_eq!(watch.result, None);
}

#[test]
fn progress_detects_thin_stroke_and_fullscreen_undo() {
    let mut watch = PixelWatch::default();
    let (w, h) = (512u32, 512u32); // 16,384 sampled cells (old 0.5% bar needed >= 82 cells)
    let mut pixels = vec![255u8; (w * h * 4) as usize];
    watch.update(&pixels, w, h);

    // 0 changed cells inside watched region still reports no progress.
    watch.region = Some([0, 0, w as i32, h as i32]);
    watch.update(&pixels, w, h);
    assert_eq!(watch.result, Some(false));

    // A thin ink stroke / undo changing just 6 sampled cells reports real progress.
    for i in 0..6usize {
        let idx = ((i * 4 + 40) * w as usize + (i * 4 + 40)) * 4;
        pixels[idx] = 0;
        pixels[idx + 1] = 0;
        pixels[idx + 2] = 0;
    }
    watch.region = Some([0, 0, w as i32, h as i32]);
    watch.update(&pixels, w, h);
    assert_eq!(watch.result, Some(true));
}

#[test]
fn pixel_watch_unions_batch_regions_and_defers_immediate_unchanged() {
    let mut watch = PixelWatch::default();
    watch.arm([10, 20, 50, 60]);
    watch.arm([200, 10, 300, 150]);
    assert_eq!(watch.region, Some([10, 10, 300, 150]));
    // Immediate DXGI timeout does not prematurely report unchanged.
    watch.unchanged();
    assert_eq!(watch.result, None);
    assert_eq!(watch.region, Some([10, 10, 300, 150]));
}

/// Windows DXGI Desktop Duplication screen capture with password-box redaction
/// Applies `WDA_EXCLUDEFROMCAPTURE` to `hwnd_raw` and reads back `GetWindowDisplayAffinity`
/// to verify the display driver actually honors capture exclusion (virtual/RDP adapters
/// can silently ignore affinity requests). Returns `true` only when read-back confirms
/// `WDA_EXCLUDEFROMCAPTURE` is active.
pub fn apply_and_verify_capture_exclusion(hwnd_raw: isize) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowDisplayAffinity, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
        };
        if hwnd_raw == 0 {
            return false;
        }
        let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
        unsafe {
            if SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_err() {
                return false;
            }
            let mut actual = 0u32;
            if GetWindowDisplayAffinity(hwnd, &mut actual).is_err() {
                return false;
            }
            actual == WDA_EXCLUDEFROMCAPTURE.0
        }
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd_raw;
        false
    }
}

/// and WIC JPEG encoding.
pub struct DxgiScreenCapture {
    output_index: u32,
    acquire_timeout_ms: u32,
    password_rects: Arc<RwLock<Vec<[i32; 4]>>>,
    excluded_rects: Vec<[i32; 4]>,
    excluded_apps: Vec<String>,
    watch: PixelWatch,
    private_capture: bool,
    force_next_frame: bool,
    #[cfg(windows)]
    state: Option<DxgiState>,
}

#[cfg(windows)]
enum CaptureOutcome {
    Frame(CapturedFrame),
    Unchanged,
    PointerOnly,
}

#[cfg(windows)]
struct DxgiState {
    origin: [i32; 2],
    device: windows::Win32::Graphics::Direct3D11::ID3D11Device,
    context: windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext,
    duplication: windows::Win32::Graphics::Dxgi::IDXGIOutputDuplication,
    staging: Option<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D>,
    width: u32,
    height: u32,
    move_buf: Vec<windows::Win32::Graphics::Dxgi::DXGI_OUTDUPL_MOVE_RECT>,
    dirty_buf: Vec<windows::Win32::Foundation::RECT>,
    dirty_rects_raw: Vec<[i32; 4]>,
    bgra_buf: Vec<u8>,
    scaled_buf: Vec<u8>,
    bgr_buf: Vec<u8>,
}

#[cfg(windows)]
unsafe impl Send for DxgiState {}
#[cfg(windows)]
unsafe impl Sync for DxgiState {}

fn output_rect([l, t, r, b]: [i32; 4], [x, y]: [i32; 2]) -> [i32; 4] {
    [
        l.saturating_sub(x),
        t.saturating_sub(y),
        r.saturating_sub(x),
        b.saturating_sub(y),
    ]
}

#[cfg(any(windows, test))]
fn apply_redactions(
    bgra: &mut [u8],
    width: u32,
    height: u32,
    origin: [i32; 2],
    password_rects: &[[i32; 4]],
    excluded_rects: &[[i32; 4]],
) -> Result<(), String> {
    for &rect in password_rects {
        if rect[0] >= rect[2] || rect[1] >= rect[3] {
            return Err("Invalid redaction bounds".into());
        }
        redact_password_rects(bgra, width, height, &[output_rect(rect, origin)]);
    }
    for &rect in excluded_rects {
        if rect[0] >= rect[2] || rect[1] >= rect[3] {
            continue;
        }
        redact_password_rects(bgra, width, height, &[output_rect(rect, origin)]);
    }
    Ok(())
}

impl DxgiScreenCapture {
    pub fn with_excluded_apps(mut self, apps: Vec<String>) -> Self {
        self.excluded_apps = apps;
        self
    }

    /// Creates a new DXGI screen capture targeting the specified display output index.
    pub fn new(output_index: u32) -> Self {
        Self {
            output_index,
            acquire_timeout_ms: DEFAULT_ACQUIRE_TIMEOUT_MS,
            password_rects: Arc::new(RwLock::new(Vec::new())),
            excluded_rects: Vec::new(),
            excluded_apps: Vec::new(),
            watch: PixelWatch::default(),
            private_capture: false,
            force_next_frame: true,
            #[cfg(windows)]
            state: None,
        }
    }

    /// Creates a new DXGI screen capture sharing an external password-rect list.
    pub fn with_password_rects(
        output_index: u32,
        password_rects: Arc<RwLock<Vec<[i32; 4]>>>,
    ) -> Self {
        Self {
            output_index,
            acquire_timeout_ms: DEFAULT_ACQUIRE_TIMEOUT_MS,
            password_rects,
            excluded_rects: Vec::new(),
            excluded_apps: Vec::new(),
            watch: PixelWatch::default(),
            private_capture: false,
            force_next_frame: true,
            #[cfg(windows)]
            state: None,
        }
    }

    /// Enables Private Capture masking so only the active foreground window is visible.
    pub fn with_private_capture(mut self, enabled: bool) -> Self {
        self.private_capture = enabled;
        self
    }

    /// Returns a shared handle to update the active password bounding rectangles.
    pub fn password_rects_handle(&self) -> Arc<RwLock<Vec<[i32; 4]>>> {
        Arc::clone(&self.password_rects)
    }

    /// Replaces the current password bounding rectangles to redact before encoding.
    pub fn set_password_rects(&self, rects: Vec<[i32; 4]>) {
        if let Ok(mut guard) = self.password_rects.write() {
            *guard = rects;
        }
    }

    #[cfg(windows)]
    fn ensure_initialized(&mut self) -> Result<(), String> {
        if self.state.is_some() {
            return Ok(());
        }

        use windows::Win32::Graphics::Direct3D::{
            D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0,
        };
        use windows::Win32::Graphics::Direct3D11::{
            D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
        };
        use windows::Win32::Graphics::Dxgi::{IDXGIAdapter, IDXGIDevice, IDXGIOutput1};
        use windows::core::Interface;

        unsafe {
            let mut device = None;
            let mut context = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;

            let device =
                device.ok_or_else(|| "D3D11CreateDevice returned no device".to_string())?;
            let context =
                context.ok_or_else(|| "D3D11CreateDevice returned no context".to_string())?;

            let dxgi_device: IDXGIDevice = device
                .cast()
                .map_err(|e| format!("IDXGIDevice cast failed: {e}"))?;
            let adapter: IDXGIAdapter = dxgi_device
                .GetAdapter()
                .map_err(|e| format!("GetAdapter failed: {e}"))?;
            let output = adapter
                .EnumOutputs(self.output_index)
                .map_err(|e| format!("EnumOutputs({}) failed: {e}", self.output_index))?;
            let output1: IDXGIOutput1 = output
                .cast()
                .map_err(|e| format!("IDXGIOutput1 cast failed: {e}"))?;
            let duplication = output1
                .DuplicateOutput(&device)
                .map_err(|e| format!("DuplicateOutput failed: {e}"))?;

            let desc = duplication.GetDesc();

            let bounds = output
                .GetDesc()
                .map_err(|_| "Cannot resolve capture output bounds")?
                .DesktopCoordinates;
            if desc.Rotation != windows::Win32::Graphics::Dxgi::Common::DXGI_MODE_ROTATION_IDENTITY
                || bounds.right - bounds.left != desc.ModeDesc.Width as i32
                || bounds.bottom - bounds.top != desc.ModeDesc.Height as i32
            {
                return Err("Cannot safely map redaction on this display orientation".into());
            }
            self.state = Some(DxgiState {
                origin: [bounds.left, bounds.top],
                device,
                context,
                duplication,
                staging: None,
                width: desc.ModeDesc.Width,
                height: desc.ModeDesc.Height,
                move_buf: Vec::new(),
                dirty_buf: Vec::new(),
                dirty_rects_raw: Vec::new(),
                bgra_buf: Vec::new(),
                scaled_buf: Vec::new(),
                bgr_buf: Vec::new(),
            });
            self.force_next_frame = true;
            Ok(())
        }
    }

    #[cfg(windows)]
    fn capture_once(&mut self) -> Result<CaptureOutcome, String> {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Direct3D11::{
            D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC,
            D3D11_USAGE_STAGING, ID3D11Texture2D,
        };
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
        };
        use windows::Win32::Graphics::Dxgi::{
            DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
            DXGI_OUTDUPL_MOVE_RECT,
        };
        use windows::core::Interface;

        self.ensure_initialized()?;

        let state = self
            .state
            .as_mut()
            .ok_or_else(|| "DXGI state uninitialized".to_string())?;

        let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut desktop_resource = None;

        let acquire_res = unsafe {
            state.duplication.AcquireNextFrame(
                self.acquire_timeout_ms,
                &mut frame_info,
                &mut desktop_resource,
            )
        };

        if let Err(err) = acquire_res {
            let code = err.code();
            if code == DXGI_ERROR_WAIT_TIMEOUT {
                return Ok(CaptureOutcome::Unchanged);
            }
            if code == DXGI_ERROR_ACCESS_LOST {
                // Secure desktop (UAC/lock screen) or display mode change.
                self.state = None;
                self.force_next_frame = true;
                return Ok(CaptureOutcome::Frame(CapturedFrame {
                    origin: [0, 0],
                    width: 0,
                    height: 0,
                    jpeg_bytes: Bytes::new(),
                    secure_desktop_active: true,
                }));
            }
            return Err(format!("AcquireNextFrame failed: {err}"));
        }

        // Ensure ReleaseFrame is always called once AcquireNextFrame succeeds.
        let result = (|| -> Result<CaptureOutcome, String> {
            let meta_bytes = frame_info.TotalMetadataBufferSize as usize;
            if meta_bytes == 0 && frame_info.AccumulatedFrames == 0 && !self.force_next_frame {
                return Ok(CaptureOutcome::PointerOnly);
            }

            state.dirty_rects_raw.clear();
            let mut move_rect_count = 0usize;

            if meta_bytes > 0 {
                let move_cap =
                    (meta_bytes / std::mem::size_of::<DXGI_OUTDUPL_MOVE_RECT>().max(1)).max(1);
                state.move_buf.clear();
                state
                    .move_buf
                    .resize(move_cap, DXGI_OUTDUPL_MOVE_RECT::default());
                let mut move_bytes_req = 0u32;
                let move_res = unsafe {
                    state.duplication.GetFrameMoveRects(
                        (state.move_buf.len() * std::mem::size_of::<DXGI_OUTDUPL_MOVE_RECT>())
                            as u32,
                        state.move_buf.as_mut_ptr(),
                        &mut move_bytes_req,
                    )
                };
                if move_res.is_ok() {
                    move_rect_count =
                        (move_bytes_req as usize) / std::mem::size_of::<DXGI_OUTDUPL_MOVE_RECT>();
                }

                let dirty_cap = (meta_bytes / std::mem::size_of::<RECT>().max(1)).max(1);
                state.dirty_buf.clear();
                state.dirty_buf.resize(dirty_cap, RECT::default());
                let mut dirty_bytes_req = 0u32;
                let dirty_res = unsafe {
                    state.duplication.GetFrameDirtyRects(
                        (state.dirty_buf.len() * std::mem::size_of::<RECT>()) as u32,
                        state.dirty_buf.as_mut_ptr(),
                        &mut dirty_bytes_req,
                    )
                };
                if dirty_res.is_ok() {
                    let count = (dirty_bytes_req as usize) / std::mem::size_of::<RECT>();
                    state.dirty_rects_raw.extend(
                        state.dirty_buf[..count]
                            .iter()
                            .map(|r| [r.left, r.top, r.right, r.bottom]),
                    );
                }
            }

            if !should_emit_frame(
                &state.dirty_rects_raw,
                move_rect_count,
                self.force_next_frame,
            ) {
                return Ok(CaptureOutcome::Unchanged);
            }

            let resource = desktop_resource
                .ok_or_else(|| "AcquireNextFrame returned no desktop resource".to_string())?;
            let frame_tex: ID3D11Texture2D = resource
                .cast()
                .map_err(|e| format!("ID3D11Texture2D cast failed: {e}"))?;

            let mut tex_desc = D3D11_TEXTURE2D_DESC::default();
            unsafe { frame_tex.GetDesc(&mut tex_desc) };
            let width = tex_desc.Width;
            let height = tex_desc.Height;

            if state.staging.is_none() || state.width != width || state.height != height {
                let staging_desc = D3D11_TEXTURE2D_DESC {
                    Width: width,
                    Height: height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                let mut staging_tex = None;
                unsafe {
                    state
                        .device
                        .CreateTexture2D(&staging_desc, None, Some(&mut staging_tex))
                }
                .map_err(|e| format!("CreateTexture2D staging failed: {e}"))?;
                state.staging = staging_tex;
                state.width = width;
                state.height = height;
            }

            let staging = state
                .staging
                .as_ref()
                .ok_or_else(|| "missing staging texture".to_string())?;

            unsafe { state.context.CopyResource(staging, &frame_tex) };

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            unsafe {
                state
                    .context
                    .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            }
            .map_err(|e| format!("Map staging texture failed: {e}"))?;

            let row_bytes = (width as usize) * 4;
            let total_bytes = row_bytes * (height as usize);
            state.bgra_buf.resize(total_bytes, 0);
            let bgra = &mut state.bgra_buf;
            unsafe {
                let src_base = mapped.pData as *const u8;
                let pitch = mapped.RowPitch as usize;
                for y in 0..(height as usize) {
                    let src = std::slice::from_raw_parts(src_base.add(y * pitch), row_bytes);
                    let dst = &mut bgra[y * row_bytes..(y + 1) * row_bytes];
                    dst.copy_from_slice(src);
                }
                state.context.Unmap(staging, 0);
            }

            if self.private_capture {
                let keep =
                    foreground_window_rect().ok_or("Private capture requires foreground bounds")?;
                mask_outside_rect(bgra, width, height, output_rect(keep, state.origin));
            }
            {
                let passwords = self
                    .password_rects
                    .read()
                    .map_err(|_| "Password masks unavailable")?;
                apply_redactions(
                    bgra,
                    width,
                    height,
                    state.origin,
                    &passwords,
                    &self.excluded_rects,
                )?;
            }

            self.watch.update(bgra, width, height);
            let jpeg_bytes = encode_bgra_jpeg_wic(
                &state.bgra_buf,
                width,
                height,
                &mut state.scaled_buf,
                &mut state.bgr_buf,
            )?;
            self.force_next_frame = false;

            Ok(CaptureOutcome::Frame(CapturedFrame {
                origin: state.origin,
                width,
                height,
                jpeg_bytes: Bytes::from(jpeg_bytes),
                secure_desktop_active: false,
            }))
        })();

        unsafe {
            let _ = state.duplication.ReleaseFrame();
        }

        result
    }
}

#[cfg(windows)]
fn wic_imaging_factory() -> Result<windows::Win32::Graphics::Imaging::IWICImagingFactory, String> {
    use std::cell::RefCell;
    use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    };

    thread_local! {
        static WIC_FACTORY: RefCell<Option<IWICImagingFactory>> = const { RefCell::new(None) };
    }

    WIC_FACTORY.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some(factory) = slot.as_ref() {
            return Ok(factory.clone());
        }
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("CoCreateInstance WICImagingFactory failed: {e}"))?;
            *slot = Some(factory.clone());
            Ok(factory)
        }
    })
}

#[cfg(windows)]
fn encode_bgra_jpeg_wic(
    bgra: &[u8],
    width: u32,
    height: u32,
    scaled_buf: &mut Vec<u8>,
    bgr_buf: &mut Vec<u8>,
) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::Graphics::Imaging::{
        GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR, IWICBitmapEncoder,
        WICBitmapEncoderNoCache,
    };
    use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
    use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};

    let factory = wic_imaging_factory()?;

    unsafe {
        let stream: IStream = CreateStreamOnHGlobal(HGLOBAL::default(), true)
            .map_err(|e| format!("CreateStreamOnHGlobal failed: {e}"))?;

        let encoder: IWICBitmapEncoder = factory
            .CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())
            .map_err(|e| format!("WIC CreateEncoder failed: {e}"))?;

        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("WIC encoder Initialize failed: {e}"))?;

        let mut frame_encode = None;
        let mut prop_bag = None;
        encoder
            .CreateNewFrame(&mut frame_encode, &mut prop_bag)
            .map_err(|e| format!("WIC CreateNewFrame failed: {e}"))?;
        let frame_encode =
            frame_encode.ok_or_else(|| "WIC CreateNewFrame returned None".to_string())?;

        if let Some(ref bag) = prop_bag {
            use windows::Win32::System::Com::StructuredStorage::PROPBAG2;
            use windows::Win32::System::Variant::VARIANT;
            use windows::core::PWSTR;

            let mut prop_name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
            let prop = PROPBAG2 {
                pstrName: PWSTR(prop_name.as_mut_ptr()),
                ..Default::default()
            };
            let val = VARIANT::from(0.68_f32);
            let _ = bag.Write(1, &prop, &val);
        }

        let (scaled, out_w, out_h): (&[u8], u32, u32) = if let Some((w, h)) =
            downscale_bgra_bilinear_into(bgra, width, height, MAX_CAPTURE_WIDTH_PX, scaled_buf)
        {
            (scaled_buf.as_slice(), w, h)
        } else {
            (bgra, width, height)
        };

        frame_encode
            .Initialize(prop_bag.as_ref())
            .map_err(|e| format!("WIC frame Initialize failed: {e}"))?;
        frame_encode
            .SetSize(out_w, out_h)
            .map_err(|e| format!("WIC SetSize failed: {e}"))?;

        let mut pixel_format = GUID_WICPixelFormat24bppBGR;
        frame_encode
            .SetPixelFormat(&mut pixel_format)
            .map_err(|e| format!("WIC SetPixelFormat failed: {e}"))?;

        bgra_to_bgr_into(scaled, out_w, out_h, bgr_buf);
        let stride = out_w * 3;
        frame_encode
            .WritePixels(out_h, stride, bgr_buf.as_slice())
            .map_err(|e| format!("WIC WritePixels failed: {e}"))?;

        frame_encode
            .Commit()
            .map_err(|e| format!("WIC frame Commit failed: {e}"))?;
        encoder
            .Commit()
            .map_err(|e| format!("WIC encoder Commit failed: {e}"))?;

        stream
            .Seek(0, STREAM_SEEK_SET, None)
            .map_err(|e| format!("IStream Seek failed: {e}"))?;

        let mut out = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let mut read = 0u32;
            let hr = stream.Read(
                chunk.as_mut_ptr() as *mut std::ffi::c_void,
                chunk.len() as u32,
                Some(&mut read),
            );
            if hr.is_err() {
                return Err(format!("IStream Read failed: {hr:?}"));
            }
            if read == 0 {
                break;
            }
            out.extend_from_slice(&chunk[..read as usize]);
        }

        Ok(out)
    }
}

#[async_trait]
impl ScreenSource for DxgiScreenCapture {
    fn requires_privacy_preflight(&self) -> bool {
        true
    }
    fn excluded_apps(&self) -> &[String] {
        &self.excluded_apps
    }
    fn private_capture(&self) -> bool {
        self.private_capture
    }
    fn set_excluded_rects(&mut self, rects: Vec<[i32; 4]>) {
        self.excluded_rects = rects;
    }

    fn watch_progress(&mut self, bounds: Option<[i32; 4]>) {
        let (w, h) = self.watch.size;
        if w == 0 || h == 0 {
            return;
        }
        #[cfg(windows)]
        let bounds =
            bounds.and_then(|rect| self.state.as_ref().map(|s| output_rect(rect, s.origin)));
        let [l, t, r, b] = bounds.unwrap_or([0, 0, w as i32, h as i32]);
        if l.max(0) < r.min(w as i32) && t.max(0) < b.min(h as i32) {
            self.watch
                .arm([l.max(0), t.max(0), r.min(w as i32), b.min(h as i32)]);
        }
    }
    fn take_progress(&mut self) -> Option<bool> {
        self.watch.result.take()
    }

    async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
        #[cfg(windows)]
        {
            match self.capture_once()? {
                CaptureOutcome::Frame(frame) => {
                    if frame.secure_desktop_active {
                        self.watch = PixelWatch::default();
                    }
                    Ok(Some(frame))
                }
                CaptureOutcome::Unchanged => {
                    self.watch.unchanged();
                    Ok(None)
                }
                CaptureOutcome::PointerOnly => Ok(None),
            }
        }
        #[cfg(not(windows))]
        {
            Err("DXGI screen capture is only supported on Windows".to_string())
        }
    }

    fn set_password_rects(&self, rects: Vec<[i32; 4]>) {
        DxgiScreenCapture::set_password_rects(self, rects);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_use_output_coordinates_and_separate_storage() {
        assert_eq!(
            output_rect([-1900, 150, -1800, 200], [-1920, 100]),
            [20, 50, 120, 100]
        );
        let mut capture = DxgiScreenCapture::new(0);
        capture.set_excluded_rects(vec![[10, 20, 30, 40]]);
        capture.set_password_rects(vec![[50, 60, 70, 80]]);
        capture.set_password_rects(vec![]);
        assert_eq!(capture.excluded_rects, vec![[10, 20, 30, 40]]);
    }

    #[test]
    fn mask_outside_rect_keeps_only_foreground_window() {
        let (w, h) = (4u32, 4u32);
        let mut bgra = vec![200u8; (w * h * 4) as usize];
        mask_outside_rect(&mut bgra, w, h, [1, 1, 3, 3]);
        // Outside (0,0) -> opaque black
        assert_eq!(&bgra[0..4], &[0, 0, 0, 255]);
        // Inside (1,1) -> untouched
        let idx = ((w + 1) * 4) as usize;
        assert_eq!(&bgra[idx..idx + 4], &[200, 200, 200, 200]);
        // Outside (3,3) -> opaque black
        let idx2 = ((3 * w + 3) * 4) as usize;
        assert_eq!(&bgra[idx2..idx2 + 4], &[0, 0, 0, 255]);
    }

    #[test]
    fn redact_password_rects_inflates_by_4px_and_fills_black() {
        let width = 20u32;
        let height = 20u32;
        // Initialize all pixels to white (255, 255, 255, 255).
        let mut bgra = vec![0xFFu8; (width * height * 4) as usize];

        // Password box at [8, 8, 12, 12] -> inflated by 4px => [4, 4, 16, 16].
        redact_password_rects(&mut bgra, width, height, &[[8, 8, 12, 12]]);

        let pixel_at = |x: u32, y: u32| -> [u8; 4] {
            let idx = ((y * width + x) * 4) as usize;
            [bgra[idx], bgra[idx + 1], bgra[idx + 2], bgra[idx + 3]]
        };

        // Inside inflated region
        assert_eq!(pixel_at(4, 4), [0, 0, 0, 255]);
        assert_eq!(pixel_at(10, 10), [0, 0, 0, 255]);
        assert_eq!(pixel_at(15, 15), [0, 0, 0, 255]);

        // Just outside inflated region
        assert_eq!(pixel_at(3, 4), [255, 255, 255, 255]);
        assert_eq!(pixel_at(16, 15), [255, 255, 255, 255]);
        assert_eq!(pixel_at(4, 3), [255, 255, 255, 255]);
        assert_eq!(pixel_at(15, 16), [255, 255, 255, 255]);
    }

    #[test]
    fn redact_password_rects_clamps_to_frame_bounds() {
        let width = 10u32;
        let height = 10u32;
        let mut bgra = vec![0xAAu8; (width * height * 4) as usize];

        // Partially out-of-bounds rect; should not panic and should clamp cleanly.
        redact_password_rects(&mut bgra, width, height, &[[-2, -2, 3, 3], [8, 8, 15, 15]]);

        assert_eq!(&bgra[0..4], &[0, 0, 0, 255]);
        let last_idx = ((9 * width + 9) * 4) as usize;
        assert_eq!(&bgra[last_idx..last_idx + 4], &[0, 0, 0, 255]);
    }

    #[test]
    fn dirty_rect_gating_skips_empty_and_emits_on_valid_or_forced() {
        // No dirty rects, no move rects, not forced -> skip.
        assert!(!should_emit_frame(&[], 0, false));

        // Degenerate zero-area dirty rect -> skip.
        assert!(!should_emit_frame(&[[10, 10, 10, 20]], 0, false));

        // Forced initial/recovery frame -> emit even with no dirty rects.
        assert!(should_emit_frame(&[], 0, true));

        // Move rect present -> emit.
        assert!(should_emit_frame(&[], 1, false));

        // Non-empty dirty rect -> emit.
        assert!(should_emit_frame(&[[0, 0, 5, 5]], 0, false));
    }

    #[test]
    fn downscale_bgra_bilinear_noop_when_within_max_width() {
        let width = 800u32;
        let height = 600u32;
        let bgra = vec![0x42u8; (width * height * 4) as usize];

        let (out, out_w, out_h) = downscale_bgra_bilinear(&bgra, width, height, 1280);
        assert_eq!(out_w, 800);
        assert_eq!(out_h, 600);
        assert_eq!(out.len(), bgra.len());
        assert_eq!(out, bgra);
    }

    #[test]
    fn downscale_bgra_bilinear_1080p_to_720p() {
        let width = 1920u32;
        let height = 1080u32;
        let bgra = vec![0x7Fu8; (width * height * 4) as usize];

        let (out, out_w, out_h) = downscale_bgra_bilinear(&bgra, width, height, 1280);
        assert_eq!(out_w, 1280);
        assert_eq!(out_h, 720);
        assert_eq!(out.len(), 1280 * 720 * 4);
        assert!(out.iter().all(|&b| b == 0x7F));
    }

    #[test]
    fn downscale_bgra_bilinear_into_reuses_scratch_buffer() {
        let bgra = vec![0x55u8; 1920 * 1080 * 4];
        let mut scratch = Vec::new();
        assert_eq!(
            downscale_bgra_bilinear_into(&bgra, 1920, 1080, 1280, &mut scratch),
            Some((1280, 720))
        );
        let ptr = scratch.as_ptr();
        let cap = scratch.capacity();
        assert_eq!(
            downscale_bgra_bilinear_into(&bgra, 1920, 1080, 1280, &mut scratch),
            Some((1280, 720))
        );
        assert_eq!(scratch.as_ptr(), ptr);
        assert_eq!(scratch.capacity(), cap);
        assert_eq!(
            downscale_bgra_bilinear_into(&bgra[..800 * 600 * 4], 800, 600, 1280, &mut scratch),
            None
        );
    }

    #[test]
    fn apply_redactions_skips_degenerate_excluded_but_fails_closed_on_passwords() {
        let mut bgra = vec![0xFFu8; 20 * 20 * 4];
        let res = apply_redactions(
            &mut bgra,
            20,
            20,
            [0, 0],
            &[],
            &[[10, 10, 10, 20], [15, 5, 10, 15], [8, 8, 12, 12]],
        );
        assert!(res.is_ok());
        let idx = ((10 * 20 + 10) * 4) as usize;
        assert_eq!(&bgra[idx..idx + 4], &[0, 0, 0, 255]);

        let err = apply_redactions(&mut bgra, 20, 20, [0, 0], &[[10, 10, 10, 20]], &[]);
        assert_eq!(err.unwrap_err(), "Invalid redaction bounds");
    }

    #[cfg(windows)]
    #[test]
    fn bgra_to_bgr_into_matches_pure_and_reuses_buffer() {
        let bgra = [10u8, 20, 30, 255, 40, 50, 60, 128];
        let mut scratch = Vec::new();
        bgra_to_bgr_into(&bgra, 2, 1, &mut scratch);
        assert_eq!(scratch, bgra_to_bgr(&bgra, 2, 1));
        assert_eq!(scratch, vec![10, 20, 30, 40, 50, 60]);
        let ptr = scratch.as_ptr();
        let cap = scratch.capacity();
        bgra_to_bgr_into(&bgra, 2, 1, &mut scratch);
        assert_eq!(scratch.as_ptr(), ptr);
        assert_eq!(scratch.capacity(), cap);
    }
}
