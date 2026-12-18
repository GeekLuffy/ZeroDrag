use crate::dsl::{ActionCommand, MediaAction, SnapDirection};

/// A single local fast-path action and optional post-execution delay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FastPathStep {
    pub command: ActionCommand,
    pub delay_ms: u64,
}

/// A locally resolved action plan that executes without cloud LLM calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FastPathPlan {
    Single(ActionCommand),
    Sequence {
        steps: Vec<FastPathStep>,
        done_summary: String,
    },
}

impl FastPathPlan {
    /// Converts the plan into an ordered list of steps and a completion summary.
    pub fn into_steps(self) -> (Vec<FastPathStep>, String) {
        match self {
            FastPathPlan::Single(cmd) => {
                let summary = format!("Executed (local): {}", format_action_command(&cmd));
                (
                    vec![FastPathStep {
                        command: cmd,
                        delay_ms: 0,
                    }],
                    summary,
                )
            }
            FastPathPlan::Sequence {
                steps,
                done_summary,
            } => (steps, done_summary),
        }
    }
}

const VISUAL_OR_AMBIGUOUS_CUES: &[&str] = &[
    "click",
    "on screen",
    "this",
    "that",
    "read",
    "summarize",
    "reply",
    "find",
    "play",
];

/// Attempts to resolve a user goal locally in <50ms without calling any LLM API.
/// Returns `None` for visual, ambiguous, or multi-step reasoning tasks.
pub fn try_resolve_local(goal: &str) -> Option<FastPathPlan> {
    let trimmed = goal.trim();
    if trimmed.is_empty() {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();

    // Exact standalone phrases (checked before cue guardrails so "copy that" works).
    match lower.as_str() {
        "copy" | "copy that" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+c".into(),
            }));
        }
        "paste" | "paste it" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+v".into(),
            }));
        }
        "undo" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+z".into(),
            }));
        }
        "scroll up" => {
            return Some(FastPathPlan::Single(ActionCommand::Scroll {
                dx: 0,
                dy: 360,
            }));
        }
        "scroll down" => {
            return Some(FastPathPlan::Single(ActionCommand::Scroll {
                dx: 0,
                dy: -360,
            }));
        }
        "open youtube" => {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://www.youtube.com".into(),
            }));
        }
        "mute" | "unmute" => {
            return Some(FastPathPlan::Single(ActionCommand::ToggleMute));
        }
        "play pause" | "play/pause" => {
            return Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::PlayPause,
            }));
        }
        "next track" => {
            return Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::Next,
            }));
        }
        "previous track" | "prev track" => {
            return Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::Prev,
            }));
        }
        "snap left" => {
            return Some(FastPathPlan::Single(ActionCommand::WindowSnap {
                direction: SnapDirection::Left,
            }));
        }
        "snap right" => {
            return Some(FastPathPlan::Single(ActionCommand::WindowSnap {
                direction: SnapDirection::Right,
            }));
        }
        "maximize window" => {
            return Some(FastPathPlan::Single(ActionCommand::WindowSnap {
                direction: SnapDirection::Maximize,
            }));
        }
        "minimize window" => {
            return Some(FastPathPlan::Single(ActionCommand::WindowSnap {
                direction: SnapDirection::Minimize,
            }));
        }
        _ => {}
    }

    // Volume control: "volume <n>" / "set volume to <n>%"
    if let Some(raw_pct) = strip_prefix_ci(trimmed, &lower, "set volume to ")
        .or_else(|| strip_prefix_ci(trimmed, &lower, "set volume "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "volume "))
        && let Ok(percent) = raw_pct.trim().trim_end_matches('%').trim().parse::<u8>()
        && percent <= 100
    {
        return Some(FastPathPlan::Single(ActionCommand::SetVolume { percent }));
    }

    // Guardrail: defer to the vision/reasoning planner if visual or ambiguous cues appear.
    if VISUAL_OR_AMBIGUOUS_CUES
        .iter()
        .any(|cue| contains_cue(&lower, cue))
    {
        return None;
    }

    // YouTube search: "search youtube for <q>" / "youtube <q>"
    if let Some(query) = strip_prefix_ci(trimmed, &lower, "search youtube for ")
        .or_else(|| strip_prefix_ci(trimmed, &lower, "youtube "))
        && !query.is_empty()
    {
        return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
            url: format!(
                "https://www.youtube.com/results?search_query={}",
                url_encode_query(query)
            ),
        }));
    }

    // Calculator sequence: "calculate <expr>" / "calc <expr>" / "open calculator and do <expr>"
    if let Some(raw_expr) = strip_prefix_ci(trimmed, &lower, "open calculator and do ")
        .or_else(|| strip_prefix_ci(trimmed, &lower, "calculate "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "calc "))
        && let Some(expr) = normalize_calc_expr(raw_expr)
    {
        return Some(FastPathPlan::Sequence {
            steps: vec![
                FastPathStep {
                    command: ActionCommand::LaunchApp {
                        target: "Calculator".into(),
                    },
                    delay_ms: 450,
                },
                FastPathStep {
                    command: ActionCommand::Type {
                        text: format!("{expr}="),
                    },
                    delay_ms: 0,
                },
            ],
            done_summary: format!("Calculated {expr} in Calculator"),
        });
    }

    // Direct URL open: "open <url>"
    if let Some(target) = strip_prefix_ci(trimmed, &lower, "open ")
        && !target.is_empty()
        && !target.contains(char::is_whitespace)
    {
        let target_lower = target.to_ascii_lowercase();
        if target_lower.starts_with("http://") || target_lower.starts_with("https://") {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: target.to_string(),
            }));
        }
        if target.contains('.') {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: format!("https://{target}"),
            }));
        }
    }

    // Single app launch: "open <app>" / "launch <app>" / "start <app>"
    if let Some(app) = strip_prefix_ci(trimmed, &lower, "open ")
        .or_else(|| strip_prefix_ci(trimmed, &lower, "launch "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "start "))
        && !app.is_empty()
        && !lower.contains(" and ")
    {
        return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
            target: app.to_string(),
        }));
    }

    // Window focus: "focus <win>" / "switch to <win>"
    if let Some(title) = strip_prefix_ci(trimmed, &lower, "focus ")
        .or_else(|| strip_prefix_ci(trimmed, &lower, "switch to "))
        && !title.is_empty()
    {
        return Some(FastPathPlan::Single(ActionCommand::FocusWindow {
            title: title.to_string(),
        }));
    }

    None
}

