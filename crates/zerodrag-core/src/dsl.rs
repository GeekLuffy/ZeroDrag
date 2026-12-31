use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Media playback control key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaAction {
    PlayPause,
    Stop,
    Next,
    Prev,
}

/// Window snap direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SnapDirection {
    Left,
    Right,
    Maximize,
    Minimize,
}

/// Constrained 1-command-per-line action DSL emitted by the planner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionCommand {
    Click {
        x: i32,
        y: i32,
    },
    DoubleClick {
        x: i32,
        y: i32,
    },
    RightClick {
        x: i32,
        y: i32,
    },
    ClickElement {
        id: usize,
    },
    TypeElement {
        id: usize,
        text: String,
    },
    Move {
        x: i32,
        y: i32,
    },
    Drag {
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
    },
    DragPath {
        points: Vec<(i32, i32)>,
    },
    Scroll {
        dx: i32,
        dy: i32,
    },
    Type {
        text: String,
    },
    Press {
        combo: String,
    },
    InvokeElement {
        name: String,
    },
    FocusWindow {
        title: String,
    },
    CloseWindow {
        title: String,
    },
    OpenUrl {
        url: String,
    },
    LaunchApp {
        target: String,
    },
    ClipboardRead,
    ClipboardWrite {
        text: String,
    },
    SetVolume {
        percent: u8,
    },
    ToggleMute,
    MediaKey {
        action: MediaAction,
    },
    WindowSnap {
        direction: SnapDirection,
    },
    RunPowershellSafe {
        script: String,
    },
    #[cfg(target_os = "linux")]
    RunShell {
        script: String,
    },
    Wait {
        ms: u64,
    },
    Look {
        reason: String,
    },
    ExpectWindow {
        title: String,
        timeout_ms: u64,
    },
    ExpectText {
        text: String,
        timeout_ms: u64,
    },
    ExpectGone {
        text: String,
        timeout_ms: u64,
    },
    ExpectChange {
        timeout_ms: u64,
    },
    AskUser {
        question: String,
    },
    Done {
        summary: String,
    },
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DslError {
    #[error("empty command line")]
    Empty,
    #[error("unknown command: {0}")]
    UnknownCommand(String),
    #[error("invalid arguments for {0}: {1}")]
    InvalidArgs(String, String),
}

