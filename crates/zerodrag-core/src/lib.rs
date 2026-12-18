pub mod agent;
pub mod dsl;
pub mod safety;
pub mod traits;

pub use agent::{AgentEvent, AgentLoop, PlannerBackend};
pub use dsl::{ActionCommand, DslError, parse_action_line};
pub use safety::{RiskTier, SafetyDecision, SafetyGate};
pub use traits::{
    CapturedFrame, InputInjector, ScreenSource, UiElement, UiaProvider,
};

/// Operating mode of the ZeroDrag agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AgentMode {
    /// Visual overlays only; input injection is disabled.
    Guide,
    /// Plans and previews every step on the HUD; awaits explicit approval.
    DryRun,
    /// Executes approved actions via UIA and paced SendInput.
    Drive,
}

impl Default for AgentMode {
    fn default() -> Self {
        Self::Guide
    }
}