/// Formats an [`ActionCommand`] into a readable DSL line for logs and UI events.
pub fn format_action_command(cmd: &ActionCommand) -> String {
    match cmd {
        ActionCommand::Click { x, y } => format!("click {x} {y}"),
        ActionCommand::DoubleClick { x, y } => format!("double_click {x} {y}"),
        ActionCommand::RightClick { x, y } => format!("right_click {x} {y}"),
        ActionCommand::ClickElement { id } => format!("click #{id}"),
        ActionCommand::TypeElement { id, text } => format!("type #{id} \"{text}\""),
        ActionCommand::Move { x, y } => format!("move {x} {y}"),
        ActionCommand::Scroll { dx, dy } => format!("scroll {dx} {dy}"),
        ActionCommand::Type { text } => format!("type \"{text}\""),
        ActionCommand::Press { combo } => format!("press {combo}"),
        ActionCommand::InvokeElement { name } => format!("invoke \"{name}\""),
        ActionCommand::FocusWindow { title } => format!("focus \"{title}\""),
        ActionCommand::OpenUrl { url } => format!("open_url \"{url}\""),
        ActionCommand::LaunchApp { target } => format!("launch \"{target}\""),
        ActionCommand::ClipboardRead => "clipboard_read".into(),
        ActionCommand::ClipboardWrite { text } => format!("clipboard_write \"{text}\""),
        ActionCommand::SetVolume { percent } => format!("set_volume {percent}"),
        ActionCommand::ToggleMute => "mute".into(),
        ActionCommand::MediaKey { action } => {
            let label = match action {
                MediaAction::PlayPause => "play_pause",
                MediaAction::Next => "next",
                MediaAction::Prev => "prev",
            };
            format!("media \"{label}\"")
        }
        ActionCommand::WindowSnap { direction } => {
            let label = match direction {
                SnapDirection::Left => "left",
                SnapDirection::Right => "right",
                SnapDirection::Maximize => "max",
                SnapDirection::Minimize => "min",
            };
            format!("window_snap \"{label}\"")
        }
        ActionCommand::RunPowershellSafe { script } => format!("run_ps \"{script}\""),
        ActionCommand::Wait { ms } => format!("wait {ms}"),
        ActionCommand::AskUser { question } => format!("ask \"{question}\""),
        ActionCommand::Done { summary } => format!("done \"{summary}\""),
    }
}

