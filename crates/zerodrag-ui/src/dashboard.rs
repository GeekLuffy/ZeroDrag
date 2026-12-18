//! Glassmorphic GPUI Command Bar + Dock view and state model for ZeroDrag.

use std::sync::Arc;

use gpui::{
    Context, FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, div, px, rgba,
};

use crate::backdrop::{ThemeMode, ThemeTokens};

/// Validated execution modes supported by the ZeroDrag dashboard dock.
pub const VALID_MODES: [&str; 3] = ["Guide", "Dry-Run", "Drive"];

/// Validated voice pipeline states displayed in the dashboard dock.
pub const VALID_VOICE_STATES: [&str; 4] = ["Idle", "Listening", "Thinking", "Acting"];

/// Default LLM provider label shown in the dashboard status bar.
pub const DEFAULT_PROVIDER: &str = "Google Gemini (Recommended)";

/// Default Gemini model label shown alongside the active provider.
pub const DEFAULT_MODEL: &str = "gemini-3.5-flash-lite";

/// Workbench tab views in the OS-like ZeroDrag shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkbenchTab {
    #[default]
    Command,
    Logs,
    Settings,
}

/// Filter applied to the Activity Logs tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogFilter {
    #[default]
    All,
    Warnings,
}

/// Supported BYOK provider labels selectable in Settings.
pub const BYOK_PROVIDERS: [&str; 6] = [
    "Google Gemini (Recommended)",
    "OpenAI",
    "Anthropic (Claude)",
    "DeepSeek",
    "OpenRouter",
    "Ollama (Local)",
];

/// Supported Gemini models selectable in the dashboard header.
pub const SELECTABLE_MODELS: [&str; 4] = [
    "gemini-3.5-flash-lite",
    "gemini-4-hydrogen",
    "gemini-4-carbon",
    "gemini-4-neon",
];

/// Live updates pushed from background voice or agent workers into [`DashboardState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiUpdate {
    Status(String),
    VoiceState(String),
    Preview { action: String, risk: String },
    ClearPreview,
}

/// Reactive UI state model backing [`ZeroDragDashboard`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DashboardState {
    /// Active Windows 11 Mica appearance polarity.
    pub theme_mode: ThemeMode,
    /// Current execution mode: `"Guide"`, `"Dry-Run"`, or `"Drive"`.
    pub active_mode: String,
    /// Current voice pipeline state: `"Idle"`, `"Listening"`, `"Thinking"`, or `"Acting"`.
    pub voice_state: String,
    /// Active LLM provider display name.
    pub active_provider: String,
    /// Active model identifier for the selected provider.
    pub active_model: String,
    /// Whether the target or host process is running at an elevated UIPI integrity level.
    pub uipi_elevated: bool,
    /// Whether the `Esc×2` emergency abort latch is armed.
    pub esc_armed: bool,
    /// Whether a Gemini BYOK (`AIza...`) API key is configured.
    pub gemini_key_configured: bool,
    /// Current typed command text in the primary Command Input Bar.
    pub input_text: String,
    /// Exact planned DSL action line staged for preview before execution.
    pub preview_action: Option<String>,
    /// Risk tier label associated with the staged preview action (e.g. `"Low"`, `"Medium"`, `"High"`).
    pub preview_risk: Option<String>,
    /// Human-readable status line displayed in the dashboard.
    pub status_message: String,
    /// Recent step/event history lines (most recent last, max 40).
    pub recent_history: Vec<String>,
    /// Active OS-like workbench tab (`Command`, `Logs`, `Settings`).
    pub active_tab: WorkbenchTab,
    /// Active filter on the `Logs` tab (`All` or `Warnings`).
    pub log_filter: LogFilter,
}

impl Default for DashboardState {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::Dark,
            active_mode: "Guide".to_string(),
            voice_state: "Idle".to_string(),
            active_provider: DEFAULT_PROVIDER.to_string(),
            active_model: DEFAULT_MODEL.to_string(),
            uipi_elevated: false,
            esc_armed: true,
            gemini_key_configured: false,
            input_text: String::new(),
            preview_action: None,
            preview_risk: None,
            status_message: "Ready — type a command or press Mic.".to_string(),
            recent_history: Vec::new(),
            active_tab: WorkbenchTab::Command,
            log_filter: LogFilter::All,
        }
    }
}

impl DashboardState {
    /// Creates a new [`DashboardState`] with default values.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a single character to `input_text`.
    pub fn push_input_char(&mut self, ch: char) {
        self.input_text.push(ch);
    }

    /// Removes and returns the last character from `input_text`, if any.
    pub fn pop_input_char(&mut self) -> Option<char> {
        self.input_text.pop()
    }

    /// Takes `input_text`, leaving an empty string in its place.
    pub fn take_input_text(&mut self) -> String {
        std::mem::take(&mut self.input_text)
    }

