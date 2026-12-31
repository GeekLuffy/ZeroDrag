#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod doctor;
#[cfg(target_os = "linux")]
mod linux;
mod live;
mod mcp;
mod models;
mod planner;
mod runtime;
mod updater;
mod usage;
mod workspace;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager};
use tokio::sync::{RwLock, mpsc};
use zerodrag_core::{
    AgentEvent, AgentMode, InputInjector, UiElement, UiaProvider, WindowInfo, parse_action_line,
};
use zerodrag_llm::gemini::{DEFAULT_GEMINI_MODEL, GeminiClient};
use zerodrag_llm::{ProviderKind, default_presets};
use zerodrag_win::audio::WasapiCaptureHandle;
#[cfg(any(windows, target_os = "linux"))]
use zerodrag_win::hooks::HookHandle;
use zerodrag_win::hooks::SafetyHookState;
use zerodrag_win::input::WinInputInjector;
use zerodrag_win::uia::{WinUiaProvider, enumerate_visible_windows, focus_window_by_query};
use zerodrag_win::vault;

use crate::planner::PlannerConfig;
use crate::runtime::{UiEvent, build_live_agent, log_file_path, spawn_runtime_workers};

#[derive(Debug, PartialEq, Eq)]
enum RunMode {
    Gui,
    HeadlessDemo { goal: String },
    Mcp,
    Connect(String),
    Doctor,
    UiaWorker,
}

fn parse_args<I>(args: I) -> RunMode
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        if arg == "connect" {
            return RunMode::Connect(
                iter.next()
                    .filter(|_| iter.next().is_none())
                    .unwrap_or_default(),
            );
        }
        if arg == "--mcp" {
            return RunMode::Mcp;
        }
        if arg == "--doctor" {
            return RunMode::Doctor;
        }
        if arg == "--uia-worker" {
            return RunMode::UiaWorker;
        }
        if arg == "--headless-demo" {
            let goal = iter
                .next()
                .unwrap_or_else(|| "Inspect foreground window".to_string());
            return RunMode::HeadlessDemo { goal };
        }
    }
    RunMode::Gui
}

fn parse_provider_kind(raw: &str) -> Result<ProviderKind, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "gemini" => Ok(ProviderKind::Gemini),
        "openai" => Ok(ProviderKind::OpenAi),
        "anthropic" => Ok(ProviderKind::Anthropic),
        "deepseek" => Ok(ProviderKind::DeepSeek),
        "qwen" => Ok(ProviderKind::Qwen),
        "glm" => Ok(ProviderKind::Glm),
        "kimi" => Ok(ProviderKind::Kimi),
        "openrouter" => Ok(ProviderKind::OpenRouter),
        "ollama" => Ok(ProviderKind::Ollama),
        "lmstudio" | "lm_studio" => Ok(ProviderKind::LmStudio),
        "vllm" => Ok(ProviderKind::Vllm),
        "openaicompatible" | "openai_compatible" | "custom" => Ok(ProviderKind::OpenAiCompatible),
        _ => Err(format!("unknown provider: {raw}")),
    }
}

fn provider_vault_id(kind: &ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Gemini => "gemini",
        ProviderKind::OpenAi => "openai",
        ProviderKind::Anthropic => "anthropic",
        ProviderKind::DeepSeek => "deepseek",
        ProviderKind::Qwen => "qwen",
        ProviderKind::Glm => "glm",
        ProviderKind::Kimi => "kimi",
        ProviderKind::OpenRouter => "openrouter",
        ProviderKind::Ollama => "ollama",
        ProviderKind::LmStudio => "lmstudio",
        ProviderKind::Vllm => "vllm",
        ProviderKind::OpenAiCompatible => "custom",
    }
}

fn suggested_models_for(kind: &ProviderKind) -> Vec<&'static str> {
    match kind {
        ProviderKind::Gemini => vec![DEFAULT_GEMINI_MODEL, "gemini-3.6-flash", "gemini-3.8-flash"],
        ProviderKind::OpenAi => vec!["gpt-4.1-mini", "gpt-4.1"],
        ProviderKind::Anthropic => vec!["claude-haiku-5-5", "claude-sonnet-5-6"],
        ProviderKind::DeepSeek => vec!["deepseek-chat", "deepseek-reasoner"],
        ProviderKind::Qwen => vec!["qwen-plus", "qwen-max"],
        ProviderKind::Glm => vec!["glm-4-flash", "glm-4-plus"],
        ProviderKind::Kimi => vec!["moonshot-v1-8k", "moonshot-v1-32k"],
        ProviderKind::OpenRouter => vec!["openrouter/auto"],
        ProviderKind::Ollama => vec!["qwen2.5:7b", "llama3.2:latest"],
        ProviderKind::LmStudio | ProviderKind::Vllm | ProviderKind::OpenAiCompatible => {
            vec!["default"]
        }
    }
}

fn provider_key_url(kind: &ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Gemini => "https://aistudio.google.com/apikey",
        ProviderKind::OpenAi => "https://platform.openai.com/api-keys",
        ProviderKind::Anthropic => "https://console.anthropic.com/settings/keys",
        ProviderKind::DeepSeek => "https://platform.deepseek.com/api_keys",
        ProviderKind::Qwen => "https://dashscope.console.aliyun.com/apiKey",
        ProviderKind::Glm => "https://open.bigmodel.cn/usercenter/apikeys",
        ProviderKind::Kimi => "https://platform.moonshot.ai/console/api-keys",
        ProviderKind::OpenRouter => "https://openrouter.ai/keys",
        ProviderKind::Ollama => "https://ollama.com/download",
        ProviderKind::LmStudio => "https://lmstudio.ai",
        ProviderKind::Vllm => "https://docs.vllm.ai",
        ProviderKind::OpenAiCompatible => "",
    }
}

fn is_allowed_provider_url(url: &str) -> bool {
    let trimmed = url.trim();
    !trimmed.is_empty()
        && default_presets()
            .iter()
            .any(|p| provider_key_url(&p.kind) == trimmed)
}

#[derive(Serialize)]
struct ProviderInfoDto {
    kind: String,
    display_name: String,
    default_base_url: String,
    requires_key: bool,
    has_key: bool,
    note: String,
    default_model: String,
    suggested_models: Vec<&'static str>,
    key_url: &'static str,
}

#[derive(Serialize)]
struct BootstrapStateDto {
    app_version: String,
    mode: String,
    voice_enabled: bool,
    active_base_url: Option<String>,
    config_warning: Option<String>,
    active_provider: String,
    active_model: String,
    smart_fallback_model: String,
    log_path: String,
    providers: Vec<ProviderInfoDto>,
}

