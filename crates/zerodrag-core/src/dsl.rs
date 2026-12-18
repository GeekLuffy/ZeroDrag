use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Constrained 1-command-per-line action DSL emitted by the planner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionCommand {
    Click { x: i32, y: i32 },
    DoubleClick { x: i32, y: i32 },
    RightClick { x: i32, y: i32 },
    Move { x: i32, y: i32 },
    Scroll { dx: i32, dy: i32 },
    Type { text: String },
    Press { combo: String },
    InvokeElement { name: String },
    FocusWindow { title: String },
    Wait { ms: u64 },
    AskUser { question: String },
    Done { summary: String },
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
            let (x, y) = parse_xy("click", rest)?;
            Ok(ActionCommand::Click { x, y })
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
        "scroll" => {
            let (dx, dy) = parse_xy("scroll", rest)?;
            Ok(ActionCommand::Scroll { dx, dy })
        }
        "type" => Ok(ActionCommand::Type {
            text: unquote(rest),
        }),
        "press" => {
            if rest.is_empty() {
                return Err(DslError::InvalidArgs(
                    "press".into(),
                    "missing key combo".into(),
                ));
            }
            Ok(ActionCommand::Press {
                combo: rest.to_string(),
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
        "wait" => {
            let ms = rest
                .parse::<u64>()
                .map_err(|_| DslError::InvalidArgs("wait".into(), rest.to_string()))?;
            Ok(ActionCommand::Wait { ms })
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

fn parse_xy(verb: &str, rest: &str) -> Result<(i32, i32), DslError> {
    let coords: Vec<&str> = rest.split_whitespace().collect();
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

fn unquote(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        trimmed[1..trimmed.len() - 1].to_string()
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
}
