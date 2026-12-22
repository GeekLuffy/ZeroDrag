use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tokio::sync::mpsc;

use crate::{
    AgentMode, CapturedFrame, InputInjector, SafetyDecision, SafetyGate, ScreenSource, UiElement,
    UiaProvider, parse_action_line, uia_diff,
};

// The planner uses only the first 64 controls. Keep stable snapshot IDs
// within each priority and stop once the highest priority fills the budget.
fn ranked_controls(elements: &[UiElement]) -> impl Iterator<Item = (usize, &UiElement)> {
    const LIMIT: usize = 64;
    let mut groups: [Vec<_>; 4] = std::array::from_fn(|_| Vec::new());
    for (idx, e) in elements.iter().enumerate() {
        if e.name.trim().is_empty() && e.control_type != "Edit" {
            continue;
        }
        let primary = matches!(
            e.control_type.as_str(),
            "Hyperlink" | "Button" | "Edit" | "ListItem" | "MenuItem"
        );
        let priority = 2 * usize::from(e.bounds[1] < 120) + usize::from(!primary);
        if groups[priority].len() < LIMIT {
            groups[priority].push((idx, e));
            if priority == 0 && groups[0].len() == LIMIT {
                break;
            }
        }
    }
    groups.into_iter().flatten().take(LIMIT)
}

/// Per-step phase durations captured during [`AgentLoop::run_step`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StepTiming {
    pub capture_ms: u64,
    pub uia_ms: u64,
    pub llm_ms: u64,
    pub exec_ms: u64,
}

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
    fn set_recovery(&mut self, _enabled: bool) {}
    fn has_smart_fallback(&self) -> bool {
        false
    }

    async fn plan_next_line(
        &self,
        goal: &str,
        frame: Option<&CapturedFrame>,
        ui_summary: &str,
    ) -> Result<String, String>;
}

// Preflight the entire response before accepting any tail actions. A command
// requiring fresh focus, a higher risk tier or malformed output ends batching.
fn parse_plan(output: &str, remaining: usize) -> Result<Vec<(&str, crate::ActionCommand)>, String> {
    use crate::ActionCommand::*;
    let mut lines = output.trim().lines().map(str::trim);
    let first = lines.next().unwrap_or_default();
    let mut actions = vec![(first, parse_action_line(first).map_err(|e| e.to_string())?)];
    if remaining <= 1 || lines.clone().next().is_none() {
        return Ok(actions);
    }
    let eligible = |cmd: &crate::ActionCommand| {
        let independent = match cmd {
            LaunchApp { target } => !target.contains(['/', '\\', ':']),
            OpenUrl { .. } | MediaKey { .. } | SetVolume { .. } | ToggleMute => true,
            _ => false,
        };
        independent && SafetyGate.evaluate(AgentMode::Drive, cmd) == SafetyDecision::Allow
    };
    if !eligible(&actions[0].1) {
        return Ok(actions);
    }
    for line in lines {
        let Ok(cmd) = parse_action_line(line) else {
            actions.truncate(1);
            break;
        };
        if actions.len() == 3 || !eligible(&cmd) || actions.iter().any(|(_, prev)| prev == &cmd) {
            actions.truncate(1);
            break;
        }
        actions.push((line, cmd));
    }
    actions.truncate(remaining);
    Ok(actions)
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
    pub cached_elements: Vec<UiElement>,
    pub last_frame_hash: Option<u64>,
    pub prev_frame_hash: Option<u64>,
    pub feedback: Vec<String>,
    pub repeat_streak: usize,
    pub consecutive_errors: usize,
    pub stalled_actions: usize,
    pub last_mutating_no_change: bool,
    pub done_rejected_once: bool,
    pub excluded_rects: Vec<[i32; 4]>,
    pub last_fg_hwnd: Option<isize>,
    pub last_step_timing: Option<StepTiming>,
}

