use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tokio::sync::mpsc;

use crate::{
    AgentMode, CapturedFrame, InputInjector, SafetyDecision, SafetyGate, ScreenSource, UiElement,
    UiaProvider, parse_action_line, uia_diff,
};

fn is_primary_control(control_type: &str) -> bool {
    matches!(
        control_type,
        "Hyperlink"
            | "Button"
            | "Edit"
            | "ListItem"
            | "MenuItem"
            | "CheckBox"
            | "RadioButton"
            | "ComboBox"
            | "TabItem"
            | "Slider"
            | "TreeItem"
    )
}

// The planner uses only the first 64 controls. Keep stable snapshot IDs
// within each priority and stop once the highest priority fills the budget.
fn ranked_controls(elements: &[UiElement]) -> impl Iterator<Item = (usize, &UiElement)> {
    ranked_controls_with_prev(elements, &HashSet::new())
        .into_iter()
        .map(|(idx, e, _)| (idx, e))
}

fn ranked_controls_with_prev<'a>(
    elements: &'a [UiElement],
    prev_keys: &HashSet<(&str, &str)>,
) -> Vec<(usize, &'a UiElement, bool)> {
    const LIMIT: usize = 64;
    let track_new = !prev_keys.is_empty();
    let highest = if track_new { 0 } else { 2 };
    let mut groups: [Vec<(usize, &'a UiElement, bool)>; 7] = std::array::from_fn(|_| Vec::new());
    for (idx, e) in elements.iter().enumerate() {
        if e.name.trim().is_empty() && e.control_type != "Edit" {
            continue;
        }
        let primary = is_primary_control(e.control_type.as_str());
        let is_new = track_new && !prev_keys.contains(&(e.control_type.as_str(), e.name.as_str()));
        let top = e.bounds[1] < 120;
        let priority = match (is_new, primary, top) {
            (true, true, false) => 0,
            (true, true, true) => 1,
            (false, true, false) => 2,
            (false, true, true) => 3,
            (true, false, _) => 4,
            (false, false, false) => 5,
            (false, false, true) => 6,
        };
        if groups[priority].len() < LIMIT {
            groups[priority].push((idx, e, is_new));
            if priority == highest && groups[highest].len() == LIMIT {
                break;
            }
        }
    }
    groups.into_iter().flatten().take(LIMIT).collect()
}

fn more_control_names<'a>(elements: &'a [UiElement], shown_ids: &HashSet<usize>) -> Vec<&'a str> {
    const MORE_LIMIT: usize = 60;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (idx, e) in elements.iter().enumerate() {
        if shown_ids.contains(&idx) || e.is_password || !is_primary_control(e.control_type.as_str())
        {
            continue;
        }
        let name = e.name.trim();
        if name.is_empty() || !seen.insert(name) {
            continue;
        }
        out.push(name);
        if out.len() == MORE_LIMIT {
            break;
        }
    }
    out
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
    /// When `true`, `AgentLoop` may skip screen capture on turns where the
    /// foreground UIA tree already has rich interactive controls and the goal
    /// is non-visual; the planner can emit `look` anytime to request a frame.
    fn supports_text_first(&self) -> bool {
        false
    }
    /// Optional live line-streaming entry point. When implemented and returning `Some(rx)`,
    /// `AgentLoop` executes safe action lines as soon as each `\n` arrives over SSE while
    /// the model continues generating. Dropping `rx` cancels the upstream HTTP stream.
    fn start_plan_stream(
        &self,
        _goal: &str,
        _frame: Option<&CapturedFrame>,
        _ui_summary: &str,
    ) -> Option<mpsc::Receiver<Result<String, String>>> {
        None
    }

    async fn plan_next_line(
        &self,
        goal: &str,
        frame: Option<&CapturedFrame>,
        ui_summary: &str,
    ) -> Result<String, String>;
}

fn is_drag_command(cmd: &crate::ActionCommand) -> bool {
    matches!(
        cmd,
        crate::ActionCommand::Drag { .. } | crate::ActionCommand::DragPath { .. }
    )
}

const MAX_DRAG_BATCH: usize = 12;

enum RepeatDecision {
    Allow,
    SkipAndReplan,
    Stop,
}

enum StreamOutcome {
    Continue,
    ExpectPassed,
    BreakAndReplan,
    Stop,
}

fn canonical_press_combo(combo: &str) -> Vec<String> {
    let mut tokens: Vec<String> = combo
        .split('+')
        .map(|t| match t.trim().to_ascii_lowercase().as_str() {
            "control" => "ctrl".to_string(),
            "super" | "meta" | "lwin" | "rwin" => "win".to_string(),
            "menu" => "alt".to_string(),
            "delete" => "del".to_string(),
            "escape" => "esc".to_string(),
            other => other.to_string(),
        })
        .filter(|t| !t.is_empty())
        .collect();
    tokens.sort();
    tokens.dedup();
    tokens
}

fn same_action_command(a: &crate::ActionCommand, b: &crate::ActionCommand) -> bool {
    match (a, b) {
        (crate::ActionCommand::Press { combo: ca }, crate::ActionCommand::Press { combo: cb }) => {
            canonical_press_combo(ca) == canonical_press_combo(cb)
        }
        _ => a == b,
    }
}

fn is_tool_setup_click(cmd: &crate::ActionCommand) -> bool {
    matches!(
        cmd,
        crate::ActionCommand::ClickElement { .. } | crate::ActionCommand::Click { .. }
    ) && SafetyGate.evaluate(AgentMode::Drive, cmd) == SafetyDecision::Allow
}

fn union_progress_bounds(
    acc: Option<Option<[i32; 4]>>,
    next: Option<[i32; 4]>,
) -> Option<Option<[i32; 4]>> {
    match (acc, next) {
        (None, b) => Some(b),
        (Some(None), _) | (_, None) => Some(None),
        (Some(Some(a)), Some(b)) => Some(Some([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ])),
    }
}

