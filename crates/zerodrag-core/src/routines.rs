use serde::{Deserialize, Serialize};

use crate::{ActionCommand, UiElement};

/// Maximum number of steps allowed in a recorded routine.
pub const MAX_ROUTINE_STEPS: usize = 40;

const MAX_SEARCH_WORD_LEN: usize = 40;

/// Portable, secret-free action kind recorded in a routine step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoutineAction {
    Click,
    Invoke,
    TypeSearch,
    Plan,
}

/// A single replayable step referencing a UI element by `(control_type, name)`.
/// Never stores raw screen coordinates or free-form typed text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineStep {
    pub action: RoutineAction,
    pub control_type: String,
    pub name: String,
    pub word_index: Option<usize>,
}

impl RoutineStep {
    fn plan() -> Self {
        Self {
            action: RoutineAction::Plan,
            control_type: String::new(),
            name: String::new(),
            word_index: None,
        }
    }
}

/// A portable, secret-free sequence of steps captured from a successful task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routine {
    pub request: String,
    pub target: String,
    pub steps: Vec<RoutineStep>,
}

impl Routine {
    /// Resolves step `index` against the live UI element snapshot.
    ///
    /// Returns `None` for `Plan` steps, out-of-bounds indices, password fields,
    /// disabled elements, or when `(control_type, name)` does not match exactly
    /// one element in `elements`.
    pub fn resolve_step(
        &self,
        index: usize,
        elements: &[UiElement],
        request: &str,
    ) -> Option<ActionCommand> {
        let step = self.steps.get(index)?;
        if step.action == RoutineAction::Plan {
            return None;
        }

        let mut matches = elements
            .iter()
            .enumerate()
            .filter(|(_, el)| el.control_type == step.control_type && el.name == step.name);
        let (idx, el) = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        if !el.is_enabled || el.is_password {
            return None;
        }

        let id = idx + 1;
        match step.action {
            RoutineAction::Click => Some(ActionCommand::ClickElement { id }),
            RoutineAction::Invoke => Some(ActionCommand::InvokeElement {
                name: el.name.clone(),
            }),
            RoutineAction::TypeSearch => {
                if !is_search_field(el) {
                    return None;
                }
                let word = extract_request_word(request, step.word_index)?;
                Some(ActionCommand::TypeElement {
                    id,
                    text: word.to_string(),
                })
            }
            RoutineAction::Plan => None,
        }
    }
}

/// Records acknowledged actions into a candidate `Routine`, disqualifying any
/// task that touches password fields, performs free-form typing, or exceeds
/// `MAX_ROUTINE_STEPS`.
#[derive(Debug, Clone)]
pub struct RoutineRecorder {
    request: String,
    target: String,
    steps: Vec<RoutineStep>,
    eligible: bool,
}

impl RoutineRecorder {
    pub fn new(request: impl Into<String>, target: impl Into<String>) -> Self {
        Self {
            request: request.into(),
            target: target.into(),
            steps: Vec::new(),
            eligible: true,
        }
    }

    pub fn record(&mut self, cmd: &ActionCommand, hit: Option<&UiElement>) {
        if !self.eligible {
            return;
        }
        if matches!(
            cmd,
            ActionCommand::Wait { .. } | ActionCommand::AskUser { .. } | ActionCommand::Done { .. }
        ) {
            return;
        }
        if self.steps.len() >= MAX_ROUTINE_STEPS || hit.is_some_and(|el| el.is_password) {
            self.eligible = false;
            return;
        }

        match cmd {
            ActionCommand::Type { .. } => {
                self.eligible = false;
            }
            ActionCommand::TypeElement { text, .. } => {
                let Some(el) = hit else {
                    self.eligible = false;
                    return;
                };
                if !is_search_field(el) || el.name.trim().is_empty() {
                    self.eligible = false;
                    return;
                }
                let Some(word_index) = find_plain_word_index(&self.request, text) else {
                    self.eligible = false;
                    return;
                };
                self.steps.push(RoutineStep {
                    action: RoutineAction::TypeSearch,
                    control_type: el.control_type.clone(),
                    name: el.name.clone(),
                    word_index: Some(word_index),
                });
            }
            ActionCommand::ClickElement { .. } | ActionCommand::Click { .. } => {
                self.push_element_or_plan(RoutineAction::Click, hit);
            }
            ActionCommand::InvokeElement { .. } => {
                self.push_element_or_plan(RoutineAction::Invoke, hit);
            }
            _ => {
                self.steps.push(RoutineStep::plan());
            }
        }
    }

    pub fn finish(&self, succeeded: bool) -> Option<Routine> {
        if !succeeded
            || !self.eligible
            || self.steps.is_empty()
            || self.request.trim().is_empty()
            || self.target.trim().is_empty()
        {
            return None;
        }
        Some(Routine {
            request: self.request.clone(),
            target: self.target.clone(),
            steps: self.steps.clone(),
        })
    }

