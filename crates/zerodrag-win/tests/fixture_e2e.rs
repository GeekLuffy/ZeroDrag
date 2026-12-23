use std::sync::Arc;
use std::sync::atomic::Ordering;

use zerodrag_core::{ActionCommand, InputInjector, UiaProvider};
#[cfg(windows)]
use zerodrag_win::capture::{DxgiScreenCapture, redact_password_rects};
use zerodrag_win::hooks::SafetyHookState;
use zerodrag_win::input::WinInputInjector;
use zerodrag_win::uia::WinUiaProvider;

#[tokio::test]
async fn win_uia_provider_snapshot_foreground_returns_cleanly() {
    match WinUiaProvider::new() {
        Ok(provider) => {
            // In headless or non-interactive sessions this may return Ok(elements) or Err(msg),
            // but it must complete cleanly without panicking.
            let _result = provider.snapshot_foreground().await;
        }
        Err(err) => {
            assert!(
                !err.is_empty(),
                "WinUiaProvider::new() error should be descriptive"
            );
        }
    }
}

#[cfg(windows)]
#[test]
fn dxgi_capture_redacts_password_rect_in_synthetic_bgra_buffer() {
    let width: u32 = 64;
    let height: u32 = 64;
    let sentinel = [0x2A_u8, 0x7F_u8, 0xC3_u8, 0xFF_u8];

    let mut bgra = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        bgra.extend_from_slice(&sentinel);
    }

    let password_rect = [20_i32, 20, 32, 28];
    let capture = DxgiScreenCapture::new(0);
    capture.set_password_rects(vec![password_rect]);

    let rects = capture
        .password_rects_handle()
        .read()
        .expect("password_rects lock should not be poisoned")
        .clone();

    redact_password_rects(&mut bgra, width, height, &rects);

    let pixel_at = |x: usize, y: usize| -> [u8; 4] {
        let idx = (y * (width as usize) + x) * 4;
        [bgra[idx], bgra[idx + 1], bgra[idx + 2], bgra[idx + 3]]
    };

    // Every pixel inside the simulated password box must be redacted to opaque #000000.
    for y in 20..28 {
        for x in 20..32 {
            assert_eq!(
                pixel_at(x, y),
                [0x00, 0x00, 0x00, 0xFF],
                "expected redacted black pixel at ({x}, {y})"
            );
        }
    }

    // Surrounding pixels outside the 4px redaction padding must remain intact.
    assert_eq!(pixel_at(0, 0), sentinel);
    assert_eq!(pixel_at(15, 15), sentinel);
    assert_eq!(pixel_at(36, 32), sentinel);
    assert_eq!(pixel_at(63, 63), sentinel);
}

#[tokio::test]
async fn safety_hook_abort_blocks_click_and_reset_restores_clean_state() {
    let safety = SafetyHookState::new();
    let injector = WinInputInjector::new(Arc::clone(&safety));

    // Simulate a Guide-mode / double-Esc abort and verify Click is blocked.
    safety.aborted.store(true, Ordering::SeqCst);
    assert!(safety.is_aborted());

    let click_result = injector
        .execute(&ActionCommand::Click { x: 100, y: 100 })
        .await;
    assert!(
        click_result.is_err(),
        "Click must be blocked while SafetyHookState is aborted"
    );

    // Resetting safety state must restore clean state and allow safe commands again.
    safety.reset();
    assert!(!safety.is_aborted());
    assert!(!safety.user_takeover.load(Ordering::SeqCst));

    let wait_result = injector.execute(&ActionCommand::Wait { ms: 1 }).await;
    assert!(
        wait_result.is_ok(),
        "safe Wait command should succeed after SafetyHookState::reset()"
    );
}

#[cfg(windows)]
#[test]
fn dxgi_capture_redacts_multiple_adjacent_and_offscreen_password_rects() {
    let width: u32 = 80;
    let height: u32 = 80;
    let sentinel = [0x14_u8, 0x88_u8, 0xD2_u8, 0xFF_u8];
    let black = [0x00_u8, 0x00_u8, 0x00_u8, 0xFF_u8];

    let mut bgra = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        bgra.extend_from_slice(&sentinel);
    }

    let password_rects = vec![
        // Two adjacent/stacked password fields (Password + Confirm Password).
        [16_i32, 16, 48, 24],
        [16_i32, 26, 48, 34],
        // Partially off-screen left edge.
        [-10_i32, 46, 14, 54],
        // Partially off-screen bottom-right edge.
        [68_i32, 70, 96, 92],
        // Completely off-screen rects (must clamp harmlessly without panicking).
        [-40_i32, -40, -10, -10],
        [100_i32, 100, 140, 140],
    ];

    let capture = DxgiScreenCapture::new(0);
    capture.set_password_rects(password_rects);
    let rects = capture
        .password_rects_handle()
        .read()
        .expect("password_rects lock should not be poisoned")
        .clone();

    redact_password_rects(&mut bgra, width, height, &rects);

    let pixel_at = |x: usize, y: usize| -> [u8; 4] {
        let idx = (y * (width as usize) + x) * 4;
        [bgra[idx], bgra[idx + 1], bgra[idx + 2], bgra[idx + 3]]
    };

    // Every pixel inside both adjacent fields and the gap between them (covered by 4px pad) is black.
    for y in 16..34 {
        for x in 16..48 {
            assert_eq!(pixel_at(x, y), black, "unredacted pixel at ({x}, {y})");
        }
    }
    // Visible clipped portions on left and bottom-right edges must be black.
    for y in 46..54 {
        for x in 0..14 {
            assert_eq!(pixel_at(x, y), black, "left-edge unredacted ({x}, {y})");
        }
    }
    for y in 70..80 {
        for x in 68..80 {
            assert_eq!(pixel_at(x, y), black, "corner unredacted ({x}, {y})");
        }
    }
    // Unrelated pixels well outside the 4px padding remain untouched.
    for (x, y) in [(0, 0), (79, 0), (0, 79), (60, 10), (40, 60)] {
        assert_eq!(pixel_at(x, y), sentinel, "unexpected edit at ({x}, {y})");
    }
}

#[cfg(windows)]
#[test]
fn uia_sanitize_redacts_multiple_password_elements_and_preserves_siblings() {
    use zerodrag_core::UiElement;
    use zerodrag_win::uia::sanitize_ui_elements;

    let elements = vec![
        UiElement {
            name: "Username".into(),
            control_type: "Edit".into(),
            bounds: [24, 24, 374, 52],
            is_enabled: true,
            is_password: false,
        },
        UiElement {
            name: "Secret123!".into(),
            control_type: "Edit".into(),
            bounds: [24, 68, 374, 96],
            is_enabled: true,
            is_password: true,
        },
        UiElement {
            name: "EdgeSecret9!".into(),
            control_type: "Edit".into(),
            bounds: [340, 148, 500, 176],
            is_enabled: true,
            is_password: true,
        },
        UiElement {
            name: "Submit".into(),
            control_type: "Button".into(),
            bounds: [24, 196, 134, 228],
            is_enabled: true,
            is_password: false,
        },
    ];

    let sanitized = sanitize_ui_elements(elements);
    assert_eq!(sanitized[0].name, "Username");
    assert_eq!(sanitized[1].name, "[REDACTED]");
    assert_eq!(sanitized[2].name, "[REDACTED]");
    assert_eq!(sanitized[3].name, "Submit");
    assert!(sanitized[1].is_password && sanitized[2].is_password);
}
