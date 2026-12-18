//! Glassmorphic GPUI dashboard view and state model for ZeroDrag.

use std::sync::Arc;

use gpui::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px, rgba,
};

use crate::backdrop::{ThemeMode, ThemeTokens};

/// Validated execution modes supported by the ZeroDrag dashboard dock.
pub const VALID_MODES: [&str; 3] = ["Guide", "Dry-Run", "Drive"];

/// Validated voice pipeline states displayed in the dashboard dock.
pub const VALID_VOICE_STATES: [&str; 4] = ["Idle", "Listening", "Thinking", "Acting"];

/// Default LLM provider label shown in the dashboard status bar.
pub const DEFAULT_PROVIDER: &str = "Google Gemini (Recommended)";

/// Default Gemini model label shown alongside the active provider.
pub const DEFAULT_MODEL: &str = "gemini-2.5-flash";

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
    /// Exact planned DSL action line staged for preview before execution.
    pub preview_action: Option<String>,
    /// Risk tier label associated with the staged preview action (e.g. `"Low"`, `"Medium"`, `"High"`).
    pub preview_risk: Option<String>,
    /// Human-readable status line displayed in the dashboard.
    pub status_message: String,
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
            preview_action: None,
            preview_risk: None,
            status_message: "Ready — awaiting voice or text instruction.".to_string(),
        }
    }
}

impl DashboardState {
    /// Creates a new [`DashboardState`] with default values.
    pub fn new() -> Self {
        Self::default()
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
}

/// Callback type for verifying a pasted Gemini API key without storing it in UI state.
pub type VerifyGeminiCallback = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;

/// Top-level GPUI glass dashboard view for ZeroDrag.
pub struct ZeroDragDashboard {
    /// Current reactive dashboard state.
    pub state: DashboardState,
    /// Optional callback invoked when the user clicks `"Paste & Verify Key"`.
    pub on_verify_gemini: Option<VerifyGeminiCallback>,
}

impl ZeroDragDashboard {
    /// Creates a new [`ZeroDragDashboard`] with the given initial state.
    pub fn new(state: DashboardState) -> Self {
        Self {
            state,
            on_verify_gemini: None,
        }
    }