struct PendingAction {
    id: u64,
    line: String,
    target: Option<crate::runtime::ConfirmTarget>,
}

struct AppState {
    safety_state: Arc<SafetyHookState>,
    voice_enabled: Arc<AtomicBool>,
    active_mode: Arc<Mutex<String>>,
    planner_config: Arc<RwLock<PlannerConfig>>,
    goal_tx: mpsc::UnboundedSender<(String, String)>,
    ui_tx: std::sync::mpsc::Sender<UiEvent>,
    pending_action: Arc<Mutex<Option<PendingAction>>>,
    next_action_id: AtomicU64,
    _audio_capture: Option<WasapiCaptureHandle>,
}

#[tauri::command]
async fn get_bootstrap_state(
    state: tauri::State<'_, AppState>,
) -> Result<BootstrapStateDto, String> {
    let mode = state
        .active_mode
        .lock()
        .map(|m| m.clone())
        .unwrap_or_else(|_| "Guide".to_string());
    let cfg = state.planner_config.read().await.clone();

    #[cfg(target_os = "linux")]
    let stored_keys = blocking(|| {
        let mut providers = std::collections::HashSet::new();
        for p in default_presets() {
            let id = provider_vault_id(&p.kind);
            match vault::read_secret(id, "default") {
                Ok(key) if !key.trim().is_empty() => {
                    providers.insert(id);
                }
                // Stop probing the same inaccessible service for every provider.
                Err(vault::VaultError::Os(_)) => break,
                _ => {}
            }
        }
        Ok(providers)
    })
    .await?;
    let providers = default_presets()
        .into_iter()
        .map(|p| {
            let vid = provider_vault_id(&p.kind);
            #[cfg(target_os = "linux")]
            let has_key = stored_keys.contains(vid);
            #[cfg(not(target_os = "linux"))]
            let has_key = vault::read_secret(vid, "default")
                .map(|k| !k.trim().is_empty())
                .unwrap_or(false);
            let suggested = suggested_models_for(&p.kind);
            let default_model = suggested.first().copied().unwrap_or("default").to_string();
            ProviderInfoDto {
                kind: format!("{:?}", p.kind),
                display_name: p.display_name,
                default_base_url: p.default_base_url,
                requires_key: p.requires_key,
                has_key,
                note: p.note,
                default_model,
                suggested_models: suggested,
                key_url: provider_key_url(&p.kind),
            }
        })
        .collect();

    Ok(BootstrapStateDto {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        mode,
        voice_enabled: state.voice_enabled.load(Ordering::SeqCst),
        active_base_url: cfg.base_url,
        config_warning: config::config_warning(),
        active_provider: format!("{:?}", cfg.provider),
        active_model: cfg.model,
        smart_fallback_model: cfg.smart_fallback_model,
        log_path: log_file_path().to_string_lossy().to_string(),
        providers,
    })
}

#[tauri::command]
fn submit_goal(goal: String, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let mode = state
        .active_mode
        .lock()
        .map(|m| m.clone())
        .unwrap_or_else(|_| "Guide".to_string());
    state
        .goal_tx
        .send((goal, mode))
        .map_err(|e| format!("failed to queue goal: {e}"))
}

#[tauri::command]
fn set_mode(mode: String, state: tauri::State<'_, AppState>) -> Result<(), String> {
    if !matches!(mode.as_str(), "Guide" | "DryRun" | "Drive" | "Background") {
        return Err("Unknown control mode".into());
    }
    *state.active_mode.lock().map_err(|_| "Mode unavailable")? = mode;
    Ok(())
}

#[tauri::command]
fn get_user_config() -> crate::config::UserConfig {
    crate::config::load_user_config()
}

fn position_island_window(island: &tauri::WebviewWindow, position: &str, size: &str) {
    let (logical_w, logical_h) = match size {
        "mini" => (212.0_f64, 34.0_f64),
        "compact" => (296.0_f64, 42.0_f64),
        _ => (420.0_f64, 56.0_f64),
    };
    let _ = island.set_size(tauri::LogicalSize::new(logical_w, logical_h));
    let mon = island
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| island.primary_monitor().ok().flatten());
    if let Some(monitor) = mon {
        let scale = monitor.scale_factor().max(1.0);
        let mon_pos = monitor.position();
        let mon_size = monitor.size();
        let island_w = (logical_w * scale).round() as i32;
        let island_h = (logical_h * scale).round() as i32;
        let pad_x = (16.0 * scale).round() as i32;
        let pad_top = (12.0 * scale).round() as i32;
        let pad_bottom = (64.0 * scale).round() as i32;
        let centered_x = mon_pos.x + ((mon_size.width as i32 - island_w) / 2).max(0);
        let (x, y) = match position {
            "top_right" => (
                mon_pos.x + (mon_size.width as i32 - island_w - pad_x).max(0),
                mon_pos.y + pad_top,
            ),
            "bottom_center" => (
                centered_x,
                mon_pos.y + (mon_size.height as i32 - island_h - pad_bottom).max(0),
            ),
            _ => (centered_x, mon_pos.y + pad_top),
        };
        let _ = island.set_position(tauri::PhysicalPosition::new(x, y));
    }
}

#[tauri::command]
async fn sync_island_appearance(
    payload: serde_json::Value,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let cfg = config::load_user_config();
    let position = payload
        .get("position")
        .and_then(|v| v.as_str())
        .unwrap_or(cfg.island_position.as_str())
        .to_string();
    let size = payload
        .get("size")
        .and_then(|v| v.as_str())
        .unwrap_or(cfg.island_size.as_str())
        .to_string();
    let _ = app.emit_to("island", "zerodrag://island-appearance", payload);
    let h = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(island) = h.get_webview_window("island") {
            if position == "off" {
                let _ = island.hide();
            } else {
                position_island_window(&island, &position, &size);
            }
        }
    });
    Ok(())
}

#[tauri::command]
async fn save_user_config(
    mut config: crate::config::UserConfig,
    state: tauri::State<'_, AppState>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let (saved_timeout, island_pos, island_size) = blocking(move || {
        config::update_config(|saved| {
            config.model_provider = saved.model_provider.clone();
            config.fast_model = saved.fast_model.clone();
            config.smart_fallback_model = saved.smart_fallback_model.clone();
            config.base_url = saved.base_url.clone();
            config.mcp_mode = saved.mcp_mode.clone();
            *saved = config.clone();
        })?;
        zerodrag_core::set_active_permission_mode(config.permission_mode);
        crate::config::set_auto_startup(config.auto_startup)?;
        let fresh = config::load_user_config();
        Ok((
            fresh.llm_timeout_secs,
            fresh.island_position,
            fresh.island_size,
        ))
    })
    .await?;
    state.planner_config.write().await.request_timeout_secs = saved_timeout;
    let h = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(island) = h.get_webview_window("island") {
            if island_pos == "off" {
                let _ = island.hide();
            } else {
                position_island_window(&island, &island_pos, &island_size);
            }
        }
    });
    Ok(())
}

