mod planner;
mod runtime;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use tokio::sync::mpsc;
use zerodrag_core::{
    ActionCommand, AgentEvent, AgentLoop, AgentMode, CapturedFrame, InputInjector, PlannerBackend,
    SafetyGate, ScreenSource, UiElement, UiaProvider,
};
use zerodrag_llm::default_presets;
use zerodrag_ui::ThemeMode;
use zerodrag_ui::dashboard::{DashboardState, ZeroDragDashboard};
use zerodrag_ui::gpui::{
    App, AppContext, Bounds, TaskExt, TitlebarOptions, Window, WindowBackgroundAppearance,
    WindowBounds, WindowOptions, px, size,
};
use zerodrag_win::hooks::{HookHandle, SafetyHookState};
use zerodrag_win::init_dpi_awareness;
use zerodrag_win::vault::{self, VaultError};

/// Execution mode selected via CLI flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunMode {
    Gui,
    HeadlessDemo,
}

fn main() {
    init_dpi_awareness();

    let run_mode = parse_cli_args(std::env::args());
    let safety_state = SafetyHookState::new();
    let gemini_key_configured = check_gemini_key_configured();
    let initial_state =
        build_initial_dashboard_state(gemini_key_configured, !safety_state.is_aborted());

    match run_mode {
        RunMode::HeadlessDemo => {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("failed to create Tokio runtime for headless demo");
            if let Err(err) = rt.block_on(run_headless_demo(&initial_state, &safety_state)) {
                eprintln!("ZeroDrag headless demo failed: {err}");
                std::process::exit(1);
            }
        }
        RunMode::Gui => {
            let _hook_guard = match HookHandle::spawn(Arc::clone(&safety_state)) {
                Ok(handle) => Some(handle),
                Err(err) => {
                    eprintln!("Warning: low-level safety hooks unavailable: {err}");
                    None
                }
            };
            run_gui(initial_state, safety_state);
        }
    }
}

/// Parses CLI arguments to choose between default GUI mode and `--demo` / `--headless` mode.
fn parse_cli_args<I, S>(args: I) -> RunMode
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    for arg in args.into_iter().skip(1) {
        match arg.as_ref() {
            "--demo" | "--headless" => return RunMode::HeadlessDemo,
            _ => {}
        }
    }
    RunMode::Gui
}

/// Checks whether a Gemini BYOK secret is present in Windows Credential Manager.
fn check_gemini_key_configured() -> bool {
    match vault::read_secret("gemini", "default") {
        Ok(secret) => !secret.trim().is_empty(),
        Err(VaultError::NotFound(_)) | Err(_) => false,
    }
}

/// Builds the initial [`DashboardState`] from runtime readiness probes.
fn build_initial_dashboard_state(gemini_key_configured: bool, esc_armed: bool) -> DashboardState {
    let mut state = DashboardState::new();
    state.set_gemini_key_configured(gemini_key_configured);
    state.esc_armed = esc_armed;
    state
}

async fn run_headless_demo(
    initial_state: &DashboardState,
    safety_state: &Arc<SafetyHookState>,
) -> Result<(), String> {
    let presets = default_presets();
    let (tx, mut rx) = mpsc::channel(8);

    let mut agent = AgentLoop {
        mode: AgentMode::DryRun,
        screen: DemoScreenSource,
        uia: DemoUiaProvider,
        planner: DemoPlanner,
        injector: DemoInputInjector,
        gate: SafetyGate,
        abort_flag: Arc::new(AtomicBool::new(safety_state.is_aborted())),
        events: tx,
        step_history: Vec::new(),
    };

    let cont = agent.run_step("Preview a safe demo click").await?;

    let mut planned_action = None;
    while let Ok(event) = rx.try_recv() {
        if let AgentEvent::PlannedAction { line, decision } = event {
            planned_action = Some(json!({
                "line": line,
                "decision": format!("{decision:?}"),
            }));
        }
    }

    let summary = json!({
        "status": "ready",
        "mode": "dry-run",
        "providers_count": presets.len(),
        "active_provider": initial_state.active_provider,
        "active_model": initial_state.active_model,
        "gemini_key_configured": initial_state.gemini_key_configured,
        "esc_armed": initial_state.esc_armed,
        "uipi_elevated": initial_state.uipi_elevated,
        "dry_run_continued": cont,
        "planned_action": planned_action,
    });

    println!(
        "{}",
        serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn run_gui(mut initial_state: DashboardState, safety_state: Arc<SafetyHookState>) {
    let voice_enabled = Arc::new(AtomicBool::new(true));
    let active_mode = Arc::new(Mutex::new(initial_state.active_mode.clone()));
    let active_model = Arc::new(Mutex::new(initial_state.active_model.clone()));
    let (ui_tx, ui_rx) = std::sync::mpsc::channel();
    let (goal_tx, _capture_guard) = runtime::spawn_runtime_workers(
        safety_state,
        Arc::clone(&voice_enabled),
        Arc::clone(&active_mode),
        Arc::clone(&active_model),
        ui_tx,
    );

    if voice_enabled.load(Ordering::SeqCst) {
        let _ = initial_state.set_voice_state("Listening");
        initial_state.status_message =
            "Listening — speak or type a command (e.g. open YouTube).".to_string();
    }

    let app = gpui_platform::application();
    app.run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(740.0), px(520.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_background: WindowBackgroundAppearance::Blurred,
            titlebar: Some(TitlebarOptions {
                title: Some("ZeroDrag".into()),
                appears_transparent: false,
                ..Default::default()
            }),
            focus: true,
            ..Default::default()
        };

        cx.open_window(options, move |window, cx| {
            apply_mica_if_available(window, initial_state.theme_mode);
            let state = initial_state;
            let goal_tx_submit = goal_tx.clone();
            let mode_for_submit = Arc::clone(&active_mode);
            let model_for_change = Arc::clone(&active_model);
            let voice_toggle_flag = Arc::clone(&voice_enabled);

            let view = cx.new(|_| {
                ZeroDragDashboard::new(state)
                    .with_verify_gemini(Arc::new(verify_and_save_gemini))
                    .with_model_change(Arc::new(move |model| {
                        if let Ok(mut guard) = model_for_change.lock() {
                            *guard = model.to_string();
                        }
                    }))
                    .with_submit_goal(Arc::new(move |goal, mode| {
                        if let Ok(mut guard) = mode_for_submit.lock() {
                            *guard = mode.to_string();
                        }
                        let _ = goal_tx_submit.send((goal.to_string(), mode.to_string()));
                    }))
                    .with_toggle_voice(Arc::new(move |listening| {
                        voice_toggle_flag.store(listening, Ordering::SeqCst);
                    }))
            });

            let weak_view = view.downgrade();
            cx.spawn(async move |cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                    let mut updates = Vec::new();
                    while let Ok(ev) = ui_rx.try_recv() {
                        updates.push(ev);
                    }
                    if !updates.is_empty() {
                        let res = weak_view.update(cx, |dash, cx| {
                            for ev in updates {
                                dash.state.apply_ui_update(ev);
                            }
                            cx.notify();
                        });
                        if res.is_err() {
                            break;
                        }
                    }
                }
            })
            .detach();

            view
        })
        .detach_and_log_err(cx);
    });
}

