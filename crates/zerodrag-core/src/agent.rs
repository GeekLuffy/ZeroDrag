use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc;

use crate::{
    AgentMode, CapturedFrame, InputInjector, SafetyDecision, SafetyGate, ScreenSource, UiaProvider,
    parse_action_line,
};

/// Events emitted by the agent loop to the UI / tray / overlay.
#[derive(Debug, Clone)]
pub enum AgentEvent {
    ModeChanged(AgentMode),
    Status(String),
    PlannedAction {
        line: String,
        decision: SafetyDecision,
    },
    ExecutedAction {
        line: String,
    },
    Aborted(String),
    Error(String),
}

/// Abstract planner interface so `zerodrag-core` stays decoupled from HTTP/LLM crates.
#[async_trait::async_trait]
pub trait PlannerBackend: Send + Sync {
    async fn plan_next_line(
        &self,
        goal: &str,
        frame: Option<&CapturedFrame>,
        ui_summary: &str,
    ) -> Result<String, String>;
}

/// Core agent orchestrator connecting capture, UIA, planner, safety gate, and input injection.
pub struct AgentLoop<S, U, P, I>
where
    S: ScreenSource,
    U: UiaProvider,
    P: PlannerBackend,
    I: InputInjector,
{
    pub mode: AgentMode,
    pub screen: S,
    pub uia: U,
    pub planner: P,
    pub injector: I,
    pub gate: SafetyGate,
    pub abort_flag: Arc<AtomicBool>,
    pub events: mpsc::Sender<AgentEvent>,
    pub step_history: Vec<String>,
}

impl<S, U, P, I> AgentLoop<S, U, P, I>
where
    S: ScreenSource,
    U: UiaProvider,
    P: PlannerBackend,
    I: InputInjector,
{
    pub async fn run_step(&mut self, goal: &str) -> Result<bool, String> {
        if self.abort_flag.load(Ordering::SeqCst) {
            let _ = self.injector.release_all_modifiers().await;
            let _ = self
                .events
                .send(AgentEvent::Aborted("Emergency stop triggered".into()))
                .await;
            return Ok(false);
        }

        let frame = self.screen.next_frame().await?;
        if let Some(ref f) = frame
            && f.secure_desktop_active
        {
            let _ = self
                .events
                .send(AgentEvent::Status("Paused: Secure Desktop active".into()))
                .await;
            return Ok(true);
        }

        let elements = self.uia.snapshot_foreground().await.unwrap_or_default();
        let ui_list = elements
            .iter()
            .take(32)
            .map(|e| format!("{} [{}] {:?}", e.name, e.control_type, e.bounds))
            .collect::<Vec<_>>()
            .join("\n");

        let ui_summary = if self.step_history.is_empty() {
            ui_list
        } else {
            format!(
                "<recent_steps>\n{}\n</recent_steps>\n\n{}",
                self.step_history.join("\n"),
                ui_list
            )
        };

        let line = self
            .planner
            .plan_next_line(goal, frame.as_ref(), &ui_summary)
            .await?;

        if self.step_history.last().is_some_and(|prev| prev == &line) {
            let _ = self
                .events
                .send(AgentEvent::Status(format!(
                    "Stopped: avoided repeating `{line}`"
                )))
                .await;
            return Ok(false);
        }

        let cmd = parse_action_line(&line).map_err(|e| e.to_string())?;
        let decision = self.gate.evaluate(self.mode, &cmd);

        let _ = self
            .events
            .send(AgentEvent::PlannedAction {
                line: line.clone(),
                decision: decision.clone(),
            })
            .await;

        match decision {
            SafetyDecision::Allow => {
                if matches!(cmd, crate::ActionCommand::Done { .. }) {
                    return Ok(false);
                }
                self.injector.execute(&cmd).await?;
                self.step_history.push(line.clone());
                let _ = self.events.send(AgentEvent::ExecutedAction { line }).await;
                Ok(true)
            }
            SafetyDecision::Block { reason } => {
                let _ = self.events.send(AgentEvent::Status(reason)).await;
                Ok(false)
            }
            SafetyDecision::RequireConfirm { .. } => {
                // Caller / HUD handles confirmation before re-dispatching.
                Ok(false)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ActionCommand, UiElement};
    use std::sync::Mutex;

    struct MockScreen;
    #[async_trait::async_trait]
    impl ScreenSource for MockScreen {
        async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
            Ok(None)
        }
    }

    struct MockUia;
    #[async_trait::async_trait]
    impl UiaProvider for MockUia {
        async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
            Ok(vec![])
        }
    }

    struct MockPlanner(&'static str);
    #[async_trait::async_trait]
    impl PlannerBackend for MockPlanner {
        async fn plan_next_line(
            &self,
            _goal: &str,
            _frame: Option<&CapturedFrame>,
            _ui_summary: &str,
        ) -> Result<String, String> {
            Ok(self.0.to_string())
        }
    }

    struct MockInjector {
        executed: Mutex<Vec<ActionCommand>>,
        released: AtomicBool,
    }
    #[async_trait::async_trait]
    impl InputInjector for MockInjector {
        async fn execute(&self, cmd: &ActionCommand) -> Result<(), String> {
            self.executed.lock().unwrap().push(cmd.clone());
            Ok(())
        }
        async fn release_all_modifiers(&self) -> Result<(), String> {
            self.released.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    #[tokio::test]
    async fn abort_flag_stops_step_and_releases_modifiers() {
        let (tx, mut rx) = mpsc::channel(8);
        let abort = Arc::new(AtomicBool::new(true));
        let mut agent = AgentLoop {
            mode: AgentMode::Drive,
            screen: MockScreen,
            uia: MockUia,
            planner: MockPlanner("click 10 10"),
            injector: MockInjector {
                executed: Mutex::new(vec![]),
                released: AtomicBool::new(false),
            },
            gate: SafetyGate,
            abort_flag: abort,
            events: tx,
            step_history: Vec::new(),
        };

        let cont = agent.run_step("test").await.unwrap();
        assert!(!cont);
        assert!(agent.injector.released.load(Ordering::SeqCst));
        assert!(matches!(rx.recv().await, Some(AgentEvent::Aborted(_))));
    }
}