#[tauri::command]
async fn list_routines() -> Result<Vec<zerodrag_core::Routine>, String> {
    blocking(move || Ok(crate::config::load_routines())).await
}

#[tauri::command]
async fn delete_routine(index: usize) -> Result<Vec<zerodrag_core::Routine>, String> {
    blocking(move || crate::config::delete_routine(index)).await
}

#[tauri::command]
async fn save_routine(
    request: String,
    target: String,
    steps: Vec<zerodrag_core::routines::RoutineStep>,
) -> Result<(), String> {
    blocking(move || {
        let req = request.trim().to_string();
        let tgt = target.trim().to_string();
        if req.is_empty() || tgt.is_empty() {
            return Err("request and target cannot be empty".to_string());
        }
        if steps.is_empty() {
            return Err("routine must contain at least one step".to_string());
        }
        crate::config::save_routine(zerodrag_core::Routine {
            request: req,
            target: tgt,
            steps,
        })
    })
    .await
}

#[tauri::command]
async fn save_last_routine() -> Result<String, String> {
    blocking(move || {
        let Some(routine) = crate::runtime::last_recorded_routine() else {
            return Err(
                "No savable routine from the last run. Only completed runs without passwords or free-form typing can be saved as routines."
                    .to_string(),
            );
        };
        let label = routine.request.clone();
        crate::config::save_routine(routine)?;
        Ok(label)
    })
    .await
}

#[tauri::command]
fn run_routine(index: usize, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let routines = crate::config::load_routines();
    let routine = routines
        .get(index)
        .ok_or_else(|| format!("routine #{index} not found"))?;
    let mode = state
        .active_mode
        .lock()
        .map(|m| m.clone())
        .unwrap_or_else(|_| "Guide".to_string());
    state
        .goal_tx
        .send((routine.request.clone(), mode))
        .map_err(|e| format!("failed to queue routine: {e}"))
}

#[tauri::command]
fn toggle_voice(enabled: bool, state: tauri::State<'_, AppState>) -> Result<(), String> {
    state.voice_enabled.store(enabled, Ordering::SeqCst);
    let _ = state.ui_tx.send(UiEvent::Status {
        message: if enabled { "Listening..." } else { "Paused" }.to_string(),
    });
    Ok(())
}

#[tauri::command]
fn set_task_paused(paused: bool, state: tauri::State<'_, AppState>) {
    state
        .safety_state
        .pause_requested
        .store(paused, Ordering::SeqCst);
}

#[tauri::command]
fn abort_agent(state: tauri::State<'_, AppState>) -> Result<(), String> {
    if let Ok(mut guard) = state.pending_action.lock() {
        *guard = None;
    }
    state
        .safety_state
        .abort_with(zerodrag_win::hooks::AbortReason::StopRequested);
    state.safety_state.set_driving(false);
    let _ = state.ui_tx.send(UiEvent::Aborted {
        message: "Stopped".to_string(),
    });
    Ok(())
}

fn element_center(id: usize, bounds: [i32; 4]) -> Result<(i32, i32), String> {
    let width = bounds[2] - bounds[0];
    let height = bounds[3] - bounds[1];
    if width <= 0 || height <= 0 {
        return Err(format!("element #{id} has zero-area bounds {bounds:?}"));
    }
    Ok((bounds[0] + width / 2, bounds[1] + height / 2))
}

fn targets_match(expected: &crate::runtime::ConfirmTarget, actual: &UiElement) -> bool {
    actual.name == expected.name
        && actual.control_type == expected.control_type
        && actual.bounds == expected.bounds
}

async fn resolve_verified_element_center(
    id: usize,
    expected: Option<&crate::runtime::ConfirmTarget>,
) -> Result<(i32, i32), String> {
    if let Some(exp) = expected
        && let Some(expected_hwnd) = exp.hwnd
    {
        let current_fg = list_windows()
            .await?
            .into_iter()
            .find(|w| w.is_foreground)
            .map(|w| w.hwnd);
        if current_fg != Some(expected_hwnd) {
            return Err(format!(
                "aborted element #{id}: foreground window changed since confirmation"
            ));
        }
    }
    let uia =
        zerodrag_win::uia::WinUiaProvider::new().map_err(|e| format!("UIA init failed: {e}"))?;
    let elements = uia.snapshot_foreground().await?;
    let el = id
        .checked_sub(1)
        .and_then(|idx| elements.get(idx))
        .ok_or_else(|| format!("element #{id} not found in foreground window"))?;
    if let Some(exp) = expected
        && !targets_match(exp, el)
    {
        return Err(format!(
            "aborted element #{id}: target changed since confirmation (expected '{}' [{}] at {:?}, got '{}' [{}] at {:?})",
            exp.name, exp.control_type, exp.bounds, el.name, el.control_type, el.bounds
        ));
    }
    element_center(id, el.bounds)
}

