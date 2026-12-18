use std::sync::Arc;
use std::sync::atomic::Ordering;

use zerodrag_core::{ActionCommand, InputInjector, UiaProvider};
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
