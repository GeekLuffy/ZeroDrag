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
        let windows = self.uia.list_windows().await.unwrap_or_default();

        // Preserve original 1-based #IDs so `click #ID` resolves accurately, while
        // prioritizing content-area interactive elements (e.g. web links/buttons below browser chrome).
        let mut ranked: Vec<(usize, &crate::UiElement)> = elements
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.name.trim().is_empty() || e.control_type == "Edit")
            .collect();
        ranked.sort_by_key(|(idx, e)| {
            let in_content_area = e.bounds[1] >= 120;
            let is_primary_interactive = matches!(
                e.control_type.as_str(),
                "Link" | "Button" | "Edit" | "ListItem" | "MenuItem"
            );
            (
                u8::from(!in_content_area),
                u8::from(!is_primary_interactive),
                *idx,
            )
        });

        let ui_list = ranked
            .into_iter()
            .take(96)
            .map(|(idx, e)| {
                format!(
                    "#{} [{}] \"{}\" {:?}{}",
                    idx + 1,
                    e.control_type,
                    e.name,
                    e.bounds,
                    if e.is_enabled { "" } else { " (disabled)" }
                )
            })
            .collect::<Vec<_>>()
            .join("\n");

        let win_list = windows
            .iter()
            .take(16)
            .map(|w| {
                format!(
                    "- [{}] \"{}\" ({}x{}){}",
                    w.process_name,
                    w.title,
                    (w.bounds[2] - w.bounds[0]).max(0),
                    (w.bounds[3] - w.bounds[1]).max(0),
                    if w.is_foreground { " [FOREGROUND]" } else { "" }
                )
            })
            .collect::<Vec<_>>()
            .join("\n");

        let mut sections = Vec::new();
        if !self.step_history.is_empty() {
            sections.push(format!(
                "<recent_steps>\n{}\n</recent_steps>",
                self.step_history.join("\n")
            ));
        }
        if !win_list.is_empty() {
            sections.push(format!("<open_windows>\n{win_list}\n</open_windows>"));
        }
        if !ui_list.is_empty() {
            sections.push(format!(
                "<foreground_elements>\n{ui_list}\n</foreground_elements>"
            ));
        }
        let ui_summary = sections.join("\n\n");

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
                if let crate::ActionCommand::Done { summary } = &cmd {
                    let _ = self
                        .events
                        .send(AgentEvent::Status(format!("Done: {summary}")))
                        .await;
                    return Ok(false);
                }
                if let crate::ActionCommand::AskUser { question } = &cmd {
                    let _ = self
                        .events
                        .send(AgentEvent::Status(format!("Ask: {question}")))
                        .await;
                    return Ok(false);
                }
                self.execute_command(&cmd, &elements).await?;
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

    async fn execute_command(
        &self,
        cmd: &crate::ActionCommand,
        snapshot: &[crate::UiElement],
    ) -> Result<(), String> {
        match cmd {
            crate::ActionCommand::ClickElement { id } => {
                let (cx, cy) = self.resolve_verified_center(*id, snapshot).await?;
                self.injector
                    .execute(&crate::ActionCommand::Click { x: cx, y: cy })
                    .await
            }
            crate::ActionCommand::TypeElement { id, text } => {
                let (cx, cy) = self.resolve_verified_center(*id, snapshot).await?;
                self.injector
                    .execute(&crate::ActionCommand::Click { x: cx, y: cy })
                    .await?;
                self.injector
                    .execute(&crate::ActionCommand::Type { text: text.clone() })
                    .await
            }
            other => self.injector.execute(other).await,
        }
    }

    async fn resolve_verified_center(
        &self,
        id: usize,
        initial_snapshot: &[crate::UiElement],
    ) -> Result<(i32, i32), String> {
        let idx = id
            .checked_sub(1)
            .ok_or_else(|| "element id must be >= 1".to_string())?;
        let initial = initial_snapshot
            .get(idx)
            .ok_or_else(|| format!("element #{id} not found in foreground UIA tree"))?;
        if !initial.is_enabled {
            return Err(format!("element #{id} ({}) is disabled", initial.name));
        }

        // Pre-action bounds verification inspired by Freefall: re-snapshot and ensure
        // the target element hasn't shifted significantly before clicking.
        let verified = match self.uia.snapshot_foreground().await {
            Ok(fresh) => match fresh.get(idx) {
                Some(el) if el.name == initial.name && el.control_type == initial.control_type => {
                    let dx = (el.bounds[0] - initial.bounds[0]).abs();
                    let dy = (el.bounds[1] - initial.bounds[1]).abs();
                    if dx > 48 || dy > 48 {
                        return Err(format!(
                            "aborted: element #{id} ({}) shifted by ({dx}, {dy})px before action",
                            el.name
                        ));
                    }
                    el.bounds
                }
                _ => initial.bounds,
            },
            Err(_) => initial.bounds,
        };

        let width = verified[2] - verified[0];
        let height = verified[3] - verified[1];
        if width <= 0 || height <= 0 {
            return Err(format!("element #{id} has zero-area bounds {verified:?}"));
        }
        Ok((verified[0] + width / 2, verified[1] + height / 2))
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
