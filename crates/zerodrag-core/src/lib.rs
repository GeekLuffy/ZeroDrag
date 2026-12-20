pub mod agent;
pub mod dsl;
pub mod fast_path;
pub mod routines;
pub mod safety;
pub mod traits;
pub mod uia_diff;

pub use agent::{AgentEvent, AgentLoop, PlannerBackend};
pub use dsl::{ActionCommand, DslError, MediaAction, SnapDirection, parse_action_line};
pub use fast_path::{FastPathPlan, FastPathStep, format_action_command, try_resolve_local};
pub use routines::{MAX_ROUTINE_STEPS, Routine, RoutineAction, RoutineRecorder, RoutineStep};
pub use safety::{
    PermissionMode, RiskTier, SafetyDecision, SafetyGate, active_permission_mode,
    set_active_permission_mode,
};
pub use traits::{CapturedFrame, InputInjector, ScreenSource, UiElement, UiaProvider, WindowInfo};

/// Operating mode of the ZeroDrag agent.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AgentMode {
    /// Visual overlays only; input injection is disabled.
    #[default]
    Guide,
    /// Plans and previews every step on the HUD; awaits explicit approval.
    DryRun,
    /// Acts inside the target app in the background without moving your mouse pointer.
    Background,
    /// Executes approved actions via UIA and paced SendInput.
    Drive,
}