    /// Transitions `active_mode` if `mode` is one of `"Guide"`, `"Dry-Run"`, or `"Drive"`.
    pub fn set_mode(&mut self, mode: &str) -> Result<(), &'static str> {
        if VALID_MODES.contains(&mode) {
            self.active_mode = mode.to_string();
            Ok(())
        } else {
            Err("invalid mode; expected Guide, Dry-Run, or Drive")
        }
    }

    /// Transitions `voice_state` if `state` is one of `"Idle"`, `"Listening"`, `"Thinking"`, or `"Acting"`.
    pub fn set_voice_state(&mut self, state: &str) -> Result<(), &'static str> {
        if VALID_VOICE_STATES.contains(&state) {
            self.voice_state = state.to_string();
            Ok(())
        } else {
            Err("invalid voice state; expected Idle, Listening, Thinking, or Acting")
        }
    }

    /// Toggles between [`ThemeMode::Dark`] and [`ThemeMode::Light`].
    pub fn toggle_theme(&mut self) {
        self.theme_mode = match self.theme_mode {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        };
    }

    /// Stages a planned DSL line and its risk tier for pre-execution preview.
    pub fn stage_preview(&mut self, dsl_line: impl Into<String>, risk_tier: impl Into<String>) {
        self.preview_action = Some(dsl_line.into());
        self.preview_risk = Some(risk_tier.into());
    }

    /// Clears any staged action preview and risk tier.
    pub fn clear_preview(&mut self) {
        self.preview_action = None;
        self.preview_risk = None;
    }

    /// Updates whether a valid Gemini BYOK (`AIza...`) API key is configured.
    pub fn set_gemini_key_configured(&mut self, configured: bool) {
        self.gemini_key_configured = configured;
    }

    /// Applies a background worker update to the dashboard state.
    pub fn apply_ui_update(&mut self, update: UiUpdate) {
        match update {
            UiUpdate::Status(msg) => {
                if !msg.trim().is_empty() && self.status_message != msg {
                    self.recent_history.push(msg.clone());
                    if self.recent_history.len() > 40 {
                        self.recent_history.remove(0);
                    }
                }
                self.status_message = msg;
            }
            UiUpdate::VoiceState(state) => {
                let _ = self.set_voice_state(&state);
            }
            UiUpdate::Preview { action, risk } => self.stage_preview(action, risk),
            UiUpdate::ClearPreview => self.clear_preview(),
        }
    }
}

/// Callback type for verifying a pasted Gemini API key without storing it in UI state.
pub type VerifyGeminiCallback = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;

/// Callback type invoked when the user submits a goal from the command bar: `(goal, active_mode)`.
pub type SubmitGoalCallback = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// Callback type invoked when the user toggles voice listening: `(listening)`.
pub type ToggleVoiceCallback = Arc<dyn Fn(bool) + Send + Sync>;

/// Callback type invoked when the user switches the active Gemini model: `(model)`.
pub type ModelChangeCallback = Arc<dyn Fn(&str) + Send + Sync>;

/// Top-level GPUI glass Command Bar + Dock view for ZeroDrag.
pub struct ZeroDragDashboard {
    /// Current reactive dashboard state.
    pub state: DashboardState,
    /// Optional callback invoked when the user clicks `"Paste & Verify Key"`.
    pub on_verify_gemini: Option<VerifyGeminiCallback>,
    /// Optional callback invoked when the user submits a command via Enter or Run.
    pub on_submit_goal: Option<SubmitGoalCallback>,
    /// Optional callback invoked when the user toggles voice listening.
    pub on_toggle_voice: Option<ToggleVoiceCallback>,
    /// Optional callback invoked when the user cycles the active Gemini model.
    pub on_model_change: Option<ModelChangeCallback>,
    /// Lazily created focus handle for keyboard input on the command bar.
    focus_handle: Option<FocusHandle>,
}

impl ZeroDragDashboard {
    /// Creates a new [`ZeroDragDashboard`] with the given initial state.
    pub fn new(state: DashboardState) -> Self {
        Self {
            state,
            on_verify_gemini: None,
            on_submit_goal: None,
            on_toggle_voice: None,
            on_model_change: None,
            focus_handle: None,
        }
    }

    /// Attaches a Gemini API key verification callback to the dashboard.
    pub fn with_verify_gemini(mut self, callback: VerifyGeminiCallback) -> Self {
        self.on_verify_gemini = Some(callback);
        self
    }

    /// Attaches a goal submission callback `(goal, active_mode)` to the dashboard.
    pub fn with_submit_goal(mut self, callback: SubmitGoalCallback) -> Self {
        self.on_submit_goal = Some(callback);
        self
    }

    /// Attaches a voice toggle callback `(listening)` to the dashboard.
    pub fn with_toggle_voice(mut self, callback: ToggleVoiceCallback) -> Self {
        self.on_toggle_voice = Some(callback);
        self
    }

    /// Attaches a model selection callback `(model)` to the dashboard.
    pub fn with_model_change(mut self, callback: ModelChangeCallback) -> Self {
        self.on_model_change = Some(callback);
        self
    }

    /// Cycles `active_model` through [`SELECTABLE_MODELS`] and notifies `on_model_change`.
    fn cycle_model(&mut self) {
        let current_idx = SELECTABLE_MODELS
            .iter()
            .position(|&m| m == self.state.active_model)
            .unwrap_or(0);
        let next_model = SELECTABLE_MODELS[(current_idx + 1) % SELECTABLE_MODELS.len()];
        self.state.active_model = next_model.to_string();
        self.state.status_message = format!("Switched model to {next_model}");
        if let Some(cb) = self.on_model_change.as_ref() {
            cb(next_model);
        }
    }