    fn push_element_or_plan(&mut self, action: RoutineAction, hit: Option<&UiElement>) {
        match hit {
            Some(el) if !el.control_type.trim().is_empty() && !el.name.trim().is_empty() => {
                self.steps.push(RoutineStep {
                    action,
                    control_type: el.control_type.clone(),
                    name: el.name.clone(),
                    word_index: None,
                });
            }
            _ => self.steps.push(RoutineStep::plan()),
        }
    }
}

fn is_search_field(el: &UiElement) -> bool {
    !el.is_password
        && (el.control_type.to_ascii_lowercase().contains("search")
            || el.name.to_ascii_lowercase().contains("search"))
}

fn is_plain_word(word: &str) -> bool {
    !word.is_empty()
        && word.chars().count() <= MAX_SEARCH_WORD_LEN
        && word.chars().all(char::is_alphabetic)
}

fn find_plain_word_index(request: &str, text: &str) -> Option<usize> {
    if !is_plain_word(text) {
        return None;
    }
    request
        .split_whitespace()
        .position(|w| w == text)
        .map(|idx| idx + 1)
}

fn extract_request_word(request: &str, word_index: Option<usize>) -> Option<&str> {
    let idx = word_index?.checked_sub(1)?;
    let word = request.split_whitespace().nth(idx)?;
    is_plain_word(word).then_some(word)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn elem(control_type: &str, name: &str, is_enabled: bool, is_password: bool) -> UiElement {
        UiElement {
            name: name.to_string(),
            control_type: control_type.to_string(),
            bounds: [0, 0, 100, 30],
            is_enabled,
            is_password,
        }
    }

    #[test]
    fn exact_single_match_resolves() {
        let mut recorder = RoutineRecorder::new("search rust", "Browser");
        let search_box = elem("Edit", "Search", true, false);
        let go_btn = elem("Button", "Go", true, false);
        let save_item = elem("MenuItem", "Save", true, false);

        recorder.record(
            &ActionCommand::TypeElement {
                id: 1,
                text: "rust".into(),
            },
            Some(&search_box),
        );
        recorder.record(&ActionCommand::ClickElement { id: 2 }, Some(&go_btn));
        recorder.record(
            &ActionCommand::InvokeElement {
                name: "Save".into(),
            },
            Some(&save_item),
        );

        let routine = recorder.finish(true).expect("routine should be recorded");
        assert_eq!(routine.steps.len(), 3);
        assert_eq!(routine.steps[0].word_index, Some(2));

        let live = vec![
            elem("Text", "Header", true, false),
            elem("Edit", "Search", true, false),
            elem("Button", "Go", true, false),
            elem("MenuItem", "Save", true, false),
        ];
        assert_eq!(
            routine.resolve_step(0, &live, "search cargo"),
            Some(ActionCommand::TypeElement {
                id: 2,
                text: "cargo".into()
            })
        );
        assert_eq!(
            routine.resolve_step(1, &live, "search cargo"),
            Some(ActionCommand::ClickElement { id: 3 })
        );
        assert_eq!(
            routine.resolve_step(2, &live, "search cargo"),
            Some(ActionCommand::InvokeElement {
                name: "Save".into()
            })
        );
    }

    #[test]
    fn ambiguous_disabled_password_and_plan_return_none() {
        let routine = Routine {
            request: "open ok".into(),
            target: "App".into(),
            steps: vec![
                RoutineStep {
                    action: RoutineAction::Click,
                    control_type: "Button".into(),
                    name: "OK".into(),
                    word_index: None,
                },
                RoutineStep::plan(),
            ],
        };

        let ambiguous = vec![
            elem("Button", "OK", true, false),
            elem("Button", "OK", true, false),
        ];
        assert_eq!(routine.resolve_step(0, &ambiguous, "open ok"), None);

        let disabled = vec![elem("Button", "OK", false, false)];
        assert_eq!(routine.resolve_step(0, &disabled, "open ok"), None);

        let password = vec![elem("Button", "OK", true, true)];
        assert_eq!(routine.resolve_step(0, &password, "open ok"), None);

        let valid = vec![elem("Button", "OK", true, false)];
        assert_eq!(routine.resolve_step(1, &valid, "open ok"), None);
    }

    #[test]
    fn recorder_disqualifies_password_free_form_type_and_overflow() {
        let mut free_form = RoutineRecorder::new("type note", "Editor");
        free_form.record(
            &ActionCommand::Type {
                text: "secret".into(),
            },
            None,
        );
        assert_eq!(free_form.finish(true), None);

        let mut pw = RoutineRecorder::new("login", "App");
        pw.record(
            &ActionCommand::ClickElement { id: 1 },
            Some(&elem("Edit", "Password", true, true)),
        );
        assert_eq!(pw.finish(true), None);

        let mut overflow = RoutineRecorder::new("many clicks", "App");
        let btn = elem("Button", "Next", true, false);
        for _ in 0..=MAX_ROUTINE_STEPS {
            overflow.record(&ActionCommand::ClickElement { id: 1 }, Some(&btn));
        }
        assert_eq!(overflow.finish(true), None);
    }
}