#[tauri::command]
async fn approve_pending_action(
    action_id: Option<u64>,
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let id = action_id.ok_or("Missing approval ID")?;
    let safety = &state.safety_state;
    let generation = safety.abort_gen();
    struct Armed<'a>(&'a SafetyHookState);
    impl Drop for Armed<'_> {
        fn drop(&mut self) {
            self.0.disarm_approval();
        }
    }
    let initial = safety.arm_approval()?;
    let armed = Armed(safety);
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    let pending = loop {
        {
            let mut guard = state
                .pending_action
                .lock()
                .map_err(|_| "Pending action unavailable")?;
            if guard.as_ref().map(|p| p.id) != Some(id) {
                return Ok(());
            }
            let expired = tokio::time::Instant::now() >= deadline;
            if expired || safety.is_aborted() || generation != safety.abort_gen() {
                guard.take();
                drop(guard);
                let message = if expired {
                    "Physical F8 confirmation timed out"
                } else {
                    "Approval cancelled"
                };
                let _ = app.emit(
                    "zerodrag://event",
                    &UiEvent::Error {
                        message: message.into(),
                    },
                );
                return Err(message.into());
            }
            if safety.approval_sequence() != initial {
                break guard.take().ok_or("Confirmation expired")?;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    };
    drop(armed);
    struct Driving<'a>(&'a SafetyHookState);
    impl Drop for Driving<'_> {
        fn drop(&mut self) {
            self.0.set_driving(false);
        }
    }
    safety.set_driving(true);
    let _driving = Driving(safety);
    let line = pending.line;
    let _ = app.emit(
        "zerodrag://event",
        &UiEvent::Status {
            message: "Approved action.".to_string(),
        },
    );
    let result: Result<(), String> = async {
        let cmd = parse_action_line(&line).map_err(|e| e.to_string())?;
        let user_cfg = config::load_user_config();
        let mode = state
            .active_mode
            .lock()
            .map(|g| runtime::parse_agent_mode(&g))
            .map_err(|_| "Unable to verify the current mode")?;
        if mode == zerodrag_core::AgentMode::Guide {
            return Err("Guide mode never injects OS input".to_string());
        }
        let background = mode == zerodrag_core::AgentMode::Background
            || (mode == zerodrag_core::AgentMode::Drive && user_cfg.background_mode);
        let injector = WinInputInjector::new(Arc::clone(&state.safety_state))
            .with_smooth_cursor(user_cfg.show_cursor_movement)
            .with_background_mode(background);

        match cmd {
            zerodrag_core::ActionCommand::ClickElement { id } => {
                let (cx, cy) = resolve_verified_element_center(id, pending.target.as_ref()).await?;
                injector
                    .execute(&zerodrag_core::ActionCommand::Click { x: cx, y: cy })
                    .await
            }
            zerodrag_core::ActionCommand::TypeElement { id, text } => {
                let (cx, cy) = resolve_verified_element_center(id, pending.target.as_ref()).await?;
                injector
                    .execute(&zerodrag_core::ActionCommand::Click { x: cx, y: cy })
                    .await?;
                injector
                    .execute(&zerodrag_core::ActionCommand::Type { text })
                    .await
            }
            other => injector.execute(&other).await,
        }
    }
    .await;
    let event = match &result {
        Ok(()) => UiEvent::Status {
            message: "Ready".into(),
        },
        Err(message) => UiEvent::Error {
            message: message.clone(),
        },
    };
    let _ = app.emit("zerodrag://event", &event);
    result
}

#[tauri::command]
fn reject_pending_action(
    action_id: Option<u64>,
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    if let Ok(mut guard) = state.pending_action.lock() {
        if let Some(req_id) = action_id
            && guard.as_ref().is_some_and(|p| p.id != req_id)
        {
            return Ok(());
        }
        *guard = None;
    }
    let _ = app.emit(
        "zerodrag://event",
        &UiEvent::Status {
            message: "Action cancelled.".to_string(),
        },
    );
    Ok(())
}

#[tauri::command]
async fn save_provider_key(
    provider: String,
    key: String,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let kind = parse_provider_kind(&provider)?;
    let trimmed = key.trim().to_string();
    if trimmed.is_empty() {
        return Err("API key cannot be empty".into());
    }
    if kind == ProviderKind::Gemini {
        let client =
            GeminiClient::new(&trimmed, DEFAULT_GEMINI_MODEL).map_err(|e| e.to_string())?;
        client.verify_key().await.map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        let key = trimmed.clone();
        let vid = provider_vault_id(&kind);
        blocking(move || vault::write_secret(vid, "default", &key).map_err(|e| e.to_string()))
            .await?;
    }
    #[cfg(not(target_os = "linux"))]
    vault::write_secret(provider_vault_id(&kind), "default", &trimmed)
        .map_err(|e| format!("DPAPI vault save failed: {e}"))?;

    let mut cfg = state.planner_config.write().await;
    if cfg.provider == kind {
        cfg.api_key = Some(trimmed);
    }
    Ok(())
}

fn resolve_model(kind: &ProviderKind, model: &str) -> String {
    match model.trim() {
        "" => suggested_models_for(kind)
            .first()
            .copied()
            .unwrap_or("default")
            .to_owned(),
        custom => custom.to_owned(),
    }
}

#[test]
fn model_defaults_preserve_explicit_choices() {
    for preset in default_presets() {
        let kind = preset.kind;
        assert_eq!(resolve_model(&kind, "  "), suggested_models_for(&kind)[0]);
        assert_eq!(resolve_model(&kind, " custom/model "), "custom/model");
    }
}

#[tauri::command]
fn preview_local_steps(
    goal: String,
    aliases: std::collections::BTreeMap<String, String>,
) -> Option<usize> {
    runtime::preview_local_steps(goal, aliases)
}

#[tauri::command]
async fn list_available_models(
    provider: String,
    base_url: Option<String>,
) -> Result<Vec<String>, String> {
    tokio::time::timeout(
        std::time::Duration::from_secs(15),
        models::list(parse_provider_kind(&provider)?, base_url.as_deref()),
    )
    .await
    .map_err(|_| "Model discovery timed out")?
}

fn select_model_settings(
    kind: ProviderKind,
    model: &str,
    smart: Option<String>,
    base: Option<String>,
) -> Result<PlannerConfig, String> {
    let base_url = config::validated_endpoint(base)?;
    Ok(PlannerConfig {
        model: resolve_model(&kind, model),
        provider: kind,
        base_url,
        smart_fallback_model: smart.unwrap_or_default().trim().to_owned(),
        api_key: None,
        request_timeout_secs: 0,
    })
}

#[test]
fn select_provider_model_preserves_custom_endpoint_and_slots() {
    let plan = select_model_settings(
        ProviderKind::OpenAiCompatible,
        " custom ",
        Some(" large ".into()),
        Some(" http://localhost:1234/v1/ ".into()),
    )
    .unwrap();
    assert_eq!(plan.model, "custom");
    assert_eq!(plan.base_url.as_deref(), Some("http://localhost:1234/v1"));
    assert_eq!(plan.smart_fallback_model, "large");
    assert!(
        select_model_settings(
            ProviderKind::Ollama,
            "a",
            None,
            Some("http://remote.invalid".into())
        )
        .is_err()
    );
    assert!(default_presets().iter().any(|p| p.kind == plan.provider));
}

#[tauri::command]
async fn select_provider_model(
    smart_fallback_model: Option<String>,
    provider: String,
    model: String,
    base_url: Option<String>,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let mut next = select_model_settings(
        parse_provider_kind(&provider)?,
        &model,
        smart_fallback_model,
        base_url,
    )?;
    let mut cfg = state.planner_config.write().await;
    *cfg = blocking(move || {
        next.api_key = vault::read_secret(provider_vault_id(&next.provider), "default").ok();
        config::update_config(|saved| {
            saved.model_provider = format!("{:?}", next.provider);
            saved.fast_model = next.model.clone();
            saved.smart_fallback_model = next.smart_fallback_model.clone();
            saved.base_url = next.base_url.clone();
            next.request_timeout_secs = saved.llm_timeout_secs;
        })?;
        Ok(next)
    })
    .await?;
    Ok(())
}

async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|e| format!("Background operation failed: {e}"))?
}