/// Parses a single planner output line into a typed `ActionCommand`.
pub fn parse_action_line(line: &str) -> Result<ActionCommand, DslError> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err(DslError::Empty);
    }

    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let verb = parts.next().unwrap_or_default().to_ascii_lowercase();
    let rest = parts.next().unwrap_or_default().trim();

    match verb.as_str() {
        "click" => {
            if let Some(id) = try_parse_element_id(rest) {
                Ok(ActionCommand::ClickElement { id })
            } else {
                let (x, y) = parse_xy("click", rest)?;
                Ok(ActionCommand::Click { x, y })
            }
        }
        "click_el" => {
            let id = try_parse_element_id(rest)
                .ok_or_else(|| DslError::InvalidArgs("click_el".into(), rest.to_string()))?;
            Ok(ActionCommand::ClickElement { id })
        }
        "double_click" => {
            let (x, y) = parse_xy("double_click", rest)?;
            Ok(ActionCommand::DoubleClick { x, y })
        }
        "right_click" => {
            let (x, y) = parse_xy("right_click", rest)?;
            Ok(ActionCommand::RightClick { x, y })
        }
        "move" => {
            let (x, y) = parse_xy("move", rest)?;
            Ok(ActionCommand::Move { x, y })
        }
        "drag" => {
            let points = parse_points("drag", rest)?;
            if points.len() != 2 {
                return Err(DslError::InvalidArgs(
                    "drag".into(),
                    format!("expected 2 coordinate pairs, got {}: {rest}", points.len()),
                ));
            }
            Ok(ActionCommand::Drag {
                x1: points[0].0,
                y1: points[0].1,
                x2: points[1].0,
                y2: points[1].1,
            })
        }
        "drag_path" => {
            let points = parse_points("drag_path", rest)?;
            if !(2..=64).contains(&points.len()) {
                return Err(DslError::InvalidArgs(
                    "drag_path".into(),
                    format!("expected 2..=64 coordinate pairs, got {}", points.len()),
                ));
            }
            Ok(ActionCommand::DragPath { points })
        }
        "scroll" => {
            let (dx, dy) = parse_xy("scroll", rest)?;
            Ok(ActionCommand::Scroll { dx, dy })
        }
        "type" => {
            let mut split = rest.splitn(2, char::is_whitespace);
            if let (Some(first), Some(tail)) = (split.next(), split.next())
                && let Some(id) = try_parse_element_id(first)
            {
                return Ok(ActionCommand::TypeElement {
                    id,
                    text: unquote(tail),
                });
            }
            if try_parse_element_id(rest).is_some() {
                return Err(DslError::InvalidArgs(
                    "type".into(),
                    "missing text for element".into(),
                ));
            }
            let text = unquote(rest);
            if text.eq_ignore_ascii_case("{ENTER}") {
                return Ok(ActionCommand::Press {
                    combo: "enter".to_string(),
                });
            }
            Ok(ActionCommand::Type { text })
        }
        "type_el" => {
            let mut split = rest.splitn(2, char::is_whitespace);
            let id = split
                .next()
                .and_then(try_parse_element_id)
                .ok_or_else(|| DslError::InvalidArgs("type_el".into(), rest.to_string()))?;
            let text = split.next().map(unquote).unwrap_or_default();
            Ok(ActionCommand::TypeElement { id, text })
        }
        "press" => {
            if rest.is_empty() {
                return Err(DslError::InvalidArgs(
                    "press".into(),
                    "missing key combo".into(),
                ));
            }
            Ok(ActionCommand::Press {
                combo: unquote(rest),
            })
        }
        "invoke" => {
            if rest.is_empty() {
                return Err(DslError::InvalidArgs(
                    "invoke".into(),
                    "missing element name".into(),
                ));
            }
            Ok(ActionCommand::InvokeElement {
                name: unquote(rest),
            })
        }
        "focus" => {
            if rest.is_empty() {
                return Err(DslError::InvalidArgs(
                    "focus".into(),
                    "missing window title".into(),
                ));
            }
            Ok(ActionCommand::FocusWindow {
                title: unquote(rest),
            })
        }
        "close" => {
            let title = unquote(rest);
            if title.is_empty() {
                return Err(DslError::InvalidArgs(
                    "close".into(),
                    "missing window title".into(),
                ));
            }
            Ok(ActionCommand::CloseWindow { title })
        }
        "open_url" => {
            let url = unquote(rest);
            if url.is_empty() {
                return Err(DslError::InvalidArgs(
                    "open_url".into(),
                    "missing URL".into(),
                ));
            }
            Ok(ActionCommand::OpenUrl { url })
        }
        "launch" | "launch_app" => {
            let target = unquote(rest);
            if target.is_empty() {
                return Err(DslError::InvalidArgs(
                    "launch".into(),
                    "missing application target".into(),
                ));
            }
            Ok(ActionCommand::LaunchApp { target })
        }
        "clipboard_read" => Ok(ActionCommand::ClipboardRead),
        "clipboard_write" => Ok(ActionCommand::ClipboardWrite {
            text: unquote(rest),
        }),
        "set_volume" => {
            let raw = unquote(rest);
            let cleaned = raw.trim().trim_end_matches('%').trim();
            let percent = cleaned
                .parse::<u8>()
                .ok()
                .filter(|&p| p <= 100)
                .ok_or_else(|| DslError::InvalidArgs("set_volume".into(), rest.to_string()))?;
            Ok(ActionCommand::SetVolume { percent })
        }
        "mute" | "toggle_mute" => Ok(ActionCommand::ToggleMute),
        "media" => {
            let action = match unquote(rest).to_ascii_lowercase().as_str() {
                "play_pause" | "playpause" | "play" | "pause" => MediaAction::PlayPause,
                "stop" => MediaAction::Stop,
                "next" | "next_track" => MediaAction::Next,
                "prev" | "previous" | "prev_track" => MediaAction::Prev,
                _ => return Err(DslError::InvalidArgs("media".into(), rest.to_string())),
            };
            Ok(ActionCommand::MediaKey { action })
        }
        "window_snap" => {
            let direction = match unquote(rest).to_ascii_lowercase().as_str() {
                "left" => SnapDirection::Left,
                "right" => SnapDirection::Right,
                "max" | "maximize" => SnapDirection::Maximize,
                "min" | "minimize" => SnapDirection::Minimize,
                _ => {
                    return Err(DslError::InvalidArgs(
                        "window_snap".into(),
                        rest.to_string(),
                    ));
                }
            };
            Ok(ActionCommand::WindowSnap { direction })
        }
        #[cfg(target_os = "linux")]
        "run_sh" => {
            let script = unquote(rest);
            if script.trim().is_empty()
                || script.contains(char::is_control)
                || script.starts_with('-')
            {
                return Err(DslError::InvalidArgs(
                    "run_sh".into(),
                    "expected a single shell command".into(),
                ));
            }
            Ok(ActionCommand::RunShell { script })
        }
        "run_ps" => {
            let script = unquote(rest);
            if script.is_empty() {
                return Err(DslError::InvalidArgs(
                    "run_ps".into(),
                    "missing script".into(),
                ));
            }
            Ok(ActionCommand::RunPowershellSafe { script })
        }
        "wait" => {
            let ms = rest
                .parse::<u64>()
                .map_err(|_| DslError::InvalidArgs("wait".into(), rest.to_string()))?
                .min(30_000);
            Ok(ActionCommand::Wait { ms })
        }
        "look" => Ok(ActionCommand::Look {
            reason: unquote(rest),
        }),
        "expect_window" => {
            let (title, timeout_ms) = parse_expect_args("expect_window", rest)?;
            Ok(ActionCommand::ExpectWindow { title, timeout_ms })
        }
        "expect_text" => {
            let (text, timeout_ms) = parse_expect_args("expect_text", rest)?;
            Ok(ActionCommand::ExpectText { text, timeout_ms })
        }
        "expect_gone" => {
            let (text, timeout_ms) = parse_expect_args("expect_gone", rest)?;
            Ok(ActionCommand::ExpectGone { text, timeout_ms })
        }
        "expect_change" => {
            let trimmed = rest.trim();
            let timeout_ms = if trimmed.is_empty() {
                1200
            } else {
                trimmed
                    .parse::<u64>()
                    .map_err(|_| DslError::InvalidArgs("expect_change".into(), rest.to_string()))?
                    .clamp(100, 5000)
            };
            Ok(ActionCommand::ExpectChange { timeout_ms })
        }
        "ask" => Ok(ActionCommand::AskUser {
            question: unquote(rest),
        }),
        "done" => Ok(ActionCommand::Done {
            summary: unquote(rest),
        }),
        _ => Err(DslError::UnknownCommand(verb)),
    }
}

