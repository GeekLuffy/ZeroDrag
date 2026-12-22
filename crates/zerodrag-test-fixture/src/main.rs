use std::process::ExitCode;

#[derive(Debug, Clone, PartialEq, Eq)]
struct FixtureConfig {
    check: bool,
    timeout_ms: Option<u32>,
}

fn parse_args<I>(args: I) -> Result<FixtureConfig, String>
where
    I: IntoIterator<Item = String>,
{
    let mut check = false;
    let mut timeout_ms = None;
    let mut iter = args.into_iter();

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--check" => check = true,
            "--timeout-ms" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "missing value for --timeout-ms".to_string())?;
                let parsed = value
                    .parse::<u32>()
                    .map_err(|_| format!("invalid --timeout-ms value: {value}"))?;
                timeout_ms = Some(parsed);
            }
            _ => {
                if let Some(value) = arg.strip_prefix("--timeout-ms=") {
                    let parsed = value
                        .parse::<u32>()
                        .map_err(|_| format!("invalid --timeout-ms value: {value}"))?;
                    timeout_ms = Some(parsed);
                } else {
                    return Err(format!("unknown argument: {arg}"));
                }
            }
        }
    }

    Ok(FixtureConfig { check, timeout_ms })
}

fn main() -> ExitCode {
    let config = match parse_args(std::env::args().skip(1)) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::from(2);
        }
    };

    if config.check {
        println!("ZeroDrag deterministic Win32 test fixture ready.");
        return ExitCode::SUCCESS;
    }

    if let Err(err) = platform::run_window(config.timeout_ms) {
        eprintln!("fixture error: {err}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}

#[cfg(windows)]
mod platform {
    use core::ffi::c_void;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::{COLOR_WINDOW, HBRUSH};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        ES_AUTOHSCROLL, ES_PASSWORD, GetMessageW, HMENU, IDC_ARROW, KillTimer, LoadCursorW, MSG,
        PostQuitMessage, RegisterClassW, SetTimer, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE,
        WM_CREATE, WM_DESTROY, WM_TIMER, WNDCLASSW, WS_BORDER, WS_CHILD, WS_OVERLAPPEDWINDOW,
        WS_TABSTOP, WS_VISIBLE,
    };
    use windows::core::{PCWSTR, w};

    const TIMER_AUTO_CLOSE: usize = 1;
    const ID_NAME_EDIT: isize = 1001;
    const ID_PASSWORD_EDIT: isize = 1002;
    const ID_SUBMIT_BUTTON: isize = 1003;
    const ID_CONFIRM_PASSWORD_EDIT: isize = 1004;
    const ID_CLIPPED_PASSWORD_EDIT: isize = 1005;

    pub fn run_window(timeout_ms: Option<u32>) -> Result<(), String> {
        unsafe {
            let instance =
                GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW failed: {e}"))?;
            let class_name = w!("ZeroDragTestFixtureWindow");

            let cursor =
                LoadCursorW(None, IDC_ARROW).map_err(|e| format!("LoadCursorW failed: {e}"))?;

            let wc = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                hCursor: cursor,
                hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as *mut c_void),
                lpszClassName: class_name,
                ..Default::default()
            };

            if RegisterClassW(&wc) == 0 {
                return Err("RegisterClassW failed".to_string());
            }

            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                w!("ZeroDrag Test Fixture"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                120,
                120,
                420,
                280,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

            if let Some(ms) = timeout_ms {
                let elapse = ms.max(1);
                if SetTimer(Some(hwnd), TIMER_AUTO_CLOSE, elapse, None) == 0 {
                    let _ = DestroyWindow(hwnd);
                    return Err("SetTimer failed".to_string());
                }
            }

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn create_child(
        parent: HWND,
        class_name: PCWSTR,
        text: PCWSTR,
        style: WINDOW_STYLE,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        control_id: isize,
    ) {
        unsafe {
            let _ = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                text,
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                width,
                height,
                Some(parent),
                Some(HMENU(control_id as *mut c_void)),
                None,
                None,
            );
        }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_CREATE => {
                let edit_style = WINDOW_STYLE(ES_AUTOHSCROLL as u32) | WS_BORDER | WS_TABSTOP;
                create_child(
                    hwnd,
                    w!("EDIT"),
                    w!("Name"),
                    edit_style,
                    24,
                    24,
                    350,
                    28,
                    ID_NAME_EDIT,
                );

                let password_style =
                    WINDOW_STYLE((ES_PASSWORD | ES_AUTOHSCROLL) as u32) | WS_BORDER | WS_TABSTOP;
                create_child(
                    hwnd,
                    w!("EDIT"),
                    w!("Secret123!"),
                    password_style,
                    24,
                    68,
                    350,
                    28,
                    ID_PASSWORD_EDIT,
                );

                // Second adjacent password field (e.g. Confirm Password).
                create_child(
                    hwnd,
                    w!("EDIT"),
                    w!("Secret123!"),
                    password_style,
                    24,
                    108,
                    350,
                    28,
                    ID_CONFIRM_PASSWORD_EDIT,
                );

                // Partially clipped password field extending beyond the right window edge.
                create_child(
                    hwnd,
                    w!("EDIT"),
                    w!("EdgeSecret9!"),
                    password_style,
                    340,
                    148,
                    160,
                    28,
                    ID_CLIPPED_PASSWORD_EDIT,
                );

                let button_style = WINDOW_STYLE(BS_PUSHBUTTON as u32) | WS_TABSTOP;
                create_child(
                    hwnd,
                    w!("BUTTON"),
                    w!("Submit"),
                    button_style,
                    24,
                    196,
                    110,
                    32,
                    ID_SUBMIT_BUTTON,
                );

                LRESULT(0)
            }
            WM_TIMER => {
                if wparam.0 == TIMER_AUTO_CLOSE {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_AUTO_CLOSE);
                        let _ = DestroyWindow(hwnd);
                    }
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn run_window(_timeout_ms: Option<u32>) -> Result<(), String> {
        Err("Win32 fixture window is only supported on Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_check_and_timeout_flags() {
        let cfg = parse_args([
            "--check".to_string(),
            "--timeout-ms".to_string(),
            "250".to_string(),
        ])
        .expect("valid flags");
        assert_eq!(
            cfg,
            FixtureConfig {
                check: true,
                timeout_ms: Some(250),
            }
        );

        let eq_cfg = parse_args(["--timeout-ms=500".to_string()]).expect("valid = flag");
        assert_eq!(
            eq_cfg,
            FixtureConfig {
                check: false,
                timeout_ms: Some(500),
            }
        );

        assert!(parse_args(["--timeout-ms".to_string()]).is_err());
        assert!(parse_args(["--timeout-ms".to_string(), "abc".to_string()]).is_err());
        assert!(parse_args(["--unknown".to_string()]).is_err());
    }
}