    /// Submits `state.input_text` to `on_submit_goal` if non-empty, updates `status_message`,
    /// and clears `input_text`.
    fn submit_current_goal(&mut self) {
        let raw = self.state.take_input_text();
        let goal = raw.trim();
        if goal.is_empty() {
            return;
        }

        self.state.status_message = format!("Running ({}) — {}", self.state.active_mode, goal);
        if let Some(cb) = self.on_submit_goal.as_ref() {
            cb(goal, &self.state.active_mode);
        }
    }

    /// Toggles `voice_state` between `"Idle"` and `"Listening"` and notifies `on_toggle_voice`.
    fn toggle_voice(&mut self) {
        let listening = self.state.voice_state == "Idle";
        let next = if listening { "Listening" } else { "Idle" };
        if self.state.set_voice_state(next).is_ok() {
            self.state.status_message = if listening {
                "Listening for voice command...".to_string()
            } else {
                "Voice input paused.".to_string()
            };
            if let Some(cb) = self.on_toggle_voice.as_ref() {
                cb(listening);
            }
        }
    }

    /// Runs the configured Gemini verification hook against a transient key candidate,
    /// updating `gemini_key_configured` and `status_message` without storing the raw key.
    fn apply_gemini_verification(&mut self, candidate: &str) {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            self.state.status_message =
                "Clipboard is empty — copy your Gemini API key first.".to_string();
            return;
        }