#[tauri::command]
async fn list_windows() -> Result<Vec<WindowInfo>, String> {
    blocking(move || Ok(enumerate_visible_windows())).await
}

#[tauri::command]
async fn focus_window(query: String) -> Result<WindowInfo, String> {
    blocking(move || focus_window_by_query(&query)).await
}

#[tauri::command]
async fn snapshot_uia() -> Result<Vec<UiElement>, String> {
    let provider = WinUiaProvider::new()?;
    provider.snapshot_foreground().await
}

#[tauri::command]
async fn get_usage_summary() -> Result<crate::usage::UsageLedger, String> {
    blocking(move || Ok(crate::usage::snapshot())).await
}

#[tauri::command]
async fn reset_usage_summary() -> Result<crate::usage::UsageLedger, String> {
    blocking(move || Ok(crate::usage::reset())).await
}

#[tauri::command]
async fn clear_logs() -> Result<(), String> {
    blocking(move || {
        crate::runtime::clear_disk_log();
        Ok(())
    })
    .await
}

#[tauri::command]
async fn tail_logs(max_lines: Option<usize>) -> Result<Vec<String>, String> {
    blocking(move || Ok(crate::runtime::tail_disk_log(max_lines.unwrap_or(200)))).await
}

#[tauri::command]
fn open_log_dir() -> Result<(), String> {
    let path = log_file_path();
    let dir = path.parent().unwrap_or(path.as_path());
    std::fs::create_dir_all(dir).map_err(|e| format!("failed to create log dir: {e}"))?;
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(dir)
            .spawn()
            .map_err(|e| format!("failed to open log dir: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map(|mut child| {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            })
            .map_err(|e| format!("failed to open log dir: {e}"))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Err("open_log_dir is only supported on Windows".to_string())
    }
}

fn compute_default_logical_size(win: &tauri::WebviewWindow) -> (f64, f64) {
    if let Ok(Some(monitor)) = win.current_monitor() {
        let scale = monitor.scale_factor().max(1.0);
        let phys = monitor.size();
        let logical_w = (phys.width as f64) / scale;
        let logical_h = (phys.height as f64) / scale;
        let w = (logical_w * 0.55).round().clamp(680.0, 960.0);
        let h = (logical_h * 0.55).round().clamp(440.0, 620.0);
        (w, h)
    } else {
        (760.0, 480.0)
    }
}

#[tauri::command]
async fn check_for_update() -> updater::UpdateStatus {
    updater::check_github_releases().await
}

#[tauri::command]
async fn install_update() -> Result<String, String> {
    updater::download_and_install_update().await
}

#[tauri::command]
fn relaunch_app(app: tauri::AppHandle) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate executable: {e}"))?;
    #[cfg(target_os = "linux")]
    let launch_path = linux::UPDATED_EXE.get().cloned().unwrap_or(exe);
    #[cfg(not(target_os = "linux"))]
    let launch_path = if exe
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("old"))
    {
        exe.with_extension("")
    } else {
        exe
    };
    std::process::Command::new(launch_path)
        .spawn()
        .map_err(|e| format!("failed to restart ZeroDrag: {e}"))?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
async fn open_release_url(url: String) -> Result<(), String> {
    if !updater::is_allowed_release_url(&url) {
        return Err("blocked non-ZeroDrag release URL".to_string());
    }
    let injector = WinInputInjector::new(SafetyHookState::new());
    let cmd = zerodrag_core::ActionCommand::OpenUrl { url };
    injector.execute(&cmd).await
}

#[tauri::command]
async fn open_provider_url(url: String) -> Result<(), String> {
    if !is_allowed_provider_url(&url) {
        return Err("blocked unknown provider URL".to_string());
    }
    let injector = WinInputInjector::new(SafetyHookState::new());
    let cmd = zerodrag_core::ActionCommand::OpenUrl { url };
    injector.execute(&cmd).await
}

#[test]
fn provider_key_urls_are_strict_https_allowlisted() {
    assert!(is_allowed_provider_url(
        "https://aistudio.google.com/apikey"
    ));
    assert!(is_allowed_provider_url(
        "https://platform.openai.com/api-keys"
    ));
    assert!(is_allowed_provider_url(
        "https://console.anthropic.com/settings/keys"
    ));
    assert!(is_allowed_provider_url("https://openrouter.ai/keys"));
    assert!(is_allowed_provider_url("https://ollama.com/download"));
    assert!(!is_allowed_provider_url("https://evil.example/apikey"));
    assert!(!is_allowed_provider_url(
        "http://aistudio.google.com/apikey"
    ));
    assert!(!is_allowed_provider_url(""));
    for preset in default_presets() {
        let url = provider_key_url(&preset.kind);
        if !url.is_empty() {
            assert!(url.starts_with("https://"), "non-HTTPS provider URL: {url}");
            assert!(is_allowed_provider_url(url));
        }
    }
}

#[tauri::command]
fn win_minimize(window: tauri::WebviewWindow) -> Result<(), String> {
    window.minimize().map_err(|e| e.to_string())
}

#[tauri::command]
fn win_toggle_maximize(window: tauri::WebviewWindow) -> Result<bool, String> {
    let is_max = window.is_maximized().map_err(|e| e.to_string())?;
    if is_max {
        window.unmaximize().map_err(|e| e.to_string())?;
        Ok(false)
    } else {
        window.maximize().map_err(|e| e.to_string())?;
        Ok(true)
    }
}

#[tauri::command]
fn win_close(window: tauri::WebviewWindow) -> Result<(), String> {
    window.hide().map_err(|e| e.to_string())
}

#[tauri::command]
fn win_set_hud(window: tauri::WebviewWindow, enabled: bool) -> Result<(), String> {
    window
        .set_always_on_top(enabled)
        .map_err(|e| e.to_string())?;
    if enabled {
        if window.is_maximized().unwrap_or(false) {
            let _ = window.unmaximize();
        }
        window
            .set_size(tauri::LogicalSize::new(640.0, 116.0))
            .map_err(|e| e.to_string())?;
    } else {
        let (w, h) = compute_default_logical_size(&window);
        window
            .set_size(tauri::LogicalSize::new(w, h))
            .map_err(|e| e.to_string())?;
        let _ = window.center();
    }
    Ok(())
}

fn main() {
    let mode = parse_args(std::env::args());
    if mode == RunMode::UiaWorker {
        zerodrag_win::init_dpi_awareness();
        zerodrag_win::uia::run_uia_worker_stdio();
    }

    zerodrag_win::init_dpi_awareness();
    zerodrag_win::uia::enable_supervised_uia_worker();

    match mode {
        RunMode::UiaWorker => unreachable!(),
        RunMode::HeadlessDemo { goal } => run_headless_demo(goal),
        RunMode::Connect(target) => {
            if let Err(error) = mcp::connect(&target) {
                eprintln!("{error}");
                std::process::exit(1);
            }
            println!("Registered ZeroDrag for {target}. Restart the client to reload its tools.");
        }
        RunMode::Mcp => run_mcp(),
        RunMode::Doctor => run_doctor_cli(),
        RunMode::Gui => run_gui(),
    }
}