impl<S, U, P, I> AgentLoop<S, U, P, I>
where
    S: ScreenSource,
    U: UiaProvider,
    P: PlannerBackend,
    I: InputInjector,
{
    fn pack_frame_signature(hwnd: Option<isize>, elements: &[UiElement], jpeg_len: usize) -> u64 {
        let mut hash: u64 = 0xcbf29ce484222325;
        let feed_bytes = |h: &mut u64, bytes: &[u8]| {
            for &b in bytes {
                *h ^= u64::from(b);
                *h = h.wrapping_mul(0x100000001b3);
            }
        };
        feed_bytes(&mut hash, &hwnd.unwrap_or(0).to_le_bytes());
        feed_bytes(&mut hash, &(elements.len() as u32).to_le_bytes());
        for el in elements {
            feed_bytes(&mut hash, el.name.as_bytes());
            feed_bytes(&mut hash, &[0]);
            feed_bytes(&mut hash, el.control_type.as_bytes());
            feed_bytes(&mut hash, &[0]);
            for coord in el.bounds {
                feed_bytes(&mut hash, &coord.to_le_bytes());
            }
            feed_bytes(
                &mut hash,
                &[u8::from(el.is_enabled), u8::from(el.is_password)],
            );
        }
        let ctx_hash32 = ((hash >> 32) ^ hash) as u32;
        let len32 = u32::try_from(jpeg_len).unwrap_or(u32::MAX);
        (u64::from(ctx_hash32) << 32) | u64::from(len32)
    }

    fn frame_signature_changed(prev: u64, cur: u64) -> bool {
        if (prev >> 32) != (cur >> 32) {
            return true;
        }
        let prev_len = prev as u32 as u64;
        let cur_len = cur as u32 as u64;
        if prev_len == 0 && cur_len == 0 {
            return false;
        }
        let max_len = prev_len.max(cur_len);
        let diff = prev_len.abs_diff(cur_len);
        // Ignore sub-1.5% JPEG size jitter (e.g. blinking cursors/clock ticks)
        // when the foreground HWND and UIA snapshot are unchanged.
        diff.saturating_mul(1000) > max_len.saturating_mul(15)
    }

    fn raw_step_line(entry: &str) -> &str {
        let Some((num, rest)) = entry.split_once(". [") else {
            return entry;
        };
        if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
            return entry;
        }
        rest.split_once("] ").map(|(_, line)| line).unwrap_or(entry)
    }

    fn is_mutating_command(cmd: &crate::ActionCommand) -> bool {
        matches!(
            cmd,
            crate::ActionCommand::Click { .. }
                | crate::ActionCommand::ClickElement { .. }
                | crate::ActionCommand::Type { .. }
                | crate::ActionCommand::TypeElement { .. }
                | crate::ActionCommand::InvokeElement { .. }
                | crate::ActionCommand::Press { .. }
                | crate::ActionCommand::DoubleClick { .. }
                | crate::ActionCommand::RightClick { .. }
                | crate::ActionCommand::Scroll { .. }
                | crate::ActionCommand::LaunchApp { .. }
                | crate::ActionCommand::FocusWindow { .. }
                | crate::ActionCommand::CloseWindow { .. }
                | crate::ActionCommand::OpenUrl { .. }
                | crate::ActionCommand::WindowSnap { .. }
        )
    }

    fn is_fatal_exec_error(err: &str) -> bool {
        let lower = err.to_ascii_lowercase();
        lower.contains("cancel") || lower.contains("abort") || lower.contains("kill")
    }

    pub fn set_excluded_rects(&mut self, rects: Vec<[i32; 4]>) {
        self.excluded_rects = rects;
        self.screen.set_password_rects(self.excluded_rects.clone());
    }

    fn push_feedback(&mut self, msg: impl Into<String>) {
        self.feedback.push(msg.into());
        if self.feedback.len() > 3 {
            let excess = self.feedback.len() - 3;
            self.feedback.drain(0..excess);
        }
    }

    async fn stop_if_aborted(&self) -> bool {
        if !self.abort_flag.load(Ordering::SeqCst) {
            return false;
        }
        let _ = self.injector.release_all_modifiers().await;
        let _ = self
            .events
            .send(AgentEvent::Aborted("Emergency stop triggered".into()))
            .await;
        true
    }

    pub async fn run_step(&mut self, goal: &str) -> Result<bool, String> {
        self.run_step_with_budget(goal, 1).await
    }

    /// One observation and plan can cover up to three independent actions.
    /// No unexecuted commands survive this turn or a confirmation request.
    pub async fn run_step_with_budget(
        &mut self,
        goal: &str,
        remaining: usize,
    ) -> Result<bool, String> {
        if self.stop_if_aborted().await || remaining == 0 {
            return Ok(false);
        }

        self.last_step_timing = None;

        // Overlap screen capture with UIA queries. When cached_elements is empty (step 1),
        // run snapshot_foreground() and list_windows() concurrently with next_frame().
        // When cached_elements is populated, overlap next_frame() with list_windows() and
        // only re-snapshot foreground elements when a new frame arrives so unchanged steps
        // keep reusing cached_elements without extra UIA work.
        let (frame, capture_ms, prefetched_fresh, windows, mut uia_ms) =
            if self.cached_elements.is_empty() {
                let capture_fut = async {
                    let t = Instant::now();
                    let res = self.screen.next_frame().await;
                    (res, t.elapsed().as_millis() as u64)
                };
                let uia_fut = async {
                    let t = Instant::now();
                    let snap_fut = async {
                        tokio::time::timeout(
                            std::time::Duration::from_millis(1200),
                            self.uia.snapshot_foreground(),
                        )
                        .await
                        .unwrap_or_else(|_| Err("UIA snapshot timed out after 1200ms".into()))
                    };
                    let res = tokio::join!(snap_fut, self.uia.list_windows());
                    (res, t.elapsed().as_millis() as u64)
                };
                let ((frame_res, cap_ms), ((fresh_res, windows_res), u_ms)) =
                    tokio::join!(capture_fut, uia_fut);
                let frame = frame_res?;
                (
                    frame,
                    cap_ms,
                    Some(fresh_res),
                    windows_res.unwrap_or_default(),
                    u_ms,
                )
            } else {
                let capture_fut = async {
                    let t = Instant::now();
                    let res = self.screen.next_frame().await;
                    (res, t.elapsed().as_millis() as u64)
                };
                let windows_fut = async {
                    let t = Instant::now();
                    let res = self.uia.list_windows().await;
                    (res, t.elapsed().as_millis() as u64)
                };
                let ((frame_res, cap_ms), (windows_res, u_ms)) =
                    tokio::join!(capture_fut, windows_fut);
                let frame = frame_res?;
                (frame, cap_ms, None, windows_res.unwrap_or_default(), u_ms)
            };

        if let Some(ref f) = frame
            && f.secure_desktop_active
        {
            self.last_step_timing = Some(StepTiming {
                capture_ms,
                uia_ms,
                llm_ms: 0,
                exec_ms: 0,
            });
            let _ = self
                .events
                .send(AgentEvent::Status("Paused: Secure Desktop active".into()))
                .await;
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            return Ok(true);
        }

        let fg_win = windows.iter().find(|w| w.is_foreground);
        let cur_hwnd = fg_win.map(|w| w.hwnd).filter(|&h| h != 0);
        let fg_proc = fg_win
            .map(|w| w.process_name.as_str())
            .filter(|p| !p.trim().is_empty())
            .unwrap_or("desktop");

        let window_changed = self.last_fg_hwnd.zip(cur_hwnd).is_some_and(|(a, b)| a != b);
        if cur_hwnd.is_some() {
            self.last_fg_hwnd = cur_hwnd;
        }

        let fresh = if frame.is_some() {
            let fresh_res = match prefetched_fresh {
                Some(res) => res,
                None => {
                    let t = Instant::now();
                    let res = tokio::time::timeout(
                        std::time::Duration::from_millis(1200),
                        self.uia.snapshot_foreground(),
                    )
                    .await
                    .unwrap_or_else(|_| Err("UIA snapshot timed out after 1200ms".into()));
                    uia_ms = uia_ms.saturating_add(t.elapsed().as_millis() as u64);
                    res
                }
            };
            match fresh_res {
                Ok(elements) => {
                    let mut pw_rects: Vec<[i32; 4]> = elements
                        .iter()
                        .filter(|el| el.is_password)
                        .map(|el| el.bounds)
                        .collect();
                    pw_rects.extend_from_slice(&self.excluded_rects);
                    self.screen.set_password_rects(pw_rects);
                    Some(elements)
                }
                Err(err) => {
                    let _ = self
                        .events
                        .send(AgentEvent::Error(format!("UIA snapshot failed: {err}")))
                        .await;
                    None
                }
            }
        } else if !self.cached_elements.is_empty() {
            None
        } else {
            prefetched_fresh.and_then(Result::ok)
        };
        let elements = fresh.as_ref().unwrap_or(&self.cached_elements);
        if let Some(ref f) = frame {
            self.last_frame_hash = Some(Self::pack_frame_signature(
                cur_hwnd,
                elements,
                f.jpeg_bytes.len(),
            ));
        }
        let signature_changed = self
            .prev_frame_hash
            .zip(self.last_frame_hash)
            .map(|(a, b)| Self::frame_signature_changed(a, b))
            .unwrap_or(true);
        let pixels = self.screen.take_progress();
        let frame_changed = window_changed || pixels.unwrap_or(signature_changed);
        if pixels.is_some() {
            self.stalled_actions = if frame_changed {
                0
            } else {
                self.stalled_actions + 1
            };
            if self.stalled_actions >= 3 {
                let _ = self.events.send(AgentEvent::Status("Paused: three actions produced no visible progress. Check the target before resuming.".into())).await;
                return Ok(false);
            }
        } else if window_changed || (frame.is_some() && signature_changed) {
            self.stalled_actions = 0;
        }
        if pixels.is_some() || (frame.is_some() && self.prev_frame_hash.is_some()) {
            self.last_mutating_no_change = !frame_changed;
            if frame_changed {
                self.done_rejected_once = false;
            }
        } else if frame.is_some() {
            self.last_mutating_no_change = false;
        }

        // Always send ranked <foreground_elements> on stateless turns so unchanged #IDs remain visible.
        // Preserve original 1-based #IDs so `click #ID` resolves accurately, while
        // prioritizing content-area interactive elements (e.g. web links/buttons below browser chrome).
        let ui_section = {
            let ui_list = ranked_controls(elements)
                .map(|(idx, e)| uia_diff::format_element_line(idx + 1, e))
                .collect::<Vec<_>>()
                .join("\n");

            if ui_list.is_empty() {
                None
            } else {
                Some(format!(
                    "<foreground_elements>\n{ui_list}\n</foreground_elements>"
                ))
            }
        };

        if pixels == Some(false) && !window_changed {
            self.push_feedback("No pixel change at the last target. Verify the intended control before acting again.");
        }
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
            const MAX_VISIBLE_STEPS: usize = 12;
            let rendered_steps = if self.step_history.len() > MAX_VISIBLE_STEPS {
                let omitted = self.step_history.len() - MAX_VISIBLE_STEPS;
                format!(
                    "(earlier steps 1..{omitted} omitted)\n{}",
                    self.step_history[omitted..].join("\n")
                )
            } else {
                self.step_history.join("\n")
            };
            sections.push(format!("<recent_steps>\n{rendered_steps}\n</recent_steps>"));
        }
        if !win_list.is_empty() {
            sections.push(format!("<open_windows>\n{win_list}\n</open_windows>"));
        }
        if let Some(section) = ui_section {
            sections.push(section);
        }
        if !self.feedback.is_empty() {
            sections.push(format!(
                "<feedback>\n{}\n</feedback>",
                self.feedback.join("\n")
            ));
        }
        let ui_summary = sections.join("\n\n");

        self.planner.set_recovery(
            self.stalled_actions >= 2 || self.consecutive_errors >= 2 || self.repeat_streak >= 2,
        );
        let llm_start = Instant::now();
        let mut line = self
            .planner
            .plan_next_line(goal, frame.as_ref(), &ui_summary)
            .await?;
        if let Some(snapshot) = fresh {
            self.cached_elements = snapshot;
        }

        let actions = match parse_plan(&line, remaining) {
            Ok(plan) => plan,
            Err(parse_err) => {
                let retry_summary = format!(
                    "{ui_summary}\n\n[Syntax error in previous output `{line}`: {parse_err}. Emit ONE valid command line.]"
                );
                line = self
                    .planner
                    .plan_next_line(goal, frame.as_ref(), &retry_summary)
                    .await?;
                if parse_plan(&line, 1).is_err() && self.planner.has_smart_fallback() {
                    self.planner.set_recovery(true);
                    line = self
                        .planner
                        .plan_next_line(goal, frame.as_ref(), &retry_summary)
                        .await?;
                }
                parse_plan(&line, 1)?
            }
        };
        let llm_ms = llm_start.elapsed().as_millis() as u64;
        self.last_step_timing = Some(StepTiming {
            capture_ms,
            uia_ms,
            llm_ms,
            exec_ms: 0,
        });

        let batching = actions.len() > 1;
        let mut changed_context = false;
        let mut total_exec = std::time::Duration::ZERO;
        for (text, cmd) in actions {
            if self.stop_if_aborted().await {
                return Ok(false);
            }
            let line = text.to_owned();
            let is_exact_repeat = self
                .step_history
                .last()
                .is_some_and(|prev| Self::raw_step_line(prev) == line);
            let is_oscillation = if self.step_history.len() >= 3 {
                let n = self.step_history.len();
                let a1 = Self::raw_step_line(&self.step_history[n - 3]);
                let b1 = Self::raw_step_line(&self.step_history[n - 2]);
                let a2 = Self::raw_step_line(&self.step_history[n - 1]);
                a1 == a2 && b1 == line
            } else {
                false
            };
            if is_oscillation && (frame.is_none() || !frame_changed) {
                let _ = self
                    .events
                    .send(AgentEvent::Status(format!(
                        "Stopped: avoided repeating `{line}`"
                    )))
                    .await;
                return Ok(false);
            }

            let repeat_exempt = matches!(
                cmd,
                crate::ActionCommand::Scroll { .. }
                    | crate::ActionCommand::Wait { .. }
                    | crate::ActionCommand::SetVolume { .. }
            );
            if is_exact_repeat {
                if !frame_changed || !repeat_exempt {
                    self.repeat_streak += 1;
                    let max_repeats = if !frame_changed { 3 } else { 2 };
                    if self.repeat_streak >= max_repeats {
                        let msg = if !frame_changed {
                            format!("Stopped: stuck repeating `{line}` with no screen change")
                        } else {
                            format!("Stopped: avoided repeating `{line}` multiple times in a row")
                        };
                        let _ = self.events.send(AgentEvent::Status(msg)).await;
                        return Ok(false);
                    }
                    self.push_feedback(if !frame_changed {
                    format!(
                        "Command `{line}` repeated with no visible screen change ({}/{max_repeats}). Try a different action.",
                        self.repeat_streak
                    )
                } else {
                    format!(
                        "Command `{line}` already ran in the previous step. Do not repeat it (e.g. avoid duplicate Enter/downloads); verify state or emit done."
                    )
                });
                    let _ = self
                        .events
                        .send(AgentEvent::Status(format!(
                            "Warning: `{line}` repeated ({}/{max_repeats})",
                            self.repeat_streak
                        )))
                        .await;
                    return Ok(true);
                } else {
                    self.repeat_streak = 0;
                }
            } else {
                self.repeat_streak = 0;
            }

            let decision = self.gate.evaluate_with_permission(
                self.mode,
                crate::safety::active_permission_mode(),
                &cmd,
            );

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
                        if self.last_mutating_no_change && !self.done_rejected_once {
                            self.done_rejected_once = true;
                            self.push_feedback(
                            "Last action produced no visible change. Verify the screen before finishing.",
                        );
                            let _ = self
                                .events
                                .send(AgentEvent::Status(
                                    "Deferred done: last action produced no visible change".into(),
                                ))
                                .await;
                            return Ok(true);
                        }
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
                    if self.stop_if_aborted().await {
                        return Ok(false);
                    }
                    let mutating = Self::is_mutating_command(&cmd);
                    let hash_before_exec = self.last_frame_hash;
                    let exec_start = Instant::now();
                    let exec_res = self.execute_command(&cmd, &self.cached_elements).await;
                    total_exec += exec_start.elapsed();
                    let exec_ms = total_exec.as_millis() as u64;
                    self.last_step_timing = Some(StepTiming {
                        capture_ms,
                        uia_ms,
                        llm_ms,
                        exec_ms,
                    });
                    if let Err(e) = exec_res {
                        if Self::is_fatal_exec_error(&e) || self.abort_flag.load(Ordering::SeqCst) {
                            return Err(e);
                        }
                        self.consecutive_errors += 1;
                        if self.consecutive_errors >= 3 {
                            return Err(e);
                        }
                        self.push_feedback(format!("Previous command failed: {e}"));
                        let _ = self.events.send(AgentEvent::Error(e)).await;
                        return Ok(true);
                    }
                    if mutating {
                        use crate::ActionCommand::*;
                        let bounds = match &cmd {
                            ClickElement { id } | TypeElement { id, .. } => id
                                .checked_sub(1)
                                .and_then(|i| self.cached_elements.get(i))
                                .map(|e| e.bounds),
                            Click { x, y } | DoubleClick { x, y } | RightClick { x, y } => Some([
                                x.saturating_sub(32),
                                y.saturating_sub(32),
                                x.saturating_add(32),
                                y.saturating_add(32),
                            ]),
                            _ => None,
                        };
                        self.screen.watch_progress(bounds);
                    }
                    self.consecutive_errors = 0;
                    let fg_proc = if changed_context { "system" } else { fg_proc };
                    changed_context |= mutating;
                    self.prev_frame_hash = if changed_context {
                        hash_before_exec
                    } else {
                        None
                    };
                    if batching && mutating {
                        // A launch can change focus; refresh element IDs next turn.
                        self.cached_elements.clear();
                    }
                    let step_num = self.step_history.len() + 1;
                    self.step_history
                        .push(format!("{step_num}. [{fg_proc}] {line}"));
                    let _ = self.events.send(AgentEvent::ExecutedAction { line }).await;
                }
                SafetyDecision::Block { reason } => {
                    let _ = self.events.send(AgentEvent::Status(reason)).await;
                    return Ok(false);
                }
                SafetyDecision::RequireConfirm { .. } => {
                    // Caller / HUD handles confirmation before re-dispatching.
                    return Ok(false);
                }
            }
        }
        Ok(true)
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

        // Pre-action bounds verification: query targeted element bounds first
        // to avoid re-snapshotting the entire UIA tree.
        let verified = match self
            .uia
            .verify_element_bounds(&initial.name, &initial.control_type, Some(initial.bounds))
            .await
        {
            Ok(Some(bounds)) => {
                let dx = (bounds[0] - initial.bounds[0]).abs();
                let dy = (bounds[1] - initial.bounds[1]).abs();
                if dx > 48 || dy > 48 {
                    return Err(format!(
                        "aborted: element #{id} ({}) shifted by ({dx}, {dy})px before action",
                        initial.name
                    ));
                }
                bounds
            }
            Ok(None) => {
                return Err(format!(
                    "aborted: element #{id} ({}) could not be re-verified before action",
                    initial.name
                ));
            }
            Err(err) => {
                return Err(format!(
                    "aborted: bounds verification failed for element #{id} ({}): {err}",
                    initial.name
                ));
            }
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

    #[test]
    fn ranked_controls_match_full_sort_and_preserve_ids() {
        let items: Vec<_> = (0..1200)
            .map(|i| UiElement {
                name: if i % 3 == 0 {
                    String::new()
                } else {
                    i.to_string()
                },
                control_type: ["Text", "Button", "Edit", "MenuItem", "Image"][i % 5].into(),
                bounds: [0, (i % 240) as i32, 10, 250],
                is_enabled: true,
                is_password: false,
            })
            .collect();
        for n in [0, 1, 63, 64, 65, 121, 180, 256, 1200] {
            let mut ids: Vec<_> = (0..n)
                .filter(|&i| !items[i].name.is_empty() || items[i].control_type == "Edit")
                .collect();
            ids.sort_by_key(|&i| {
                (
                    items[i].bounds[1] < 120,
                    matches!(items[i].control_type.as_str(), "Text" | "Image"),
                    i,
                )
            });
            ids.truncate(64);
            assert_eq!(
                ranked_controls(&items[..n])
                    .map(|x| x.0)
                    .collect::<Vec<_>>(),
                ids
            );
        }
    }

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

    fn mock_agent<I: InputInjector>(
        plan: &'static str,
        injector: I,
    ) -> (
        AgentLoop<MockScreen, MockUia, MockPlanner, I>,
        mpsc::Receiver<AgentEvent>,
    ) {
        test_agent(MockScreen, MockPlanner(plan), injector)
    }

    fn test_agent<S: ScreenSource, P: PlannerBackend, I: InputInjector>(
        screen: S,
        planner: P,
        injector: I,
    ) -> (AgentLoop<S, MockUia, P, I>, mpsc::Receiver<AgentEvent>) {
        let (tx, rx) = mpsc::channel(8);
        let agent = AgentLoop {
            mode: AgentMode::Drive,
            screen,
            uia: MockUia,
            planner,
            injector,
            gate: SafetyGate,
            abort_flag: Arc::new(AtomicBool::new(false)),
            events: tx,
            step_history: Vec::new(),
            cached_elements: Vec::new(),
            last_frame_hash: None,
            prev_frame_hash: None,
            feedback: Vec::new(),
            repeat_streak: 0,
            consecutive_errors: 0,
            stalled_actions: 0,
            last_mutating_no_change: false,
            done_rejected_once: false,
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
        };

        (agent, rx)
    }

    #[tokio::test]
    async fn three_stalls_pause_before_fourth_call() {
        struct Deferred(bool);
        #[async_trait::async_trait]
        impl ScreenSource for Deferred {
            async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
                Ok(None)
            }
            fn watch_progress(&mut self, bounds: Option<[i32; 4]>) {
                assert!(bounds.is_some());
                self.0 = true;
            }
            fn take_progress(&mut self) -> Option<bool> {
                std::mem::take(&mut self.0).then_some(false)
            }
        }
        struct Turns(bool, Mutex<Vec<bool>>);
        #[async_trait::async_trait]
        impl PlannerBackend for Turns {
            fn set_recovery(&mut self, enabled: bool) {
                self.0 = enabled;
            }
            async fn plan_next_line(
                &self,
                _: &str,
                _: Option<&CapturedFrame>,
                _: &str,
            ) -> Result<String, String> {
                let mut calls = self.1.lock().unwrap();
                calls.push(self.0);
                Ok(format!("click {} 100", calls.len() * 100))
            }
        }
        let (mut agent, mut rx) = test_agent(
            Deferred(false),
            Turns(false, Mutex::new(vec![])),
            mock_injector(),
        );
        for _ in 0..3 {
            assert!(agent.run_step("test").await.unwrap());
        }
        assert!(!agent.run_step("test").await.unwrap());
        assert_eq!(*agent.planner.1.lock().unwrap(), [false, false, true]);
        assert_eq!(agent.injector.executed.lock().unwrap().len(), 3);
        let mut paused = false;
        while let Ok(ev) = rx.try_recv() {
            if let AgentEvent::Status(s) = ev {
                paused |= s.starts_with("Paused:");
            }
        }
        assert!(paused);
    }

    fn mock_injector() -> MockInjector {
        MockInjector {
            executed: Mutex::new(Vec::new()),
            released: AtomicBool::new(false),
        }
    }

    #[test]
    fn batch_preflight_rejects_entire_tail_on_invalid_or_dependent_actions() {
        for tail in [
            "click #1",
            "type hello",
            "press Enter",
            "done",
            "unknown",
            "launch cmd",
            "launch C:\\apps\\notepad.exe",
            "open_url file:///test",
            "mute",
            "media next\nlaunch calc",
        ] {
            let plan = format!("mute\nset_volume 33\n{tail}");
            let actions = parse_plan(&plan, 3).unwrap();
            assert_eq!(actions, vec![("mute", ActionCommand::ToggleMute)], "{plan}");
        }
    }

    #[tokio::test]
    async fn batch_obeys_remaining_budget_and_emits_per_action_history() {
        for remaining in 0..=4 {
            let (mut agent, mut rx) = mock_agent(
                "launch calc\r\nset_volume 35\r\nmedia stop",
                mock_injector(),
            );
            assert_eq!(
                agent.run_step_with_budget("test", remaining).await.unwrap(),
                remaining > 0
            );
            let count = remaining.min(3);
            assert_eq!(agent.injector.executed.lock().unwrap().len(), count);
            assert_eq!(agent.step_history.len(), count);
            for entry in &agent.step_history {
                let AgentEvent::PlannedAction {
                    line,
                    decision: SafetyDecision::Allow,
                } = rx.try_recv().unwrap()
                else {
                    panic!()
                };
                assert!(entry.ends_with(&line));
                assert!(
                    matches!(rx.try_recv(), Ok(AgentEvent::ExecutedAction {line: executed}) if executed == line)
                );
            }
            assert!(rx.try_recv().is_err());
        }
    }

    #[tokio::test]
    async fn batch_stops_on_confirmation_failure_or_cancellation() {
        struct Interrupt(Option<Arc<AtomicBool>>);
        #[async_trait::async_trait]
        impl InputInjector for Interrupt {
            async fn execute(&self, cmd: &ActionCommand) -> Result<(), String> {
                assert_eq!(*cmd, ActionCommand::ToggleMute);
                if let Some(flag) = &self.0 {
                    flag.store(true, Ordering::SeqCst);
                    Ok(())
                } else {
                    Err("cannot mute".into())
                }
            }
            async fn release_all_modifiers(&self) -> Result<(), String> {
                Ok(())
            }
        }
        let plan = "mute\nlaunch calc";
        let (mut agent, mut rx) = mock_agent(plan, Interrupt(None));
        agent.mode = AgentMode::DryRun;
        assert!(!agent.run_step_with_budget("test", 3).await.unwrap());
        assert!(matches!(
            rx.try_recv(),
            Ok(AgentEvent::PlannedAction {
                decision: SafetyDecision::RequireConfirm { .. },
                ..
            })
        ));
        agent.mode = AgentMode::Drive;
        assert!(agent.run_step_with_budget("test", 3).await.unwrap());
        assert_eq!(agent.consecutive_errors, 1);
        assert!(agent.step_history.is_empty());
        agent.injector.0 = Some(agent.abort_flag.clone());
        assert!(!agent.run_step_with_budget("test", 3).await.unwrap());
        assert_eq!(agent.step_history.len(), 1);
    }

    #[tokio::test]
    async fn abort_flag_stops_step_and_releases_modifiers() {
        let (mut agent, mut rx) = mock_agent("click 10 10", mock_injector());
        agent.abort_flag.store(true, Ordering::SeqCst);
        let cont = agent.run_step("test").await.unwrap();
        assert!(!cont);
        assert!(agent.injector.released.load(Ordering::SeqCst));
        assert!(matches!(rx.recv().await, Some(AgentEvent::Aborted(_))));
    }

    #[tokio::test]
    async fn reuses_cached_elements_when_next_frame_returns_none_on_step_2() {
        use std::collections::VecDeque;
        use std::sync::atomic::AtomicUsize;

        struct SequenceScreen {
            frames: VecDeque<Option<CapturedFrame>>,
        }
        #[async_trait::async_trait]
        impl ScreenSource for SequenceScreen {
            async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
                Ok(self.frames.pop_front().unwrap_or(None))
            }
        }

        struct CountingUia {
            snapshot_calls: Arc<AtomicUsize>,
        }
        #[async_trait::async_trait]
        impl UiaProvider for CountingUia {
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                self.snapshot_calls.fetch_add(1, Ordering::SeqCst);
                Ok(vec![UiElement {
                    name: "Save".to_string(),
                    control_type: "Button".to_string(),
                    bounds: [10, 150, 110, 190],
                    is_enabled: true,
                    is_password: false,
                }])
            }
            async fn verify_element_bounds(
                &self,
                _name: &str,
                _control_type: &str,
                expected_bounds: Option<[i32; 4]>,
            ) -> Result<Option<[i32; 4]>, String> {
                Ok(expected_bounds)
            }
        }

        struct RecordingPlanner {
            lines: Mutex<VecDeque<&'static str>>,
            summaries: Mutex<Vec<String>>,
        }
        #[async_trait::async_trait]
        impl PlannerBackend for RecordingPlanner {
            async fn plan_next_line(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                ui_summary: &str,
            ) -> Result<String, String> {
                self.summaries.lock().unwrap().push(ui_summary.to_string());
                Ok(self
                    .lines
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or("done")
                    .to_string())
            }
        }

        let snapshot_calls = Arc::new(AtomicUsize::new(0));
        let (tx, _rx) = mpsc::channel(16);
        let mut agent = AgentLoop {
            mode: AgentMode::Drive,
            screen: SequenceScreen {
                frames: VecDeque::from([
                    Some(CapturedFrame {
                        width: 100,
                        height: 100,
                        jpeg_bytes: bytes::Bytes::from_static(b"frame-1"),
                        secure_desktop_active: false,
                    }),
                    None,
                ]),
            },
            uia: CountingUia {
                snapshot_calls: Arc::clone(&snapshot_calls),
            },
            planner: RecordingPlanner {
                lines: Mutex::new(VecDeque::from(["click #1", "click 50 50"])),
                summaries: Mutex::new(Vec::new()),
            },
            injector: MockInjector {
                executed: Mutex::new(vec![]),
                released: AtomicBool::new(false),
            },
            gate: SafetyGate,
            abort_flag: Arc::new(AtomicBool::new(false)),
            events: tx,
            step_history: Vec::new(),
            cached_elements: Vec::new(),
            last_frame_hash: None,
            prev_frame_hash: None,
            feedback: Vec::new(),
            repeat_streak: 0,
            consecutive_errors: 0,
            stalled_actions: 0,
            last_mutating_no_change: false,
            done_rejected_once: false,
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
        };

        assert!(agent.run_step("save file").await.unwrap());
        assert_eq!(snapshot_calls.load(Ordering::SeqCst), 1);
        assert!(agent.last_frame_hash.is_some());
        assert_eq!(agent.cached_elements.len(), 1);

        assert!(agent.run_step("save file").await.unwrap());
        assert_eq!(snapshot_calls.load(Ordering::SeqCst), 1);
        let summaries = agent.planner.summaries.lock().unwrap();
        assert_eq!(summaries.len(), 2);
        assert!(summaries[0].contains("#1 [Button] \"Save\""));
        assert!(summaries[1].contains("<foreground_elements>"));
        assert!(summaries[1].contains("#1 [Button] \"Save\""));
        assert!(!summaries[1].contains("<foreground_elements_delta>"));
    }

    #[tokio::test]
    async fn ranks_hyperlinks_ahead_of_non_interactive_text() {
        struct MixedUia;
        #[async_trait::async_trait]
        impl UiaProvider for MixedUia {
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                Ok(vec![
                    UiElement {
                        name: "Static heading".to_string(),
                        control_type: "Text".to_string(),
                        bounds: [10, 150, 200, 180],
                        is_enabled: true,
                        is_password: false,
                    },
                    UiElement {
                        name: "Docs link".to_string(),
                        control_type: "Hyperlink".to_string(),
                        bounds: [10, 200, 120, 230],
                        is_enabled: true,
                        is_password: false,
                    },
                ])
            }
        }

        struct CapturingPlanner {
            summaries: Mutex<Vec<String>>,
        }
        #[async_trait::async_trait]
        impl PlannerBackend for CapturingPlanner {
            async fn plan_next_line(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                ui_summary: &str,
            ) -> Result<String, String> {
                self.summaries.lock().unwrap().push(ui_summary.to_string());
                Ok("wait 10".to_string())
            }
        }

        let (tx, _rx) = mpsc::channel(8);
        let mut agent = AgentLoop {
            mode: AgentMode::Drive,
            screen: MockScreen,
            uia: MixedUia,
            planner: CapturingPlanner {
                summaries: Mutex::new(Vec::new()),
            },
            injector: MockInjector {
                executed: Mutex::new(vec![]),
                released: AtomicBool::new(false),
            },
            gate: SafetyGate,
            abort_flag: Arc::new(AtomicBool::new(false)),
            events: tx,
            step_history: Vec::new(),
            cached_elements: Vec::new(),
            last_frame_hash: None,
            prev_frame_hash: None,
            feedback: Vec::new(),
            repeat_streak: 0,
            consecutive_errors: 0,
            stalled_actions: 0,
            last_mutating_no_change: false,
            done_rejected_once: false,
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
        };

        assert!(agent.run_step("open docs").await.unwrap());
        let summaries = agent.planner.summaries.lock().unwrap();
        let hyperlink_pos = summaries[0].find("#2 [Hyperlink] \"Docs link\"").unwrap();
        let text_pos = summaries[0].find("#1 [Text] \"Static heading\"").unwrap();
        assert!(hyperlink_pos < text_pos);
    }

    #[tokio::test]
    async fn resolve_verified_center_fails_closed_on_missing_or_error_bounds() {
        struct UnverifiedUia {
            fail_err: bool,
        }
        #[async_trait::async_trait]
        impl UiaProvider for UnverifiedUia {
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                Ok(Vec::new())
            }
            async fn verify_element_bounds(
                &self,
                _name: &str,
                _control_type: &str,
                _expected_bounds: Option<[i32; 4]>,
            ) -> Result<Option<[i32; 4]>, String> {
                if self.fail_err {
                    Err("UIA disconnected".into())
                } else {
                    Ok(None)
                }
            }
        }

        let snapshot = vec![UiElement {
            name: "Submit".to_string(),
            control_type: "Button".to_string(),
            bounds: [10, 150, 110, 190],
            is_enabled: true,
            is_password: false,
        }];

        let (tx1, _rx1) = mpsc::channel(8);
        let agent_none = AgentLoop {
            mode: AgentMode::Drive,
            screen: MockScreen,
            uia: UnverifiedUia { fail_err: false },
            planner: MockPlanner("done"),
            injector: MockInjector {
                executed: Mutex::new(vec![]),
                released: AtomicBool::new(false),
            },
            gate: SafetyGate,
            abort_flag: Arc::new(AtomicBool::new(false)),
            events: tx1,
            step_history: Vec::new(),
            cached_elements: Vec::new(),
            last_frame_hash: None,
            prev_frame_hash: None,
            feedback: Vec::new(),
            repeat_streak: 0,
            consecutive_errors: 0,
            stalled_actions: 0,
            last_mutating_no_change: false,
            done_rejected_once: false,
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
        };
        let err_none = agent_none
            .resolve_verified_center(1, &snapshot)
            .await
            .unwrap_err();
        assert!(err_none.contains("could not be re-verified"));

        let (tx2, _rx2) = mpsc::channel(8);
        let agent_err = AgentLoop {
            mode: AgentMode::Drive,
            screen: MockScreen,
            uia: UnverifiedUia { fail_err: true },
            planner: MockPlanner("done"),
            injector: MockInjector {
                executed: Mutex::new(vec![]),
                released: AtomicBool::new(false),
            },
            gate: SafetyGate,
            abort_flag: Arc::new(AtomicBool::new(false)),
            events: tx2,
            step_history: Vec::new(),
            cached_elements: Vec::new(),
            last_frame_hash: None,
            prev_frame_hash: None,
            feedback: Vec::new(),
            repeat_streak: 0,
            consecutive_errors: 0,
            stalled_actions: 0,
            last_mutating_no_change: false,
            done_rejected_once: false,
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
        };
        let err_disc = agent_err
            .resolve_verified_center(1, &snapshot)
            .await
            .unwrap_err();
        assert!(err_disc.contains("UIA disconnected"));
    }

    #[tokio::test]
    async fn detects_and_stops_two_step_oscillation() {
        use std::collections::VecDeque;

        struct SequencePlanner {
            lines: Mutex<VecDeque<&'static str>>,
        }
        #[async_trait::async_trait]
        impl PlannerBackend for SequencePlanner {
            async fn plan_next_line(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Result<String, String> {
                Ok(self
                    .lines
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or("done")
                    .to_string())
            }
        }

        let (tx, mut rx) = mpsc::channel(16);
        let mut agent = AgentLoop {
            mode: AgentMode::Drive,
            screen: MockScreen,
            uia: MockUia,
            planner: SequencePlanner {
                lines: Mutex::new(VecDeque::from([
                    "click 10 10",
                    "click 20 20",
                    "click 10 10",
                    "click 20 20",
                ])),
            },
            injector: MockInjector {
                executed: Mutex::new(vec![]),
                released: AtomicBool::new(false),
            },
            gate: SafetyGate,
            abort_flag: Arc::new(AtomicBool::new(false)),
            events: tx,
            step_history: Vec::new(),
            cached_elements: Vec::new(),
            last_frame_hash: None,
            prev_frame_hash: None,
            feedback: Vec::new(),
            repeat_streak: 0,
            consecutive_errors: 0,
            stalled_actions: 0,
            last_mutating_no_change: false,
            done_rejected_once: false,
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
        };

        assert!(agent.run_step("oscillate").await.unwrap());
        assert!(agent.run_step("oscillate").await.unwrap());
        assert!(agent.run_step("oscillate").await.unwrap());
        assert!(!agent.run_step("oscillate").await.unwrap());

        assert_eq!(agent.step_history.len(), 3);
        assert_eq!(agent.step_history[0], "1. [desktop] click 10 10");
        assert_eq!(agent.step_history[1], "2. [desktop] click 20 20");
        assert_eq!(agent.step_history[2], "3. [desktop] click 10 10");

        let mut saw_stopped = false;
        while let Ok(ev) = rx.try_recv() {
            if let AgentEvent::Status(msg) = ev
                && msg.contains("avoided repeating")
            {
                saw_stopped = true;
            }
        }
        assert!(saw_stopped);
    }

    #[tokio::test]
    async fn retries_once_on_invalid_dsl_and_self_corrects() {
        use std::collections::VecDeque;

        struct RecordingPlanner {
            lines: Mutex<VecDeque<&'static str>>,
            summaries: Mutex<Vec<String>>,
        }
        #[async_trait::async_trait]
        impl PlannerBackend for RecordingPlanner {
            async fn plan_next_line(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                ui_summary: &str,
            ) -> Result<String, String> {
                self.summaries.lock().unwrap().push(ui_summary.to_string());
                Ok(self
                    .lines
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or("done")
                    .to_string())
            }
        }

        let (tx, _rx) = mpsc::channel(16);
        let mut agent = AgentLoop {
            mode: AgentMode::Drive,
            screen: MockScreen,
            uia: MockUia,
            planner: RecordingPlanner {
                lines: Mutex::new(VecDeque::from(["click 320", "click 320 240"])),
                summaries: Mutex::new(Vec::new()),
            },
            injector: MockInjector {
                executed: Mutex::new(vec![]),
                released: AtomicBool::new(false),
            },
            gate: SafetyGate,
            abort_flag: Arc::new(AtomicBool::new(false)),
            events: tx,
            step_history: Vec::new(),
            cached_elements: Vec::new(),
            last_frame_hash: None,
            prev_frame_hash: None,
            feedback: Vec::new(),
            repeat_streak: 0,
            consecutive_errors: 0,
            stalled_actions: 0,
            last_mutating_no_change: false,
            done_rejected_once: false,
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
        };

        assert!(agent.run_step("click target").await.unwrap());
        assert_eq!(agent.step_history, vec!["1. [desktop] click 320 240"]);

        let executed = agent.injector.executed.lock().unwrap();
        assert_eq!(executed.len(), 1);
        assert_eq!(executed[0], ActionCommand::Click { x: 320, y: 240 });

        let summaries = agent.planner.summaries.lock().unwrap();
        assert_eq!(summaries.len(), 2);
        assert!(summaries[1].contains("Syntax error in previous output `click 320`"));
        assert!(summaries[1].contains("Emit ONE valid command line."));
    }

    #[tokio::test]
    async fn allows_productive_repeat_when_frame_changes() {
        use std::collections::VecDeque;

        struct SequenceScreen {
            frames: VecDeque<Option<CapturedFrame>>,
        }
        #[async_trait::async_trait]
        impl ScreenSource for SequenceScreen {
            async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
                Ok(self.frames.pop_front().unwrap_or(None))
            }
        }

        let (tx, _rx) = mpsc::channel(16);
        let mut agent = AgentLoop {
            mode: AgentMode::Drive,
            screen: SequenceScreen {
                frames: VecDeque::from([
                    Some(CapturedFrame {
                        width: 100,
                        height: 100,
                        jpeg_bytes: bytes::Bytes::from(vec![0u8; 100]),
                        secure_desktop_active: false,
                    }),
                    Some(CapturedFrame {
                        width: 100,
                        height: 100,
                        jpeg_bytes: bytes::Bytes::from(vec![0u8; 140]),
                        secure_desktop_active: false,
                    }),
                ]),
            },
            uia: MockUia,
            planner: MockPlanner("scroll 0 -360"),
            injector: MockInjector {
                executed: Mutex::new(vec![]),
                released: AtomicBool::new(false),
            },
            gate: SafetyGate,
            abort_flag: Arc::new(AtomicBool::new(false)),
            events: tx,
            step_history: Vec::new(),
            cached_elements: Vec::new(),
            last_frame_hash: None,
            prev_frame_hash: None,
            feedback: Vec::new(),
            repeat_streak: 0,
            consecutive_errors: 0,
            stalled_actions: 0,
            last_mutating_no_change: false,
            done_rejected_once: false,
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
        };

        assert!(agent.run_step("scroll down").await.unwrap());
        assert!(agent.run_step("scroll down").await.unwrap());
        assert_eq!(agent.repeat_streak, 0);
        assert_eq!(agent.injector.executed.lock().unwrap().len(), 2);
        assert!(agent.feedback.is_empty());
    }

    #[tokio::test]
    async fn warns_then_stops_on_no_change_repeat() {
        struct ConstantScreen;
        #[async_trait::async_trait]
        impl ScreenSource for ConstantScreen {
            async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
                Ok(Some(CapturedFrame {
                    width: 100,
                    height: 100,
                    jpeg_bytes: bytes::Bytes::from_static(b"same-frame"),
                    secure_desktop_active: false,
                }))
            }
        }

        let (tx, _rx) = mpsc::channel(16);
        let mut agent = AgentLoop {
            mode: AgentMode::Drive,
            screen: ConstantScreen,
            uia: MockUia,
            planner: MockPlanner("click 10 10"),
            injector: MockInjector {
                executed: Mutex::new(vec![]),
                released: AtomicBool::new(false),
            },
            gate: SafetyGate,
            abort_flag: Arc::new(AtomicBool::new(false)),
            events: tx,
            step_history: Vec::new(),
            cached_elements: Vec::new(),
            last_frame_hash: None,
            prev_frame_hash: None,
            feedback: Vec::new(),
            repeat_streak: 0,
            consecutive_errors: 0,
            stalled_actions: 0,
            last_mutating_no_change: false,
            done_rejected_once: false,
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
        };

        assert!(agent.run_step("click button").await.unwrap());
        assert_eq!(agent.injector.executed.lock().unwrap().len(), 1);
        assert_eq!(agent.repeat_streak, 0);

        // 1st no-change repeat warns and skips execution.
        assert!(agent.run_step("click button").await.unwrap());
        assert_eq!(agent.injector.executed.lock().unwrap().len(), 1);
        assert_eq!(agent.repeat_streak, 1);
        assert_eq!(agent.feedback.len(), 1);

        // 2nd no-change repeat warns and skips execution.
        assert!(agent.run_step("click button").await.unwrap());
        assert_eq!(agent.repeat_streak, 2);

        // 3rd consecutive identical no-change attempt stops as stuck.
        assert!(!agent.run_step("click button").await.unwrap());
        assert_eq!(agent.repeat_streak, 3);
    }

    #[tokio::test]
    async fn rejects_done_once_after_no_change_mutating_action() {
        use std::collections::VecDeque;

        struct ConstantScreen;
        #[async_trait::async_trait]
        impl ScreenSource for ConstantScreen {
            async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
                Ok(Some(CapturedFrame {
                    width: 100,
                    height: 100,
                    jpeg_bytes: bytes::Bytes::from_static(b"same-frame"),
                    secure_desktop_active: false,
                }))
            }
        }

        struct RecordingPlanner {
            lines: Mutex<VecDeque<&'static str>>,
            summaries: Mutex<Vec<String>>,
        }
        #[async_trait::async_trait]
        impl PlannerBackend for RecordingPlanner {
            async fn plan_next_line(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                ui_summary: &str,
            ) -> Result<String, String> {
                self.summaries.lock().unwrap().push(ui_summary.to_string());
                Ok(self
                    .lines
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or("done")
                    .to_string())
            }
        }

        let (tx, _rx) = mpsc::channel(16);
        let mut agent = AgentLoop {
            mode: AgentMode::Drive,
            screen: ConstantScreen,
            uia: MockUia,
            planner: RecordingPlanner {
                lines: Mutex::new(VecDeque::from([
                    "click 10 10",
                    "done \"finished\"",
                    "done \"finished\"",
                ])),
                summaries: Mutex::new(Vec::new()),
            },
            injector: MockInjector {
                executed: Mutex::new(vec![]),
                released: AtomicBool::new(false),
            },
            gate: SafetyGate,
            abort_flag: Arc::new(AtomicBool::new(false)),
            events: tx,
            step_history: Vec::new(),
            cached_elements: Vec::new(),
            last_frame_hash: None,
            prev_frame_hash: None,
            feedback: Vec::new(),
            repeat_streak: 0,
            consecutive_errors: 0,
            stalled_actions: 0,
            last_mutating_no_change: false,
            done_rejected_once: false,
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
        };

        assert!(agent.run_step("submit form").await.unwrap());
        // First done after no-change mutating action is rejected once with feedback.
        assert!(agent.run_step("submit form").await.unwrap());
        assert!(agent.done_rejected_once);
        // Second done is accepted.
        assert!(!agent.run_step("submit form").await.unwrap());

        let summaries = agent.planner.summaries.lock().unwrap();
        assert_eq!(summaries.len(), 3);
        assert!(summaries[2].contains("<feedback>"));
        assert!(summaries[2].contains("Last action produced no visible change."));
    }

    #[test]
    fn ignores_tiny_jpeg_jitter_with_identical_hwnd_and_uia() {
        let elements = vec![UiElement {
            name: "Submit".to_string(),
            control_type: "Button".to_string(),
            bounds: [10, 150, 110, 190],
            is_enabled: true,
            is_password: false,
        }];
        let sig_a =
            AgentLoop::<MockScreen, MockUia, MockPlanner, MockInjector>::pack_frame_signature(
                Some(42),
                &elements,
                10_000,
            );
        // 0.5% JPEG byte jitter with identical HWND and UIA stays unchanged.
        let sig_jitter =
            AgentLoop::<MockScreen, MockUia, MockPlanner, MockInjector>::pack_frame_signature(
                Some(42),
                &elements,
                10_050,
            );
        assert!(
            !AgentLoop::<MockScreen, MockUia, MockPlanner, MockInjector>::frame_signature_changed(
                sig_a, sig_jitter
            )
        );

        // >1.5% JPEG size delta counts as changed.
        let sig_resized =
            AgentLoop::<MockScreen, MockUia, MockPlanner, MockInjector>::pack_frame_signature(
                Some(42),
                &elements,
                10_300,
            );
        assert!(
            AgentLoop::<MockScreen, MockUia, MockPlanner, MockInjector>::frame_signature_changed(
                sig_a,
                sig_resized
            )
        );

        // HWND change counts as changed even with identical JPEG length and UIA.
        let sig_hwnd =
            AgentLoop::<MockScreen, MockUia, MockPlanner, MockInjector>::pack_frame_signature(
                Some(99),
                &elements,
                10_000,
            );
        assert!(
            AgentLoop::<MockScreen, MockUia, MockPlanner, MockInjector>::frame_signature_changed(
                sig_a, sig_hwnd
            )
        );

        // UIA change counts as changed even with identical HWND and JPEG length.
        let mut changed_elements = elements;
        changed_elements[0].name = "Saved".to_string();
        let sig_uia =
            AgentLoop::<MockScreen, MockUia, MockPlanner, MockInjector>::pack_frame_signature(
                Some(42),
                &changed_elements,
                10_000,
            );
        assert!(
            AgentLoop::<MockScreen, MockUia, MockPlanner, MockInjector>::frame_signature_changed(
                sig_a, sig_uia
            )
        );
    }
}