fn parse_expect_args(verb: &str, rest: &str) -> Result<(String, u64), DslError> {
    let trimmed = rest.trim();
    if trimmed.is_empty() {
        return Err(DslError::InvalidArgs(
            verb.into(),
            "missing expected target".into(),
        ));
    }
    let (target_raw, timeout_ms) = if let Some(after_open) = trimmed.strip_prefix('"') {
        let mut escaped = false;
        let mut end_idx = None;
        for (i, ch) in after_open.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                end_idx = Some(i);
                break;
            }
        }
        if let Some(end) = end_idx {
            let quoted = &trimmed[..end + 2];
            let tail = trimmed[end + 2..].trim();
            let ms = if tail.is_empty() {
                1500
            } else {
                tail.parse::<u64>()
                    .map_err(|_| DslError::InvalidArgs(verb.into(), rest.to_string()))?
                    .clamp(100, 5000)
            };
            (quoted, ms)
        } else {
            (trimmed, 1500)
        }
    } else {
        (trimmed, 1500)
    };
    let target = unquote(target_raw);
    if target.is_empty() {
        return Err(DslError::InvalidArgs(
            verb.into(),
            "empty expected target".into(),
        ));
    }
    Ok((target, timeout_ms))
}

fn strip_trailing_markup(token: &str) -> &str {
    let trimmed = token.trim();
    if let Some(idx) = trimmed.rfind("[/")
        && trimmed.ends_with(']')
    {
        return trimmed[..idx].trim();
    }
    trimmed
}