fn run_doctor_cli() {
    let Ok(rt) = tokio::runtime::Runtime::new() else {
        eprintln!("Failed to initialize Tokio runtime");
        return;
    };
    let report = rt.block_on(doctor::run_doctor());
    if let Ok(json) = serde_json::to_string_pretty(&report) {
        println!("{json}");
    }
}

#[cfg(windows)]
fn require_hooks(safety: &Arc<SafetyHookState>) -> HookHandle {
    HookHandle::spawn(Arc::clone(safety)).unwrap_or_else(|err| {
        let message = format!("ZeroDrag stopped because Windows safety hooks failed: {err}");
        eprintln!("{message}");
        runtime::append_log("ERROR", &message);
        std::process::exit(1)
    })
}

#[cfg(target_os = "linux")]
fn require_hooks(safety: &Arc<SafetyHookState>) -> Option<HookHandle> {
    HookHandle::spawn(Arc::clone(safety)).map_err(|err| {
        let message = format!("Global Esc x2, Right Ctrl and F8 unavailable: {err}. Use the on-screen Stop button.");
        eprintln!("{message}");
        runtime::append_log("WARN", &message);
    }).ok()
}

fn run_mcp() {
    let Ok(rt) = tokio::runtime::Runtime::new() else {
        eprintln!("Failed to initialize Tokio runtime");
        return;
    };
    let safety_state = SafetyHookState::new();
    #[cfg(any(windows, target_os = "linux"))]
    let _hooks = require_hooks(&safety_state);
    let user_cfg = config::load_user_config();
    // ZERODRAG_MCP_MODE (env) / mcp_mode (config.json) let an MCP deployment
    // select the execution mode explicitly. On Linux the input injector only
    // accepts pointer/keyboard commands in Drive mode (background injection is
    // Windows-only), so a headless MCP server needs "drive" to perform
    // clicks/typing. Both unset keeps the historical behavior exactly:
    // background_mode config -> Background, otherwise the default (Guide,
    // read-only). SafetyGate and permission tiers are unaffected.
    let mode_name = match std::env::var("ZERODRAG_MCP_MODE") {
        Ok(v) if !v.trim().is_empty() => v.trim().to_ascii_lowercase(),
        _ => user_cfg.mcp_mode.trim().to_ascii_lowercase(),
    };
    let mode = match mode_name.as_str() {
        "drive" => AgentMode::Drive,
        "background" => AgentMode::Background,
        "guide" => AgentMode::Guide,
        "" => {
            if user_cfg.background_mode {
                AgentMode::Background
            } else {
                AgentMode::default()
            }
        }
        other => {
            eprintln!(
                "Unknown MCP mode '{other}' (ZERODRAG_MCP_MODE / mcp_mode); using config-based mode"
            );
            if user_cfg.background_mode {
                AgentMode::Background
            } else {
                AgentMode::default()
            }
        }
    };
    let ctx = mcp::McpContext { safety_state, mode };
    rt.block_on(mcp::run_mcp_stdio(ctx));
}

fn run_headless_demo(goal: String) {
    let Ok(rt) = tokio::runtime::Runtime::new() else {
        eprintln!("Failed to initialize Tokio runtime");
        return;
    };

    rt.block_on(async move {
        let api_key = match vault::read_secret("gemini", "default") {
            Ok(key) if !key.trim().is_empty() => key,
            _ => {
                #[cfg(target_os = "linux")]
                eprintln!("Gemini key unavailable. Check your Secret Service session.");
                #[cfg(not(target_os = "linux"))]
                eprintln!("No Gemini API key found in DPAPI vault.");
                return;
            }
        };

        let safety_state = SafetyHookState::new();
        #[cfg(any(windows, target_os = "linux"))]
        let _hooks = require_hooks(&safety_state);
        let planner_config = Arc::new(RwLock::new(PlannerConfig {
            provider: ProviderKind::Gemini,
            model: DEFAULT_GEMINI_MODEL.to_string(),
            smart_fallback_model: String::new(),
            api_key: Some(api_key),
            base_url: None,
            request_timeout_secs: config::load_user_config().llm_timeout_secs,
        }));
        let (tx, mut rx) = mpsc::channel::<AgentEvent>(16);

        let mut agent = match build_live_agent(AgentMode::DryRun, planner_config, safety_state, tx)
        {
            Ok(a) => a,
            Err(err) => {
                eprintln!("Failed to build agent: {err}");
                return;
            }
        };

        if let Err(err) = agent.run_step(&goal).await {
            eprintln!("Agent step error: {err}");
        }
        while let Ok(ev) = rx.try_recv() {
            println!("{ev:?}");
        }
    });
}