    /// Attaches a Gemini API key verification callback to the dashboard.
    pub fn with_verify_gemini(mut self, callback: VerifyGeminiCallback) -> Self {
        self.on_verify_gemini = Some(callback);
        self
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

    fn render_top_status_bar(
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
        let danger = tokens.danger.to_gpui_rgba();

        let uipi_label = if self.state.uipi_elevated {
            "UIPI: Elevated"
        } else {
            "UIPI: Standard"
        };
        let uipi_dot = if self.state.uipi_elevated {
            danger
        } else {
            confirm
        };

        let esc_label = if self.state.esc_armed {
            "Esc×2 Armed"
        } else {
            "Esc×2 Standby"
        };
        let esc_bg = if self.state.esc_armed {
            rgba(0xdc354533)
        } else {
            rgba(0xffffff12)
        };
        let esc_text = if self.state.esc_armed {
            danger
        } else {
            text_secondary
        };

        let theme_label = match self.state.theme_mode {
            ThemeMode::Dark => "Theme: Dark",
            ThemeMode::Light => "Theme: Light",
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .px(px(16.0))
            .py(px(10.0))
            .bg(surface_elevated)
            .border_1()
            .border_color(border_subtle)
            .rounded(px(tokens.corner_radius_px))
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
                            .child(self.state.active_provider.clone()),
                    )
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .bg(rgba(0x60a5fa26))
                            .text_xs()
                            .text_color(accent)
                            .child(self.state.active_model.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(999.0))
                            .bg(rgba(0x60a5fa26))
                            .border_1()
                            .border_color(border_subtle)
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(accent)
                            .child(format!("Mode: {}", self.state.active_mode)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(999.0))
                            .bg(rgba(0xffffff10))
                            .border_1()
                            .border_color(border_subtle)
                            .text_xs()
                            .text_color(text_primary)
                            .child(div().w(px(6.0)).h(px(6.0)).rounded(px(999.0)).bg(uipi_dot))
                            .child(uipi_label),
                    )
                    .child(
                        div()
                            .id("theme-toggle")
                            .cursor_pointer()
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(999.0))
                            .bg(rgba(0xffffff10))
                            .border_1()
                            .border_color(border_subtle)
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(text_primary)
                            .child(theme_label)
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                this.state.toggle_theme();
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(999.0))
                            .bg(esc_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(esc_text)
                            .child(esc_label),
                    ),
            )
    }

    fn render_center_cards(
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

        let planned_dsl = self.state.preview_action.clone().unwrap_or_else(|| {
            "No action staged — dry-run or guide preview will appear here.".to_string()
        });
        let risk_tier = self
            .state
            .preview_risk
            .clone()
            .unwrap_or_else(|| "None".to_string());

        let (key_status_text, key_badge_bg, key_badge_text) = if self.state.gemini_key_configured {
            ("Configured (AIza••••)", rgba(0x22c55e28), confirm)
        } else {
            ("Missing AIza... Key", rgba(0x60a5fa24), accent)
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .gap(px(12.0))
            .child(
                // Action Preview Card
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .p(px(16.0))
                    .gap(px(10.0))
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
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(text_primary)
                                    .child("Action Preview"),
                            )
                            .child(
                                div()
                                    .px(px(10.0))
                                    .py(px(3.0))
                                    .rounded(px(999.0))
                                    .bg(rgba(0xffffff14))
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(text_secondary)
                                    .child(format!("Risk Tier: {risk_tier}")),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .px(px(12.0))
                            .py(px(10.0))
                            .rounded(px(8.0))
                            .bg(rgba(0x00000038))
                            .border_1()
                            .border_color(border_subtle)
                            .text_sm()
                            .text_color(text_primary)
                            .child(planned_dsl),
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
                                    .text_xs()
                                    .text_color(text_secondary)
                                    .child(self.state.status_message.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("preview-clear")
                                            .cursor_pointer()
                                            .px(px(10.0))
                                            .py(px(4.0))
                                            .rounded(px(8.0))
                                            .bg(rgba(0xffffff12))
                                            .border_1()
                                            .border_color(border_subtle)
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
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
                                            .px(px(10.0))
                                            .py(px(4.0))
                                            .rounded(px(8.0))
                                            .bg(rgba(0x22c55e28))
                                            .border_1()
                                            .border_color(border_subtle)
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(confirm)
                                            .child("Approve")
                                            .on_click(cx.listener(|this, _event, _window, cx| {
                                                this.state.status_message = if this
                                                    .state
                                                    .preview_action
                                                    .is_some()
                                                {
                                                    "Action approved for execution.".to_string()
                                                } else {
                                                    "No staged action to approve.".to_string()
                                                };
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    ),
            )
            .child(
                // Gemini BYOK Quick-Setup Card
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .p(px(14.0))
                    .bg(surface_elevated)
                    .border_1()
                    .border_color(border_subtle)
                    .rounded(px(tokens.corner_radius_px))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(text_primary)
                                    .child("Gemini BYOK Quick-Setup"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(text_secondary)
                                    .child("Bring your own Google AI Studio key (AIza...) for direct multimodal inference."),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("paste-verify-gemini-key")
                                    .cursor_pointer()
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(8.0))
                                    .bg(rgba(0x60a5fa28))
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(accent)
                                    .child("Paste & Verify Key")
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
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(8.0))
                                    .bg(key_badge_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(key_badge_text)
                                    .child(key_status_text),
                            ),
                    ),
            )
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
                rgba(0x60a5fa38)
            } else {
                rgba(0xffffff0e)
            };
            let fg = if is_active { accent } else { text_secondary };

            div()
                .id(label)
                .cursor_pointer()
                .px(px(14.0))
                .py(px(7.0))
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
            rgba(0x22c55e30)
        } else {
            rgba(0xffffff0e)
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
            .gap(px(10.0))
            .px(px(14.0))
            .py(px(8.0))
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
                    .py(px(7.0))
                    .rounded(px(999.0))
                    .bg(voice_bg)
                    .border_1()
                    .border_color(border_subtle)
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(voice_fg)
                    .child(format!("Voice: {}", self.state.voice_state))
                    .on_click(cx.listener(|this, _event, _window, cx| {
                        let next = if this.state.voice_state == "Idle" {
                            "Listening"
                        } else {
                            "Idle"
                        };
                        if this.state.set_voice_state(next).is_ok() {
                            cx.notify();
                        }
                    })),
            )
    }
}

impl Default for ZeroDragDashboard {
    fn default() -> Self {
        Self::new(DashboardState::default())
    }
}

impl Render for ZeroDragDashboard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = ThemeTokens::for_mode(self.state.theme_mode);

        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .size_full()
            .p(px(16.0))
            .gap(px(14.0))
            .bg(tokens.surface_tint.to_gpui_rgba())
            .text_color(tokens.text_primary.to_gpui_rgba())
            .child(self.render_top_status_bar(&tokens, cx))
            .child(self.render_center_cards(&tokens, cx))
            .child(self.render_bottom_dock(&tokens, cx))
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