fn render_recent_steps(history: &[String]) -> String {
    const MAX_VISIBLE_LINES: usize = 12;
    if history.is_empty() {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::new();
    let mut i = 0;
    while i < history.len() {
        let entry = &history[i];
        let raw = entry
            .split_once("] ")
            .map(|(_, rest)| rest)
            .unwrap_or(entry);
        if raw.starts_with("drag ") || raw.starts_with("drag_path ") {
            let proc_tag = entry
                .split_once(". [")
                .and_then(|(_, r)| r.split_once("] ").map(|(p, _)| p))
                .unwrap_or("app");
            let start = i;
            while i < history.len() {
                let e = &history[i];
                let r = e.split_once("] ").map(|(_, rest)| rest).unwrap_or(e);
                let p = e
                    .split_once(". [")
                    .and_then(|(_, rest)| rest.split_once("] ").map(|(p, _)| p))
                    .unwrap_or("app");
                if p == proc_tag && (r.starts_with("drag ") || r.starts_with("drag_path ")) {
                    i += 1;
                } else {
                    break;
                }
            }
            let count = i - start;
            if count >= 3 {
                lines.push(format!(
                    "{}-{}. [{proc_tag}] {count} strokes drawn",
                    start + 1,
                    i
                ));
                continue;
            }
            for item in &history[start..i] {
                lines.push(item.clone());
            }
            continue;
        }
        lines.push(entry.clone());
        i += 1;
    }
    if lines.len() <= MAX_VISIBLE_LINES {
        return lines.join("\n");
    }
    let head_keep = 2;
    let tail_keep = MAX_VISIBLE_LINES - head_keep - 1;
    let tail_start = lines.len() - tail_keep;
    let mut out = Vec::with_capacity(MAX_VISIBLE_LINES + 1);
    out.extend_from_slice(&lines[..head_keep]);
    out.push(format!(
        "(earlier steps omitted: {} entries)",
        tail_start - head_keep
    ));
    out.extend_from_slice(&lines[tail_start..]);
    out.join("\n")
}

fn is_repeat_exempt(cmd: &crate::ActionCommand) -> bool {
    match cmd {
        crate::ActionCommand::Scroll { .. }
        | crate::ActionCommand::Wait { .. }
        | crate::ActionCommand::SetVolume { .. }
        | crate::ActionCommand::MediaKey {
            action: crate::MediaAction::Next | crate::MediaAction::Prev,
        } => true,
        crate::ActionCommand::Press { combo } => {
            let tokens = canonical_press_combo(combo);
            let single = matches!(
                tokens.as_slice(),
                [k] if matches!(
                    k.as_str(),
                    "up" | "down"
                        | "left"
                        | "right"
                        | "tab"
                        | "pgup"
                        | "pageup"
                        | "pgdn"
                        | "pagedown"
                        | "home"
                        | "end"
                        | "backspace"
                        | "volume_up"
                        | "volume_down"
                )
            );
            let chord = matches!(
                tokens.as_slice(),
                [a, b] if (a == "shift" && b == "tab")
                    || (a == "ctrl"
                        && matches!(b.as_str(), "z" | "y" | "=" | "+" | "plus" | "-" | "minus"))
            );
            single || chord
        }
        _ => false,
    }
}

fn is_independent_batch_cmd(cmd: &crate::ActionCommand) -> bool {
    use crate::ActionCommand::*;
    let independent = match cmd {
        LaunchApp { target } => !target.contains(['/', '\\', ':']),
        OpenUrl { .. } | MediaKey { .. } | SetVolume { .. } | ToggleMute => true,
        _ => false,
    };
    independent && SafetyGate.evaluate(AgentMode::Drive, cmd) == SafetyDecision::Allow
}

fn is_expect_command(cmd: &crate::ActionCommand) -> bool {
    matches!(
        cmd,
        crate::ActionCommand::ExpectWindow { .. }
            | crate::ActionCommand::ExpectText { .. }
            | crate::ActionCommand::ExpectGone { .. }
            | crate::ActionCommand::ExpectChange { .. }
    )
}

// Preflight the entire response before accepting any tail actions. A command
// requiring fresh focus, a higher risk tier or malformed output ends batching.
fn parse_plan(output: &str, remaining: usize) -> Result<Vec<(&str, crate::ActionCommand)>, String> {
    use crate::ActionCommand::*;
    let mut lines = output
        .trim()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty());
    let first = lines.next().unwrap_or_default();
    let mut actions = vec![(first, parse_action_line(first).map_err(|e| e.to_string())?)];
    if remaining <= 1 || lines.clone().next().is_none() {
        return Ok(actions);
    }
    // Allow any single action to be followed by 1-2 local `expect_*` assertions
    // and an optional trailing `done` (verified locally without an extra LLM turn).
    let tail_lines: Vec<&str> = lines.clone().collect();
    if tail_lines.len() <= 3
        && tail_lines
            .first()
            .and_then(|l| parse_action_line(l).ok())
            .is_some_and(|c| is_expect_command(&c))
    {
        let mut valid_tail = Vec::new();
        let mut saw_done = false;
        let mut ok = true;
        for l in &tail_lines {
            let Ok(cmd) = parse_action_line(l) else {
                ok = false;
                break;
            };
            if saw_done {
                ok = false;
                break;
            }
            if is_expect_command(&cmd) {
                valid_tail.push((*l, cmd));
            } else if matches!(cmd, Done { .. }) {
                saw_done = true;
                valid_tail.push((*l, cmd));
            } else {
                ok = false;
                break;
            }
        }
        if ok && !valid_tail.is_empty() {
            actions.extend(valid_tail);
            actions.truncate(remaining.max(2));
            return Ok(actions);
        }
    }

    let first_is_drag = is_drag_command(&actions[0].1)
        && SafetyGate.evaluate(AgentMode::Drive, &actions[0].1) == SafetyDecision::Allow;
    let first_is_setup_then_drag = is_tool_setup_click(&actions[0].1)
        && tail_lines.iter().take(2).any(|l| {
            parse_action_line(l).is_ok_and(|c| {
                is_drag_command(&c)
                    && SafetyGate.evaluate(AgentMode::Drive, &c) == SafetyDecision::Allow
            })
        });
    if first_is_drag || first_is_setup_then_drag {
        let mut strokes = usize::from(first_is_drag);
        let mut setup_clicks = usize::from(first_is_setup_then_drag);
        for line in lines {
            let Ok(cmd) = parse_action_line(line) else {
                // Keep the valid prefix on a malformed trailing stroke.
                break;
            };
            if actions
                .iter()
                .any(|(_, prev)| same_action_command(prev, &cmd))
            {
                break;
            }
            if strokes == 0 && setup_clicks < 2 && is_tool_setup_click(&cmd) {
                setup_clicks += 1;
                actions.push((line, cmd));
            } else if is_drag_command(&cmd)
                && SafetyGate.evaluate(AgentMode::Drive, &cmd) == SafetyDecision::Allow
                && strokes < MAX_DRAG_BATCH
            {
                strokes += 1;
                actions.push((line, cmd));
            } else if strokes > 0 && matches!(cmd, Look { .. }) {
                actions.push((line, cmd));
                break;
            } else {
                break;
            }
        }
        actions.truncate(remaining.min(MAX_DRAG_BATCH + 3));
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
    pub failed_attempts: Vec<String>,
    pub excluded_rects: Vec<[i32; 4]>,
    pub last_fg_hwnd: Option<isize>,
    pub last_step_timing: Option<StepTiming>,
    pub vision_requested: bool,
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

    fn same_command_entry(prev_entry: &str, line: &str, cmd: &crate::ActionCommand) -> bool {
        let prev_raw = Self::raw_step_line(prev_entry);
        prev_raw == line
            || parse_action_line(prev_raw)
                .ok()
                .is_some_and(|prev| same_action_command(&prev, cmd))
    }

    async fn check_repeat_guard(
        &mut self,
        line: &str,
        cmd: &crate::ActionCommand,
        window_changed: bool,
        frame_changed: bool,
        has_frame: bool,
    ) -> RepeatDecision {
        let is_exact_repeat = self
            .step_history
            .last()
            .is_some_and(|prev| Self::same_command_entry(prev, line, cmd));
        let n = self.step_history.len();
        let dead_end = n >= 2
            && !is_exact_repeat
            && !window_changed
            && (!has_frame || !frame_changed)
            && Self::same_command_entry(&self.step_history[n - 2], line, cmd);
        if dead_end {
            self.remember_failure(line);
        }
        if self.failed_attempts.iter().any(|prev| {
            parse_action_line(prev)
                .ok()
                .is_some_and(|p| same_action_command(&p, cmd))
        }) {
            self.push_feedback(format!(
                "Already failed: `{line}`. Choose a different approach."
            ));
            let _ = self
                .events
                .send(AgentEvent::Status(format!(
                    "Stopped: avoided repeating `{line}`"
                )))
                .await;
            return RepeatDecision::Stop;
        }

        if is_exact_repeat && (!frame_changed || !is_repeat_exempt(cmd)) {
            self.repeat_streak += 1;
            let max_repeats = if !frame_changed { 3 } else { 2 };
            if self.repeat_streak >= max_repeats {
                let msg = if !frame_changed {
                    format!("Stopped: stuck repeating `{line}` with no screen change")
                } else {
                    format!("Stopped: avoided repeating `{line}` multiple times in a row")
                };
                self.push_feedback(format!(
                    "Repeated `{line}` without progress. Choose a different action or ask the user."
                ));
                let _ = self.events.send(AgentEvent::Status(msg)).await;
                return RepeatDecision::Stop;
            }
            self.push_feedback(if !frame_changed {
                format!(
                    "Command `{line}` repeated with no visible screen change ({}/{max_repeats}). Try a different action.",
                    self.repeat_streak
                )
            } else if matches!(cmd, crate::ActionCommand::Look { .. }) || is_expect_command(cmd) {
                format!(
                    "Check `{line}` already ran in the previous step. Do not repeat it; act on the current screen or emit done."
                )
            } else {
                format!(
                    "Command `{line}` already ran in the previous step. Do not repeat it (e.g. avoid duplicate Enter/downloads/toggles); verify state or emit done."
                )
            });
            let _ = self
                .events
                .send(AgentEvent::Status(format!(
                    "Warning: `{line}` repeated ({}/{max_repeats})",
                    self.repeat_streak
                )))
                .await;
            return RepeatDecision::SkipAndReplan;
        }

        self.repeat_streak = 0;
        RepeatDecision::Allow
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

    fn goal_requires_vision(goal: &str) -> bool {
        let lower = goal.to_ascii_lowercase();
        [
            "describe",
            "what's on",
            "what is on",
            "screenshot",
            "image",
            "picture",
            "photo",
            "video",
            "chart",
            "graph",
            "canvas",
            "draw",
            "paint",
            "sketch",
            "whiteboard",
            "figma",
            "excalidraw",
            "diagram",
            "design",
            "layout",
            "plot",
            "color",
            "colour",
            "map",
            "icon",
            "look at",
            "see what",
            "read this",
            "summarize",
            "summarise",
        ]
        .iter()
        .any(|kw| lower.contains(kw))
    }

    fn format_open_window(w: &crate::WindowInfo) -> String {
        let width = (w.bounds[2] - w.bounds[0]).max(0);
        let height = (w.bounds[3] - w.bounds[1]).max(0);
        if w.is_foreground {
            let cx = (w.bounds[0] + w.bounds[2]) / 2;
            let cy = (w.bounds[1] + w.bounds[3]) / 2;
            format!(
                "- [{}] \"{}\" ({}x{} at {},{}..{},{}, center {},{}) [FOREGROUND]",
                w.process_name,
                w.title,
                width,
                height,
                w.bounds[0],
                w.bounds[1],
                w.bounds[2],
                w.bounds[3],
                cx,
                cy
            )
        } else {
            format!(
                "- [{}] \"{}\" ({}x{})",
                w.process_name, w.title, width, height
            )
        }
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
                | crate::ActionCommand::Drag { .. }
                | crate::ActionCommand::DragPath { .. }
                | crate::ActionCommand::Scroll { .. }
                | crate::ActionCommand::LaunchApp { .. }
                | crate::ActionCommand::FocusWindow { .. }
                | crate::ActionCommand::CloseWindow { .. }
                | crate::ActionCommand::OpenUrl { .. }
                | crate::ActionCommand::WindowSnap { .. }
        )
    }

    fn protected_layout(
        &self,
        windows: &[crate::WindowInfo],
    ) -> Vec<(isize, [i32; 4], bool, bool)> {
        windows
            .iter()
            .filter_map(|w| {
                let excluded = self.excludes(w);
                (w.is_foreground || excluded).then_some((
                    w.hwnd,
                    w.bounds,
                    w.is_foreground,
                    excluded,
                ))
            })
            .collect()
    }

    fn excludes(&self, w: &crate::WindowInfo) -> bool {
        self.excluded_rects.contains(&w.bounds)
            || self.screen.excluded_apps().iter().any(|app| {
                let key = app.trim().to_ascii_lowercase();
                !key.is_empty()
                    && (w.title.to_ascii_lowercase().contains(&key)
                        || w.process_name.to_ascii_lowercase().contains(&key))
            })
    }

    fn verify_goal_done(&self, goal: &str) -> bool {
        let mut words = goal.split_whitespace().map(str::to_ascii_lowercase);
        let verb = words.find(|word| {
            !matches!(
                word.as_str(),
                "please" | "can" | "could" | "would" | "you" | "kindly"
            )
        });
        let imperative = matches!(
            verb.as_deref(),
            Some(
                "open"
                    | "launch"
                    | "click"
                    | "type"
                    | "press"
                    | "write"
                    | "save"
                    | "send"
                    | "close"
                    | "start"
                    | "stop"
                    | "play"
                    | "pause"
                    | "create"
                    | "move"
                    | "drag"
                    | "draw"
                    | "delete"
                    | "set"
                    | "search"
                    | "download"
                    | "install"
                    | "run"
                    | "switch"
                    | "scroll"
                    | "copy"
                    | "paste"
                    | "submit"
                    | "fill"
                    | "turn"
                    | "mute"
                    | "change"
            )
        );
        self.consecutive_errors == 0
            && (!imperative || !self.step_history.is_empty() || self.mode == AgentMode::Guide)
    }

    fn remember_failure(&mut self, line: &str) {
        if self.failed_attempts.len() >= 8 {
            self.failed_attempts.remove(0);
        }
        self.failed_attempts.push(line.to_owned());
    }

    fn is_fatal_exec_error(err: &str) -> bool {
        let lower = err.to_ascii_lowercase();
        lower.contains("cancel")
            || lower.contains("abort")
            || lower.contains("kill")
            || lower.contains("takeover")
    }

    pub fn set_excluded_rects(&mut self, rects: Vec<[i32; 4]>) {
        self.excluded_rects = rects;
        self.screen.set_excluded_rects(self.excluded_rects.clone());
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

    async fn plan_with_abort(
        &self,
        goal: &str,
        frame: Option<&CapturedFrame>,
        ui_summary: &str,
    ) -> Result<Option<String>, String> {
        let fut = self.planner.plan_next_line(goal, frame, ui_summary);
        tokio::pin!(fut);
        loop {
            if self.abort_flag.load(Ordering::SeqCst) {
                return Ok(None);
            }
            tokio::select! {
                res = &mut fut => return res.map(Some),
                _ = tokio::time::sleep(std::time::Duration::from_millis(25)) => {}
            }
        }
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
        self.run_step_with_context(goal, remaining, |_| None).await
    }

    /// Resolve notes only against this turn's verified, permitted foreground.
    pub async fn run_step_with_context(
        &mut self,
        goal: &str,
        remaining: usize,
        context: impl FnOnce(&str) -> Option<String> + Send,
    ) -> Result<bool, String> {
        let prev_elements = std::mem::take(&mut self.cached_elements);
        if self.stop_if_aborted().await || remaining == 0 {
            return Ok(false);
        }

        self.last_step_timing = None;

        let start = Instant::now();
        let mut uia_ms = 0u64;
        let mut capture_ms = 0u64;
        let mut windows = Vec::new();
        let mut masks = Vec::new();
        let mut fresh = Vec::new();
        let mut fg_snapshot = None;
        let mut frame = None;
        let mut need_frame = false;
        let strict = self.screen.requires_privacy_preflight();

        for capture_attempt in 0..2 {
            let phase_start = Instant::now();
            windows = self.uia.list_windows().await?;
            if strict && !windows.iter().any(|w| w.is_foreground) {
                if capture_attempt == 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                    continue;
                }
                if let Some(fg) = self.uia.foreground_window().await? {
                    if self.excludes(&fg) {
                        return Err("Foreground app excluded from capture".into());
                    }
                    if fg.title.is_empty()
                        && fg.process_name.is_empty()
                        && !self.screen.excluded_apps().is_empty()
                    {
                        return Err(
                            "Cannot verify untitled or elevated foreground window against excluded apps"
                                .into(),
                        );
                    }
                    if fg.title == "Program Manager" && self.screen.private_capture() {
                        return Err(
                            "Desktop is focused; switch to an app window for private capture"
                                .into(),
                        );
                    }
                    windows.push(fg);
                } else {
                    return Err("Cannot verify foreground window for private capture".into());
                }
            }
            masks = self.excluded_rects.clone();
            for w in windows.iter().filter(|w| self.excludes(w)) {
                if w.is_foreground {
                    return Err("Foreground app excluded from capture".into());
                }
                masks.push(w.bounds);
            }
            fresh = tokio::time::timeout(
                std::time::Duration::from_millis(2800),
                self.uia.snapshot_foreground(),
            )
            .await
            .map_err(|_| "Privacy check timed out")?
            .map_err(|e| format!("Cannot verify password fields: {e}"))?;
            let mut passwords = Vec::new();
            for el in fresh.iter_mut().filter(|e| e.is_password) {
                if el.bounds[0] >= el.bounds[2] || el.bounds[1] >= el.bounds[3] {
                    return Err("Cannot determine password field bounds".into());
                }
                passwords.push(el.bounds);
                el.name = "[REDACTED]".into();
            }
            let before = strict.then(|| self.protected_layout(&windows));
            fg_snapshot = windows
                .iter()
                .find(|w| w.is_foreground)
                .map(|w| (w.hwnd, w.process_name.clone(), w.title.trim().to_string()));
            windows.retain(|w| {
                !w.title.is_empty()
                    && !self.excludes(w)
                    && (!self.screen.private_capture() || w.is_foreground)
            });
            self.screen.set_excluded_rects(masks.clone());
            self.screen.set_password_rects(passwords);
            uia_ms += phase_start.elapsed().as_millis() as u64;
            let uia_rich = ranked_controls(&fresh).count() >= 4;
            need_frame = !self.planner.supports_text_first()
                || self.vision_requested
                || Self::goal_requires_vision(goal)
                || !uia_rich
                || self.stalled_actions > 0
                || self.consecutive_errors > 0
                || self.repeat_streak > 0
                || self.last_mutating_no_change;
            let cap_start = Instant::now();
            frame = if need_frame {
                self.screen.next_frame().await?
            } else {
                None
            };
            capture_ms += cap_start.elapsed().as_millis() as u64;
            if frame.is_some() {
                self.vision_requested = false;
            }

            if let Some(ref f) = frame
                && f.secure_desktop_active
            {
                break;
            }

            if let Some(before) = before
                && frame.is_some()
            {
                let check = Instant::now();
                let after = self.uia.list_windows().await?;
                uia_ms += check.elapsed().as_millis() as u64;
                if self.protected_layout(&after) != before {
                    if capture_attempt == 0 {
                        // A transient focus/resize flicker occurred (e.g. launching an app);
                        // re-run the full privacy preflight + capture once cleanly.
                        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                        continue;
                    }
                    return Err("Protected window layout changed during capture".into());
                }
            }
            break;
        }
        let _ = start;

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

        let cur_hwnd = fg_snapshot.as_ref().map(|(h, _, _)| *h).filter(|&h| h != 0);
        let fg_proc = fg_snapshot
            .as_ref()
            .map(|(_, p, _)| p.as_str())
            .filter(|p| !p.trim().is_empty())
            .unwrap_or("desktop");

        let window_changed = self.last_fg_hwnd.zip(cur_hwnd).is_some_and(|(a, b)| a != b);
        if cur_hwnd.is_some() {
            self.last_fg_hwnd = cur_hwnd;
        }
        let note = context(
            fg_snapshot
                .as_ref()
                .map(|(_, _, t)| t.as_str())
                .unwrap_or_default(),
        );
        let contextual = note.map(|note| format!("{goal}\n\n{note}"));
        let goal = contextual.as_deref().unwrap_or(goal);
        let elements = &fresh;
        if let Some(ref f) = frame {
            self.last_frame_hash = Some(Self::pack_frame_signature(
                cur_hwnd,
                elements,
                f.jpeg_bytes.len(),
            ));
        } else if !need_frame {
            self.last_frame_hash = Some(Self::pack_frame_signature(cur_hwnd, elements, 0));
        }
        let signature_changed = self
            .prev_frame_hash
            .zip(self.last_frame_hash)
            .map(|(a, b)| Self::frame_signature_changed(a, b))
            .unwrap_or(true);
        let uia_changed = self
            .prev_frame_hash
            .zip(self.last_frame_hash)
            .is_some_and(|(a, b)| (a >> 32) != (b >> 32));
        let pixels = self.screen.take_progress();
        let frame_changed = window_changed
            || pixels
                .map(|p| p || uia_changed)
                .unwrap_or(signature_changed);
        if window_changed
            || uia_changed
            || (frame.is_some() && self.prev_frame_hash.is_some() && frame_changed)
        {
            self.failed_attempts.clear();
        }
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
        // prioritizing newly-appeared and content-area interactive elements.
        let ui_section = {
            let prev_keys: HashSet<(&str, &str)> = if !window_changed && !prev_elements.is_empty() {
                prev_elements
                    .iter()
                    .filter(|e| !e.name.trim().is_empty() || e.control_type == "Edit")
                    .map(|e| (e.control_type.as_str(), e.name.as_str()))
                    .collect()
            } else {
                HashSet::new()
            };
            let ranked = ranked_controls_with_prev(elements, &prev_keys);
            let shown_ids: HashSet<usize> = ranked.iter().map(|(idx, _, _)| *idx).collect();
            let ui_list = ranked
                .into_iter()
                .map(|(idx, e, is_new)| {
                    let line = uia_diff::format_element_line(idx + 1, e);
                    if is_new {
                        format!("[NEW] {line}")
                    } else {
                        line
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");

            if ui_list.is_empty() {
                None
            } else {
                let mut block = format!("<foreground_elements>\n{ui_list}\n</foreground_elements>");
                let more = more_control_names(elements, &shown_ids);
                if !more.is_empty() {
                    block.push_str(&format!(
                        "\n<more_controls>{}</more_controls>",
                        more.join(", ")
                    ));
                }
                Some(block)
            }
        };

        if pixels == Some(false) && !window_changed {
            self.push_feedback("No pixel change at the last target. Verify the intended control before acting again.");
        }
        let win_list = windows
            .iter()
            .take(16)
            .map(Self::format_open_window)
            .collect::<Vec<_>>()
            .join("\n");

        let mut sections = Vec::new();
        if !self.step_history.is_empty() {
            let rendered_steps = render_recent_steps(&self.step_history);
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
        if let Some(rx) = self
            .planner
            .start_plan_stream(goal, frame.as_ref(), &ui_summary)
        {
            self.cached_elements = fresh;
            return self
                .run_streaming_plan_lines(
                    rx,
                    goal,
                    frame.as_ref(),
                    &ui_summary,
                    remaining,
                    fg_proc,
                    &masks,
                    window_changed,
                    frame_changed,
                    capture_ms,
                    uia_ms,
                    llm_start,
                )
                .await;
        }
        let Some(mut line) = self
            .plan_with_abort(goal, frame.as_ref(), &ui_summary)
            .await?
        else {
            let _ = self
                .events
                .send(AgentEvent::Aborted("Aborted during planning".into()))
                .await;
            return Ok(false);
        };
        self.cached_elements = fresh;

        let actions = match parse_plan(&line, remaining) {
            Ok(plan) => plan,
            Err(parse_err) => {
                let retry_summary = format!(
                    "{ui_summary}\n\n[Syntax error in previous output `{line}`: {parse_err}. Emit ONE valid command line. For drag_path resend 2-64 complete x,y pairs, check the final y and use normalized n for intentional canvas edges.]"
                );
                let Some(retry_line) = self
                    .plan_with_abort(goal, frame.as_ref(), &retry_summary)
                    .await?
                else {
                    let _ = self
                        .events
                        .send(AgentEvent::Aborted("Aborted during planning".into()))
                        .await;
                    return Ok(false);
                };
                line = retry_line;
                if parse_plan(&line, 1).is_err() && self.planner.has_smart_fallback() {
                    self.planner.set_recovery(true);
                    let Some(fallback_line) = self
                        .plan_with_abort(goal, frame.as_ref(), &retry_summary)
                        .await?
                    else {
                        let _ = self
                            .events
                            .send(AgentEvent::Aborted("Aborted during planning".into()))
                            .await;
                        return Ok(false);
                    };
                    line = fallback_line;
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

        let _batching = actions.len() > 1;
        let mut changed_context = false;
        let mut total_exec = std::time::Duration::ZERO;
        for (text, cmd) in actions {
            if self.stop_if_aborted().await {
                return Ok(false);
            }
            let line = text.to_owned();
            match self
                .check_repeat_guard(&line, &cmd, window_changed, frame_changed, frame.is_some())
                .await
            {
                RepeatDecision::Allow => {}
                RepeatDecision::SkipAndReplan => return Ok(true),
                RepeatDecision::Stop => return Ok(false),
            }

            let mut decision = self.gate.evaluate_with_exclusions(
                self.mode,
                crate::safety::active_permission_mode(),
                &cmd,
                &masks,
            );
            if decision == SafetyDecision::Allow {
                let matched_el = match &cmd {
                    crate::ActionCommand::ClickElement { id } => {
                        id.checked_sub(1).and_then(|i| self.cached_elements.get(i))
                    }
                    crate::ActionCommand::Click { x, y }
                    | crate::ActionCommand::DoubleClick { x, y } => {
                        self.cached_elements.iter().find(|el| {
                            *x >= el.bounds[0]
                                && *x <= el.bounds[2]
                                && *y >= el.bounds[1]
                                && *y <= el.bounds[3]
                                && matches!(
                                    el.control_type.to_ascii_lowercase().as_str(),
                                    "button" | "hyperlink" | "menuitem" | "splitbutton"
                                )
                                && crate::safety::is_irreversible_control(&el.name)
                        })
                    }
                    _ => None,
                };
                if let Some(el) = matched_el
                    && matches!(
                        el.control_type.to_ascii_lowercase().as_str(),
                        "button" | "hyperlink" | "menuitem" | "splitbutton"
                    )
                    && crate::safety::is_irreversible_control(&el.name)
                {
                    decision = SafetyDecision::RequireConfirm {
                        tier: crate::RiskTier::Tier3Critical,
                        reason: format!("Irreversible action control: {}", el.name),
                    };
                }
            }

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
                        if !self.verify_goal_done(goal) {
                            self.push_feedback("Completion unverified. Perform the requested action or ask for clarification.");
                            let _ = self.events.send(AgentEvent::Status("Deferred done: no successful action since the last error or request".into())).await;
                            return Ok(true);
                        }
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
                    if let crate::ActionCommand::Look { reason } = &cmd {
                        if frame.is_some() && !changed_context {
                            self.push_feedback(
                                "Screenshot already attached; emit an action or done.",
                            );
                        } else {
                            if frame.is_none() {
                                self.vision_requested = true;
                            }
                            let status = if reason.is_empty() {
                                "Look: capturing screenshot".to_string()
                            } else {
                                format!("Look: {reason}")
                            };
                            let _ = self.events.send(AgentEvent::Status(status)).await;
                        }
                        return Ok(true);
                    }
                    if is_expect_command(&cmd) {
                        let exec_start = Instant::now();
                        let check_res = self.verify_expect_command(&cmd).await;
                        total_exec += exec_start.elapsed();
                        let exec_ms = total_exec.as_millis() as u64;
                        self.last_step_timing = Some(StepTiming {
                            capture_ms,
                            uia_ms,
                            llm_ms,
                            exec_ms,
                        });
                        match check_res {
                            Ok(()) => {
                                self.consecutive_errors = 0;
                                self.stalled_actions = 0;
                                self.last_mutating_no_change = false;
                                let step_num = self.step_history.len() + 1;
                                self.step_history
                                    .push(format!("{step_num}. [{fg_proc}] {line}"));
                                let _ = self.events.send(AgentEvent::ExecutedAction { line }).await;
                                continue;
                            }
                            Err(reason) => {
                                if Self::is_fatal_exec_error(&reason)
                                    || self.abort_flag.load(Ordering::SeqCst)
                                {
                                    return Err(reason);
                                }
                                self.push_feedback(format!("Assertion failed: {reason}"));
                                let _ = self
                                    .events
                                    .send(AgentEvent::Status(format!("Check failed: {reason}")))
                                    .await;
                                return Ok(true);
                            }
                        }
                    }
                    if self.stop_if_aborted().await {
                        return Ok(false);
                    }
                    let mutating = Self::is_mutating_command(&cmd);
                    let focus_may_change = matches!(
                        cmd,
                        crate::ActionCommand::LaunchApp { .. }
                            | crate::ActionCommand::OpenUrl { .. }
                            | crate::ActionCommand::FocusWindow { .. }
                            | crate::ActionCommand::CloseWindow { .. }
                            | crate::ActionCommand::WindowSnap { .. }
                    );
                    let hash_before_exec = self.last_frame_hash;
                    let exec_start = Instant::now();
                    let exec_res = self
                        .execute_command(&cmd, &self.cached_elements, &masks)
                        .await;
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
                        self.remember_failure(&line);
                        self.consecutive_errors += 1;
                        if self.consecutive_errors >= 3 {
                            return Err(e);
                        }
                        self.push_feedback(format!("Previous command failed: {e}"));
                        let _ = self.events.send(AgentEvent::Error(e)).await;
                        return Ok(true);
                    }
                    if mutating {
                        let bounds = self.command_progress_bounds(&cmd);
                        self.screen.watch_progress(bounds);
                    }
                    self.consecutive_errors = 0;
                    let fg_proc = if changed_context && focus_may_change {
                        "system"
                    } else {
                        fg_proc
                    };
                    changed_context |= mutating;
                    self.prev_frame_hash = if changed_context {
                        hash_before_exec
                    } else {
                        None
                    };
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

    fn command_progress_bounds(&self, cmd: &crate::ActionCommand) -> Option<[i32; 4]> {
        use crate::ActionCommand::*;
        let pad_bbox = |points: &[(i32, i32)]| -> Option<[i32; 4]> {
            let &(first_x, first_y) = points.first()?;
            let (mut min_x, mut min_y, mut max_x, mut max_y) = (first_x, first_y, first_x, first_y);
            for &(x, y) in &points[1..] {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
            Some([
                min_x.saturating_sub(32),
                min_y.saturating_sub(32),
                max_x.saturating_add(32),
                max_y.saturating_add(32),
            ])
        };
        match cmd {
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
            Drag { x1, y1, x2, y2 } => pad_bbox(&[(*x1, *y1), (*x2, *y2)]),
            DragPath { points } => pad_bbox(points),
            _ => None,
        }
    }

    fn point_in_rects(x: i32, y: i32, rects: &[[i32; 4]]) -> bool {
        rects
            .iter()
            .any(|r| x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3])
    }

    fn title_matches_excluded(&self, title: &str) -> bool {
        let lower = title.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return false;
        }
        self.screen.excluded_apps().iter().any(|app| {
            let key = app.trim().to_ascii_lowercase();
            !key.is_empty() && lower.contains(&key)
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_streaming_plan_lines(
        &mut self,
        mut rx: mpsc::Receiver<Result<String, String>>,
        goal: &str,
        frame: Option<&CapturedFrame>,
        ui_summary: &str,
        remaining: usize,
        fg_proc: &str,
        masks: &[[i32; 4]],
        window_changed: bool,
        frame_changed: bool,
        capture_ms: u64,
        uia_ms: u64,
        llm_start: Instant,
    ) -> Result<bool, String> {
        let mut executed = 0usize;
        let mut seen_cmds: Vec<crate::ActionCommand> = Vec::new();
        let mut first_was_independent = false;
        let mut first_was_drag = false;
        let mut first_was_setup = false;
        let mut strokes = 0usize;
        let mut setup_clicks = 0usize;
        let mut batch_bounds: Option<Option<[i32; 4]>> = None;
        let mut saw_expect_passed = false;
        let mut changed_context = false;
        let mut total_exec = std::time::Duration::ZERO;
        let mut llm_ms = 0u64;

        loop {
            let next_item = loop {
                if self.abort_flag.load(Ordering::SeqCst) {
                    let _ = self.injector.release_all_modifiers().await;
                    let _ = self
                        .events
                        .send(AgentEvent::Aborted("Aborted during planning".into()))
                        .await;
                    return Ok(false);
                }
                tokio::select! {
                    biased;
                    maybe = rx.recv() => break maybe,
                    _ = tokio::time::sleep(std::time::Duration::from_millis(25)) => {}
                }
            };

            let Some(item) = next_item else {
                if executed == 0 {
                    return Err("planner returned empty output".into());
                }
                return Ok(true);
            };
            let line = match item {
                Ok(l) => l,
                Err(err) => {
                    if executed == 0 {
                        return Err(err);
                    }
                    return Ok(true);
                }
            };

            if executed == 0 {
                llm_ms = llm_start.elapsed().as_millis() as u64;
                self.last_step_timing = Some(StepTiming {
                    capture_ms,
                    uia_ms,
                    llm_ms,
                    exec_ms: 0,
                });
            }

            let cmd = match parse_action_line(&line) {
                Ok(c) => c,
                Err(parse_err) => {
                    if executed > 0 {
                        self.push_feedback(format!("Skipped invalid stroke or command: {parse_err}. Recheck the canvas and resend only missing complete x,y pairs."));
                        return Ok(true);
                    }
                    drop(rx);
                    let retry_summary = format!(
                        "{ui_summary}\n\n[Syntax error in previous output `{line}`: {parse_err}. Emit ONE valid command line. For drag_path resend 2-64 complete x,y pairs, check the final y and use normalized n for intentional canvas edges.]"
                    );
                    let Some(mut retry_line) =
                        self.plan_with_abort(goal, frame, &retry_summary).await?
                    else {
                        let _ = self
                            .events
                            .send(AgentEvent::Aborted("Aborted during planning".into()))
                            .await;
                        return Ok(false);
                    };
                    if parse_action_line(&retry_line).is_err() && self.planner.has_smart_fallback()
                    {
                        self.planner.set_recovery(true);
                        let Some(fb) = self.plan_with_abort(goal, frame, &retry_summary).await?
                        else {
                            let _ = self
                                .events
                                .send(AgentEvent::Aborted("Aborted during planning".into()))
                                .await;
                            return Ok(false);
                        };
                        retry_line = fb;
                    }
                    let retry_cmd = parse_action_line(&retry_line).map_err(|e| e.to_string())?;
                    let outcome = self
                        .execute_single_streamed_cmd(
                            goal,
                            frame,
                            retry_line,
                            retry_cmd,
                            fg_proc,
                            masks,
                            window_changed,
                            frame_changed,
                            capture_ms,
                            uia_ms,
                            llm_start.elapsed().as_millis() as u64,
                            &mut total_exec,
                            &mut changed_context,
                            false,
                        )
                        .await?;
                    return Ok(!matches!(outcome, StreamOutcome::Stop));
                }
            };

            if executed > 0 {
                let allow_setup_click = first_was_setup
                    && strokes == 0
                    && setup_clicks < 2
                    && is_tool_setup_click(&cmd);
                let drag_tail = (first_was_drag || first_was_setup)
                    && strokes < MAX_DRAG_BATCH
                    && (is_drag_command(&cmd)
                        || (strokes > 0 && matches!(cmd, crate::ActionCommand::Look { .. })));
                let allowed_tail = !seen_cmds.iter().any(|prev| same_action_command(prev, &cmd))
                    && (allow_setup_click
                        || drag_tail
                        || (executed < remaining.min(4)
                            && (is_expect_command(&cmd)
                                || (saw_expect_passed
                                    && matches!(cmd, crate::ActionCommand::Done { .. }))
                                || (first_was_independent
                                    && executed < 3
                                    && is_independent_batch_cmd(&cmd)))));
                if !allowed_tail {
                    return Ok(true);
                }
                if allow_setup_click {
                    setup_clicks += 1;
                } else if is_drag_command(&cmd) {
                    strokes += 1;
                }
            } else {
                first_was_independent = is_independent_batch_cmd(&cmd);
                first_was_drag = is_drag_command(&cmd);
                first_was_setup = is_tool_setup_click(&cmd);
                strokes = usize::from(first_was_drag);
                setup_clicks = usize::from(first_was_setup);
            }

            if Self::is_mutating_command(&cmd) {
                batch_bounds =
                    union_progress_bounds(batch_bounds, self.command_progress_bounds(&cmd));
            }
            seen_cmds.push(cmd.clone());
            let outcome = self
                .execute_single_streamed_cmd(
                    goal,
                    frame,
                    line,
                    cmd,
                    fg_proc,
                    masks,
                    window_changed,
                    frame_changed,
                    capture_ms,
                    uia_ms,
                    llm_ms,
                    &mut total_exec,
                    &mut changed_context,
                    executed > 0,
                )
                .await?;
            if let Some(bounds) = batch_bounds {
                self.screen.watch_progress(bounds);
            }
            match outcome {
                StreamOutcome::Stop => return Ok(false),
                StreamOutcome::BreakAndReplan => return Ok(true),
                StreamOutcome::ExpectPassed => {
                    executed += 1;
                    saw_expect_passed = true;
                }
                StreamOutcome::Continue => {
                    executed += 1;
                }
            }
            if executed >= remaining {
                return Ok(true);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn execute_single_streamed_cmd(
        &mut self,
        goal: &str,
        frame: Option<&CapturedFrame>,
        line: String,
        cmd: crate::ActionCommand,
        fg_proc: &str,
        masks: &[[i32; 4]],
        window_changed: bool,
        frame_changed: bool,
        capture_ms: u64,
        uia_ms: u64,
        llm_ms: u64,
        total_exec: &mut std::time::Duration,
        changed_context: &mut bool,
        batching: bool,
    ) -> Result<StreamOutcome, String> {
        if self.stop_if_aborted().await {
            return Ok(StreamOutcome::Stop);
        }
        match self
            .check_repeat_guard(&line, &cmd, window_changed, frame_changed, frame.is_some())
            .await
        {
            RepeatDecision::Allow => {}
            RepeatDecision::SkipAndReplan => return Ok(StreamOutcome::BreakAndReplan),
            RepeatDecision::Stop => return Ok(StreamOutcome::Stop),
        }

        let mut decision = self.gate.evaluate_with_exclusions(
            self.mode,
            crate::safety::active_permission_mode(),
            &cmd,
            masks,
        );
        if decision == SafetyDecision::Allow {
            let matched_el = match &cmd {
                crate::ActionCommand::ClickElement { id } => {
                    id.checked_sub(1).and_then(|i| self.cached_elements.get(i))
                }
                crate::ActionCommand::Click { x, y }
                | crate::ActionCommand::DoubleClick { x, y } => {
                    self.cached_elements.iter().find(|el| {
                        *x >= el.bounds[0]
                            && *x <= el.bounds[2]
                            && *y >= el.bounds[1]
                            && *y <= el.bounds[3]
                            && matches!(
                                el.control_type.to_ascii_lowercase().as_str(),
                                "button" | "hyperlink" | "menuitem" | "splitbutton"
                            )
                            && crate::safety::is_irreversible_control(&el.name)
                    })
                }
                _ => None,
            };
            if let Some(el) = matched_el
                && matches!(
                    el.control_type.to_ascii_lowercase().as_str(),
                    "button" | "hyperlink" | "menuitem" | "splitbutton"
                )
                && crate::safety::is_irreversible_control(&el.name)
            {
                decision = SafetyDecision::RequireConfirm {
                    tier: crate::RiskTier::Tier3Critical,
                    reason: format!("Irreversible action control: {}", el.name),
                };
            }
        }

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
                    if !self.verify_goal_done(goal) {
                        self.push_feedback("Completion unverified. Perform the requested action or ask for clarification.");
                        let _ = self.events.send(AgentEvent::Status("Deferred done: no successful action since the last error or request".into())).await;
                        return Ok(StreamOutcome::BreakAndReplan);
                    }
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
                        return Ok(StreamOutcome::BreakAndReplan);
                    }
                    let _ = self
                        .events
                        .send(AgentEvent::Status(format!("Done: {summary}")))
                        .await;
                    return Ok(StreamOutcome::Stop);
                }
                if let crate::ActionCommand::AskUser { question } = &cmd {
                    let _ = self
                        .events
                        .send(AgentEvent::Status(format!("Ask: {question}")))
                        .await;
                    return Ok(StreamOutcome::Stop);
                }
                if let crate::ActionCommand::Look { reason } = &cmd {
                    if frame.is_some() && !*changed_context {
                        self.push_feedback("Screenshot already attached; emit an action or done.");
                    } else {
                        if frame.is_none() {
                            self.vision_requested = true;
                        }
                        let status = if reason.is_empty() {
                            "Look: capturing screenshot".to_string()
                        } else {
                            format!("Look: {reason}")
                        };
                        let _ = self.events.send(AgentEvent::Status(status)).await;
                    }
                    return Ok(StreamOutcome::BreakAndReplan);
                }
                if is_expect_command(&cmd) {
                    let exec_start = Instant::now();
                    let check_res = self.verify_expect_command(&cmd).await;
                    *total_exec += exec_start.elapsed();
                    self.last_step_timing = Some(StepTiming {
                        capture_ms,
                        uia_ms,
                        llm_ms,
                        exec_ms: total_exec.as_millis() as u64,
                    });
                    return match check_res {
                        Ok(()) => {
                            self.consecutive_errors = 0;
                            self.stalled_actions = 0;
                            self.last_mutating_no_change = false;
                            let step_num = self.step_history.len() + 1;
                            self.step_history
                                .push(format!("{step_num}. [{fg_proc}] {line}"));
                            let _ = self.events.send(AgentEvent::ExecutedAction { line }).await;
                            Ok(StreamOutcome::ExpectPassed)
                        }
                        Err(reason) => {
                            if Self::is_fatal_exec_error(&reason)
                                || self.abort_flag.load(Ordering::SeqCst)
                            {
                                return Err(reason);
                            }
                            self.push_feedback(format!("Assertion failed: {reason}"));
                            let _ = self
                                .events
                                .send(AgentEvent::Status(format!("Check failed: {reason}")))
                                .await;
                            Ok(StreamOutcome::BreakAndReplan)
                        }
                    };
                }
                if self.stop_if_aborted().await {
                    return Ok(StreamOutcome::Stop);
                }
                let mutating = Self::is_mutating_command(&cmd);
                let focus_may_change = matches!(
                    cmd,
                    crate::ActionCommand::LaunchApp { .. }
                        | crate::ActionCommand::OpenUrl { .. }
                        | crate::ActionCommand::FocusWindow { .. }
                        | crate::ActionCommand::CloseWindow { .. }
                        | crate::ActionCommand::WindowSnap { .. }
                );
                let hash_before_exec = self.last_frame_hash;
                let exec_start = Instant::now();
                let exec_res = self
                    .execute_command(&cmd, &self.cached_elements, masks)
                    .await;
                *total_exec += exec_start.elapsed();
                self.last_step_timing = Some(StepTiming {
                    capture_ms,
                    uia_ms,
                    llm_ms,
                    exec_ms: total_exec.as_millis() as u64,
                });
                if let Err(e) = exec_res {
                    if Self::is_fatal_exec_error(&e) || self.abort_flag.load(Ordering::SeqCst) {
                        return Err(e);
                    }
                    self.remember_failure(&line);
                    self.consecutive_errors += 1;
                    if self.consecutive_errors >= 3 {
                        return Err(e);
                    }
                    self.push_feedback(format!("Previous command failed: {e}"));
                    let _ = self.events.send(AgentEvent::Error(e)).await;
                    return Ok(StreamOutcome::BreakAndReplan);
                }
                if mutating {
                    let bounds = self.command_progress_bounds(&cmd);
                    self.screen.watch_progress(bounds);
                }
                self.consecutive_errors = 0;
                let fg_proc = if *changed_context && focus_may_change {
                    "system"
                } else {
                    fg_proc
                };
                *changed_context |= mutating;
                self.prev_frame_hash = if *changed_context {
                    hash_before_exec
                } else {
                    None
                };
                let _ = batching;
                let step_num = self.step_history.len() + 1;
                self.step_history
                    .push(format!("{step_num}. [{fg_proc}] {line}"));
                let _ = self.events.send(AgentEvent::ExecutedAction { line }).await;
                Ok(StreamOutcome::Continue)
            }
            SafetyDecision::Block { reason } => {
                let _ = self.events.send(AgentEvent::Status(reason)).await;
                Ok(StreamOutcome::Stop)
            }
            SafetyDecision::RequireConfirm { .. } => Ok(StreamOutcome::Stop),
        }
    }

    async fn verify_expect_command(&mut self, cmd: &crate::ActionCommand) -> Result<(), String> {
        let timeout_ms = match cmd {
            crate::ActionCommand::ExpectWindow { timeout_ms, .. }
            | crate::ActionCommand::ExpectText { timeout_ms, .. }
            | crate::ActionCommand::ExpectGone { timeout_ms, .. }
            | crate::ActionCommand::ExpectChange { timeout_ms } => *timeout_ms,
            _ => return Ok(()),
        };
        let deadline = Instant::now() + std::time::Duration::from_millis(timeout_ms);
        loop {
            if self.abort_flag.load(Ordering::SeqCst) {
                return Err("aborted during assertion check".into());
            }
            let matched = match cmd {
                crate::ActionCommand::ExpectWindow { title, .. } => {
                    let needle = title.to_ascii_lowercase();
                    self.uia.list_windows().await.is_ok_and(|wins| {
                        wins.iter().any(|w| {
                            !self.excludes(w)
                                && (w.title.to_ascii_lowercase().contains(&needle)
                                    || w.process_name.to_ascii_lowercase().contains(&needle))
                        })
                    })
                }
                crate::ActionCommand::ExpectText { text, .. } => {
                    let needle = text.to_ascii_lowercase();
                    self.uia.snapshot_foreground().await.is_ok_and(|els| {
                        els.iter().any(|e| {
                            !e.is_password && e.name.to_ascii_lowercase().contains(&needle)
                        })
                    })
                }
                crate::ActionCommand::ExpectGone { text, .. } => {
                    let needle = text.to_ascii_lowercase();
                    self.uia.snapshot_foreground().await.is_ok_and(|els| {
                        !els.iter().any(|e| {
                            !e.is_password && e.name.to_ascii_lowercase().contains(&needle)
                        })
                    })
                }
                crate::ActionCommand::ExpectChange { .. } => {
                    let uia_changed = if let (Ok(wins), Ok(els)) = (
                        self.uia.list_windows().await,
                        self.uia.snapshot_foreground().await,
                    ) {
                        let fg_hwnd = wins
                            .iter()
                            .find(|w| w.is_foreground)
                            .map(|w| w.hwnd)
                            .filter(|&h| h != 0);
                        let sig = Self::pack_frame_signature(fg_hwnd, &els, 0);
                        self.last_frame_hash
                            .is_some_and(|prev| (prev >> 32) != (sig >> 32))
                    } else {
                        false
                    };
                    if uia_changed {
                        true
                    } else {
                        let _ = self.screen.next_frame().await;
                        self.screen.take_progress() == Some(true)
                    }
                }
                _ => true,
            };
            if matched {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(match cmd {
                    crate::ActionCommand::ExpectWindow { title, .. } => {
                        format!("window \"{title}\" did not appear within {timeout_ms}ms")
                    }
                    crate::ActionCommand::ExpectText { text, .. } => {
                        format!("text \"{text}\" not visible within {timeout_ms}ms")
                    }
                    crate::ActionCommand::ExpectGone { text, .. } => {
                        format!("text \"{text}\" still visible after {timeout_ms}ms")
                    }
                    crate::ActionCommand::ExpectChange { .. } => {
                        format!("no visible ROI or UI change within {timeout_ms}ms")
                    }
                    _ => "assertion failed".into(),
                });
            }
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        }
    }

    async fn verify_foreground_not_changed(&self) -> Result<(), String> {
        let has_exclusions =
            !self.screen.excluded_apps().is_empty() || !self.excluded_rects.is_empty();
        if self.last_fg_hwnd.is_none() && !has_exclusions {
            return Ok(());
        }
        let windows = match self.uia.list_windows().await {
            Ok(windows) => windows,
            Err(err) => {
                if has_exclusions {
                    return Err(format!(
                        "aborted: cannot verify foreground window against exclusions: {err}"
                    ));
                }
                return Ok(());
            }
        };
        let Some(fg) = windows.into_iter().find(|w| w.is_foreground) else {
            if has_exclusions && self.screen.requires_privacy_preflight() {
                return Err("aborted: cannot verify foreground window".to_string());
            }
            return Ok(());
        };
        if self.excludes(&fg) {
            return Err("aborted: an excluded app moved to the foreground".to_string());
        }
        if let Some(expected_hwnd) = self.last_fg_hwnd
            && fg.hwnd != expected_hwnd
        {
            return Err("recoverable: foreground window changed during planning".to_string());
        }
        Ok(())
    }

    async fn execute_command(
        &self,
        cmd: &crate::ActionCommand,
        snapshot: &[crate::UiElement],
        excluded_rects: &[[i32; 4]],
    ) -> Result<(), String> {
        match cmd {
            crate::ActionCommand::Click { .. }
            | crate::ActionCommand::DoubleClick { .. }
            | crate::ActionCommand::RightClick { .. }
            | crate::ActionCommand::Move { .. } => {
                if let Some((x, y)) = crate::safety::command_hits_excluded_rect(cmd, excluded_rects)
                {
                    return Err(format!(
                        "recoverable: target coordinate ({x}, {y}) is inside an excluded window"
                    ));
                }
                self.verify_foreground_not_changed().await?;
                self.injector.execute(cmd).await
            }
            crate::ActionCommand::Drag { .. } => {
                if let Some((x, y)) = crate::safety::command_hits_excluded_rect(cmd, excluded_rects)
                {
                    return Err(format!(
                        "recoverable: drag crosses excluded window at ({x}, {y})"
                    ));
                }
                self.verify_foreground_not_changed().await?;
                self.injector.execute(cmd).await
            }
            crate::ActionCommand::DragPath { points } => {
                if !(2..=64).contains(&points.len()) {
                    return Err(format!(
                        "recoverable: drag_path requires 2..=64 points, got {}",
                        points.len()
                    ));
                }
                if let Some((x, y)) = crate::safety::command_hits_excluded_rect(cmd, excluded_rects)
                {
                    return Err(format!(
                        "recoverable: drag_path crosses excluded window at ({x}, {y})"
                    ));
                }
                self.verify_foreground_not_changed().await?;
                self.injector.execute(cmd).await
            }
            crate::ActionCommand::Type { .. }
            | crate::ActionCommand::Press { .. }
            | crate::ActionCommand::Scroll { .. }
            | crate::ActionCommand::WindowSnap { .. }
            | crate::ActionCommand::InvokeElement { .. } => {
                self.verify_foreground_not_changed().await?;
                self.injector.execute(cmd).await
            }
            crate::ActionCommand::FocusWindow { title }
            | crate::ActionCommand::CloseWindow { title } => {
                if self.title_matches_excluded(title) {
                    return Err(format!(
                        "aborted: target window '{title}' matches an excluded app"
                    ));
                }
                self.injector.execute(cmd).await
            }
            crate::ActionCommand::ClickElement { id } => {
                self.verify_foreground_not_changed().await?;
                let (cx, cy) = self.resolve_verified_center(*id, snapshot).await?;
                if Self::point_in_rects(cx, cy, excluded_rects) {
                    return Err("recoverable: target element is inside an excluded window".into());
                }
                self.injector
                    .execute(&crate::ActionCommand::Click { x: cx, y: cy })
                    .await
            }
            crate::ActionCommand::TypeElement { id, text } => {
                self.verify_foreground_not_changed().await?;
                let (cx, cy) = self.resolve_verified_center(*id, snapshot).await?;
                if Self::point_in_rects(cx, cy, excluded_rects) {
                    return Err("recoverable: target element is inside an excluded window".into());
                }
                self.injector
                    .execute(&crate::ActionCommand::Click { x: cx, y: cy })
                    .await?;
                self.verify_foreground_not_changed().await?;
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
                let old_cx = (initial.bounds[0] + initial.bounds[2]) / 2;
                let old_cy = (initial.bounds[1] + initial.bounds[3]) / 2;
                let new_cx = (bounds[0] + bounds[2]) / 2;
                let new_cy = (bounds[1] + bounds[3]) / 2;
                if dx > 48
                    || dy > 48
                    || (new_cx - old_cx).abs() > 48
                    || (new_cy - old_cy).abs() > 48
                {
                    return Err(format!(
                        "recoverable: element #{id} ({}) shifted by ({dx}, {dy})px before action",
                        initial.name
                    ));
                }
                bounds
            }
            Ok(None) => {
                return Err(format!(
                    "recoverable: element #{id} ({}) could not be re-verified before action",
                    initial.name
                ));
            }
            Err(err) => {
                return Err(format!(
                    "recoverable: bounds verification failed for element #{id} ({}): {err}",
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
                    matches!(items[i].control_type.as_str(), "Text" | "Image"),
                    items[i].bounds[1] < 120,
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
        test_agent(MockScreen, MockUia, MockPlanner(plan), injector)
    }

    fn test_agent<S: ScreenSource, U: UiaProvider, P: PlannerBackend, I: InputInjector>(
        screen: S,
        uia: U,
        planner: P,
        injector: I,
    ) -> (AgentLoop<S, U, P, I>, mpsc::Receiver<AgentEvent>) {
        let (tx, rx) = mpsc::channel(8);
        let agent = AgentLoop {
            mode: AgentMode::Drive,
            screen,
            uia,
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
            failed_attempts: Vec::new(),
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
            vision_requested: false,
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
            MockUia,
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

    #[tokio::test]
    async fn privacy_preflight_precedes_capture_and_blocks_unsafe_snapshots() {
        #[derive(Default)]
        struct Screen(Mutex<Vec<[i32; 4]>>, Vec<[i32; 4]>, usize, Vec<String>);
        #[async_trait::async_trait]
        impl ScreenSource for Screen {
            fn requires_privacy_preflight(&self) -> bool {
                true
            }
            fn excluded_apps(&self) -> &[String] {
                &self.3
            }
            fn set_password_rects(&self, p: Vec<[i32; 4]>) {
                *self.0.lock().unwrap() = p;
            }
            fn set_excluded_rects(&mut self, p: Vec<[i32; 4]>) {
                self.1 = p;
            }
            async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
                assert_eq!(*self.0.lock().unwrap(), [[1, 2, 3, 4]]);
                assert_eq!(self.1, [[20, 30, 40, 50]]);
                self.2 += 1;
                Ok(None)
            }
        }
        struct Uia(bool, bool);
        #[async_trait::async_trait]
        impl UiaProvider for Uia {
            async fn list_windows(&self) -> Result<Vec<crate::WindowInfo>, String> {
                Ok(vec![
                    crate::WindowInfo {
                        hwnd: 1,
                        title: "Secret".into(),
                        process_name: "vault.exe".into(),
                        bounds: [20, 30, 40, 50],
                        is_foreground: self.0,
                    },
                    crate::WindowInfo {
                        hwnd: 2,
                        title: "Public".into(),
                        process_name: "safe".into(),
                        bounds: [0, 0, 20, 20],
                        is_foreground: !self.0,
                    },
                ])
            }
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                if self.1 {
                    return Err("failed".into());
                }
                Ok(vec![UiElement {
                    name: "sensitive".into(),
                    control_type: "Edit".into(),
                    bounds: [1, 2, 3, 4],
                    is_enabled: true,
                    is_password: true,
                }])
            }
        }
        struct Planner;
        #[async_trait::async_trait]
        impl PlannerBackend for Planner {
            async fn plan_next_line(
                &self,
                _: &str,
                _: Option<&CapturedFrame>,
                summary: &str,
            ) -> Result<String, String> {
                assert!(summary.contains("Public"));
                for secret in ["Secret", "sensitive", "vault"] {
                    assert!(!summary.contains(secret));
                }
                Ok("done".into())
            }
        }
        let (mut agent, _rx) = test_agent(
            Screen::default(),
            Uia(false, false),
            Planner,
            mock_injector(),
        );
        agent.screen.3.push("VAULT".into());
        agent
            .run_step_with_context("test", 1, |title| {
                assert_eq!(title, "Public");
                None
            })
            .await
            .unwrap();
        assert_eq!(agent.cached_elements[0].name, "[REDACTED]");
        agent.uia = Uia(false, true);
        assert!(
            agent
                .run_step_with_context("test", 1, |_| panic!("unsafe context"))
                .await
                .is_err()
        );
        assert!(agent.cached_elements.is_empty());
        agent.uia = Uia(true, false);
        assert!(agent.run_step("test").await.is_err());

        assert_eq!(agent.screen.2, 1);
    }

    #[tokio::test]
    async fn errors_and_empty_imperative_goals_cannot_claim_completion() {
        struct Failing;
        #[async_trait::async_trait]
        impl InputInjector for Failing {
            async fn execute(&self, _: &ActionCommand) -> Result<(), String> {
                Err("unavailable".into())
            }
            async fn release_all_modifiers(&self) -> Result<(), String> {
                Ok(())
            }
        }
        let (mut agent, mut rx) = mock_agent("done", Failing);
        assert!(agent.run_step("Please open calculator").await.unwrap());
        assert!(agent.verify_goal_done("What is on screen?"));
        for command in ["click 1 1", "click 2 2"] {
            agent.planner = MockPlanner(command);
            assert!(agent.run_step("test").await.unwrap());
        }
        while rx.try_recv().is_ok() {}
        agent.planner = MockPlanner("done");
        assert!(agent.run_step("test").await.unwrap());
        agent.planner = MockPlanner("click 3 3");
        assert_eq!(agent.run_step("test").await.unwrap_err(), "unavailable");
        assert_eq!(agent.consecutive_errors, 3);
        for e in ["CANCELLED", "Abort requested", "Kill switch"] {
            assert!(AgentLoop::<MockScreen, MockUia, MockPlanner, Failing>::is_fatal_exec_error(e));
        }
        assert!(
            !AgentLoop::<MockScreen, MockUia, MockPlanner, Failing>::is_fatal_exec_error(
                "unavailable"
            )
        );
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
        assert!(!agent.run_step_with_budget("test", 3).await.unwrap());
        assert_eq!(agent.consecutive_errors, 1);
        let (mut agent, _rx) = mock_agent(plan, Interrupt(None));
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
    async fn refreshes_password_bounds_even_when_frame_is_unchanged() {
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
                        origin: [0, 0],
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
            failed_attempts: Vec::new(),
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
            vision_requested: false,
        };

        assert!(agent.run_step("save file").await.unwrap());
        assert_eq!(snapshot_calls.load(Ordering::SeqCst), 1);
        assert!(agent.last_frame_hash.is_some());
        assert_eq!(agent.cached_elements.len(), 1);

        assert!(agent.run_step("save file").await.unwrap());
        assert_eq!(snapshot_calls.load(Ordering::SeqCst), 2);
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
            failed_attempts: Vec::new(),
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
            vision_requested: false,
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
            failed_attempts: Vec::new(),
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
            vision_requested: false,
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
            failed_attempts: Vec::new(),
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
            vision_requested: false,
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
            failed_attempts: Vec::new(),
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
            vision_requested: false,
        };

        assert!(agent.run_step("oscillate").await.unwrap());
        assert!(agent.run_step("oscillate").await.unwrap());
        assert!(!agent.run_step("oscillate").await.unwrap());

        assert_eq!(agent.step_history.len(), 2);
        assert_eq!(agent.step_history[0], "1. [desktop] click 10 10");
        assert_eq!(agent.step_history[1], "2. [desktop] click 20 20");
        assert_eq!(agent.failed_attempts, ["click 10 10"]);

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
            failed_attempts: Vec::new(),
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
            vision_requested: false,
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
                        origin: [0, 0],
                        width: 100,
                        height: 100,
                        jpeg_bytes: bytes::Bytes::from(vec![0u8; 100]),
                        secure_desktop_active: false,
                    }),
                    Some(CapturedFrame {
                        origin: [0, 0],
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
            failed_attempts: Vec::new(),
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
            vision_requested: false,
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
                    origin: [0, 0],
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
            failed_attempts: Vec::new(),
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
            vision_requested: false,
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
                    origin: [0, 0],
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
            failed_attempts: Vec::new(),
            excluded_rects: Vec::new(),
            last_fg_hwnd: None,
            last_step_timing: None,
            vision_requested: false,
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

    #[test]
    fn physical_takeover_is_treated_as_fatal_exec_error() {
        assert!(
            AgentLoop::<MockScreen, MockUia, MockPlanner, MockInjector>::is_fatal_exec_error(
                "paused due to physical user takeover"
            )
        );
    }

    #[tokio::test]
    async fn coordinate_click_inside_excluded_rect_is_rejected() {
        let (mut agent, _rx) =
            test_agent(MockScreen, MockUia, MockPlanner("done"), mock_injector());
        agent.set_excluded_rects(vec![[100, 100, 300, 300]]);
        let rects = agent.excluded_rects.clone();
        let err = agent
            .execute_command(&crate::ActionCommand::Click { x: 150, y: 150 }, &[], &rects)
            .await
            .expect_err("click inside excluded rect must be blocked");
        assert!(err.contains("excluded"));
    }

    #[tokio::test]
    async fn coordinate_click_on_irreversible_button_requires_confirmation() {
        struct PayUia(Vec<UiElement>);
        #[async_trait::async_trait]
        impl UiaProvider for PayUia {
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                Ok(self.0.clone())
            }
            async fn list_windows(&self) -> Result<Vec<crate::WindowInfo>, String> {
                Ok(vec![crate::WindowInfo {
                    hwnd: 1,
                    title: "Checkout".into(),
                    process_name: "chrome.exe".into(),
                    bounds: [0, 0, 1280, 720],
                    is_foreground: true,
                }])
            }
        }
        let (mut agent, mut rx) = test_agent(
            MockScreen,
            PayUia(vec![UiElement {
                name: "Pay Now".to_string(),
                control_type: "Button".to_string(),
                bounds: [100, 100, 220, 140],
                is_enabled: true,
                is_password: false,
            }]),
            MockPlanner("click 150 120"),
            mock_injector(),
        );
        let cont = agent.run_step("pay invoice").await.unwrap();
        assert!(
            !cont,
            "coordinate click on Pay Now must pause for confirmation"
        );
        let mut saw_confirm = false;
        while let Ok(ev) = rx.try_recv() {
            if let AgentEvent::PlannedAction {
                decision:
                    SafetyDecision::RequireConfirm {
                        tier: crate::RiskTier::Tier3Critical,
                        ..
                    },
                ..
            } = ev
            {
                saw_confirm = true;
            }
        }
        assert!(saw_confirm, "expected Tier3Critical RequireConfirm event");
    }

    #[tokio::test]
    async fn text_first_skips_capture_and_look_triggers_frame_next_step() {
        struct CountingScreen(Arc<std::sync::atomic::AtomicUsize>);
        #[async_trait::async_trait]
        impl ScreenSource for CountingScreen {
            async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok(Some(CapturedFrame {
                    origin: [0, 0],
                    width: 1280,
                    height: 720,
                    jpeg_bytes: bytes::Bytes::from_static(b"fake-jpeg"),
                    secure_desktop_active: false,
                }))
            }
        }
        struct RichUia;
        #[async_trait::async_trait]
        impl UiaProvider for RichUia {
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                Ok((0..5)
                    .map(|i| UiElement {
                        name: format!("Item {i}"),
                        control_type: "Button".into(),
                        bounds: [10, 150 + i * 30, 120, 175 + i * 30],
                        is_enabled: true,
                        is_password: false,
                    })
                    .collect())
            }
            async fn list_windows(&self) -> Result<Vec<crate::WindowInfo>, String> {
                Ok(vec![crate::WindowInfo {
                    hwnd: 7,
                    title: "App".into(),
                    process_name: "app.exe".into(),
                    bounds: [0, 0, 1280, 720],
                    is_foreground: true,
                }])
            }
        }
        struct LookThenDonePlanner(std::sync::atomic::AtomicUsize);
        #[async_trait::async_trait]
        impl PlannerBackend for LookThenDonePlanner {
            fn supports_text_first(&self) -> bool {
                true
            }
            async fn plan_next_line(
                &self,
                _goal: &str,
                frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Result<String, String> {
                let n = self.0.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    assert!(frame.is_none(), "first text-first step should skip capture");
                    Ok("look \"need visual check\"".into())
                } else {
                    assert!(frame.is_some(), "step after look must attach screenshot");
                    Ok("done \"checked\"".into())
                }
            }
        }
        let captures = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (mut agent, _rx) = test_agent(
            CountingScreen(Arc::clone(&captures)),
            RichUia,
            LookThenDonePlanner(std::sync::atomic::AtomicUsize::new(0)),
            mock_injector(),
        );
        assert!(agent.run_step("check status").await.unwrap());
        assert_eq!(captures.load(Ordering::SeqCst), 0);
        assert!(!agent.run_step("check status").await.unwrap());
        assert_eq!(captures.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn expect_text_verifies_locally_and_never_matches_password_fields() {
        struct SecretUia;
        #[async_trait::async_trait]
        impl UiaProvider for SecretUia {
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                Ok(vec![
                    UiElement {
                        name: "super-secret-pin".into(),
                        control_type: "Edit".into(),
                        bounds: [10, 150, 120, 180],
                        is_enabled: true,
                        is_password: true,
                    },
                    UiElement {
                        name: "Saved".into(),
                        control_type: "Text".into(),
                        bounds: [10, 200, 120, 225],
                        is_enabled: true,
                        is_password: false,
                    },
                ])
            }
            async fn list_windows(&self) -> Result<Vec<crate::WindowInfo>, String> {
                Ok(vec![crate::WindowInfo {
                    hwnd: 1,
                    title: "Editor".into(),
                    process_name: "editor.exe".into(),
                    bounds: [0, 0, 1280, 720],
                    is_foreground: true,
                }])
            }
        }
        let (mut agent, _rx) =
            test_agent(MockScreen, SecretUia, MockPlanner("done"), mock_injector());
        assert!(
            agent
                .verify_expect_command(&crate::ActionCommand::ExpectText {
                    text: "Saved".into(),
                    timeout_ms: 150,
                })
                .await
                .is_ok()
        );
        assert!(
            agent
                .verify_expect_command(&crate::ActionCommand::ExpectText {
                    text: "super-secret-pin".into(),
                    timeout_ms: 120,
                })
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn streaming_planner_executes_line_one_before_line_two_arrives() {
        let line1_executed = Arc::new(tokio::sync::Notify::new());
        let line1_exec_clone = Arc::clone(&line1_executed);

        struct BarrierInjector {
            executed: Mutex<Vec<ActionCommand>>,
            on_exec: Arc<tokio::sync::Notify>,
        }
        #[async_trait::async_trait]
        impl InputInjector for BarrierInjector {
            async fn execute(&self, cmd: &ActionCommand) -> Result<(), String> {
                self.executed.lock().unwrap().push(cmd.clone());
                self.on_exec.notify_one();
                Ok(())
            }
            async fn release_all_modifiers(&self) -> Result<(), String> {
                Ok(())
            }
        }

        struct LiveStreamPlanner(Arc<tokio::sync::Notify>);
        #[async_trait::async_trait]
        impl PlannerBackend for LiveStreamPlanner {
            fn start_plan_stream(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Option<mpsc::Receiver<Result<String, String>>> {
                let (tx, rx) = mpsc::channel(4);
                let notify = Arc::clone(&self.0);
                tokio::spawn(async move {
                    tx.send(Ok("mute".into())).await.unwrap();
                    // Wait until line 1 has ALREADY executed before emitting line 2!
                    notify.notified().await;
                    tx.send(Ok("set_volume 40".into())).await.unwrap();
                });
                Some(rx)
            }
            async fn plan_next_line(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Result<String, String> {
                unreachable!("start_plan_stream must be called")
            }
        }

        let (mut agent, _rx) = test_agent(
            MockScreen,
            MockUia,
            LiveStreamPlanner(Arc::clone(&line1_executed)),
            BarrierInjector {
                executed: Mutex::new(Vec::new()),
                on_exec: line1_exec_clone,
            },
        );
        let cont = agent
            .run_step_with_budget("mute and set volume 40", 3)
            .await
            .unwrap();
        assert!(cont);
        let cmds = agent.injector.executed.lock().unwrap();
        assert_eq!(
            *cmds,
            vec![
                ActionCommand::ToggleMute,
                ActionCommand::SetVolume { percent: 40 },
            ]
        );
    }

    #[tokio::test]
    async fn streaming_planner_does_not_execute_duplicate_press_twice() {
        struct RepeatHotkeyPlanner;
        #[async_trait::async_trait]
        impl PlannerBackend for RepeatHotkeyPlanner {
            fn start_plan_stream(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Option<mpsc::Receiver<Result<String, String>>> {
                let (tx, rx) = mpsc::channel(2);
                tokio::spawn(async move {
                    tx.send(Ok("press \"ctrl+shift+i\"".into())).await.unwrap();
                });
                Some(rx)
            }
            async fn plan_next_line(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Result<String, String> {
                unreachable!("start_plan_stream must be called")
            }
        }

        let (mut agent, _rx) = test_agent(
            MockScreen,
            MockUia,
            RepeatHotkeyPlanner,
            MockInjector {
                executed: Mutex::new(Vec::new()),
                released: AtomicBool::new(false),
            },
        );
        // Step 1: opens DevTools once
        assert!(agent.run_step("open devtools").await.unwrap());
        assert_eq!(agent.injector.executed.lock().unwrap().len(), 1);

        // Step 2: planner mistakenly repeats `press "ctrl+shift+i"` — MUST NOT execute a 2nd time!
        assert!(agent.run_step("open devtools").await.unwrap());
        assert_eq!(
            agent.injector.executed.lock().unwrap().len(),
            1,
            "duplicate press hotkey must be skipped instead of toggling DevTools back off"
        );
        assert!(
            agent
                .feedback
                .iter()
                .any(|f| f.contains("already ran") || f.contains("repeated")),
            "expected actionable anti-repeat feedback, got {:?}",
            agent.feedback
        );

        // Step 3: planner insists on repeating past max_repeats (2) — pauses cleanly without double-executing
        assert!(!agent.run_step("open devtools").await.unwrap());
        assert_eq!(agent.injector.executed.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn semantic_repeat_with_extra_whitespace_is_blocked() {
        struct WhitespaceRepeatPlanner(Mutex<Vec<&'static str>>);
        #[async_trait::async_trait]
        impl PlannerBackend for WhitespaceRepeatPlanner {
            fn start_plan_stream(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Option<mpsc::Receiver<Result<String, String>>> {
                let line = self.0.lock().unwrap().remove(0);
                let (tx, rx) = mpsc::channel(2);
                tokio::spawn(async move {
                    tx.send(Ok(line.into())).await.unwrap();
                });
                Some(rx)
            }
            async fn plan_next_line(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Result<String, String> {
                unreachable!()
            }
        }

        let (mut agent, _rx) = test_agent(
            MockScreen,
            MockUia,
            WhitespaceRepeatPlanner(Mutex::new(vec![
                "press \"ctrl+shift+i\"",
                "press   \"ctrl+shift+i\"",
            ])),
            MockInjector {
                executed: Mutex::new(Vec::new()),
                released: AtomicBool::new(false),
            },
        );
        assert!(agent.run_step("open devtools").await.unwrap());
        assert!(agent.run_step("open devtools").await.unwrap());
        assert_eq!(agent.injector.executed.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn semantic_repeat_normalizes_press_case_and_modifier_order() {
        struct VariantComboPlanner(Mutex<Vec<&'static str>>);
        #[async_trait::async_trait]
        impl PlannerBackend for VariantComboPlanner {
            fn start_plan_stream(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Option<mpsc::Receiver<Result<String, String>>> {
                let line = self.0.lock().unwrap().remove(0);
                let (tx, rx) = mpsc::channel(2);
                tokio::spawn(async move {
                    tx.send(Ok(line.into())).await.unwrap();
                });
                Some(rx)
            }
            async fn plan_next_line(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Result<String, String> {
                unreachable!()
            }
        }

        let (mut agent, _rx) = test_agent(
            MockScreen,
            MockUia,
            VariantComboPlanner(Mutex::new(vec![
                "press \"ctrl+shift+i\"",
                "press \"SHIFT+CONTROL+I\"",
            ])),
            MockInjector {
                executed: Mutex::new(Vec::new()),
                released: AtomicBool::new(false),
            },
        );
        assert!(agent.run_step("open devtools").await.unwrap());
        assert!(agent.run_step("open devtools").await.unwrap());
        assert_eq!(
            agent.injector.executed.lock().unwrap().len(),
            1,
            "case and modifier-order variants must be treated as the same press combo"
        );
    }

    #[tokio::test]
    async fn streaming_failed_expect_stops_batch_and_blocks_trailing_done() {
        struct ExpectThenDonePlanner;
        #[async_trait::async_trait]
        impl PlannerBackend for ExpectThenDonePlanner {
            fn start_plan_stream(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Option<mpsc::Receiver<Result<String, String>>> {
                let (tx, rx) = mpsc::channel(4);
                tokio::spawn(async move {
                    tx.send(Ok("press \"ctrl+l\"".into())).await.unwrap();
                    tx.send(Ok("expect_window \"Never Exists\" 100".into()))
                        .await
                        .unwrap();
                    tx.send(Ok("done \"finished\"".into())).await.unwrap();
                });
                Some(rx)
            }
            async fn plan_next_line(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Result<String, String> {
                unreachable!()
            }
        }

        let (mut agent, mut rx) = test_agent(
            MockScreen,
            MockUia,
            ExpectThenDonePlanner,
            MockInjector {
                executed: Mutex::new(Vec::new()),
                released: AtomicBool::new(false),
            },
        );
        let keep_going = agent
            .run_step_with_budget("open address bar", 4)
            .await
            .unwrap();
        assert!(
            keep_going,
            "failed expect_window must break out to replan instead of executing trailing done"
        );
        assert_eq!(agent.injector.executed.lock().unwrap().len(), 1);
        assert!(
            agent
                .feedback
                .iter()
                .any(|f| f.starts_with("Assertion failed:"))
        );
        while let Ok(ev) = rx.try_recv() {
            if let AgentEvent::Status(msg) = ev {
                assert!(
                    !msg.starts_with("Done:"),
                    "trailing done must not fire after failed expect_window, got {msg}"
                );
            }
        }
    }

    #[tokio::test]
    async fn streaming_consecutive_look_uses_check_feedback_not_toggle_warning() {
        use std::collections::VecDeque;

        struct TwoDifferentFrames(Mutex<VecDeque<CapturedFrame>>);
        #[async_trait::async_trait]
        impl ScreenSource for TwoDifferentFrames {
            async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
                Ok(self.0.lock().unwrap().pop_front())
            }
        }

        struct RepeatLookPlanner;
        #[async_trait::async_trait]
        impl PlannerBackend for RepeatLookPlanner {
            fn start_plan_stream(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Option<mpsc::Receiver<Result<String, String>>> {
                let (tx, rx) = mpsc::channel(2);
                tokio::spawn(async move {
                    tx.send(Ok("look \"inspect\"".into())).await.unwrap();
                });
                Some(rx)
            }
            async fn plan_next_line(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Result<String, String> {
                unreachable!()
            }
        }

        let frames = TwoDifferentFrames(Mutex::new(VecDeque::from([
            CapturedFrame {
                origin: [0, 0],
                width: 100,
                height: 100,
                jpeg_bytes: bytes::Bytes::from(vec![0u8; 100]),
                secure_desktop_active: false,
            },
            CapturedFrame {
                origin: [0, 0],
                width: 100,
                height: 100,
                jpeg_bytes: bytes::Bytes::from(vec![0u8; 160]),
                secure_desktop_active: false,
            },
        ])));
        let (mut agent, _rx) = test_agent(
            frames,
            MockUia,
            RepeatLookPlanner,
            MockInjector {
                executed: Mutex::new(Vec::new()),
                released: AtomicBool::new(false),
            },
        );
        // Seed step history with the same look command so frame_changed=true hits the Check wording.
        agent
            .step_history
            .push("1. [app] look \"inspect\"".to_string());
        agent.prev_frame_hash = Some(AgentLoop::<
            TwoDifferentFrames,
            MockUia,
            RepeatLookPlanner,
            MockInjector,
        >::pack_frame_signature(None, &[], 160));
        assert!(agent.run_step("check screen").await.unwrap());
        assert!(
            agent
                .feedback
                .iter()
                .any(|f| f.starts_with("Check `look") && !f.contains("Enter/downloads/toggles")),
            "expected check-specific repeat wording, got {:?}",
            agent.feedback
        );
    }

    #[tokio::test]
    async fn surfaces_newly_appeared_controls_first_with_new_prefix_on_same_window() {
        use std::collections::VecDeque;

        struct DynamicUia {
            windows: Mutex<VecDeque<Vec<crate::WindowInfo>>>,
            snapshots: Mutex<VecDeque<Vec<UiElement>>>,
        }
        #[async_trait::async_trait]
        impl UiaProvider for DynamicUia {
            async fn list_windows(&self) -> Result<Vec<crate::WindowInfo>, String> {
                Ok(self.windows.lock().unwrap().pop_front().unwrap_or_default())
            }
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                Ok(self
                    .snapshots
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or_default())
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

        let win_a = vec![crate::WindowInfo {
            hwnd: 10,
            title: "Browser".into(),
            process_name: "chrome.exe".into(),
            bounds: [0, 0, 1280, 720],
            is_foreground: true,
        }];
        let win_b = vec![crate::WindowInfo {
            hwnd: 20,
            title: "Other App".into(),
            process_name: "other.exe".into(),
            bounds: [0, 0, 1280, 720],
            is_foreground: true,
        }];
        let old_btn = UiElement {
            name: "Existing Action".into(),
            control_type: "Button".into(),
            bounds: [10, 180, 140, 210],
            is_enabled: true,
            is_password: false,
        };
        let popup_item = UiElement {
            name: "Popup Menu Item".into(),
            control_type: "MenuItem".into(),
            bounds: [10, 80, 150, 105],
            is_enabled: true,
            is_password: false,
        };
        let dialog_btn = UiElement {
            name: "Dialog Confirm".into(),
            control_type: "Button".into(),
            bounds: [10, 260, 150, 290],
            is_enabled: true,
            is_password: false,
        };
        let other_btn = UiElement {
            name: "Other Window Button".into(),
            control_type: "Button".into(),
            bounds: [10, 180, 160, 210],
            is_enabled: true,
            is_password: false,
        };

        let (mut agent, _rx) = test_agent(
            MockScreen,
            DynamicUia {
                windows: Mutex::new(VecDeque::from([win_a.clone(), win_a, win_b])),
                snapshots: Mutex::new(VecDeque::from([
                    vec![old_btn.clone()],
                    vec![old_btn, popup_item, dialog_btn],
                    vec![other_btn],
                ])),
            },
            CapturingPlanner {
                summaries: Mutex::new(Vec::new()),
            },
            mock_injector(),
        );

        assert!(agent.run_step("open menu").await.unwrap());
        assert!(agent.run_step("open menu").await.unwrap());
        assert!(agent.run_step("open menu").await.unwrap());

        let summaries = agent.planner.summaries.lock().unwrap();
        assert_eq!(summaries.len(), 3);
        assert!(!summaries[0].contains("[NEW]"));

        let s1 = &summaries[1];
        let dialog_pos = s1.find("[NEW] #3 [Button] \"Dialog Confirm\"").unwrap();
        let popup_pos = s1.find("[NEW] #2 [MenuItem] \"Popup Menu Item\"").unwrap();
        let existing_pos = s1.find("#1 [Button] \"Existing Action\"").unwrap();
        assert!(dialog_pos < existing_pos);
        assert!(popup_pos < existing_pos);
        assert!(!s1.contains("[NEW] #1"));

        // Switching foreground windows resets [NEW] tracking.
        assert!(!summaries[2].contains("[NEW]"));
    }

    #[tokio::test]
    async fn verify_foreground_not_changed_fails_closed_on_list_error_and_excluded_rect() {
        struct ExcludedScreen(Vec<String>);
        #[async_trait::async_trait]
        impl ScreenSource for ExcludedScreen {
            async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
                Ok(None)
            }
            fn excluded_apps(&self) -> &[String] {
                &self.0
            }
        }

        struct FailingListUia;
        #[async_trait::async_trait]
        impl UiaProvider for FailingListUia {
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                Ok(Vec::new())
            }
            async fn list_windows(&self) -> Result<Vec<crate::WindowInfo>, String> {
                Err("uia enumerator unavailable".into())
            }
        }

        let (mut agent, _rx) = test_agent(
            ExcludedScreen(vec!["1Password".into()]),
            FailingListUia,
            MockPlanner("done"),
            mock_injector(),
        );
        agent.last_fg_hwnd = Some(10);
        let err = agent
            .verify_foreground_not_changed()
            .await
            .expect_err("must fail closed when list_windows errors with exclusions active");
        assert!(err.contains("cannot verify foreground window"));

        struct RectWindowUia;
        #[async_trait::async_trait]
        impl UiaProvider for RectWindowUia {
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                Ok(Vec::new())
            }
            async fn list_windows(&self) -> Result<Vec<crate::WindowInfo>, String> {
                Ok(vec![crate::WindowInfo {
                    hwnd: 10,
                    title: "Private".into(),
                    process_name: "app.exe".into(),
                    bounds: [100, 100, 500, 500],
                    is_foreground: true,
                }])
            }
        }

        let (mut agent_rect, _rx2) = test_agent(
            MockScreen,
            RectWindowUia,
            MockPlanner("done"),
            mock_injector(),
        );
        agent_rect.last_fg_hwnd = Some(10);
        agent_rect.set_excluded_rects(vec![[100, 100, 500, 500]]);
        let rect_err = agent_rect
            .verify_foreground_not_changed()
            .await
            .expect_err("excluded_rects match must abort");
        assert!(rect_err.contains("excluded"));
    }

    #[tokio::test]
    async fn type_element_rechecks_foreground_between_click_and_type() {
        use std::sync::atomic::AtomicUsize;

        struct FocusStealUia {
            calls: AtomicUsize,
        }
        #[async_trait::async_trait]
        impl UiaProvider for FocusStealUia {
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                Ok(Vec::new())
            }
            async fn list_windows(&self) -> Result<Vec<crate::WindowInfo>, String> {
                let n = self.calls.fetch_add(1, Ordering::SeqCst);
                let hwnd = if n == 0 { 10 } else { 99 };
                Ok(vec![crate::WindowInfo {
                    hwnd,
                    title: if n == 0 { "Editor" } else { "Stealer" }.into(),
                    process_name: "app.exe".into(),
                    bounds: [0, 0, 1280, 720],
                    is_foreground: true,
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

        let snapshot = vec![UiElement {
            name: "Search".into(),
            control_type: "Edit".into(),
            bounds: [10, 150, 210, 180],
            is_enabled: true,
            is_password: false,
        }];
        let (mut agent, _rx) = test_agent(
            MockScreen,
            FocusStealUia {
                calls: AtomicUsize::new(0),
            },
            MockPlanner("done"),
            mock_injector(),
        );
        agent.last_fg_hwnd = Some(10);

        let err = agent
            .execute_command(
                &ActionCommand::TypeElement {
                    id: 1,
                    text: "sensitive".into(),
                },
                &snapshot,
                &[],
            )
            .await
            .expect_err("focus steal between click and type must abort");
        assert!(err.contains("foreground window changed"));

        let executed = agent.injector.executed.lock().unwrap();
        assert_eq!(executed.len(), 1);
        assert!(matches!(executed[0], ActionCommand::Click { .. }));
    }

    #[tokio::test]
    async fn drag_and_drag_path_check_excluded_rects_and_foreground_change() {
        use std::sync::atomic::AtomicUsize;

        struct SwitchUia(AtomicUsize);
        #[async_trait::async_trait]
        impl UiaProvider for SwitchUia {
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                Ok(Vec::new())
            }
            async fn list_windows(&self) -> Result<Vec<crate::WindowInfo>, String> {
                let n = self.0.fetch_add(1, Ordering::SeqCst);
                Ok(vec![crate::WindowInfo {
                    hwnd: if n == 0 { 10 } else { 99 },
                    title: "Canvas".into(),
                    process_name: "mspaint.exe".into(),
                    bounds: [0, 0, 1280, 720],
                    is_foreground: true,
                }])
            }
        }

        let (mut agent, _rx) = test_agent(
            MockScreen,
            SwitchUia(AtomicUsize::new(0)),
            MockPlanner("done"),
            mock_injector(),
        );
        agent.last_fg_hwnd = Some(10);
        let rects = [[100, 100, 300, 300]];

        let err_drag_start = agent
            .execute_command(
                &ActionCommand::Drag {
                    x1: 150,
                    y1: 150,
                    x2: 400,
                    y2: 400,
                },
                &[],
                &rects,
            )
            .await
            .expect_err("drag start inside excluded rect must abort");
        assert!(err_drag_start.contains("excluded"));

        let err_drag_end = agent
            .execute_command(
                &ActionCommand::Drag {
                    x1: 20,
                    y1: 20,
                    x2: 250,
                    y2: 250,
                },
                &[],
                &rects,
            )
            .await
            .expect_err("drag end inside excluded rect must abort");
        assert!(err_drag_end.contains("excluded"));

        let err_path_mid = agent
            .execute_command(
                &ActionCommand::DragPath {
                    points: vec![(10, 10), (200, 200), (500, 500)],
                },
                &[],
                &rects,
            )
            .await
            .expect_err("drag_path waypoint inside excluded rect must abort");
        assert!(err_path_mid.contains("excluded"));

        let err_short = agent
            .execute_command(
                &ActionCommand::DragPath {
                    points: vec![(10, 10)],
                },
                &[],
                &[],
            )
            .await
            .expect_err("drag_path with <2 points must abort");
        assert!(err_short.contains("2..=64"));

        // Clear drag succeeds when foreground matches (call 0 -> hwnd 10).
        agent
            .execute_command(
                &ActionCommand::Drag {
                    x1: 10,
                    y1: 20,
                    x2: 80,
                    y2: 90,
                },
                &[],
                &rects,
            )
            .await
            .unwrap();
        assert_eq!(agent.injector.executed.lock().unwrap().len(), 1);

        // Next clear drag_path fails closed because foreground changed (call 1 -> hwnd 99).
        let err_fg = agent
            .execute_command(
                &ActionCommand::DragPath {
                    points: vec![(10, 10), (50, 50), (90, 90)],
                },
                &[],
                &rects,
            )
            .await
            .expect_err("foreground change must abort drag_path");
        assert!(err_fg.contains("foreground window changed"));
        assert_eq!(agent.injector.executed.lock().unwrap().len(), 1);
    }

    #[test]
    fn parse_plan_batches_up_to_12_drag_strokes_with_trailing_look() {
        let multi = [
            "drag_path 400,200 -> 360,280 -> 440,280 -> 400,200",
            "drag_path 360,280 -> 360,460 -> 440,460 -> 440,280",
            "drag_path 360,420 -> 320,490 -> 360,460",
            "drag_path 440,420 -> 480,490 -> 440,460",
            "drag 385 330 415 360",
            "look \"verify rocket\"",
        ]
        .join("\n");
        let parsed = parse_plan(&multi, 12).expect("valid multi-stroke plan");
        assert_eq!(parsed.len(), 6);
        assert!(matches!(parsed[5].1, crate::ActionCommand::Look { .. }));

        // Non-drag command after a stroke stops batching cleanly.
        let mixed = "drag 10 10 20 20\ndone \"early\"";
        assert_eq!(parse_plan(mixed, 12).unwrap().len(), 1);
    }

    #[tokio::test]
    async fn drag_and_drag_path_are_mutating_and_watch_padded_bbox() {
        struct RecordingScreen(Arc<Mutex<Vec<Option<[i32; 4]>>>>);
        #[async_trait::async_trait]
        impl ScreenSource for RecordingScreen {
            async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
                Ok(None)
            }
            fn watch_progress(&mut self, bounds: Option<[i32; 4]>) {
                self.0.lock().unwrap().push(bounds);
            }
        }

        let watched = Arc::new(Mutex::new(Vec::new()));
        let (mut agent, _rx) = test_agent(
            RecordingScreen(Arc::clone(&watched)),
            MockUia,
            MockPlanner("drag 400,300 -> 100,200"),
            mock_injector(),
        );
        assert!(agent.run_step("draw line").await.unwrap());
        agent.planner = MockPlanner("drag_path 50,60 -> 150,20 -> 120,240");
        assert!(agent.run_step("draw triangle").await.unwrap());

        let recorded = watched.lock().unwrap();
        assert_eq!(
            *recorded,
            vec![Some([68, 168, 432, 332]), Some([18, -12, 182, 272]),]
        );
    }

    #[test]
    fn goal_requires_vision_triggers_for_visual_and_canvas_tasks() {
        for goal in [
            "open paint",
            "sketch a flowchart",
            "open whiteboard",
            "inspect figma frame",
            "open excalidraw",
            "build a system diagram",
            "review page design",
            "check the layout",
            "plot quarterly sales",
        ] {
            assert!(
                AgentLoop::<MockScreen, MockUia, MockPlanner, MockInjector>::goal_requires_vision(
                    goal
                ),
                "expected vision trigger for: {goal}"
            );
        }
        assert!(
            !AgentLoop::<MockScreen, MockUia, MockPlanner, MockInjector>::goal_requires_vision(
                "open calculator"
            )
        );
    }

    #[test]
    fn format_open_window_includes_bounds_and_center_only_for_foreground() {
        let fg = crate::WindowInfo {
            hwnd: 1,
            title: "Untitled - Paint".to_string(),
            process_name: "mspaint.exe".to_string(),
            bounds: [100, 50, 1300, 850],
            is_foreground: true,
        };
        let bg = crate::WindowInfo {
            hwnd: 2,
            title: "Notepad".to_string(),
            process_name: "notepad.exe".to_string(),
            bounds: [0, 0, 800, 600],
            is_foreground: false,
        };
        assert_eq!(
            AgentLoop::<MockScreen, MockUia, MockPlanner, MockInjector>::format_open_window(&fg),
            "- [mspaint.exe] \"Untitled - Paint\" (1200x800 at 100,50..1300,850, center 700,450) [FOREGROUND]"
        );
        assert_eq!(
            AgentLoop::<MockScreen, MockUia, MockPlanner, MockInjector>::format_open_window(&bg),
            "- [notepad.exe] \"Notepad\" (800x600)"
        );
    }

    #[tokio::test]
    async fn privacy_preflight_retries_once_when_foreground_is_transiently_missing() {
        use std::sync::atomic::AtomicUsize;

        struct StrictScreen;
        #[async_trait::async_trait]
        impl ScreenSource for StrictScreen {
            fn requires_privacy_preflight(&self) -> bool {
                true
            }
            async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
                Ok(None)
            }
        }

        struct FlakyForegroundUia {
            calls: AtomicUsize,
            always_missing: bool,
        }
        #[async_trait::async_trait]
        impl UiaProvider for FlakyForegroundUia {
            async fn list_windows(&self) -> Result<Vec<crate::WindowInfo>, String> {
                let n = self.calls.fetch_add(1, Ordering::SeqCst);
                if self.always_missing || n == 0 {
                    return Ok(vec![crate::WindowInfo {
                        hwnd: 1,
                        title: "Paint".into(),
                        process_name: "mspaint.exe".into(),
                        bounds: [0, 0, 1280, 720],
                        is_foreground: false,
                    }]);
                }
                Ok(vec![crate::WindowInfo {
                    hwnd: 1,
                    title: "Paint".into(),
                    process_name: "mspaint.exe".into(),
                    bounds: [0, 0, 1280, 720],
                    is_foreground: true,
                }])
            }
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                Ok(Vec::new())
            }
        }

        let (mut agent, _rx) = test_agent(
            StrictScreen,
            FlakyForegroundUia {
                calls: AtomicUsize::new(0),
                always_missing: false,
            },
            MockPlanner("click 10 10"),
            mock_injector(),
        );
        assert!(agent.run_step("draw").await.unwrap());
        // 1st empty + 2nd foreground ok + verify_foreground_not_changed before click.
        assert_eq!(agent.uia.calls.load(Ordering::SeqCst), 3);
        assert_eq!(agent.injector.executed.lock().unwrap().len(), 1);

        let (mut agent_fail, _rx2) = test_agent(
            StrictScreen,
            FlakyForegroundUia {
                calls: AtomicUsize::new(0),
                always_missing: true,
            },
            MockPlanner("click 10 10"),
            mock_injector(),
        );
        let err = agent_fail.run_step("draw").await.unwrap_err();
        assert_eq!(err, "Cannot verify foreground window for private capture");
        assert_eq!(agent_fail.uia.calls.load(Ordering::SeqCst), 2);
        assert!(agent_fail.injector.executed.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn foreground_window_fallback_keeps_privacy_fail_closed() {
        struct PolicyScreen {
            private_capture: bool,
            excluded: Vec<String>,
        }
        #[async_trait::async_trait]
        impl ScreenSource for PolicyScreen {
            fn requires_privacy_preflight(&self) -> bool {
                true
            }
            fn private_capture(&self) -> bool {
                self.private_capture
            }
            fn excluded_apps(&self) -> &[String] {
                &self.excluded
            }
            async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
                Ok(None)
            }
        }
        struct FallbackOnlyUia(Option<crate::WindowInfo>);
        #[async_trait::async_trait]
        impl UiaProvider for FallbackOnlyUia {
            async fn list_windows(&self) -> Result<Vec<crate::WindowInfo>, String> {
                Ok(Vec::new())
            }
            async fn foreground_window(&self) -> Result<Option<crate::WindowInfo>, String> {
                Ok(self.0.clone())
            }
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                Ok(Vec::new())
            }
        }

        let desktop = crate::WindowInfo {
            hwnd: 1,
            title: "Program Manager".into(),
            process_name: "explorer.exe".into(),
            bounds: [0, 0, 1920, 1080],
            is_foreground: true,
        };
        let untitled = crate::WindowInfo {
            hwnd: 2,
            title: String::new(),
            process_name: String::new(),
            bounds: [0, 0, 800, 600],
            is_foreground: true,
        };
        let excluded_win = crate::WindowInfo {
            hwnd: 3,
            title: "KeePassXC".into(),
            process_name: "keepassxc.exe".into(),
            bounds: [0, 0, 800, 600],
            is_foreground: true,
        };

        // Desktop focused without private_capture proceeds safely.
        let (mut agent_ok, _rx) = test_agent(
            PolicyScreen {
                private_capture: false,
                excluded: Vec::new(),
            },
            FallbackOnlyUia(Some(desktop.clone())),
            MockPlanner("wait 10"),
            mock_injector(),
        );
        assert!(agent_ok.run_step("wait").await.unwrap());

        // Desktop focused with private_capture fails closed with clear message.
        let (mut agent_priv, _rx2) = test_agent(
            PolicyScreen {
                private_capture: true,
                excluded: Vec::new(),
            },
            FallbackOnlyUia(Some(desktop)),
            MockPlanner("wait 10"),
            mock_injector(),
        );
        let err = agent_priv.run_step("wait").await.unwrap_err();
        assert!(err.contains("Desktop is focused"), "got {err}");

        // Untitled/elevated window with excluded_apps fails closed.
        let (mut agent_elevated, _rx3) = test_agent(
            PolicyScreen {
                private_capture: false,
                excluded: vec!["keepassxc".into()],
            },
            FallbackOnlyUia(Some(untitled)),
            MockPlanner("wait 10"),
            mock_injector(),
        );
        let err = agent_elevated.run_step("wait").await.unwrap_err();
        assert!(err.contains("excluded apps"), "got {err}");

        // Excluded foreground window fails closed.
        let (mut agent_excl, _rx4) = test_agent(
            PolicyScreen {
                private_capture: false,
                excluded: vec!["keepassxc".into()],
            },
            FallbackOnlyUia(Some(excluded_win)),
            MockPlanner("wait 10"),
            mock_injector(),
        );
        let err = agent_excl.run_step("wait").await.unwrap_err();
        assert_eq!(err, "Foreground app excluded from capture");
    }

    #[tokio::test]
    async fn ranked_controls_keeps_top_toolbar_above_non_primary_and_emits_more_controls() {
        let existing_toolbar = UiElement {
            name: "Pencil".into(),
            control_type: "Button".into(),
            bounds: [10, 60, 40, 90],
            is_enabled: true,
            is_password: false,
        };
        let new_static_text = UiElement {
            name: "Status hint".into(),
            control_type: "Text".into(),
            bounds: [10, 300, 140, 320],
            is_enabled: true,
            is_password: false,
        };
        let existing_image = UiElement {
            name: "Canvas bg".into(),
            control_type: "Image".into(),
            bounds: [10, 200, 500, 500],
            is_enabled: true,
            is_password: false,
        };
        let elements = vec![existing_image, new_static_text, existing_toolbar];
        let mut prev_keys = HashSet::new();
        prev_keys.insert(("Button", "Pencil"));
        prev_keys.insert(("Image", "Canvas bg"));

        let ranked = ranked_controls_with_prev(&elements, &prev_keys);
        assert_eq!(
            ranked.iter().map(|(idx, _, _)| *idx).collect::<Vec<_>>(),
            vec![2, 1, 0],
            "existing primary toolbar control at y<120 must rank above non-primary Text/Image"
        );

        // Overflow test: >64 primary controls plus duplicates, whitespace, empty, password, and non-primary.
        struct OverflowUia(Vec<UiElement>);
        #[async_trait::async_trait]
        impl UiaProvider for OverflowUia {
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                Ok(self.0.clone())
            }
        }
        struct RecordingPlanner(Mutex<Vec<String>>);
        #[async_trait::async_trait]
        impl PlannerBackend for RecordingPlanner {
            async fn plan_next_line(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                ui_summary: &str,
            ) -> Result<String, String> {
                self.0.lock().unwrap().push(ui_summary.to_string());
                Ok("wait 10".into())
            }
        }

        let mut many = Vec::new();
        for i in 0..64 {
            many.push(UiElement {
                name: format!("Main {i}"),
                control_type: "Button".into(),
                bounds: [0, 200 + i, 50, 220 + i],
                is_enabled: true,
                is_password: false,
            });
        }
        // Non-primary overflow should be excluded from <more_controls>.
        many.push(UiElement {
            name: "Ignored Label".into(),
            control_type: "Text".into(),
            bounds: [0, 300, 50, 320],
            is_enabled: true,
            is_password: false,
        });
        // Password field overflow should be excluded.
        many.push(UiElement {
            name: "secret".into(),
            control_type: "Edit".into(),
            bounds: [0, 320, 50, 340],
            is_enabled: true,
            is_password: true,
        });
        // Duplicate / trimmed / empty overflow names + enough to exceed cap of 60.
        many.push(UiElement {
            name: "  Pencil  ".into(),
            control_type: "Button".into(),
            bounds: [10, 40, 40, 70],
            is_enabled: true,
            is_password: false,
        });
        many.push(UiElement {
            name: "Pencil".into(),
            control_type: "MenuItem".into(),
            bounds: [50, 40, 80, 70],
            is_enabled: true,
            is_password: false,
        });
        many.push(UiElement {
            name: "   ".into(),
            control_type: "Edit".into(),
            bounds: [90, 40, 120, 70],
            is_enabled: true,
            is_password: false,
        });
        for i in 0..65 {
            many.push(UiElement {
                name: format!("Extra {i}"),
                control_type: "Button".into(),
                bounds: [i, 40, i + 20, 70],
                is_enabled: true,
                is_password: false,
            });
        }

        let (mut agent, _rx) = test_agent(
            MockScreen,
            OverflowUia(many),
            RecordingPlanner(Mutex::new(Vec::new())),
            mock_injector(),
        );
        assert!(agent.run_step("paint").await.unwrap());
        let summary = agent.planner.0.lock().unwrap()[0].clone();
        let start = summary
            .find("<more_controls>")
            .expect("expected <more_controls> line on overflow");
        let end = summary[start..].find("</more_controls>").unwrap() + start;
        let inner = &summary[start + "<more_controls>".len()..end];
        let names: Vec<&str> = inner.split(", ").collect();
        assert_eq!(names.len(), 60);
        assert_eq!(names[0], "Pencil");
        assert_eq!(names[1], "Extra 0");
        assert_eq!(names[59], "Extra 58");
        assert!(!inner.contains("Ignored Label"));
        assert!(!inner.contains("[REDACTED]"));
        assert!(!inner.contains('\n'));
    }

    #[tokio::test]
    async fn streaming_exact_repeat_warns_and_skips_first_then_pauses_on_second() {
        struct RepeatStreamPlanner(&'static str);
        #[async_trait::async_trait]
        impl PlannerBackend for RepeatStreamPlanner {
            fn start_plan_stream(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Option<mpsc::Receiver<Result<String, String>>> {
                let (tx, rx) = mpsc::channel(2);
                let line = self.0.to_string();
                tokio::spawn(async move {
                    let _ = tx.send(Ok(line)).await;
                });
                Some(rx)
            }
            async fn plan_next_line(
                &self,
                _goal: &str,
                _frame: Option<&CapturedFrame>,
                _ui_summary: &str,
            ) -> Result<String, String> {
                unreachable!("start_plan_stream must be called")
            }
        }

        let (mut agent, mut rx) = test_agent(
            MockScreen,
            MockUia,
            RepeatStreamPlanner("click 225 72"),
            mock_injector(),
        );
        // Turn 1: executes normally.
        assert!(agent.run_step("draw mouse").await.unwrap());
        assert_eq!(agent.injector.executed.lock().unwrap().len(), 1);
        assert_eq!(agent.repeat_streak, 0);

        // Turn 2: 1st exact consecutive repeat warns and skips execution.
        assert!(agent.run_step("draw mouse").await.unwrap());
        assert_eq!(agent.injector.executed.lock().unwrap().len(), 1);
        assert_eq!(agent.repeat_streak, 1);
        assert_eq!(agent.feedback.len(), 1);
        assert!(agent.feedback[0].contains("click 225 72"));
        let mut saw_warning = false;
        while let Ok(ev) = rx.try_recv() {
            if let AgentEvent::Status(msg) = ev
                && msg.starts_with("Warning:")
            {
                saw_warning = true;
            }
        }
        assert!(saw_warning);

        // Turn 3: 2nd exact consecutive repeat pauses via repeat_streak >= 2 guard.
        assert!(!agent.run_step("draw mouse").await.unwrap());
        assert_eq!(agent.injector.executed.lock().unwrap().len(), 1);
        assert_eq!(agent.repeat_streak, 2);
        let mut saw_paused = false;
        while let Ok(ev) = rx.try_recv() {
            if let AgentEvent::Status(msg) = ev
                && msg.starts_with("Stopped: avoided repeating")
            {
                saw_paused = true;
            }
        }
        assert!(saw_paused);

        // Repeat-exempt scroll still executes consecutively when progress is not stalled.
        let (mut scroll_agent, _rx2) = test_agent(
            MockScreen,
            MockUia,
            RepeatStreamPlanner("scroll 0 -360"),
            mock_injector(),
        );
        assert!(scroll_agent.run_step("scroll down").await.unwrap());
        assert!(scroll_agent.run_step("scroll down").await.unwrap());
        assert_eq!(scroll_agent.injector.executed.lock().unwrap().len(), 2);
        assert_eq!(scroll_agent.repeat_streak, 0);
    }

    #[test]
    fn parse_plan_supports_tool_setup_plus_12_strokes_and_trailing_look() {
        let mut lines = vec!["click 50 50".to_string()];
        for i in 0..12 {
            lines.push(format!(
                "drag {} {} {} {}",
                100 + i * 5,
                200,
                120 + i * 5,
                250
            ));
        }
        lines.push("look \"check\"".to_string());
        let raw = lines.join("\n");
        let parsed = parse_plan(&raw, 30).unwrap();
        assert_eq!(parsed.len(), 14);
        assert!(matches!(parsed[0].1, crate::ActionCommand::Click { .. }));
        assert!(matches!(parsed[13].1, crate::ActionCommand::Look { .. }));
    }

    #[test]
    fn parse_plan_keeps_valid_drag_prefix_on_trailing_syntax_error() {
        let raw = "drag 100,200 -> 150,250\ndrag 160,200 -> 210,250\ndrag_path broken";
        let parsed = parse_plan(raw, 12).unwrap();
        assert_eq!(parsed.len(), 2);
    }

    #[test]
    fn render_recent_steps_preserves_setup_and_collapses_drag_runs() {
        let mut history = vec![
            "1. [desktop] launch \"mspaint\"".to_string(),
            "2. [mspaint.exe] click #3".to_string(),
        ];
        for i in 0..12 {
            history.push(format!(
                "{}. [mspaint.exe] drag_path {},200 -> {},260",
                i + 3,
                100 + i * 10,
                120 + i * 10
            ));
        }
        let rendered = render_recent_steps(&history);
        assert!(rendered.contains("launch \"mspaint\""));
        assert!(rendered.contains("click #3"));
        assert!(rendered.contains("3-14. [mspaint.exe] 12 strokes drawn"));
    }

    #[test]
    fn repeat_exempt_allows_nav_and_undo_but_keeps_toggles_guarded() {
        assert!(is_repeat_exempt(
            &parse_action_line("press \"down\"").unwrap()
        ));
        assert!(is_repeat_exempt(
            &parse_action_line("press \"ctrl+z\"").unwrap()
        ));
        assert!(is_repeat_exempt(
            &parse_action_line("press \"SHIFT+Tab\"").unwrap()
        ));
        assert!(!is_repeat_exempt(
            &parse_action_line("press \"ctrl+shift+i\"").unwrap()
        ));
        assert!(!is_repeat_exempt(
            &parse_action_line("press \"enter\"").unwrap()
        ));
    }

    #[tokio::test]
    async fn recoverable_guard_error_feeds_back_instead_of_killing_run() {
        struct ShiftedUia;
        #[async_trait::async_trait]
        impl UiaProvider for ShiftedUia {
            async fn snapshot_foreground(&self) -> Result<Vec<UiElement>, String> {
                Ok(vec![UiElement {
                    name: "Pencil".into(),
                    control_type: "Button".into(),
                    bounds: [10, 10, 50, 50],
                    is_enabled: true,
                    is_password: false,
                }])
            }
            async fn verify_element_bounds(
                &self,
                _name: &str,
                _control_type: &str,
                _expected_bounds: Option<[i32; 4]>,
            ) -> Result<Option<[i32; 4]>, String> {
                // Element shifted by >48px before click — must recover and replan.
                Ok(Some([120, 10, 160, 50]))
            }
        }
        let (mut agent, _rx) = test_agent(
            MockScreen,
            ShiftedUia,
            MockPlanner("click #1"),
            mock_injector(),
        );
        let keep_going = agent.run_step("select pencil").await.unwrap();
        assert!(
            keep_going,
            "shifted element pre-exec guard must recover and replan"
        );
        assert!(agent.injector.executed.lock().unwrap().is_empty());
        assert_eq!(agent.consecutive_errors, 1);
        assert!(agent.feedback.iter().any(|f| f.contains("shifted by")));
    }
}