fn run_gui() {
    let safety_state = SafetyHookState::new();
    #[cfg(any(windows, target_os = "linux"))]
    let _hooks = require_hooks(&safety_state);
    // Start paused so ZeroDrag only listens when explicitly started.
    let voice_enabled = Arc::new(AtomicBool::new(false));
    let active_mode = Arc::new(Mutex::new("Drive".to_string()));
    let saved = config::load_user_config();
    let provider = parse_provider_kind(&saved.model_provider).unwrap_or(ProviderKind::Gemini);
    let initial_key = vault::read_secret(provider_vault_id(&provider), "default").ok();
    let planner_config = Arc::new(RwLock::new(PlannerConfig {
        model: resolve_model(&provider, &saved.fast_model),
        smart_fallback_model: saved.smart_fallback_model,
        provider,
        api_key: initial_key,
        base_url: saved.base_url,
        request_timeout_secs: saved.llm_timeout_secs,
    }));

    let (ui_tx, ui_rx) = std::sync::mpsc::channel::<UiEvent>();
    let ptt_ui_tx = ui_tx.clone();
    let ptt_safety = Arc::clone(&safety_state);
    let ptt_has_mic = true;
    let (goal_tx, audio_capture) = spawn_runtime_workers(
        Arc::clone(&safety_state),
        Arc::clone(&voice_enabled),
        Arc::clone(&active_mode),
        Arc::clone(&planner_config),
        ui_tx.clone(),
    );
    let ptt_has_mic = ptt_has_mic && audio_capture.is_some();
    let ptt_voice_enabled = Arc::clone(&voice_enabled);
    std::thread::Builder::new()
        .name("zerodrag-ptt-watch".into())
        .spawn(move || {
            let mut prev = false;
            #[cfg(windows)]
            let mut async_latched = false;
            #[cfg(windows)]
            let mut stale_hook_ticks: u8 = 0;
            loop {
                std::thread::sleep(std::time::Duration::from_millis(25));
                let hook_held = ptt_safety.is_ptt_held();
                #[cfg(windows)]
                let held = {
                    let async_held = zerodrag_win::hooks::is_rctrl_down();
                    if async_held {
                        stale_hook_ticks = 0;
                        if !hook_held {
                            ptt_safety.record_ptt_key(true);
                            async_latched = true;
                        }
                    } else if async_latched {
                        ptt_safety.record_ptt_key(false);
                        async_latched = false;
                        stale_hook_ticks = 0;
                    } else if hook_held {
                        // Recover from missed WM_KEYUP (e.g. window hide/focus/elevation shift).
                        stale_hook_ticks = stale_hook_ticks.saturating_add(1);
                        if stale_hook_ticks >= 4 {
                            ptt_safety.record_ptt_key(false);
                            stale_hook_ticks = 0;
                        }
                    } else {
                        stale_hook_ticks = 0;
                    }
                    ptt_safety.is_ptt_held() || async_held
                };
                #[cfg(not(windows))]
                let held = hook_held;
                if held && !prev {
                    ptt_safety.ptt_seen_by_audio.store(false, Ordering::SeqCst);
                    let _ = ptt_ui_tx.send(UiEvent::Status {
                        message: "PTT: listening (release Right Ctrl)...".to_string(),
                    });
                } else if !held && prev {
                    // If no mic is active or the audio loop never sampled this PTT hold
                    // (e.g. brief first-time tap or cold audio start), clear the island status
                    // immediately so it never stays stuck on "PTT: listening...".
                    let audio_saw_hold =
                        ptt_has_mic && ptt_safety.ptt_seen_by_audio.swap(false, Ordering::SeqCst);
                    if !audio_saw_hold {
                        let _ = ptt_ui_tx.send(UiEvent::Status {
                            message: if ptt_voice_enabled.load(Ordering::SeqCst) {
                                "Listening..."
                            } else {
                                "Ready"
                            }
                            .to_string(),
                        });
                    }
                }
                prev = held;
            }
        })
        .expect("failed to spawn zerodrag-ptt-watch");

    let tray_voice_enabled = Arc::clone(&voice_enabled);
    let tray_safety_state = Arc::clone(&safety_state);
    let bridge_safety = Arc::clone(&safety_state);
    let pending_action = Arc::new(Mutex::new(None::<PendingAction>));
    let bridge_pending = Arc::clone(&pending_action);
    let tray_pending = Arc::clone(&pending_action);

    let app_state = AppState {
        safety_state,
        voice_enabled,
        active_mode,
        planner_config,
        goal_tx,
        ui_tx,
        pending_action,
        next_action_id: AtomicU64::new(0),
        _audio_capture: audio_capture,
    };

    tauri::Builder::default()
        .manage(app_state)
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_bootstrap_state,
            get_user_config,
            save_user_config,
            sync_island_appearance,
            list_routines,
            delete_routine,
            save_routine,
            save_last_routine,
            run_routine,
            submit_goal,
            set_mode,
            toggle_voice,
            set_task_paused,
            abort_agent,
            approve_pending_action,
            reject_pending_action,
            save_provider_key,
            list_available_models,
            select_provider_model,
            preview_local_steps,
            list_windows,
            focus_window,
            snapshot_uia,
            clear_logs,
            tail_logs,
            open_log_dir,
            get_usage_summary,
            reset_usage_summary,
            check_for_update,
            install_update,
            relaunch_app,
            open_release_url,
            open_provider_url,
            win_minimize,
            win_toggle_maximize,
            win_close,
            win_set_hud,
        ])
        .setup(move |app| {
            let meter = app.handle().clone();
            runtime::set_mic_sink(move |level| {
                let _ = meter.emit("zerodrag://mic-level", level);
            });
            let island_capture_excluded = Arc::new(AtomicBool::new(true));
            #[cfg(windows)]
            if let Some(island) = app.get_webview_window("island")
                && let Ok(hwnd) = island.hwnd()
            {
                let verified =
                    zerodrag_win::capture::apply_and_verify_capture_exclusion(hwnd.0 as isize);
                island_capture_excluded.store(verified, Ordering::SeqCst);
                if !verified {
                    crate::runtime::append_log(
                        "WARN",
                        "WDA_EXCLUDEFROMCAPTURE read-back failed on this adapter; island will auto-hide during capture",
                    );
                }
            }
            let bridge_island_excluded = Arc::clone(&island_capture_excluded);
            let bridge_handle = app.handle().clone();
            std::thread::Builder::new()
                .name("zerodrag-ui-bridge".into())
                .spawn(move || {
                    // One resettable timeout for the whole burst of activity.
                    // The bridge sleeps on the channel when there is no pending hide.
                    let mut hide_after: Option<std::time::Duration> = None;
                    let island_gen = Arc::new(AtomicU64::new(0));
                    let hide_safety = Arc::clone(&bridge_safety);
                    loop {
                        let ev = if let Some(delay) = hide_after.take() {
                            match ui_rx.recv_timeout(delay) {
                                Ok(ev) => ev,
                                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                                    if hide_safety.is_ptt_held() {
                                        hide_after = Some(std::time::Duration::from_millis(500));
                                        continue;
                                    }
                                    let seq = island_gen.load(Ordering::SeqCst);
                                    let _ = bridge_handle.emit("zerodrag://island-state", "hiding");
                                    let h = bridge_handle.clone();
                                    let gen_ref = Arc::clone(&island_gen);
                                    let safety_ref = Arc::clone(&hide_safety);
                                    std::thread::spawn(move || {
                                        std::thread::sleep(std::time::Duration::from_millis(160));
                                        if gen_ref.load(Ordering::SeqCst) != seq
                                            || safety_ref.is_ptt_held()
                                        {
                                            return;
                                        }
                                        let h2 = h.clone();
                                        let _ = h.run_on_main_thread(move || {
                                            if gen_ref.load(Ordering::SeqCst) != seq
                                                || safety_ref.is_ptt_held()
                                            {
                                                return;
                                            }
                                            if let Some(island) = h2.get_webview_window("island") {
                                                let _ = island.hide();
                                            }
                                        });
                                    });
                                    continue;
                                }
                                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                            }
                        } else {
                            let Ok(ev) = ui_rx.recv() else { break };
                            ev
                        };
                        if matches!(ev, UiEvent::StepTiming { .. } | UiEvent::RunStarted | UiEvent::RunPaused { .. }) {
                            let _ = bridge_handle.emit_to("main", "zerodrag://event", &ev);
                            continue;
                        }
                        if matches!(ev, UiEvent::Quit) {
                            bridge_handle.exit(0);
                            break;
                        }
                        if let UiEvent::Confirm {
                            ref line,
                            ref reason,
                            ref tier,
                            ref target,
                        } = ev
                        {
                            let id = bridge_handle
                                .state::<AppState>()
                                .next_action_id
                                .fetch_add(1, Ordering::SeqCst)
                                + 1;
                            if let Ok(mut guard) = bridge_pending.lock() {
                                *guard = Some(PendingAction {
                                    id,
                                    line: line.clone(),
                                    target: target.clone(),
                                });
                            }
                            let payload = serde_json::json!({
                                "kind": "confirm",
                                "action_id": id,
                                "line": line,
                                "reason": reason,
                                "tier": tier,
                            });
                            let _ = bridge_handle.emit("zerodrag://event", payload);
                        } else {
                            let _ = bridge_handle.emit("zerodrag://event", &ev);
                        }

                        // Show Dynamic Island for all live activity (even when the main window is
                        // open & focused), and smoothly auto-hide once idle so it never lingers.
                        if bridge_handle.get_webview_window("island").is_some() {
                            let island_cfg = config::load_user_config();
                            let is_confirm = matches!(ev, UiEvent::Confirm { .. });
                            let is_idle_status = matches!(&ev, UiEvent::Status { message } if {
                                let m = message.trim().to_ascii_lowercase();
                                m == "ready" || m == "paused" || m.starts_with("paused:")
                            });
                            let is_active = is_confirm
                                || matches!(&ev, UiEvent::Status { message } if {
                                    let m = message.to_ascii_lowercase();
                                    m.starts_with("listening")
                                        || m.starts_with("ptt: listening")
                                        || m.starts_with("transcrib")
                                        || m.starts_with("planning")
                                        || m.starts_with("hearing")
                                        || m.starts_with("running")
                                });
                            let is_error =
                                matches!(ev, UiEvent::Error { .. } | UiEvent::Aborted { .. });

                            let is_planning_capture = matches!(&ev, UiEvent::Status { message } if {
                                let m = message.to_ascii_lowercase();
                                m.starts_with("planning") || m.starts_with("running") || m.starts_with("look:")
                            });
                            let is_actually_visible = bridge_handle
                                .get_webview_window("island")
                                .and_then(|w| w.is_visible().ok())
                                .unwrap_or(false);
                            if island_cfg.island_position == "off" {
                                if is_actually_visible {
                                    let h = bridge_handle.clone();
                                    let _ = bridge_handle.run_on_main_thread(move || {
                                        if let Some(island) = h.get_webview_window("island") {
                                            let _ = island.hide();
                                        }
                                    });
                                }
                                hide_after = None;
                            } else if is_planning_capture && !bridge_island_excluded.load(Ordering::SeqCst) {
                                // Virtual display adapter failed WDA_EXCLUDEFROMCAPTURE read-back:
                                // auto-hide overlay during capture so it never leaks into screenshots.
                                let h = bridge_handle.clone();
                                let _ = bridge_handle.run_on_main_thread(move || {
                                    if let Some(island) = h.get_webview_window("island") {
                                        let _ = island.hide();
                                    }
                                });
                            } else if !is_actually_visible && is_idle_status {
                                // Don't pop up the island for a passive idle state when already hidden.
                            } else {
                                island_gen.fetch_add(1, Ordering::SeqCst);
                                let h = bridge_handle.clone();
                                let pos = island_cfg.island_position.clone();
                                let sz = island_cfg.island_size.clone();
                                let _ = bridge_handle.run_on_main_thread(move || {
                                    if let Some(island) = h.get_webview_window("island") {
                                        position_island_window(&island, &pos, &sz);
                                        let _ = island.set_always_on_top(true);
                                        let _ = island.show();
                                        let _ = h.emit("zerodrag://island-state", "show");
                                    }
                                });
                                hide_after = if is_confirm {
                                    None
                                } else if is_active {
                                    // Safety ceiling so an interrupted active burst never sticks forever.
                                    Some(std::time::Duration::from_secs(15))
                                } else if is_error {
                                    Some(std::time::Duration::from_millis(2400))
                                } else {
                                    Some(std::time::Duration::from_millis(1600))
                                };
                            }
                        }
                    }
                })
                .expect("failed to spawn ui bridge");

            if let Some(island) = app.get_webview_window("island") {
                let init_cfg = config::load_user_config();
                if init_cfg.island_position != "off" {
                    position_island_window(&island, &init_cfg.island_position, &init_cfg.island_size);
                }
            }

            let show_item = MenuItem::with_id(app, "show", "Show ZeroDrag", true, None::<&str>)?;
            let toggle_item =
                MenuItem::with_id(app, "toggle", "Start / Stop ZeroDrag", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit ZeroDrag", true, None::<&str>)?;
            let tray_menu = Menu::with_items(app, &[&show_item, &toggle_item, &quit_item])?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&tray_menu)
                .tooltip("ZeroDrag (click Start to listen)")
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    "show" => {
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.unminimize();
                            let _ = win.set_focus();
                        }
                    }
                    "toggle" => {
                        let next = !tray_voice_enabled.load(Ordering::SeqCst);
                        tray_voice_enabled.store(next, Ordering::SeqCst);
                        if !next {
                            if let Ok(mut guard) = tray_pending.lock() {
                                *guard = None;
                            }
                            tray_safety_state
                                .abort_with(zerodrag_win::hooks::AbortReason::StopRequested);
                            tray_safety_state.set_driving(false);
                            let _ = app.emit(
                                "zerodrag://event",
                                &UiEvent::Status {
                                    message: "Action cancelled.".to_string(),
                                },
                            );
                        } else {
                            tray_safety_state.reset();
                        }
                        let _ = app.emit("zerodrag://voice", next);
                        let msg = if next {
                            "ZeroDrag started — listening."
                        } else {
                            "ZeroDrag stopped — paused."
                        };
                        let _ = app.emit(
                            "zerodrag://event",
                            &UiEvent::Status {
                                message: msg.to_string(),
                            },
                        );
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                        && let Some(win) = tray.app_handle().get_webview_window("main")
                    {
                        let _ = win.show();
                        let _ = win.unminimize();
                        let _ = win.set_focus();
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let _tray = tray_builder.build(app)?;

            updater::cleanup_old_update_binary();
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.unmaximize();
                let (w, h) = compute_default_logical_size(&win);
                let _ = win.set_size(tauri::LogicalSize::new(w, h));
                let _ = win.center();
                let _ = win.show();
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running ZeroDrag Tauri application");
}