fn strip_prefix_ci<'a>(original: &'a str, lower: &str, prefix: &str) -> Option<&'a str> {
    if lower.starts_with(prefix) {
        Some(original[prefix.len()..].trim())
    } else {
        None
    }
}

fn contains_cue(lower: &str, cue: &str) -> bool {
    let mut start = 0;
    while let Some(rel_idx) = lower[start..].find(cue) {
        let idx = start + rel_idx;
        let end = idx + cue.len();
        let before_ok = idx == 0
            || !lower[..idx]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric());
        let after_ok = end == lower.len()
            || !lower[end..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

fn url_encode_query(query: &str) -> String {
    let mut out = String::with_capacity(query.len());
    for byte in query.bytes() {
        match byte {
            b' ' => out.push('+'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn normalize_calc_expr(raw: &str) -> Option<String> {
    let mut s = raw.trim().to_ascii_lowercase();
    s = s.replace("divided by", "/");
    s = s.replace("times", "*");
    s = s.replace("plus", "+");
    s = s.replace("minus", "-");
    s = s.replace('x', "*");
    let normalized = s.trim().to_string();

    if normalized.is_empty() {
        return None;
    }

    let valid_chars = normalized.chars().all(|c| {
        c.is_ascii_digit() || matches!(c, '+' | '-' | '*' | '/' | '(' | ')' | '.' | '%' | ' ')
    });
    let has_digit = normalized.chars().any(|c| c.is_ascii_digit());
    let has_operator = normalized
        .chars()
        .any(|c| matches!(c, '+' | '-' | '*' | '/' | '%'));

    if valid_chars && has_digit && has_operator {
        Some(normalized)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_clipboard_and_navigation_shortcuts() {
        assert_eq!(
            try_resolve_local("copy"),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+c".into()
            }))
        );
        assert_eq!(
            try_resolve_local("Copy That"),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+c".into()
            }))
        );
        assert_eq!(
            try_resolve_local("paste it"),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+v".into()
            }))
        );
        assert_eq!(
            try_resolve_local("undo"),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+z".into()
            }))
        );
        assert_eq!(
            try_resolve_local("scroll up"),
            Some(FastPathPlan::Single(ActionCommand::Scroll {
                dx: 0,
                dy: 360
            }))
        );
        assert_eq!(
            try_resolve_local("scroll down"),
            Some(FastPathPlan::Single(ActionCommand::Scroll {
                dx: 0,
                dy: -360
            }))
        );
    }

    #[test]
    fn resolves_youtube_and_urls_preserving_casing() {
        assert_eq!(
            try_resolve_local("open youtube"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://www.youtube.com".into()
            }))
        );
        assert_eq!(
            try_resolve_local("Search YouTube for Rust Async & Tokio"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://www.youtube.com/results?search_query=Rust+Async+%26+Tokio".into()
            }))
        );
        assert_eq!(
            try_resolve_local("youtube LoFi Beats"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://www.youtube.com/results?search_query=LoFi+Beats".into()
            }))
        );
        assert_eq!(
            try_resolve_local("open https://example.com/MyPath"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://example.com/MyPath".into()
            }))
        );
        assert_eq!(
            try_resolve_local("open docs.rs/Tokio"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://docs.rs/Tokio".into()
            }))
        );
    }

    #[test]
    fn resolves_calculator_sequences() {
        let plan = try_resolve_local("open calculator and do 12 times 4").unwrap();
        assert_eq!(
            plan,
            FastPathPlan::Sequence {
                steps: vec![
                    FastPathStep {
                        command: ActionCommand::LaunchApp {
                            target: "Calculator".into()
                        },
                        delay_ms: 450,
                    },
                    FastPathStep {
                        command: ActionCommand::Type {
                            text: "12 * 4=".into()
                        },
                        delay_ms: 0,
                    },
                ],
                done_summary: "Calculated 12 * 4 in Calculator".into(),
            }
        );

        assert!(try_resolve_local("calc 100 divided by 5").is_some());
        assert!(try_resolve_local("calculate 7 plus 3 minus 2").is_some());
        assert!(try_resolve_local("calculate 9 x 8").is_some());
        assert_eq!(try_resolve_local("calculate 42"), None);
        assert_eq!(try_resolve_local("calculate hello world"), None);
    }

    #[test]
    fn resolves_app_launch_and_window_focus() {
        assert_eq!(
            try_resolve_local("open Notepad"),
            Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "Notepad".into()
            }))
        );
        assert_eq!(
            try_resolve_local("launch Spotify"),
            Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "Spotify".into()
            }))
        );
        assert_eq!(
            try_resolve_local("start Explorer"),
            Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "Explorer".into()
            }))
        );
        assert_eq!(try_resolve_local("open Notepad and write hello"), None);
        assert_eq!(
            try_resolve_local("focus Visual Studio Code"),
            Some(FastPathPlan::Single(ActionCommand::FocusWindow {
                title: "Visual Studio Code".into()
            }))
        );
        assert_eq!(
            try_resolve_local("switch to Discord"),
            Some(FastPathPlan::Single(ActionCommand::FocusWindow {
                title: "Discord".into()
            }))
        );
    }

    #[test]
    fn returns_none_for_visual_or_ambiguous_cues() {
        assert_eq!(try_resolve_local(""), None);
        assert_eq!(try_resolve_local("click the submit button"), None);
        assert_eq!(try_resolve_local("what is on screen"), None);
        assert_eq!(try_resolve_local("open this file"), None);
        assert_eq!(try_resolve_local("focus that window"), None);
        assert_eq!(try_resolve_local("read the email"), None);
        assert_eq!(try_resolve_local("summarize the page"), None);
        assert_eq!(try_resolve_local("reply to Alice"), None);
        assert_eq!(try_resolve_local("find the settings icon"), None);
        assert_eq!(try_resolve_local("play jazz on youtube"), None);
    }

    #[test]
    fn resolves_volume_media_and_window_snap_shortcuts() {
        assert_eq!(
            try_resolve_local("mute"),
            Some(FastPathPlan::Single(ActionCommand::ToggleMute))
        );
        assert_eq!(
            try_resolve_local("unmute"),
            Some(FastPathPlan::Single(ActionCommand::ToggleMute))
        );
        assert_eq!(
            try_resolve_local("volume 45"),
            Some(FastPathPlan::Single(ActionCommand::SetVolume {
                percent: 45
            }))
        );
        assert_eq!(
            try_resolve_local("set volume to 80%"),
            Some(FastPathPlan::Single(ActionCommand::SetVolume {
                percent: 80
            }))
        );
        assert_eq!(try_resolve_local("volume 150"), None);
        assert_eq!(
            try_resolve_local("play pause"),
            Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::PlayPause
            }))
        );
        assert_eq!(
            try_resolve_local("next track"),
            Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::Next
            }))
        );
        assert_eq!(
            try_resolve_local("previous track"),
            Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::Prev
            }))
        );
        assert_eq!(
            try_resolve_local("snap left"),
            Some(FastPathPlan::Single(ActionCommand::WindowSnap {
                direction: SnapDirection::Left
            }))
        );
        assert_eq!(
            try_resolve_local("snap right"),
            Some(FastPathPlan::Single(ActionCommand::WindowSnap {
                direction: SnapDirection::Right
            }))
        );
        assert_eq!(
            try_resolve_local("maximize window"),
            Some(FastPathPlan::Single(ActionCommand::WindowSnap {
                direction: SnapDirection::Maximize
            }))
        );
        assert_eq!(
            try_resolve_local("minimize window"),
            Some(FastPathPlan::Single(ActionCommand::WindowSnap {
                direction: SnapDirection::Minimize
            }))
        );
        assert_eq!(
            format_action_command(&ActionCommand::SetVolume { percent: 40 }),
            "set_volume 40"
        );
        assert_eq!(
            format_action_command(&ActionCommand::ToggleMute),
            "mute"
        );
        assert_eq!(
            format_action_command(&ActionCommand::MediaKey {
                action: MediaAction::Next
            }),
            "media \"next\""
        );
        assert_eq!(
            format_action_command(&ActionCommand::WindowSnap {
                direction: SnapDirection::Left
            }),
            "window_snap \"left\""
        );
        assert_eq!(
            format_action_command(&ActionCommand::RunPowershellSafe {
                script: "Get-Date".into()
            }),
            "run_ps \"Get-Date\""
        );
    }
}