fn try_parse_element_id(token: &str) -> Option<usize> {
    let trimmed = strip_trailing_markup(token);
    let num = trimmed.strip_prefix('#')?;
    let id = num.parse::<usize>().ok()?;
    (id > 0).then_some(id)
}

fn parse_xy(verb: &str, rest: &str) -> Result<(i32, i32), DslError> {
    let cleaned = strip_trailing_markup(rest);
    let coords: Vec<&str> = cleaned.split_whitespace().collect();
    if coords.len() != 2 {
        return Err(DslError::InvalidArgs(verb.into(), rest.to_string()));
    }
    let x = coords[0]
        .parse::<i32>()
        .map_err(|_| DslError::InvalidArgs(verb.into(), rest.to_string()))?;
    let y = coords[1]
        .parse::<i32>()
        .map_err(|_| DslError::InvalidArgs(verb.into(), rest.to_string()))?;
    Ok((x, y))
}

fn parse_coord_i32(verb: &str, raw: &str, rest: &str) -> Result<i32, DslError> {
    if let Ok(v) = raw.parse::<i32>() {
        return Ok(v);
    }
    let f = raw
        .parse::<f64>()
        .map_err(|_| DslError::InvalidArgs(verb.into(), rest.to_string()))?;
    if !f.is_finite() || f < i32::MIN as f64 || f > i32::MAX as f64 {
        return Err(DslError::InvalidArgs(verb.into(), rest.to_string()));
    }
    Ok(f.round() as i32)
}

fn parse_points(verb: &str, rest: &str) -> Result<Vec<(i32, i32)>, DslError> {
    let cleaned = strip_trailing_markup(rest);
    if cleaned.is_empty() {
        return Err(DslError::InvalidArgs(verb.into(), rest.to_string()));
    }
    let mut points = Vec::new();
    for segment in cleaned.split("->") {
        let seg = segment.trim();
        if seg.is_empty() {
            return Err(DslError::InvalidArgs(verb.into(), rest.to_string()));
        }
        if seg.starts_with(',') || seg.ends_with(',') || seg.contains(",,") {
            return Err(DslError::InvalidArgs(verb.into(), rest.to_string()));
        }
        let mut pending_x: Option<i32> = None;
        let mut expect_y_after_comma = false;
        let mut vals = Vec::new();
        for token in seg.split_whitespace() {
            if let Some(stripped) = token.strip_suffix(',') {
                if pending_x.is_some() || stripped.contains(',') || stripped.is_empty() {
                    return Err(DslError::InvalidArgs(verb.into(), rest.to_string()));
                }
                pending_x = Some(parse_coord_i32(verb, stripped, rest)?);
                expect_y_after_comma = true;
            } else if token.contains(',') {
                if pending_x.is_some() {
                    return Err(DslError::InvalidArgs(
                        verb.into(),
                        format!("unexpected coordinate pair after single value: {rest}"),
                    ));
                }
                let mut parts = token.split(',');
                let x_str = parts.next().unwrap_or_default();
                let y_str = parts.next().unwrap_or_default();
                if parts.next().is_some() || x_str.is_empty() || y_str.is_empty() {
                    return Err(DslError::InvalidArgs(verb.into(), rest.to_string()));
                }
                vals.push(parse_coord_i32(verb, x_str, rest)?);
                vals.push(parse_coord_i32(verb, y_str, rest)?);
            } else {
                let v = parse_coord_i32(verb, token, rest)?;
                if let Some(x) = pending_x.take() {
                    expect_y_after_comma = false;
                    vals.push(x);
                    vals.push(v);
                } else {
                    pending_x = Some(v);
                }
            }
        }
        if pending_x.is_some() || expect_y_after_comma || vals.is_empty() {
            return Err(DslError::InvalidArgs(
                verb.into(),
                format!("odd or missing coordinates: {rest}"),
            ));
        }
        for &[x, y] in vals.as_chunks::<2>().0 {
            points.push((x, y));
        }
    }
    Ok(points)
}