fn verify_and_save_gemini(candidate: &str) -> Result<String, String> {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return Err("Clipboard does not contain a Gemini API key".to_string());
    }
    let client = zerodrag_llm::gemini::GeminiClient::new(
        trimmed,
        zerodrag_llm::gemini::DEFAULT_GEMINI_MODEL,
    )
    .map_err(|e| e.to_string())?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let models = rt
        .block_on(client.verify_key())
        .map_err(|e| e.to_string())?;
    vault::write_secret("gemini", "default", trimmed).map_err(|e| e.to_string())?;
    Ok(format!(
        "Verified & saved to DPAPI vault ({} models available)",
        models.len()
    ))
}

fn apply_mica_if_available(window: &mut Window, theme_mode: ThemeMode) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::Foundation::HWND;
        use zerodrag_ui::{ThemeTokens, apply_glass_window_style};

        if let Ok(handle) = window.window_handle()
            && let RawWindowHandle::Win32(win32) = handle.as_raw()
        {
            let hwnd = HWND(win32.hwnd.get() as *mut core::ffi::c_void);
            let tokens = ThemeTokens::for_mode(theme_mode);
            if let Err(err) = apply_glass_window_style(hwnd, &tokens) {
                tracing::warn!("Failed to apply Windows 11 Mica backdrop: {err}");
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (window, theme_mode);
    }
}

struct DemoScreenSource;

#[async_trait::async_trait]
impl ScreenSource for DemoScreenSource {
    async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
        Ok(None)
    }
}

struct DemoUiaProvider;

#[async_trait::async_trait]
impl UiaProvider for DemoUiaProvider {
    async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
        Ok(Vec::new())
    }
}

struct DemoPlanner;

#[async_trait::async_trait]
impl PlannerBackend for DemoPlanner {
    async fn plan_next_line(
        &self,
        _goal: &str,
        _frame: Option<&CapturedFrame>,
        _ui_summary: &str,
    ) -> Result<String, String> {
        Ok("click 100 100".to_string())
    }
}

struct DemoInputInjector;

#[async_trait::async_trait]
impl InputInjector for DemoInputInjector {
    async fn execute(&self, _cmd: &ActionCommand) -> Result<(), String> {
        Err("DemoInputInjector must not execute in DryRun mode".to_string())
    }

    async fn release_all_modifiers(&self) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cli_args_defaults_to_gui() {
        assert_eq!(parse_cli_args(["zerodrag"]), RunMode::Gui);
        assert_eq!(parse_cli_args(["zerodrag", "--unknown"]), RunMode::Gui);
    }

    #[test]
    fn parse_cli_args_recognizes_demo_and_headless() {
        assert_eq!(
            parse_cli_args(["zerodrag", "--demo"]),
            RunMode::HeadlessDemo
        );
        assert_eq!(
            parse_cli_args(["zerodrag", "--headless"]),
            RunMode::HeadlessDemo
        );
        assert_eq!(
            parse_cli_args(["zerodrag", "--verbose", "--demo"]),
            RunMode::HeadlessDemo
        );
    }

    #[test]
    fn build_initial_dashboard_state_reflects_key_and_esc_status() {
        let missing_key = build_initial_dashboard_state(false, true);
        assert!(!missing_key.gemini_key_configured);
        assert!(missing_key.esc_armed);
        assert_eq!(missing_key.active_mode, "Guide");

        let configured = build_initial_dashboard_state(true, false);
        assert!(configured.gemini_key_configured);
        assert!(!configured.esc_armed);
    }
}