        if let Some(hook) = self.on_verify_gemini.as_ref() {
            match hook(trimmed) {
                Ok(msg) => {
                    self.state.set_gemini_key_configured(true);
                    self.state.status_message = msg;
                }
                Err(err) => {
                    self.state.set_gemini_key_configured(false);
                    self.state.status_message = err;
                }
            }
        } else {
            self.state.status_message = "Gemini key verification hook is not wired.".to_string();
        }
    }

    /// Handles keyboard input for the command bar (`ctrl+v`, `backspace`, `enter`, printable chars).
    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        let mods = &keystroke.modifiers;

        if mods.control && keystroke.key.eq_ignore_ascii_case("v") {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                for ch in text.chars() {
                    if !ch.is_control() {
                        self.state.push_input_char(ch);
                    }
                }
                cx.notify();
            }
            return;
        }

        if keystroke.key == "backspace" {
            self.state.pop_input_char();
            cx.notify();
            return;
        }

        if keystroke.key == "enter" {
            self.submit_current_goal();
            cx.notify();
            return;
        }

        if !mods.control && !mods.alt && !mods.platform {
            if let Some(text) = keystroke.key_char.as_deref() {
                let mut pushed = false;
                for ch in text.chars() {
                    if !ch.is_control() {
                        self.state.push_input_char(ch);
                        pushed = true;
                    }
                }
                if pushed {
                    cx.notify();
                }
            } else if keystroke.key == "space" {
                self.state.push_input_char(' ');
                cx.notify();
            }
        }
    }

    fn render_header(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let border_subtle = tokens.border_subtle.to_gpui_rgba();
        let text_primary = tokens.text_primary.to_gpui_rgba();
        let text_secondary = tokens.text_secondary.to_gpui_rgba();
        let accent = tokens.accent.to_gpui_rgba();
        let danger = tokens.danger.to_gpui_rgba();

        let esc_label = if self.state.esc_armed {
            "Esc×2"
        } else {
            "Esc×2 Off"
        };
        let esc_bg = if self.state.esc_armed {
            rgba(0xdc354524)
        } else {
            rgba(0xffffff0e)
        };
        let esc_fg = if self.state.esc_armed {
            danger
        } else {
            text_secondary
        };

        let theme_label = match self.state.theme_mode {
            ThemeMode::Dark => "Dark",
            ThemeMode::Light => "Light",
        };

        let tab_pill = |id: &'static str, label: &'static str, tab: WorkbenchTab| {
            let is_active = self.state.active_tab == tab;
            div()
                .id(id)
                .cursor_pointer()
                .px(px(10.0))
                .py(px(3.0))
                .rounded(px(6.0))
                .bg(if is_active {
                    rgba(0x10b98122)
                } else {
                    rgba(0x00000000)
                })
                .border_1()
                .border_color(if is_active {
                    rgba(0x10b98148)
                } else {
                    rgba(0x00000000)
                })
                .text_xs()
                .font_weight(if is_active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if is_active { accent } else { text_secondary })
                .child(label)
                .on_click(cx.listener(move |this, _event, _window, cx| {
                    this.state.active_tab = tab;
                    cx.notify();
                }))
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .px(px(2.0))
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text_primary)
                            .child("ZeroDrag"),
                    )
                    .child(
                        div()
                            .id("model-cycle")
                            .cursor_pointer()
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .bg(rgba(0x10b98118))
                            .border_1()
                            .border_color(border_subtle)
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(accent)
                            .child(format!("{} ↻", self.state.active_model))
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                this.cycle_model();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(2.0))
                    .p(px(2.0))
                    .rounded(px(8.0))
                    .bg(rgba(0x00000033))
                    .border_1()
                    .border_color(border_subtle)
                    .child(tab_pill("tab-cmd", "Command", WorkbenchTab::Command))
                    .child(tab_pill("tab-logs", "Logs", WorkbenchTab::Logs))
                    .child(tab_pill(
                        "tab-settings",
                        "BYOK & Settings",
                        WorkbenchTab::Settings,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("header-key-btn")
                            .cursor_pointer()
                            .px(px(9.0))
                            .py(px(3.0))
                            .rounded(px(999.0))
                            .bg(if self.state.gemini_key_configured {
                                rgba(0x22c55e1e)
                            } else {
                                rgba(0x60a5fa24)
                            })
                            .border_1()
                            .border_color(border_subtle)
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if self.state.gemini_key_configured {
                                tokens.confirm.to_gpui_rgba()
                            } else {
                                accent
                            })
                            .child(if self.state.gemini_key_configured {
                                "Key ✓"
                            } else {
                                "Paste Key"
                            })
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                if let Some(text) =
                                    cx.read_from_clipboard().and_then(|item| item.text())
                                {
                                    this.apply_gemini_verification(&text);
                                } else {
                                    this.state.status_message =
                                        "Clipboard is empty — copy your Gemini API key first."
                                            .to_string();
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(999.0))
                            .bg(esc_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(esc_fg)
                            .child(esc_label),
                    )
                    .child(
                        div()
                            .id("theme-toggle")
                            .cursor_pointer()
                            .px(px(9.0))
                            .py(px(3.0))
                            .rounded(px(999.0))
                            .bg(rgba(0xffffff10))
                            .border_1()
                            .border_color(border_subtle)
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(text_secondary)
                            .child(theme_label)
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                this.state.toggle_theme();
                                cx.notify();
                            })),
                    ),
            )
    }

    fn render_command_bar(
        &self,
        tokens: &ThemeTokens,
        focus_handle: &FocusHandle,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let surface_elevated = tokens.surface_elevated.to_gpui_rgba();
        let border_subtle = tokens.border_subtle.to_gpui_rgba();
        let text_primary = tokens.text_primary.to_gpui_rgba();
        let text_secondary = tokens.text_secondary.to_gpui_rgba();
        let accent = tokens.accent.to_gpui_rgba();
        let confirm = tokens.confirm.to_gpui_rgba();

        let specular_rim = match self.state.theme_mode {
            ThemeMode::Dark => rgba(0xffffff26),
            ThemeMode::Light => rgba(0xffffffb0),
        };

        let is_listening = self.state.voice_state == "Listening";
        let mic_bg = if is_listening {
            rgba(0x22c55e2e)
        } else {
            rgba(0xffffff10)
        };
        let mic_fg = if is_listening {
            confirm
        } else {
            text_secondary
        };
        let mic_label = if is_listening { "Listening" } else { "Mic" };

        let has_input = !self.state.input_text.is_empty();
        let focus_for_click = focus_handle.clone();

        div()
            .id("command-bar")
            .flex()
            .flex_col()
            .w_full()
            .bg(surface_elevated)
            .border_1()
            .border_color(border_subtle)
            .rounded(px(tokens.corner_radius_px))
            .overflow_hidden()
            .on_click(cx.listener(move |_this, _event, window, cx| {
                window.focus(&focus_for_click, cx);
            }))
            .child(div().w_full().h(px(1.0)).bg(specular_rim))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .px(px(14.0))
                    .py(px(12.0))
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_1()
                            .min_w(px(0.0))
                            .gap(px(2.0))
                            .child(if has_input {
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(text_primary)
                                    .child(self.state.input_text.clone())
                            } else {
                                div()
                                    .text_base()
                                    .text_color(text_secondary)
                                    .child("Ask ZeroDrag to do anything (e.g. open YouTube)...")
                            })
                            .child(div().w(px(2.0)).h(px(18.0)).rounded(px(1.0)).bg(accent)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("mic-toggle")
                                    .cursor_pointer()
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .rounded(px(8.0))
                                    .bg(mic_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(mic_fg)
                                    .child(mic_label)
                                    .on_click(cx.listener(|this, _event, _window, cx| {
                                        this.toggle_voice();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("run-command")
                                    .cursor_pointer()
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .rounded(px(8.0))
                                    .bg(rgba(0x60a5fa33))
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(accent)
                                    .child("Run")
                                    .on_click(cx.listener(|this, _event, _window, cx| {
                                        this.submit_current_goal();
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
    }

    fn render_status_and_preview(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let surface_elevated = tokens.surface_elevated.to_gpui_rgba();
        let border_subtle = tokens.border_subtle.to_gpui_rgba();
        let text_primary = tokens.text_primary.to_gpui_rgba();
        let text_secondary = tokens.text_secondary.to_gpui_rgba();
        let accent = tokens.accent.to_gpui_rgba();
        let confirm = tokens.confirm.to_gpui_rgba();

        let mut container = div().flex().flex_col().w_full().gap(px(8.0));

        if let Some(planned_dsl) = self.state.preview_action.as_ref() {
            let risk_tier = self
                .state
                .preview_risk
                .clone()
                .unwrap_or_else(|| "Low".to_string());

            container = container.child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .px(px(14.0))
                    .py(px(10.0))
                    .gap(px(8.0))
                    .bg(surface_elevated)
                    .border_1()
                    .border_color(border_subtle)
                    .rounded(px(tokens.corner_radius_px))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(text_primary)
                                    .child("Action Preview"),
                            )
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(px(999.0))
                                    .bg(rgba(0xffffff12))
                                    .text_xs()
                                    .text_color(text_secondary)
                                    .child(format!("Risk: {risk_tier}")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .rounded(px(6.0))
                                    .bg(rgba(0x00000028))
                                    .text_xs()
                                    .text_color(text_primary)
                                    .child(planned_dsl.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .id("preview-clear")
                                            .cursor_pointer()
                                            .px(px(9.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(rgba(0xffffff10))
                                            .border_1()
                                            .border_color(border_subtle)
                                            .text_xs()
                                            .text_color(text_secondary)
                                            .child("Clear")
                                            .on_click(cx.listener(|this, _event, _window, cx| {
                                                this.state.clear_preview();
                                                this.state.status_message =
                                                    "Action preview cleared.".to_string();
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("preview-approve")
                                            .cursor_pointer()
                                            .px(px(9.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(rgba(0x22c55e28))
                                            .border_1()
                                            .border_color(border_subtle)
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(confirm)
                                            .child("Approve")
                                            .on_click(cx.listener(|this, _event, _window, cx| {
                                                this.state.status_message =
                                                    if this.state.preview_action.is_some() {
                                                        "Action approved for execution.".to_string()
                                                    } else {
                                                        "No staged action to approve.".to_string()
                                                    };
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    ),
            );
        }

        let is_error = {
            let lower = self.state.status_message.to_ascii_lowercase();
            lower.contains("error")
                || lower.contains("failed")
                || lower.contains("404")
                || lower.contains("401")
        };
        let status_bg = if is_error {
            rgba(0xdc35451a)
        } else if self.state.gemini_key_configured {
            rgba(0x22c55e12)
        } else {
            surface_elevated
        };
        let status_fg = if is_error {
            tokens.danger.to_gpui_rgba()
        } else {
            text_secondary
        };

        let status_row = div()
            .flex()
            .flex_row()
            .items_start()
            .justify_between()
            .w_full()
            .px(px(12.0))
            .py(px(8.0))
            .gap(px(8.0))
            .rounded(px(10.0))
            .bg(status_bg)
            .border_1()
            .border_color(border_subtle)
            .overflow_hidden()
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .text_xs()
                    .text_color(status_fg)
                    .child(self.state.status_message.clone()),
            );

        let quick_chip = |id: &'static str, label: &'static str, goal: &'static str| {
            div()
                .id(id)
                .cursor_pointer()
                .px(px(9.0))
                .py(px(4.0))
                .rounded(px(999.0))
                .bg(rgba(0xffffff0a))
                .border_1()
                .border_color(border_subtle)
                .text_xs()
                .text_color(text_secondary)
                .child(label)
                .on_click(cx.listener(move |this, _event, _window, cx| {
                    this.state.input_text = goal.to_string();
                    this.submit_current_goal();
                    cx.notify();
                }))
        };

        let quick_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .w_full()
            .overflow_hidden()
            .child(div().text_xs().text_color(text_secondary).child("Quick:"))
            .child(quick_chip("qa-youtube", "Open YouTube", "open YouTube"))
            .child(quick_chip(
                "qa-terminal",
                "Focus Terminal",
                "focus Windows Terminal",
            ))
            .child(quick_chip(
                "qa-summarize",
                "Describe Screen",
                "describe what is on my screen",
            ));

        let mut out = container.child(status_row).child(quick_row);

        if !self.state.recent_history.is_empty() {
            let mut history_box = div()
                .flex()
                .flex_col()
                .w_full()
                .px(px(10.0))
                .py(px(6.0))
                .gap(px(3.0))
                .rounded(px(8.0))
                .bg(rgba(0x0000001c))
                .border_1()
                .border_color(border_subtle)
                .overflow_hidden();

            for item in self.state.recent_history.iter().rev().take(2) {
                history_box = history_box.child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .text_xs()
                        .text_color(text_secondary)
                        .child(format!("• {item}")),
                );
            }
            out = out.child(history_box);
        }

        out
    }

    fn render_bottom_dock(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let surface_elevated = tokens.surface_elevated.to_gpui_rgba();
        let border_subtle = tokens.border_subtle.to_gpui_rgba();
        let text_primary = tokens.text_primary.to_gpui_rgba();
        let text_secondary = tokens.text_secondary.to_gpui_rgba();
        let accent = tokens.accent.to_gpui_rgba();

        let mode_pill = |label: &'static str| {
            let is_active = self.state.active_mode == label;
            let bg = if is_active {
                rgba(0x60a5fa33)
            } else {
                rgba(0xffffff0c)
            };
            let fg = if is_active { accent } else { text_secondary };

            div()
                .id(label)
                .cursor_pointer()
                .px(px(14.0))
                .py(px(6.0))
                .rounded(px(999.0))
                .bg(bg)
                .border_1()
                .border_color(border_subtle)
                .text_xs()
                .font_weight(if is_active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(fg)
                .child(label)
                .on_click(cx.listener(move |this, _event, _window, cx| {
                    if this.state.set_mode(label).is_ok() {
                        cx.notify();
                    }
                }))
        };

        let voice_active = self.state.voice_state != "Idle";
        let voice_bg = if voice_active {
            rgba(0x22c55e2e)
        } else {
            rgba(0xffffff0c)
        };
        let voice_fg = if voice_active {
            text_primary
        } else {
            text_secondary
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .px(px(10.0))
            .py(px(6.0))
            .bg(surface_elevated)
            .border_1()
            .border_color(border_subtle)
            .rounded(px(999.0))
            .child(mode_pill("Guide"))
            .child(mode_pill("Dry-Run"))
            .child(mode_pill("Drive"))
            .child(
                div()
                    .id("voice-toggle")
                    .cursor_pointer()
                    .px(px(14.0))
                    .py(px(6.0))
                    .rounded(px(999.0))
                    .bg(voice_bg)
                    .border_1()
                    .border_color(border_subtle)
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(voice_fg)
                    .child("Voice")
                    .on_click(cx.listener(|this, _event, _window, cx| {
                        this.toggle_voice();
                        cx.notify();
                    })),
            )
    }

    fn render_logs_tab(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let surface_elevated = tokens.surface_elevated.to_gpui_rgba();
        let border_subtle = tokens.border_subtle.to_gpui_rgba();
        let text_primary = tokens.text_primary.to_gpui_rgba();
        let text_secondary = tokens.text_secondary.to_gpui_rgba();
        let accent = tokens.accent.to_gpui_rgba();
        let danger = tokens.danger.to_gpui_rgba();

        let filter_btn = |id: &'static str, label: &'static str, target: LogFilter| {
            let active = self.state.log_filter == target;
            div()
                .id(id)
                .cursor_pointer()
                .px(px(9.0))
                .py(px(3.0))
                .rounded(px(6.0))
                .bg(if active {
                    rgba(0x10b98122)
                } else {
                    rgba(0xffffff0a)
                })
                .border_1()
                .border_color(border_subtle)
                .text_xs()
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active { accent } else { text_secondary })
                .child(label)
                .on_click(cx.listener(move |this, _event, _window, cx| {
                    this.state.log_filter = target;
                    cx.notify();
                }))
        };

        let mut list = div()
            .flex()
            .flex_col()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .p(px(10.0))
            .gap(px(4.0))
            .rounded(px(10.0))
            .bg(rgba(0x050507cc))
            .border_1()
            .border_color(border_subtle)
            .overflow_hidden();

        let filtered: Vec<&String> = self
            .state
            .recent_history
            .iter()
            .rev()
            .filter(|line| {
                if self.state.log_filter == LogFilter::Warnings {
                    let l = line.to_ascii_lowercase();
                    l.contains("error")
                        || l.contains("warn")
                        || l.contains("failed")
                        || l.contains("abort")
                } else {
                    true
                }
            })
            .take(10)
            .collect();

        if filtered.is_empty() {
            list = list.child(
                div()
                    .text_xs()
                    .text_color(text_secondary)
                    .child("No execution logs yet. Run a command or switch to Drive/Dry-Run."),
            );
        } else {
            for line in filtered {
                let lower = line.to_ascii_lowercase();
                let color = if lower.contains("error") || lower.contains("failed") {
                    danger
                } else if lower.contains("executed") || lower.contains("verified") {
                    accent
                } else {
                    text_secondary
                };
                list = list.child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .text_xs()
                        .text_color(color)
                        .child(line.clone()),
                );
            }
        }

        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(surface_elevated)
                    .border_1()
                    .border_color(border_subtle)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(text_primary)
                                    .child("EXECUTION TRACE"),
                            )
                            .child(filter_btn("log-all", "All", LogFilter::All))
                            .child(filter_btn("log-warn", "Errors", LogFilter::Warnings)),
                    )
                    .child(
                        div()
                            .id("clear-logs")
                            .cursor_pointer()
                            .px(px(9.0))
                            .py(px(3.0))
                            .rounded(px(6.0))
                            .bg(rgba(0xffffff0a))
                            .border_1()
                            .border_color(border_subtle)
                            .text_xs()
                            .text_color(text_secondary)
                            .child("Clear")
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                this.state.recent_history.clear();
                                cx.notify();
                            })),
                    ),
            )
            .child(list)
            .child(
                div()
                    .text_xs()
                    .text_color(text_secondary)
                    .child("Disk log: %LOCALAPPDATA%\\ZeroDrag\\logs\\zerodrag.log"),
            )
    }

    fn render_settings_tab(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let surface_elevated = tokens.surface_elevated.to_gpui_rgba();
        let border_subtle = tokens.border_subtle.to_gpui_rgba();
        let text_primary = tokens.text_primary.to_gpui_rgba();
        let text_secondary = tokens.text_secondary.to_gpui_rgba();
        let accent = tokens.accent.to_gpui_rgba();

        let mut provider_row = div().flex().flex_row().flex_wrap().gap(px(6.0)).w_full();

        for provider in BYOK_PROVIDERS {
            let active = self.state.active_provider == provider;
            let short = provider.split(" (").next().unwrap_or(provider);
            provider_row = provider_row.child(
                div()
                    .id(provider)
                    .cursor_pointer()
                    .px(px(9.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .bg(if active {
                        rgba(0x10b98122)
                    } else {
                        rgba(0xffffff0a)
                    })
                    .border_1()
                    .border_color(if active {
                        rgba(0x10b98155)
                    } else {
                        border_subtle
                    })
                    .text_xs()
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { accent } else { text_secondary })
                    .child(short)
                    .on_click(cx.listener(move |this, _event, _window, cx| {
                        this.state.active_provider = provider.to_string();
                        this.state.status_message = format!("Provider selected: {short}");
                        cx.notify();
                    })),
            );
        }

        let mut model_row = div().flex().flex_row().flex_wrap().gap(px(6.0)).w_full();

        for model in SELECTABLE_MODELS {
            let active = self.state.active_model == model;
            model_row = model_row.child(
                div()
                    .id(model)
                    .cursor_pointer()
                    .px(px(9.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .bg(if active {
                        rgba(0x10b98122)
                    } else {
                        rgba(0xffffff0a)
                    })
                    .border_1()
                    .border_color(if active {
                        rgba(0x10b98155)
                    } else {
                        border_subtle
                    })
                    .text_xs()
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { accent } else { text_secondary })
                    .child(model)
                    .on_click(cx.listener(move |this, _event, _window, cx| {
                        this.state.active_model = model.to_string();
                        this.state.status_message = format!("Switched model to {model}");
                        if let Some(cb) = this.on_model_change.as_ref() {
                            cb(model);
                        }
                        cx.notify();
                    })),
            );
        }

        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .p(px(12.0))
                    .gap(px(8.0))
                    .rounded(px(10.0))
                    .bg(surface_elevated)
                    .border_1()
                    .border_color(border_subtle)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(text_primary)
                                    .child("BYOK PROVIDER & DPAPI VAULT"),
                            )
                            .child(
                                div()
                                    .id("settings-paste-key")
                                    .cursor_pointer()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(6.0))
                                    .bg(rgba(0x10b98122))
                                    .border_1()
                                    .border_color(rgba(0x10b98155))
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(accent)
                                    .child("Paste & Verify API Key")
                                    .on_click(cx.listener(|this, _event, _window, cx| {
                                        if let Some(text) =
                                            cx.read_from_clipboard().and_then(|item| item.text())
                                        {
                                            this.apply_gemini_verification(&text);
                                        } else {
                                            this.state.status_message =
                                                "Clipboard is empty — copy your API key first."
                                                    .to_string();
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(provider_row),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .p(px(12.0))
                    .gap(px(8.0))
                    .rounded(px(10.0))
                    .bg(surface_elevated)
                    .border_1()
                    .border_color(border_subtle)
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(text_primary)
                            .child("GEMINI MODEL (INTERACTIONS API)"),
                    )
                    .child(model_row),
            )
    }

    fn render_status_bar(&self, tokens: &ThemeTokens) -> impl IntoElement {
        let border_subtle = tokens.border_subtle.to_gpui_rgba();
        let text_secondary = tokens.text_secondary.to_gpui_rgba();
        let accent = tokens.accent.to_gpui_rgba();

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .pt(px(6.0))
            .border_t_1()
            .border_color(border_subtle)
            .text_xs()
            .text_color(text_secondary)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(div().w(px(6.0)).h(px(6.0)).rounded(px(999.0)).bg(accent))
                    .child(format!("Voice: {}", self.state.voice_state)),
            )
            .child("Vault: DPAPI  ·  Redaction: ON  ·  Esc×2 Armed")
    }
}

impl Default for ZeroDragDashboard {
    fn default() -> Self {
        Self::new(DashboardState::default())
    }
}

impl Render for ZeroDragDashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = ThemeTokens::for_mode(self.state.theme_mode);
        let focus_handle = match self.focus_handle.as_ref() {
            Some(handle) => handle.clone(),
            None => {
                let handle = cx.focus_handle();
                window.focus(&handle, cx);
                self.focus_handle = Some(handle.clone());
                handle
            }
        };

        let outer_backdrop = match self.state.theme_mode {
            ThemeMode::Dark => rgba(0x00000014),
            ThemeMode::Light => rgba(0xffffff14),
        };
        let glass_card_bg = match self.state.theme_mode {
            ThemeMode::Dark => rgba(0x0b0c10eb),
            ThemeMode::Light => rgba(0xffffffeb),
        };

        let body_view = match self.state.active_tab {
            WorkbenchTab::Command => div()
                .flex()
                .flex_col()
                .w_full()
                .flex_1()
                .min_h(px(0.0))
                .overflow_hidden()
                .gap(px(10.0))
                .child(self.render_command_bar(&tokens, &focus_handle, cx))
                .child(self.render_status_and_preview(&tokens, cx))
                .into_any_element(),
            WorkbenchTab::Logs => self.render_logs_tab(&tokens, cx).into_any_element(),
            WorkbenchTab::Settings => self.render_settings_tab(&tokens, cx).into_any_element(),
        };

        div()
            .track_focus(&focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .flex()
            .flex_col()
            .size_full()
            .p(px(8.0))
            .bg(outer_backdrop)
            .text_color(tokens.text_primary.to_gpui_rgba())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .w_full()
                    .h_full()
                    .p(px(14.0))
                    .gap(px(10.0))
                    .rounded(px(10.0))
                    .bg(glass_card_bg)
                    .border_1()
                    .border_color(tokens.border_subtle.to_gpui_rgba())
                    .overflow_hidden()
                    .child(div().flex_shrink_0().child(self.render_header(&tokens, cx)))
                    .child(body_view)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .w_full()
                            .gap(px(8.0))
                            .child(self.render_bottom_dock(&tokens, cx))
                            .child(self.render_status_bar(&tokens)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashboard_state_defaults_match_spec() {
        let state = DashboardState::default();

        assert_eq!(state.theme_mode, ThemeMode::Dark);
        assert_eq!(state.active_mode, "Guide");
        assert_eq!(state.voice_state, "Idle");
        assert_eq!(state.active_provider, "Google Gemini (Recommended)");
        assert_eq!(state.active_model, DEFAULT_MODEL);
        assert!(!state.uipi_elevated);
        assert!(state.esc_armed);
        assert!(!state.gemini_key_configured);
        assert!(state.input_text.is_empty());
        assert_eq!(state.preview_action, None);
        assert_eq!(state.preview_risk, None);
        assert!(!state.status_message.is_empty());
    }

    #[test]
    fn mode_transitions_accept_valid_modes_and_reject_unknown() {
        let mut state = DashboardState::new();

        for mode in VALID_MODES {
            assert!(state.set_mode(mode).is_ok());
            assert_eq!(state.active_mode, mode);
        }

        let err = state.set_mode("Autonomous");
        assert!(err.is_err());
        assert_eq!(state.active_mode, "Drive");
    }

    #[test]
    fn voice_state_transitions_accept_valid_states_and_reject_unknown() {
        let mut state = DashboardState::new();

        for voice in VALID_VOICE_STATES {
            assert!(state.set_voice_state(voice).is_ok());
            assert_eq!(state.voice_state, voice);
        }

        let err = state.set_voice_state("Paused");
        assert!(err.is_err());
        assert_eq!(state.voice_state, "Acting");
    }

    #[test]
    fn theme_preview_and_byok_helpers_update_state() {
        let mut state = DashboardState::new();

        state.toggle_theme();
        assert_eq!(state.theme_mode, ThemeMode::Light);
        state.toggle_theme();
        assert_eq!(state.theme_mode, ThemeMode::Dark);

        state.stage_preview("click(button=\"Submit\")", "Low");
        assert_eq!(
            state.preview_action.as_deref(),
            Some("click(button=\"Submit\")")
        );
        assert_eq!(state.preview_risk.as_deref(), Some("Low"));

        state.clear_preview();
        assert_eq!(state.preview_action, None);
        assert_eq!(state.preview_risk, None);

        state.set_gemini_key_configured(true);
        assert!(state.gemini_key_configured);
    }

    #[test]
    fn input_text_helpers_push_pop_and_take() {
        let mut state = DashboardState::new();

        state.push_input_char('h');
        state.push_input_char('i');
        state.push_input_char('!');
        assert_eq!(state.input_text, "hi!");

        assert_eq!(state.pop_input_char(), Some('!'));
        assert_eq!(state.input_text, "hi");

        assert_eq!(state.take_input_text(), "hi");
        assert!(state.input_text.is_empty());
        assert_eq!(state.pop_input_char(), None);
    }

    #[test]
    fn submit_goal_and_toggle_voice_callbacks_fire_with_expected_args() {
        use std::sync::Mutex;

        let submitted: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let voice_events: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));

        let submitted_clone = Arc::clone(&submitted);
        let voice_clone = Arc::clone(&voice_events);

        let mut dashboard = ZeroDragDashboard::new(DashboardState::new())
            .with_submit_goal(Arc::new(move |goal, mode| {
                submitted_clone
                    .lock()
                    .unwrap()
                    .push((goal.to_string(), mode.to_string()));
            }))
            .with_toggle_voice(Arc::new(move |listening| {
                voice_clone.lock().unwrap().push(listening);
            }));

        // Empty or whitespace-only input should not trigger callback.
        dashboard.state.input_text = "   ".to_string();
        dashboard.submit_current_goal();
        assert!(submitted.lock().unwrap().is_empty());
        assert!(dashboard.state.input_text.is_empty());

        // Non-empty goal submits with active mode and clears input.
        dashboard.state.set_mode("Dry-Run").unwrap();
        dashboard.state.input_text = "open YouTube".to_string();
        dashboard.submit_current_goal();
        assert!(dashboard.state.input_text.is_empty());
        assert_eq!(
            *submitted.lock().unwrap(),
            vec![("open YouTube".to_string(), "Dry-Run".to_string())]
        );
        assert!(dashboard.state.status_message.contains("open YouTube"));

        // Toggling voice flips Idle -> Listening (true) -> Idle (false).
        dashboard.toggle_voice();
        assert_eq!(dashboard.state.voice_state, "Listening");
        dashboard.toggle_voice();
        assert_eq!(dashboard.state.voice_state, "Idle");
        assert_eq!(*voice_events.lock().unwrap(), vec![true, false]);
    }

    #[test]
    fn gemini_verification_hook_updates_state_without_storing_raw_key() {
        let mut dashboard =
            ZeroDragDashboard::new(DashboardState::new()).with_verify_gemini(Arc::new(|key| {
                if key.starts_with("AIza") {
                    Ok("Gemini key verified.".to_string())
                } else {
                    Err("Invalid key format.".to_string())
                }
            }));

        let fake_secret = "AIzaSyTestSecretKey12345";
        dashboard.apply_gemini_verification(fake_secret);
        assert!(dashboard.state.gemini_key_configured);
        assert_eq!(dashboard.state.status_message, "Gemini key verified.");
        assert!(!dashboard.state.status_message.contains(fake_secret));

        dashboard.apply_gemini_verification("not-a-key");
        assert!(!dashboard.state.gemini_key_configured);
        assert_eq!(dashboard.state.status_message, "Invalid key format.");

        dashboard.apply_gemini_verification("   ");
        assert_eq!(
            dashboard.state.status_message,
            "Clipboard is empty — copy your Gemini API key first."
        );
    }
}