fn unquote(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let inner = &trimmed[1..trimmed.len() - 1];
        if !inner.contains('\\') {
            return inner.to_string();
        }
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        out
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_click_and_type() {
        assert_eq!(
            parse_action_line("click 420 680").unwrap(),
            ActionCommand::Click { x: 420, y: 680 }
        );
        assert_eq!(
            parse_action_line(r#"type "hello world""#).unwrap(),
            ActionCommand::Type {
                text: "hello world".into()
            }
        );
    }

    #[test]
    fn rejects_unknown_command() {
        assert!(matches!(
            parse_action_line("eval rm -rf /"),
            Err(DslError::UnknownCommand(_))
        ));
    }

    #[test]
    fn strips_trailing_closing_tag_from_element_id() {
        assert_eq!(
            parse_action_line("click #20[/command]").unwrap(),
            ActionCommand::ClickElement { id: 20 }
        );
        assert_eq!(
            parse_action_line("click_el #7[/action]").unwrap(),
            ActionCommand::ClickElement { id: 7 }
        );
    }

    #[test]
    fn parses_element_and_windows_actions() {
        assert_eq!(
            parse_action_line("click #4").unwrap(),
            ActionCommand::ClickElement { id: 4 }
        );
        assert_eq!(
            parse_action_line(r#"type #2 "search query""#).unwrap(),
            ActionCommand::TypeElement {
                id: 2,
                text: "search query".into()
            }
        );
        assert_eq!(
            parse_action_line(r#"open_url "https://www.youtube.com""#).unwrap(),
            ActionCommand::OpenUrl {
                url: "https://www.youtube.com".into()
            }
        );
        assert_eq!(
            parse_action_line(r#"launch "notepad.exe""#).unwrap(),
            ActionCommand::LaunchApp {
                target: "notepad.exe".into()
            }
        );
        assert_eq!(
            parse_action_line("clipboard_read").unwrap(),
            ActionCommand::ClipboardRead
        );
        assert_eq!(
            parse_action_line(r#"close "Calculator""#).unwrap(),
            ActionCommand::CloseWindow {
                title: "Calculator".into()
            }
        );
        assert!(matches!(
            parse_action_line("close"),
            Err(DslError::InvalidArgs(_, _))
        ));
    }

    #[test]
    fn parses_native_windows_system_actions() {
        assert_eq!(
            parse_action_line("set_volume 40").unwrap(),
            ActionCommand::SetVolume { percent: 40 }
        );
        assert!(matches!(
            parse_action_line("set_volume 120"),
            Err(DslError::InvalidArgs(_, _))
        ));
        assert_eq!(
            parse_action_line("mute").unwrap(),
            ActionCommand::ToggleMute
        );
        assert_eq!(
            parse_action_line(r#"media "play_pause""#).unwrap(),
            ActionCommand::MediaKey {
                action: MediaAction::PlayPause
            }
        );
        assert_eq!(
            parse_action_line(r#"media "next""#).unwrap(),
            ActionCommand::MediaKey {
                action: MediaAction::Next
            }
        );
        assert_eq!(
            parse_action_line(r#"media "prev""#).unwrap(),
            ActionCommand::MediaKey {
                action: MediaAction::Prev
            }
        );
        assert!(matches!(
            parse_action_line(r#"media "shuffle""#),
            Err(DslError::InvalidArgs(_, _))
        ));
        assert_eq!(
            parse_action_line(r#"window_snap "left""#).unwrap(),
            ActionCommand::WindowSnap {
                direction: SnapDirection::Left
            }
        );
        assert_eq!(
            parse_action_line(r#"window_snap "right""#).unwrap(),
            ActionCommand::WindowSnap {
                direction: SnapDirection::Right
            }
        );
        assert_eq!(
            parse_action_line(r#"window_snap "max""#).unwrap(),
            ActionCommand::WindowSnap {
                direction: SnapDirection::Maximize
            }
        );
        assert_eq!(
            parse_action_line(r#"window_snap "min""#).unwrap(),
            ActionCommand::WindowSnap {
                direction: SnapDirection::Minimize
            }
        );
        assert!(matches!(
            parse_action_line(r#"window_snap "up""#),
            Err(DslError::InvalidArgs(_, _))
        ));
        assert_eq!(
            parse_action_line(r#"run_ps "Get-Date""#).unwrap(),
            ActionCommand::RunPowershellSafe {
                script: "Get-Date".into()
            }
        );
        assert!(matches!(
            parse_action_line("run_ps"),
            Err(DslError::InvalidArgs(_, _))
        ));
    }

    #[test]
    fn unquote_unescapes_quotes_and_backslashes_without_breaking_paths() {
        assert_eq!(
            parse_action_line(r#"type "say \"hi\"""#).unwrap(),
            ActionCommand::Type {
                text: "say \"hi\"".into()
            }
        );
        assert_eq!(
            parse_action_line(r#"type "C:\\Users\\demo\\file.txt""#).unwrap(),
            ActionCommand::Type {
                text: r"C:\Users\demo\file.txt".into()
            }
        );
        assert_eq!(
            parse_action_line(r#"run_ps "Get-Item C:\new\test.txt""#).unwrap(),
            ActionCommand::RunPowershellSafe {
                script: r"Get-Item C:\new\test.txt".into()
            }
        );
    }

    #[test]
    fn normalizes_lone_type_enter_to_press_enter() {
        assert_eq!(
            parse_action_line(r#"type "{ENTER}""#).unwrap(),
            ActionCommand::Press {
                combo: "enter".into()
            }
        );
        assert_eq!(
            parse_action_line(r#"type "{enter}""#).unwrap(),
            ActionCommand::Press {
                combo: "enter".into()
            }
        );
    }

    #[test]
    fn parses_look_and_expect_commands_with_clamped_timeouts() {
        assert_eq!(
            parse_action_line("look").unwrap(),
            ActionCommand::Look {
                reason: String::new()
            }
        );
        assert_eq!(
            parse_action_line(r#"look "check chart""#).unwrap(),
            ActionCommand::Look {
                reason: "check chart".into()
            }
        );
        assert_eq!(
            parse_action_line(r#"expect_window "Notepad""#).unwrap(),
            ActionCommand::ExpectWindow {
                title: "Notepad".into(),
                timeout_ms: 1500
            }
        );
        assert_eq!(
            parse_action_line(r#"expect_text "Saved" 99999"#).unwrap(),
            ActionCommand::ExpectText {
                text: "Saved".into(),
                timeout_ms: 5000
            }
        );
        assert_eq!(
            parse_action_line(r#"expect_gone "Loading" 10"#).unwrap(),
            ActionCommand::ExpectGone {
                text: "Loading".into(),
                timeout_ms: 100
            }
        );
        assert_eq!(
            parse_action_line("expect_change").unwrap(),
            ActionCommand::ExpectChange { timeout_ms: 1200 }
        );
        assert_eq!(
            parse_action_line("expect_change 2500").unwrap(),
            ActionCommand::ExpectChange { timeout_ms: 2500 }
        );
        assert_eq!(
            parse_action_line("wait 999999").unwrap(),
            ActionCommand::Wait { ms: 30_000 }
        );
    }

    #[test]
    fn strips_trailing_closing_tag_from_xy_commands() {
        assert_eq!(
            parse_action_line("click 10 20[/command]").unwrap(),
            ActionCommand::Click { x: 10, y: 20 }
        );
        assert_eq!(
            parse_action_line("double_click 100 200[/action]").unwrap(),
            ActionCommand::DoubleClick { x: 100, y: 200 }
        );
        assert_eq!(
            parse_action_line("scroll 0 -360[/command]").unwrap(),
            ActionCommand::Scroll { dx: 0, dy: -360 }
        );
    }

    #[test]
    fn rejects_bare_type_element_without_text() {
        assert!(matches!(
            parse_action_line("type #2"),
            Err(DslError::InvalidArgs(ref cmd, _)) if cmd == "type"
        ));
        assert!(matches!(
            parse_action_line("type #2[/command]"),
            Err(DslError::InvalidArgs(ref cmd, _)) if cmd == "type"
        ));
        assert_eq!(
            parse_action_line(r##"type "#2""##).unwrap(),
            ActionCommand::Type { text: "#2".into() }
        );
    }

    #[test]
    fn parses_valid_drag_variants_and_strips_markup() {
        let expected = ActionCommand::Drag {
            x1: 100,
            y1: 200,
            x2: 400,
            y2: 500,
        };
        for line in [
            "drag 100 200 400 500",
            "drag 100 200 -> 400 500",
            "drag 100,200 -> 400,500",
            "drag 100,200->400,500",
            "drag 100,200 400,500",
            "drag 100,200 -> 400,500[/command]",
        ] {
            assert_eq!(parse_action_line(line).unwrap(), expected, "{line}");
        }
        assert_eq!(
            parse_action_line("drag -100,200 -> 300,-400").unwrap(),
            ActionCommand::Drag {
                x1: -100,
                y1: 200,
                x2: 300,
                y2: -400,
            }
        );
    }

    #[test]
    fn parses_valid_drag_path_and_bounds() {
        assert_eq!(
            parse_action_line("drag_path 100,200 -> 200,100 -> 300,200").unwrap(),
            ActionCommand::DragPath {
                points: vec![(100, 200), (200, 100), (300, 200)],
            }
        );
        assert_eq!(
            parse_action_line("drag_path 100 200 200 100 300 200[/action]").unwrap(),
            ActionCommand::DragPath {
                points: vec![(100, 200), (200, 100), (300, 200)],
            }
        );
        assert_eq!(
            parse_action_line("drag_path 10,20 -> 30,40").unwrap(),
            ActionCommand::DragPath {
                points: vec![(10, 20), (30, 40)],
            }
        );

        let max_line = format!(
            "drag_path {}",
            (0..64)
                .map(|i| format!("{i},{}", i * 2))
                .collect::<Vec<_>>()
                .join(" -> ")
        );
        let parsed = parse_action_line(&max_line).unwrap();
        assert!(matches!(parsed, ActionCommand::DragPath { ref points } if points.len() == 64));
    }

    #[test]
    fn rejects_invalid_drag_and_drag_path_inputs() {
        for bad in [
            "drag",
            "drag 100 200",
            "drag 100 200 300",
            "drag 100 -> 200 300 400",
            "drag 100,200 ->",
            "drag 100,200 -> -> 300,400",
            "drag 100,200 300,400 500,600",
            "drag 100,,200 300,400",
            "drag 100,200,300 400,500",
            "drag abc 200 300 400",
            "drag 100 200,300 400",
        ] {
            assert!(
                matches!(parse_action_line(bad), Err(DslError::InvalidArgs(ref cmd, _)) if cmd == "drag"),
                "expected InvalidArgs for `{bad}`"
            );
        }

        let too_many = format!(
            "drag_path {}",
            (0..65)
                .map(|i| format!("{i},{i}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
        for bad in [
            "drag_path",
            "drag_path 100,200",
            "drag_path 100 200",
            "drag_path 100 200 300",
            "drag_path 100,200 -> 300",
            "drag_path 100,200 -> foo,400",
            "drag_path 100 200,300 400",
            "drag_path 100,200 -> -> 300,400",
            too_many.as_str(),
        ] {
            assert!(
                matches!(parse_action_line(bad), Err(DslError::InvalidArgs(ref cmd, _)) if cmd == "drag_path"),
                "expected InvalidArgs for `{bad}`"
            );
        }
    }

    #[test]
    fn parses_comma_space_and_float_drag_coords() {
        assert_eq!(
            parse_action_line("drag 100, 200 -> 300, 400").unwrap(),
            ActionCommand::Drag {
                x1: 100,
                y1: 200,
                x2: 300,
                y2: 400,
            }
        );
        assert_eq!(
            parse_action_line("drag_path 100.4, 200.6 -> 300.2, 400.8").unwrap(),
            ActionCommand::DragPath {
                points: vec![(100, 201), (300, 401)],
            }
        );
    }
}
