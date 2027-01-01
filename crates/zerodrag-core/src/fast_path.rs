use crate::dsl::{ActionCommand, MediaAction, SnapDirection};

/// Required desktop state before dispatching a dependent shortcut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalGuard {
    None,
    SpotifyRenderer,
    SpotifySearch,
    SpotifyResults(String),
    CopyStart,
    CopyFinish,
    Calculator,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FastPathStep {
    pub guard: LocalGuard,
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
                        guard: LocalGuard::None,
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

const KNOWN_WEB_DOMAINS: &[&str] = &[
    "youtube.com",
    "gmail.com",
    "google.com",
    "github.com",
    "reddit.com",
    "x.com",
    "twitter.com",
    "linkedin.com",
    "spotify.com",
    "netflix.com",
    "amazon.com",
    "wikipedia.org",
    "instagram.com",
    "whatsapp.com",
    "discord.com",
    "notion.so",
    "figma.com",
    "stackoverflow.com",
    "chatgpt.com",
    "openai.com",
    "claude.ai",
    "mail.google.com",
    "docs.google.com",
    "sheets.google.com",
    "drive.google.com",
    "meet.google.com",
    "gemini.google.com",
    "outlook.com",
    "office.com",
    "slack.com",
    "twitch.tv",
    "zoom.us",
    "facebook.com",
    "docs.rs",
];

fn is_known_bare_domain(target_lower: &str) -> bool {
    let authority = target_lower
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(target_lower);
    let host = authority.split(':').next().unwrap_or(authority);
    KNOWN_WEB_DOMAINS.iter().any(|&domain| {
        host == domain
            || host
                .strip_suffix(domain)
                .is_some_and(|prefix| prefix.ends_with('.'))
    })
}

fn is_valid_localhost_url(target_lower: &str) -> bool {
    let authority = target_lower
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(target_lower);
    if authority == "localhost" {
        return true;
    }
    let Some(port_str) = authority.strip_prefix("localhost:") else {
        return false;
    };
    !port_str.is_empty()
        && port_str.bytes().all(|b| b.is_ascii_digit())
        && port_str.parse::<u16>().is_ok_and(|p| p >= 1)
}

/// Attempts to resolve a user goal locally in <50ms without calling any LLM API.
/// Returns `None` for visual, ambiguous, or multi-step reasoning tasks.
pub fn try_resolve_local(goal: &str) -> Option<FastPathPlan> {
    let trimmed = goal.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(clauses) = split_compound_clauses(trimmed) {
        return resolve_compound_clauses(&clauses);
    }

    try_resolve_single_local(trimmed)
}

fn resolve_compound_clauses(clauses: &[&str]) -> Option<FastPathPlan> {
    let mut all_steps = Vec::new();
    let mut summaries = Vec::with_capacity(clauses.len());

    for clause in clauses {
        let plan = try_resolve_single_local(clause)?;
        let (steps, summary) = plan.into_steps();
        all_steps.extend(steps);
        summaries.push(summary);
    }

    if all_steps.is_empty() {
        return None;
    }

    for idx in 1..all_steps.len() {
        if matches!(&all_steps[idx-1].command, ActionCommand::Press{combo} if combo=="ctrl+a" || combo=="ctrl+l")
            && matches!(&all_steps[idx].command,ActionCommand::Press{combo} if combo=="ctrl+c")
        {
            all_steps[idx - 1].guard = LocalGuard::CopyStart;
            all_steps[idx].guard = LocalGuard::CopyFinish;
        }
    }
    let last_idx = all_steps.len() - 1;
    for (idx, step) in all_steps.iter_mut().enumerate() {
        if idx < last_idx && is_window_changing(&step.command) && step.delay_ms < 300 {
            step.delay_ms = 300;
        }
    }

    Some(FastPathPlan::Sequence {
        steps: all_steps,
        done_summary: summaries.join("; "),
    })
}

fn is_window_changing(cmd: &ActionCommand) -> bool {
    matches!(
        cmd,
        ActionCommand::CloseWindow { .. }
            | ActionCommand::LaunchApp { .. }
            | ActionCommand::FocusWindow { .. }
            | ActionCommand::OpenUrl { .. }
            | ActionCommand::WindowSnap { .. }
    )
}

fn split_compound_clauses(input: &str) -> Option<Vec<&str>> {
    const SEPARATORS: &[&str] = &[
        ", and then ",
        " and then ",
        ", then ",
        " then ",
        ", and ",
        ", ",
    ];
    // Only commas and spaces can start a separator. Skip other bytes without
    // allocating a lowercase copy or splitting a Unicode character.
    let mut clauses = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while let Some(offset) = input[i..].find([',', ' ']) {
        i += offset;
        let rest = &input.as_bytes()[i..];
        if let Some(sep) = SEPARATORS.iter().find(|s| {
            rest.get(..s.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(s.as_bytes()))
        }) {
            let clause = input[start..i].trim();
            if clause.is_empty() {
                return None;
            }
            clauses.push(clause);
            i += sep.len();
            start = i;
        } else {
            i += 1;
        }
    }
    if clauses.is_empty() {
        return None;
    }

    let tail = input[start..].trim();
    if tail.is_empty() {
        return None;
    }
    clauses.push(tail);
    Some(clauses)
}

fn try_resolve_single_local(goal: &str) -> Option<FastPathPlan> {
    let raw_trimmed = goal.trim();
    if !raw_trimmed.contains("://") && raw_trimmed.ends_with('?') {
        return None;
    }
    let trimmed = strip_polite_wrappers(raw_trimmed.trim_end_matches(['.', '!']).trim());
    if trimmed.is_empty() {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();

    // Only complete phrases are shortcuts. Never reinterpret arbitrary "and"
    // in search text, titles or application names as a command boundary.
    let combo = match lower.as_str() {
        "focus address bar" | "select address bar" | "go to address bar" => Some("ctrl+l"),
        "find on page" | "find in page" | "open find bar" => Some("ctrl+f"),
        "find next" | "next match" => Some("f3"),
        "find previous" | "previous match" => Some("shift+f3"),
        "scroll to top" | "scroll to the top" | "go to top of page" => Some("ctrl+home"),
        "scroll to bottom" | "scroll to the bottom" | "go to bottom of page" => Some("ctrl+end"),
        "start of line" | "go to start of line" => Some("home"),
        "end of line" | "go to end of line" => Some("end"),
        "paste as plain text" | "paste without formatting" => Some("ctrl+shift+v"),
        "open file explorer" | "show file explorer" => Some("win+e"),
        "open windows settings" => Some("win+i"),
        "open windows search" => Some("win+s"),
        "next virtual desktop" => Some("win+ctrl+right"),
        "previous virtual desktop" => Some("win+ctrl+left"),
        "new virtual desktop" | "create virtual desktop" => Some("win+ctrl+d"),
        "close virtual desktop" => Some("win+ctrl+f4"),
        "open a new tab" | "open new tab" => Some("ctrl+t"),
        "switch to next tab" | "go to next tab" => Some("ctrl+tab"),
        "switch to previous tab" | "go to previous tab" => Some("ctrl+shift+tab"),
        "go to last tab" | "switch to last tab" => Some("ctrl+9"),
        "tab 1" | "first tab" | "go to tab 1" | "switch to tab 1" => Some("ctrl+1"),
        "tab 2" | "second tab" | "go to tab 2" | "switch to tab 2" => Some("ctrl+2"),
        "tab 3" | "third tab" | "go to tab 3" | "switch to tab 3" => Some("ctrl+3"),
        "tab 4" | "fourth tab" | "go to tab 4" | "switch to tab 4" => Some("ctrl+4"),
        "tab 5" | "fifth tab" | "go to tab 5" | "switch to tab 5" => Some("ctrl+5"),
        "tab 6" | "sixth tab" | "go to tab 6" | "switch to tab 6" => Some("ctrl+6"),
        "tab 7" | "seventh tab" | "go to tab 7" | "switch to tab 7" => Some("ctrl+7"),
        "tab 8" | "eighth tab" | "go to tab 8" | "switch to tab 8" => Some("ctrl+8"),
        "zoom in" | "make text bigger" | "increase zoom" => Some("ctrl+equal"),
        "zoom out" | "make text smaller" | "decrease zoom" => Some("ctrl+minus"),
        "reset zoom" | "actual size" => Some("ctrl+0"),
        "new incognito"
        | "new incognito window"
        | "open incognito"
        | "new private window"
        | "open private window" => Some("ctrl+shift+n"),
        "new window" | "open new window" => Some("ctrl+n"),
        "open history" | "browser history" | "show history" => Some("ctrl+h"),
        "browser downloads" | "show downloads" => Some("ctrl+j"),
        "bookmark this page" | "bookmark page" | "add bookmark" => Some("ctrl+d"),
        "show bookmarks" | "toggle bookmarks" | "bookmarks bar" => Some("ctrl+shift+b"),
        "close window" | "close this window" | "close active window" => Some("alt+f4"),
        "previous app" | "prev app" => Some("alt+shift+tab"),
        "print" | "print page" | "print this page" => Some("ctrl+p"),
        "save as" => Some("ctrl+shift+s"),
        "rename" | "rename file" | "rename item" => Some("f2"),
        "emoji picker" | "open emoji picker" | "open emojis" => Some("win+period"),
        "select all and copy" | "copy all text" => {
            return resolve_compound_clauses(&["select all", "copy"]);
        }
        "copy page url" | "copy current url" | "copy page address" => {
            return resolve_compound_clauses(&["focus address bar", "copy"]);
        }
        _ => None,
    };
    if let Some(combo) = combo {
        return Some(FastPathPlan::Single(ActionCommand::Press {
            combo: combo.into(),
        }));
    }

    // Exact standalone phrases (checked before cue guardrails so "copy that" works).
    match lower.as_str() {
        "stop" | "cancel" | "abort" | "never mind" => {
            return Some(FastPathPlan::Single(ActionCommand::Done {
                summary: "Stopped.".into(),
            }));
        }
        "copy" | "copy that" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+c".into(),
            }));
        }
        "cut" | "cut that" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+x".into(),
            }));
        }
        "paste" | "paste it" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+v".into(),
            }));
        }
        "undo" | "undo that" | "undo it" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+z".into(),
            }));
        }
        "redo" | "redo that" | "redo it" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+y".into(),
            }));
        }
        "select all" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+a".into(),
            }));
        }
        "save" | "save file" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+s".into(),
            }));
        }
        "new tab" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+t".into(),
            }));
        }
        "close tab" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+w".into(),
            }));
        }
        "next tab" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+tab".into(),
            }));
        }
        "previous tab" | "prev tab" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+shift+tab".into(),
            }));
        }
        "reopen tab" | "reopen closed tab" | "reopen last tab" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+shift+t".into(),
            }));
        }
        "refresh" | "refresh page" | "reload" | "reload page" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "f5".into(),
            }));
        }
        "hard refresh" | "hard reload" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+shift+r".into(),
            }));
        }
        "fullscreen" | "full screen" | "toggle fullscreen" | "toggle full screen" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "f11".into(),
            }));
        }
        "page up" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "pageup".into(),
            }));
        }
        "page down" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "pagedown".into(),
            }));
        }
        "go back" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "alt+left".into(),
            }));
        }
        "go forward" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "alt+right".into(),
            }));
        }
        "switch app" | "next app" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "alt+tab".into(),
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
        "open gmail" | "open mail" | "open mail app" | "open gmail app" | "check mail"
        | "check email" => {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com".into(),
            }));
        }
        "open sent mail" | "open sent emails" | "open sent email" | "gmail sent" => {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com/mail/u/0/#sent".into(),
            }));
        }
        "open drafts" | "open gmail drafts" | "gmail drafts" | "open email drafts" => {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com/mail/u/0/#drafts".into(),
            }));
        }
        "open starred emails" | "open starred mail" | "gmail starred" => {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com/mail/u/0/#starred".into(),
            }));
        }
        "open unread emails" | "open unread mail" | "unread emails" | "unread mail" => {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com/mail/u/0/#search/is%3Aunread".into(),
            }));
        }
        "open google meet" | "open meet" => {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://meet.google.com".into(),
            }));
        }
        "open google sheets" | "open sheets" => {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://sheets.google.com".into(),
            }));
        }
        "open google docs" | "open docs" => {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://docs.google.com".into(),
            }));
        }
        "open google slides" | "open slides" => {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://slides.google.com".into(),
            }));
        }
        "open google drive" | "open drive" => {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://drive.google.com".into(),
            }));
        }
        "open excel" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "excel.exe".into(),
            }));
        }
        "open word" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "winword.exe".into(),
            }));
        }
        "open powerpoint" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "powerpnt.exe".into(),
            }));
        }
        "open downloads" | "downloads folder" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "downloads".into(),
            }));
        }
        "open documents" | "documents folder" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "documents".into(),
            }));
        }
        "open desktop" | "desktop folder" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "desktop".into(),
            }));
        }
        "open pictures" | "pictures folder" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "pictures".into(),
            }));
        }
        "open videos" | "videos folder" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "videos".into(),
            }));
        }
        "open music" | "music folder" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "music".into(),
            }));
        }
        "compose email" | "write email" | "new email" => {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com/mail/?view=cm&fs=1".into(),
            }));
        }
        "mute" | "unmute" | "mute volume" | "unmute volume" | "mute audio" | "unmute audio" => {
            return Some(FastPathPlan::Single(ActionCommand::ToggleMute));
        }
        "volume up" | "turn volume up" | "turn up volume" | "turn up the volume"
        | "increase volume" | "raise volume" | "louder" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "volume_up".into(),
            }));
        }
        "volume down"
        | "turn volume down"
        | "turn down volume"
        | "turn down the volume"
        | "decrease volume"
        | "lower volume"
        | "quieter"
        | "softer" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "volume_down".into(),
            }));
        }
        "show desktop" | "minimize all" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "win+d".into(),
            }));
        }
        "lock screen" | "lock pc" | "lock computer" | "lock windows" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "win+l".into(),
            }));
        }
        "open run" | "run dialog" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "win+r".into(),
            }));
        }
        "open clipboard" | "clipboard history" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "win+v".into(),
            }));
        }
        "task view" | "open task view" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "win+tab".into(),
            }));
        }
        "quick settings" | "open quick settings" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "win+a".into(),
            }));
        }
        "take screenshot" | "take a screenshot" | "screenshot" | "snip" | "open snipping tool" => {
            return Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "win+shift+s".into(),
            }));
        }
        "open task manager" | "task manager" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "taskmgr.exe".into(),
            }));
        }
        "open control panel" | "control panel" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "control.exe".into(),
            }));
        }
        "open bluetooth settings" | "bluetooth settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:bluetooth".into(),
            }));
        }
        "open wifi settings" | "wifi settings" | "network settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:network-wifi".into(),
            }));
        }
        "open sound settings" | "sound settings" | "audio settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:sound".into(),
            }));
        }
        "open display settings" | "display settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:display".into(),
            }));
        }
        "open windows update" | "windows update" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:windowsupdate".into(),
            }));
        }
        "open apps settings" | "installed apps" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:appsfeatures".into(),
            }));
        }
        "open power settings" | "battery settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:batterysaver".into(),
            }));
        }
        "open storage settings" | "storage settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:storagesense".into(),
            }));
        }
        "open notification settings" | "notification settings" | "notifications settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:notifications".into(),
            }));
        }
        "open privacy settings" | "privacy settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:privacy".into(),
            }));
        }
        "open date and time settings" | "date and time settings" | "time settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:dateandtime".into(),
            }));
        }
        "open personalization settings" | "personalization settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:personalization".into(),
            }));
        }
        "open default apps" | "default apps" | "default apps settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:defaultapps".into(),
            }));
        }
        "open vpn settings" | "vpn settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:network-vpn".into(),
            }));
        }
        "open printer settings" | "printer settings" | "printers settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:printers".into(),
            }));
        }
        "open about settings" | "about pc" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:about".into(),
            }));
        }
        "open night light" | "night light settings" | "night light" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:nightlight".into(),
            }));
        }
        "open accessibility settings" | "accessibility settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:easeofaccess".into(),
            }));
        }
        "open startup apps" | "startup apps" | "startup settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:startupapps".into(),
            }));
        }
        "power settings" | "power and sleep" | "sleep settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:powersleep".into(),
            }));
        }
        "open clipboard settings" | "clipboard settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:clipboard".into(),
            }));
        }
        "open multitasking settings" | "multitasking settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:multitasking".into(),
            }));
        }
        "open focus settings" | "do not disturb settings" | "focus assist" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:quiethours".into(),
            }));
        }
        "open taskbar settings" | "taskbar settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:taskbar".into(),
            }));
        }
        "open background settings" | "wallpaper settings" | "desktop background" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:personalization-background".into(),
            }));
        }
        "open colors settings" | "theme settings" | "dark mode settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:colors".into(),
            }));
        }
        "open lock screen settings" | "lock screen settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:lockscreen".into(),
            }));
        }
        "open fonts settings" | "font settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:fonts".into(),
            }));
        }
        "open mouse settings" | "mouse settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:mousetouchpad".into(),
            }));
        }
        "open touchpad settings" | "touchpad settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:devices-touchpad".into(),
            }));
        }
        "open keyboard settings" | "keyboard settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:keyboard".into(),
            }));
        }
        "open language settings" | "language settings" | "region settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:regionlanguage".into(),
            }));
        }
        "open hotspot settings" | "mobile hotspot" | "hotspot settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:network-mobilehotspot".into(),
            }));
        }
        "open proxy settings" | "proxy settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:network-proxy".into(),
            }));
        }
        "open microphone settings" | "microphone privacy" | "mic privacy" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:privacy-microphone".into(),
            }));
        }
        "open camera settings" | "camera privacy" | "webcam privacy" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:privacy-webcam".into(),
            }));
        }
        "open location settings" | "location privacy" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:privacy-location".into(),
            }));
        }
        "open developer settings" | "developer mode" | "developer settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:developers".into(),
            }));
        }
        "open accounts settings" | "account settings" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:yourinfo".into(),
            }));
        }
        "open windows security" | "windows security" | "windows defender" | "defender" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "windowsdefender:".into(),
            }));
        }
        "open device manager" | "device manager" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "devmgmt.msc".into(),
            }));
        }
        "open disk management" | "disk management" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "diskmgmt.msc".into(),
            }));
        }
        "open services" | "windows services" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "services.msc".into(),
            }));
        }
        "open system information" | "system information" | "msinfo32" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "msinfo32.exe".into(),
            }));
        }
        "open disk cleanup" | "disk cleanup" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "cleanmgr.exe".into(),
            }));
        }
        "open resource monitor" | "resource monitor" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "resmon.exe".into(),
            }));
        }
        "snipping tool" => {
            return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-screenclip:".into(),
            }));
        }
        "play pause" | "play/pause" | "pause" | "pause music" | "pause spotify" | "resume" => {
            return Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::PlayPause,
            }));
        }
        "stop music" | "stop the music" | "stop spotify" | "stop song" | "stop the song"
        | "stop playing" | "stop playback" | "stop audio" | "stop track" => {
            return Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::Stop,
            }));
        }
        "next track" | "next song" | "skip song" | "skip track" => {
            return Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::Next,
            }));
        }
        "previous track" | "prev track" | "previous song" | "prev song" | "last song"
        | "last track" => {
            return Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::Prev,
            }));
        }
        "snap left" | "snap window left" => {
            return Some(FastPathPlan::Single(ActionCommand::WindowSnap {
                direction: SnapDirection::Left,
            }));
        }
        "snap right" | "snap window right" => {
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

    // Volume control: "volume <n>" / "set volume to <n>%" / "set volume to <n> percent"
    if let Some(raw_pct) = strip_prefix_ci(trimmed, &lower, "set volume to ")
        .or_else(|| strip_prefix_ci(trimmed, &lower, "set volume "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "volume "))
    {
        let pct_str = raw_pct.trim();
        let pct_lower = pct_str.to_ascii_lowercase();
        let stripped = if let Some(s) = pct_str.strip_suffix('%') {
            s
        } else if pct_lower.ends_with("percent") {
            &pct_str[..pct_str.len() - "percent".len()]
        } else if pct_lower.ends_with("per cent") {
            &pct_str[..pct_str.len() - "per cent".len()]
        } else {
            pct_str
        };
        if let Ok(percent) = stripped.trim().parse::<u8>()
            && percent <= 100
        {
            return Some(FastPathPlan::Single(ActionCommand::SetVolume { percent }));
        }
    }

    // Gmail sender/organization search deep-link: runs before visual-cue guard
    // so phrases like "open mail from Anthropic" or "find email from Google"
    // jump straight to search results instead of clicking around the inbox.
    if let Some(query) = strip_prefix_ci(trimmed, &lower, "open emails from ")
        .or_else(|| strip_prefix_ci(trimmed, &lower, "open email from "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "open mails from "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "open mail from "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "open emails of "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "open email of "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "open mails of "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "open mail of "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "show emails from "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "show email from "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "show mails from "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "show mail from "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "check emails from "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "check email from "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "check mail from "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "find emails from "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "find email from "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "find mail from "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "search gmail for "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "search emails for "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "search email for "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "search mail for "))
        && !query.is_empty()
        && !query.to_ascii_lowercase().contains(" and ")
        && !VISUAL_OR_AMBIGUOUS_CUES
            .iter()
            .any(|cue| contains_cue(&query.to_ascii_lowercase(), cue))
    {
        return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
            url: format!(
                "https://mail.google.com/mail/u/0/#search/{}",
                url_encode_query(query)
            ),
        }));
    }

    // Spotify search/play fast-path: runs before visual-cue guard because "play"
    // is normally deferred to the vision planner. Always focuses Spotify before
    // pressing Ctrl+K so Quick Search is never sent to the wrong window.
    let spotify_query = strip_prefix_ci(trimmed, &lower, "search spotify for ")
        .or_else(|| {
            let body = strip_prefix_ci(trimmed, &lower, "play ")?;
            let bl = body.to_ascii_lowercase();
            for suffix in [" on spotify", " in spotify"] {
                if let Some(pos) = bl.rfind(suffix)
                    && pos + suffix.len() == bl.len()
                {
                    return Some(body[..pos].trim());
                }
            }
            None
        })
        .map(str::trim);
    if let Some(query) = spotify_query
        && !query.is_empty()
        && !query.chars().any(char::is_control)
        && !query.to_ascii_lowercase().ends_with("{enter}")
        && !query.ends_with("\\n")
        && !query.to_ascii_lowercase().contains(" and ")
        && !matches!(
            query.to_ascii_lowercase().as_str(),
            "it" | "this" | "that" | "something" | "music" | "a song" | "any song"
        )
    {
        return Some(FastPathPlan::Sequence {
            steps: vec![
                FastPathStep {
                    guard: LocalGuard::None,
                    command: ActionCommand::LaunchApp {
                        target: "Spotify".to_string(),
                    },
                    delay_ms: 0,
                },
                FastPathStep {
                    guard: LocalGuard::None,
                    command: ActionCommand::FocusWindow {
                        title: "Spotify".to_string(),
                    },
                    delay_ms: 0,
                },
                FastPathStep {
                    guard: LocalGuard::SpotifyRenderer,
                    command: ActionCommand::Press {
                        combo: "ctrl+k".to_string(),
                    },
                    delay_ms: 0,
                },
                FastPathStep {
                    guard: LocalGuard::SpotifySearch,
                    command: ActionCommand::Type {
                        text: query.to_string(),
                    },
                    delay_ms: 0,
                },
                FastPathStep {
                    guard: LocalGuard::SpotifyResults(query.to_owned()),
                    command: ActionCommand::Press {
                        combo: "shift+enter".to_string(),
                    },
                    delay_ms: 0,
                },
            ],
            done_summary: format!("Requested playback of {query} on Spotify"),
        });
    }

    // Coordinate clicks for headless/MCP control — "click 825 608",
    // "click at 825 608", "mouse click 825 608". Must run before the visual-cue
    // guardrail because "click" is a visual cue; only exact integer-coordinate
    // forms match, everything else still defers to the vision planner.
    if let Some((x, y)) = parse_click_coords(&lower) {
        return Some(FastPathPlan::Single(ActionCommand::Click { x, y }));
    }

    // Guardrail: defer to the vision/reasoning planner if visual or ambiguous cues appear.
    if VISUAL_OR_AMBIGUOUS_CUES
        .iter()
        .any(|cue| contains_cue(&lower, cue))
    {
        return None;
    }

    // YouTube search (checked before Google so "search for X on youtube" never misroutes to Google).
    if let Some(query) = extract_youtube_query(trimmed, &lower) {
        return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
            url: format!(
                "https://www.youtube.com/results?search_query={}",
                url_encode_query(query)
            ),
        }));
    }

    // Google / web search: "google <q>", "search [on] google for <q>", "search for <q> [on google]", etc.
    if let Some(query) = extract_google_query(trimmed, &lower) {
        return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
            url: format!(
                "https://www.google.com/search?q={}",
                url_encode_query(query)
            ),
        }));
    }

    // Gmail compose with recipient (and optional subject): "email/compose email to user@domain.com [about <subject>]"
    if let Some(rest) = strip_prefix_ci(trimmed, &lower, "write email to ")
        .or_else(|| strip_prefix_ci(trimmed, &lower, "compose email to "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "new email to "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "send email to "))
    {
        let rest_lower = rest.to_ascii_lowercase();
        let (addr, subj) = if let Some(idx) = rest_lower.find(" about ") {
            (rest[..idx].trim(), Some(rest[idx + 7..].trim()))
        } else {
            (rest.trim(), None)
        };
        if !addr.is_empty()
            && !addr.contains(' ')
            && addr.contains('@')
            && addr.split('@').count() == 2
            && addr.split('@').nth(1).is_some_and(|d| d.contains('.'))
            && !rest_lower.contains(" saying ")
            && !rest_lower.contains(" that ")
        {
            let url = match subj {
                Some(s) if !s.is_empty() => format!(
                    "https://mail.google.com/mail/?view=cm&fs=1&to={}&su={}",
                    url_encode_query(addr),
                    url_encode_query(s)
                ),
                _ => format!(
                    "https://mail.google.com/mail/?view=cm&fs=1&to={}",
                    url_encode_query(addr)
                ),
            };
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl { url }));
        }
    }

    // Gmail compose with subject: "write/compose/new email about <topic>"
    if let Some(topic) = strip_prefix_ci(trimmed, &lower, "write email about ")
        .or_else(|| strip_prefix_ci(trimmed, &lower, "compose email about "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "new email about "))
        && !topic.is_empty()
    {
        return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
            url: format!(
                "https://mail.google.com/mail/?view=cm&fs=1&su={}",
                url_encode_query(topic)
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
                    guard: LocalGuard::None,
                    command: ActionCommand::LaunchApp {
                        target: "Calculator".into(),
                    },
                    delay_ms: 450,
                },
                FastPathStep {
                    guard: LocalGuard::Calculator,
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
        const FILE_EXTENSIONS: &[&str] = &[
            ".txt", ".rs", ".md", ".json", ".toml", ".yaml", ".yml", ".pdf", ".doc", ".docx",
            ".xls", ".xlsx", ".ppt", ".pptx", ".csv", ".png", ".jpg", ".jpeg", ".gif", ".webp",
            ".svg", ".mp3", ".mp4", ".wav", ".mov", ".mkv", ".exe", ".zip", ".7z", ".rar", ".tar",
            ".gz", ".py", ".js", ".ts", ".html", ".css", ".ps1", ".bat", ".sh", ".ini", ".log",
            ".xml", ".sql",
        ];
        let target_lower = target.to_ascii_lowercase();
        if target_lower.starts_with("http://") || target_lower.starts_with("https://") {
            return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: target.to_string(),
            }));
        }
        if target_lower == "localhost"
            || target_lower.starts_with("localhost:")
            || target_lower.starts_with("localhost/")
            || target_lower.starts_with("localhost?")
            || target_lower.starts_with("localhost#")
        {
            if is_valid_localhost_url(&target_lower) {
                return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                    url: format!("http://{target}"),
                }));
            }
            return None;
        }
        if target.contains('.') {
            if FILE_EXTENSIONS
                .iter()
                .any(|ext| target_lower.ends_with(ext))
            {
                return None;
            }
            if target_lower.starts_with("www.") || is_known_bare_domain(&target_lower) {
                return Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                    url: format!("https://{target}"),
                }));
            }
            return None;
        }
    }

    // Single app launch: "open <app>" / "launch <app>" / "start <app>"
    if let Some(app) = strip_prefix_ci(trimmed, &lower, "open ")
        .or_else(|| strip_prefix_ci(trimmed, &lower, "launch "))
        .or_else(|| strip_prefix_ci(trimmed, &lower, "start "))
        && !app.is_empty()
        && !lower.contains(" and ")
    {
        let app_lower = app.to_ascii_lowercase();
        const BAD_PREFIXES: &[&str] = &[
            "a ", "an ", "the ", "my ", "any ", "some ", "first ", "next ", "last ", "this ",
            "that ", "all ",
        ];
        const BAD_PREPOSITIONS: &[&str] = &[
            " in ", " to ", " from ", " with ", " for ", " into ", " about ", " on ", " at ",
        ];
        const NON_APPS: &[&str] = &[
            "and",
            "or",
            "it",
            "this",
            "that",
            "the",
            "a",
            "an",
            "me",
            "up",
            "down",
            "recording",
            "timer",
            "new tab",
            "search",
            "post",
            "article",
            "video",
            "link",
            "page",
            "file",
            "email",
            "message",
            "mail app",
        ];
        const NON_APP_SUFFIXES: &[&str] = &[
            " post", " article", " video", " link", " page", " email", " message",
        ];
        if BAD_PREFIXES.iter().any(|p| app_lower.starts_with(p))
            || BAD_PREPOSITIONS.iter().any(|p| app_lower.contains(p))
            || NON_APPS.contains(&app_lower.as_str())
            || NON_APP_SUFFIXES.iter().any(|s| app_lower.ends_with(s))
        {
            return None;
        }
        let normalized_target = match app_lower.as_str() {
            "spofity" | "spotfy" | "spotifiy" => "Spotify",
            "calc" => "Calculator",
            "vscode" | "vs code" => "code",
            "edge" => "msedge",
            _ => app,
        };
        return Some(FastPathPlan::Single(ActionCommand::LaunchApp {
            target: normalized_target.to_string(),
        }));
    }

    // Window focus: "focus <win>" / "switch to <win>"
    if let Some(title) = strip_prefix_ci(trimmed, &lower, "focus ")
        .or_else(|| strip_prefix_ci(trimmed, &lower, "switch to "))
        && !title.is_empty()
        && !lower.contains(" and ")
    {
        let title_lower = title.to_ascii_lowercase();
        const BAD_TARGETS: &[&str] = &["dark mode", "light mode", "incognito"];
        const BAD_PREFIXES: &[&str] = &["tab ", "the ", "a ", "an "];
        if BAD_TARGETS.contains(&title_lower.as_str())
            || BAD_PREFIXES.iter().any(|p| title_lower.starts_with(p))
        {
            return None;
        }
        return Some(FastPathPlan::Single(ActionCommand::FocusWindow {
            title: title.to_string(),
        }));
    }

    // Window close: "close <win>"
    if let Some(title) = strip_prefix_ci(trimmed, &lower, "close ")
        && !title.is_empty()
        && !lower.contains(" and ")
    {
        let title_lower = title.to_ascii_lowercase();
        let stripped_article = title_lower
            .strip_prefix("the ")
            .or_else(|| title_lower.strip_prefix("a "))
            .or_else(|| title_lower.strip_prefix("an "))
            .unwrap_or(&title_lower);
        const UI_ELEMENTS: &[&str] = &[
            "popup",
            "dialog",
            "modal",
            "tab",
            "menu",
            "banner",
            "notification",
            "sidebar",
        ];
        if UI_ELEMENTS.contains(&stripped_article) {
            return None;
        }
        return Some(FastPathPlan::Single(ActionCommand::CloseWindow {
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
        ActionCommand::Drag { x1, y1, x2, y2 } => format!("drag {x1},{y1} -> {x2},{y2}"),
        ActionCommand::DragPath { points } => format!(
            "drag_path {}",
            points
                .iter()
                .map(|(x, y)| format!("{x},{y}"))
                .collect::<Vec<_>>()
                .join(" -> ")
        ),
        ActionCommand::Scroll { dx, dy } => format!("scroll {dx} {dy}"),
        ActionCommand::Type { text } => format!("type \"{text}\""),
        ActionCommand::Press { combo } => format!("press {combo}"),
        ActionCommand::InvokeElement { name } => format!("invoke \"{name}\""),
        ActionCommand::FocusWindow { title } => format!("focus \"{title}\""),
        ActionCommand::CloseWindow { title } => format!("close \"{title}\""),
        ActionCommand::OpenUrl { url } => format!("open_url \"{url}\""),
        ActionCommand::LaunchApp { target } => format!("launch \"{target}\""),
        ActionCommand::ClipboardRead => "clipboard_read".into(),
        ActionCommand::ClipboardWrite { text } => format!("clipboard_write \"{text}\""),
        ActionCommand::SetVolume { percent } => format!("set_volume {percent}"),
        ActionCommand::ToggleMute => "mute".into(),
        ActionCommand::MediaKey { action } => {
            let label = match action {
                MediaAction::PlayPause => "play_pause",
                MediaAction::Stop => "stop",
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
        #[cfg(target_os = "linux")]
        ActionCommand::RunShell { script } => format!(
            "run_sh \"{}\"",
            script.replace('\\', "\\\\").replace('"', "\\\"")
        ),
        ActionCommand::RunPowershellSafe { script } => format!("run_ps \"{script}\""),
        ActionCommand::Wait { ms } => format!("wait {ms}"),
        ActionCommand::Look { reason } => {
            if reason.is_empty() {
                "look".into()
            } else {
                format!("look \"{reason}\"")
            }
        }
        ActionCommand::ExpectWindow { title, .. } => format!("expect_window \"{title}\""),
        ActionCommand::ExpectText { text, .. } => format!("expect_text \"{text}\""),
        ActionCommand::ExpectGone { text, .. } => format!("expect_gone \"{text}\""),
        ActionCommand::ExpectChange { .. } => "expect_change".into(),
        ActionCommand::AskUser { question } => format!("ask \"{question}\""),
        ActionCommand::Done { summary } => format!("done \"{summary}\""),
    }
}

fn strip_polite_wrappers(input: &str) -> &str {
    let mut s = input.trim();
    loop {
        let lower = s.to_ascii_lowercase();
        if let Some(rest) = strip_prefix_ci(s, &lower, "please ") {
            s = rest;
        } else if let Some(rest) = strip_prefix_ci(s, &lower, "can you ") {
            s = rest;
        } else if let Some(rest) = strip_prefix_ci(s, &lower, "could you ") {
            s = rest;
        } else if lower.ends_with(" please") {
            s = s[..s.len() - " please".len()].trim();
        } else {
            break;
        }
    }
    s
}

fn strip_prefix_ci<'a>(original: &'a str, lower: &str, prefix: &str) -> Option<&'a str> {
    if lower.starts_with(prefix) {
        Some(original[prefix.len()..].trim())
    } else {
        None
    }
}

fn strip_suffix_ci<'a>(original: &'a str, suffix: &str) -> Option<&'a str> {
    let lower = original.to_ascii_lowercase();
    lower
        .strip_suffix(suffix)
        .map(|s| original[..s.len()].trim())
}

fn valid_search_query(query: &str) -> Option<&str> {
    let q = query.trim();
    if q.is_empty() || q.chars().any(char::is_control) || q.to_ascii_lowercase().contains(" and ") {
        return None;
    }
    Some(q)
}

fn extract_youtube_query<'a>(trimmed: &'a str, lower: &str) -> Option<&'a str> {
    // Longest / most specific prefixes first so "for " is never left inside the query.
    const PREFIXES: &[&str] = &[
        "search on youtube for ",
        "search in youtube for ",
        "open youtube and search for ",
        "open youtube and search ",
        "search youtube for ",
        "on youtube search for ",
        "youtube search for ",
        "on youtube search ",
        "youtube search ",
        "search on youtube ",
        "search in youtube ",
        "search youtube ",
    ];
    for prefix in PREFIXES {
        if let Some(q) = strip_prefix_ci(trimmed, lower, prefix) {
            if !prefix.ends_with("for ") && q.eq_ignore_ascii_case("for") {
                return None;
            }
            return valid_search_query(q);
        }
    }
    for prefix in ["search for ", "search ", "look up "] {
        if let Some(rest) = strip_prefix_ci(trimmed, lower, prefix) {
            for suffix in [" on youtube", " in youtube"] {
                if let Some(q) = strip_suffix_ci(rest, suffix) {
                    return valid_search_query(q);
                }
            }
            let rest_lower = rest.to_ascii_lowercase();
            if rest_lower == "on youtube" || rest_lower == "in youtube" {
                return None;
            }
        }
    }
    None
}

fn extract_google_query<'a>(trimmed: &'a str, lower: &str) -> Option<&'a str> {
    const PREFIXES: &[&str] = &[
        "search on google for ",
        "search in google for ",
        "open google and search for ",
        "open google and search ",
        "search on the web for ",
        "search the web for ",
        "search google for ",
        "on google search for ",
        "search web for ",
        "search online for ",
        "on google search ",
        "search on google ",
        "search in google ",
        "search google ",
        "search for ",
        "google ",
    ];
    for prefix in PREFIXES {
        if let Some(mut q) = strip_prefix_ci(trimmed, lower, prefix) {
            if !prefix.ends_with("for ") && q.eq_ignore_ascii_case("for") {
                return None;
            }
            for suffix in [" on google", " in google"] {
                if let Some(stripped) = strip_suffix_ci(q, suffix) {
                    q = stripped;
                    break;
                }
            }
            let q_lower = q.to_ascii_lowercase();
            if matches!(
                q_lower.as_str(),
                "on google" | "in google" | "on youtube" | "in youtube"
            ) {
                return None;
            }
            return valid_search_query(q);
        }
    }
    if let Some(rest) = strip_prefix_ci(trimmed, lower, "search ") {
        for suffix in [" on google", " in google"] {
            if let Some(q) = strip_suffix_ci(rest, suffix) {
                return valid_search_query(q);
            }
        }
    }
    None
}

/// Parse "click [at] <x> <y>" / "mouse click [at] <x> <y>" into
/// screen coordinates. Returns None unless the phrase is exactly that form.
fn parse_click_coords(lower: &str) -> Option<(i32, i32)> {
    let rest = lower
        .strip_prefix("mouse click at ")
        .or_else(|| lower.strip_prefix("mouse click "))
        .or_else(|| lower.strip_prefix("click at "))
        .or_else(|| lower.strip_prefix("click "))?
        .trim();
    let mut parts = rest.split_whitespace();
    let x: i32 = parts.next()?.parse().ok()?;
    let y: i32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    if !(0..=100_000).contains(&x) || !(0..=100_000).contains(&y) {
        return None;
    }
    Some((x, y))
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

fn replace_multiply_x(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        if c == 'x' {
            let prev = i.checked_sub(1).and_then(|idx| chars.get(idx)).copied();
            let next = chars.get(i + 1).copied();
            let is_hex_prefix = prev == Some('0')
                && next.is_some_and(|n| n.is_ascii_hexdigit())
                && !i
                    .checked_sub(2)
                    .and_then(|idx| chars.get(idx))
                    .is_some_and(|p| p.is_ascii_digit());
            let is_standalone =
                prev.is_none_or(|p| p.is_whitespace()) && next.is_none_or(|n| n.is_whitespace());
            let is_digit_adjacent = !is_hex_prefix
                && (prev.is_some_and(|p| p.is_ascii_digit() || p == ')')
                    || next.is_some_and(|n| n.is_ascii_digit() || n == '('));
            if is_standalone || is_digit_adjacent {
                out.push('*');
                continue;
            }
        }
        out.push(c);
    }
    out
}

fn normalize_calc_expr(raw: &str) -> Option<String> {
    let mut s = raw.trim().to_ascii_lowercase();
    s = s.replace("divided by", "/");
    s = s.replace("times", "*");
    s = s.replace("plus", "+");
    s = s.replace("minus", "-");
    s = replace_multiply_x(&s);
    let normalized = s.trim().to_string();

    if normalized.is_empty() || normalized.ends_with(['+', '-', '*', '/', '^']) {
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
            try_resolve_local("volume up"),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "volume_up".into()
            }))
        );
        assert_eq!(
            try_resolve_local("turn volume down"),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "volume_down".into()
            }))
        );
        assert_eq!(
            try_resolve_local("open bluetooth settings"),
            Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "ms-settings:bluetooth".into()
            }))
        );
        assert_eq!(
            try_resolve_local("task manager"),
            Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "taskmgr.exe".into()
            }))
        );
        assert_eq!(
            try_resolve_local("take screenshot"),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "win+shift+s".into()
            }))
        );
        assert_eq!(
            try_resolve_local("show desktop"),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "win+d".into()
            }))
        );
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
            try_resolve_local("undo that"),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+z".into()
            }))
        );
        assert_eq!(
            try_resolve_local("redo it"),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+y".into()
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
        for yt_phrase in [
            "search on youtube for ronaldo videos",
            "search in youtube for ronaldo videos",
            "search for ronaldo videos on youtube",
            "search youtube ronaldo videos",
            "search on youtube ronaldo videos",
            "youtube search ronaldo videos",
            "on youtube search for ronaldo videos",
            "on youtube search ronaldo videos",
            "open youtube and search for ronaldo videos",
            "open youtube and search ronaldo videos",
            "look up ronaldo videos on youtube",
        ] {
            assert_eq!(
                try_resolve_local(yt_phrase),
                Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                    url: "https://www.youtube.com/results?search_query=ronaldo+videos".into()
                })),
                "phrase={yt_phrase}"
            );
        }
        for google_phrase in [
            "search on google for rust async",
            "search for rust async on google",
            "search google rust async",
            "search on the web for rust async",
            "search online for rust async",
            "open google and search for rust async",
        ] {
            assert_eq!(
                try_resolve_local(google_phrase),
                Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                    url: "https://www.google.com/search?q=rust+async".into()
                })),
                "phrase={google_phrase}"
            );
        }
        for empty_or_ambiguous in [
            "search on youtube for",
            "search for on youtube",
            "search for on google",
            "search on google for",
        ] {
            assert_eq!(
                try_resolve_local(empty_or_ambiguous),
                None,
                "phrase={empty_or_ambiguous}"
            );
        }
        assert_eq!(try_resolve_local("youtube LoFi Beats"), None);
        assert_eq!(
            try_resolve_local("open https://example.com/MyPath"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://example.com/MyPath".into()
            }))
        );
        assert_eq!(
            try_resolve_local("open localhost:3000"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "http://localhost:3000".into()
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
                        guard: LocalGuard::None,
                        command: ActionCommand::LaunchApp {
                            target: "Calculator".into()
                        },
                        delay_ms: 450,
                    },
                    FastPathStep {
                        guard: LocalGuard::Calculator,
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
        // Exact coordinate forms resolve locally instead of deferring.
        assert_eq!(
            try_resolve_local("click 825 608"),
            Some(FastPathPlan::Single(ActionCommand::Click {
                x: 825,
                y: 608
            }))
        );
        assert_eq!(
            try_resolve_local("click at 100 200"),
            Some(FastPathPlan::Single(ActionCommand::Click {
                x: 100,
                y: 200
            }))
        );
        assert_eq!(
            try_resolve_local("mouse click 30 40"),
            Some(FastPathPlan::Single(ActionCommand::Click { x: 30, y: 40 }))
        );
        // Non-coordinate or malformed forms still defer to the vision planner.
        assert_eq!(try_resolve_local("click 825 608 extra"), None);
        assert_eq!(try_resolve_local("click the close button"), None);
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
        assert_eq!(format_action_command(&ActionCommand::ToggleMute), "mute");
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
        assert_eq!(
            format_action_command(&ActionCommand::CloseWindow {
                title: "Calculator".into()
            }),
            "close \"Calculator\""
        );
    }

    #[test]
    fn resolves_close_and_compound_sequences() {
        assert_eq!(
            try_resolve_local("close calculator"),
            Some(FastPathPlan::Single(ActionCommand::CloseWindow {
                title: "calculator".into()
            }))
        );

        let plan = try_resolve_local("close calculator, open spotify").unwrap();
        assert_eq!(
            plan,
            FastPathPlan::Sequence {
                steps: vec![
                    FastPathStep {
                        guard: LocalGuard::None,
                        command: ActionCommand::CloseWindow {
                            title: "calculator".into(),
                        },
                        delay_ms: 300,
                    },
                    FastPathStep {
                        guard: LocalGuard::None,
                        command: ActionCommand::LaunchApp {
                            target: "spotify".into(),
                        },
                        delay_ms: 0,
                    },
                ],
                done_summary:
                    "Executed (local): close \"calculator\"; Executed (local): launch \"spotify\""
                        .into(),
            }
        );

        assert!(try_resolve_local("close calculator, then open spotify").is_some());
        assert!(try_resolve_local("close calculator and then open spotify").is_some());
        assert!(try_resolve_local("close calculator then open spotify").is_some());
        assert!(try_resolve_local("close calculator, and open spotify").is_some());
        assert_eq!(
            try_resolve_local("close calculator, open spotify and play shape of you"),
            None
        );
    }

    #[test]
    fn handles_trailing_sentence_punctuation() {
        assert_eq!(
            try_resolve_local("Open Calculator."),
            Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "Calculator".into()
            }))
        );
        assert_eq!(
            try_resolve_local("Mute."),
            Some(FastPathPlan::Single(ActionCommand::ToggleMute))
        );
        assert_eq!(
            try_resolve_local("Copy that."),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+c".into()
            }))
        );
        assert_eq!(
            try_resolve_local("volume 50."),
            Some(FastPathPlan::Single(ActionCommand::SetVolume {
                percent: 50
            }))
        );
        assert_eq!(
            try_resolve_local("open github.com."),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://github.com".into()
            }))
        );
        assert_eq!(
            try_resolve_local("close calculator."),
            Some(FastPathPlan::Single(ActionCommand::CloseWindow {
                title: "calculator".into()
            }))
        );
        assert!(try_resolve_local("calculate 2 + 2.").is_some());
        assert_eq!(
            try_resolve_local("Play pause."),
            Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::PlayPause
            }))
        );
        assert_eq!(
            try_resolve_local("open https://example.com/search?q=1"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://example.com/search?q=1".into()
            }))
        );
    }

    #[test]
    fn rejects_false_positive_phrases() {
        assert_eq!(try_resolve_local("open a new tab in chrome"), None);
        assert_eq!(try_resolve_local("start recording"), None);
        assert_eq!(try_resolve_local("close the popup"), None);
        assert_eq!(try_resolve_local("switch to chrome and open gmail"), None);
        assert_eq!(try_resolve_local("youtube video about rust"), None);
        assert_eq!(try_resolve_local("open main.rs"), None);
        assert_eq!(try_resolve_local("switch to dark mode"), None);
        assert_eq!(try_resolve_local("focus the editor"), None);
    }

    #[test]
    fn resolves_productivity_shortcuts() {
        assert_eq!(
            try_resolve_local("open gmail"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com".into()
            }))
        );
        assert_eq!(
            try_resolve_local("open meet"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://meet.google.com".into()
            }))
        );
        assert_eq!(
            try_resolve_local("open sheets"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://sheets.google.com".into()
            }))
        );
        assert_eq!(
            try_resolve_local("write email about leave"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com/mail/?view=cm&fs=1&su=leave".into()
            }))
        );
        assert_eq!(
            try_resolve_local("open excel"),
            Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "excel.exe".into()
            }))
        );
        assert_eq!(
            try_resolve_local("open google docs"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://docs.google.com".into()
            }))
        );
        assert_eq!(
            try_resolve_local("open google slides"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://slides.google.com".into()
            }))
        );
        assert_eq!(
            try_resolve_local("open google drive"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://drive.google.com".into()
            }))
        );
        assert_eq!(
            try_resolve_local("open word"),
            Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "winword.exe".into()
            }))
        );
        assert_eq!(
            try_resolve_local("open mail app."),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com".into()
            }))
        );
        assert_eq!(try_resolve_local("open any post."), None);
        assert_eq!(try_resolve_local("open video"), None);
        assert_eq!(
            try_resolve_local("open powerpoint"),
            Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "powerpnt.exe".into()
            }))
        );
        assert_eq!(
            try_resolve_local("compose email"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com/mail/?view=cm&fs=1".into()
            }))
        );
    }

    #[test]
    fn local_shortcut_batches_preserve_order_and_require_exact_phrases() {
        for (goal, keys) in [
            ("Please copy page URL!", vec!["ctrl+l", "ctrl+c"]),
            ("select all and copy", vec!["ctrl+a", "ctrl+c"]),
            (
                "scroll to bottom THEN find on page",
                vec!["ctrl+end", "ctrl+f"],
            ),
            ("paste without formatting", vec!["ctrl+shift+v"]),
            ("switch to previous tab", vec!["ctrl+shift+tab"]),
            ("next virtual desktop", vec!["win+ctrl+right"]),
        ] {
            let (steps, _) = try_resolve_local(goal).unwrap().into_steps();
            let expected: Vec<_> = keys
                .into_iter()
                .map(|key| FastPathStep {
                    guard: LocalGuard::None,
                    command: ActionCommand::Press { combo: key.into() },
                    delay_ms: 0,
                })
                .collect();
            let mut expected = expected;
            if expected.len() == 2 && goal.to_ascii_lowercase().contains("copy") {
                expected[0].guard = LocalGuard::CopyStart;
                expected[1].guard = LocalGuard::CopyFinish;
            }
            assert_eq!(steps, expected, "{goal}");
        }
        for ambiguous in [
            "copy page url?",
            "copy page url and send it",
            "select all and copy this field",
            "scroll to bottom then click that",
        ] {
            assert_eq!(try_resolve_local(ambiguous), None, "{ambiguous}");
        }
    }

    #[test]
    fn resolves_browser_tab_and_editing_shortcuts() {
        let cases = [
            ("new tab", "ctrl+t"),
            ("New tab.", "ctrl+t"),
            ("close tab", "ctrl+w"),
            ("next tab", "ctrl+tab"),
            ("previous tab", "ctrl+shift+tab"),
            ("prev tab", "ctrl+shift+tab"),
            ("refresh", "f5"),
            ("Refresh page.", "f5"),
            ("reload", "f5"),
            ("reload page", "f5"),
            ("go back", "alt+left"),
            ("go forward", "alt+right"),
            ("select all", "ctrl+a"),
            ("save", "ctrl+s"),
            ("Save file.", "ctrl+s"),
            ("switch app", "alt+tab"),
            ("next app", "alt+tab"),
        ];
        for (input, combo) in cases {
            assert_eq!(
                try_resolve_local(input),
                Some(FastPathPlan::Single(ActionCommand::Press {
                    combo: combo.into(),
                })),
                "unexpected resolution for {input:?}"
            );
        }
    }

    #[test]
    fn rejects_non_url_questions_and_strips_polite_wrappers() {
        assert_eq!(try_resolve_local("mute?"), None);
        assert_eq!(try_resolve_local("lock screen?"), None);
        assert_eq!(try_resolve_local("close calculator?"), None);
        assert_eq!(
            try_resolve_local("open https://example.com/search?q=1"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://example.com/search?q=1".into()
            }))
        );

        assert_eq!(
            try_resolve_local("please mute"),
            Some(FastPathPlan::Single(ActionCommand::ToggleMute))
        );
        assert_eq!(
            try_resolve_local("can you open notepad"),
            Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "notepad".into()
            }))
        );
        assert_eq!(
            try_resolve_local("could you lock screen please"),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "win+l".into()
            }))
        );
        assert_eq!(
            try_resolve_local("Please take a screenshot please."),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "win+shift+s".into()
            }))
        );
    }

    #[test]
    fn resolves_new_voice_phrasings_and_guards_calc_and_extensions() {
        assert_eq!(
            try_resolve_local("set volume to 50 percent"),
            Some(FastPathPlan::Single(ActionCommand::SetVolume {
                percent: 50
            }))
        );
        assert_eq!(
            try_resolve_local("set volume to 25 per cent"),
            Some(FastPathPlan::Single(ActionCommand::SetVolume {
                percent: 25
            }))
        );
        assert_eq!(
            try_resolve_local("pause"),
            Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::PlayPause
            }))
        );
        assert_eq!(
            try_resolve_local("pause music"),
            Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::PlayPause
            }))
        );
        assert_eq!(
            try_resolve_local("resume"),
            Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::PlayPause
            }))
        );
        assert_eq!(
            try_resolve_local("skip song"),
            Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::Next
            }))
        );
        assert_eq!(
            try_resolve_local("take a screenshot"),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "win+shift+s".into()
            }))
        );
        assert_eq!(
            try_resolve_local("cut"),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+x".into()
            }))
        );
        assert_eq!(
            try_resolve_local("cut that"),
            Some(FastPathPlan::Single(ActionCommand::Press {
                combo: "ctrl+x".into()
            }))
        );

        assert_eq!(try_resolve_local("calculate 0x10 + 5"), None);
        assert_eq!(try_resolve_local("calculate 5 +"), None);
        assert_eq!(try_resolve_local("calculate 10 /"), None);
        assert_eq!(try_resolve_local("calculate 2 ^"), None);
        assert!(try_resolve_local("calculate 9x8").is_some());

        assert_eq!(try_resolve_local("open script.ps1"), None);
        assert_eq!(try_resolve_local("open archive.tar.gz"), None);
        assert_eq!(try_resolve_local("open song.mp3"), None);
        assert_eq!(try_resolve_local("open logo.svg"), None);
        assert_eq!(try_resolve_local("open notes.doc"), None);
    }

    #[test]
    fn resolves_gmail_sender_search_and_idempotent_media_stop() {
        assert_eq!(
            try_resolve_local("open mail from Google"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com/mail/u/0/#search/Google".into(),
            }))
        );
        assert_eq!(
            try_resolve_local("find email from John Doe"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com/mail/u/0/#search/John+Doe".into(),
            }))
        );
        assert_eq!(
            try_resolve_local("open emails of OpenAI"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com/mail/u/0/#search/OpenAI".into(),
            }))
        );
        assert_eq!(
            try_resolve_local("stop spotify"),
            Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::Stop,
            }))
        );
        assert_eq!(
            try_resolve_local("stop the music"),
            Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::Stop,
            }))
        );
        assert_eq!(
            try_resolve_local("pause spotify"),
            Some(FastPathPlan::Single(ActionCommand::MediaKey {
                action: MediaAction::PlayPause,
            }))
        );
    }

    #[test]
    fn guards_unknown_bare_domains() {
        assert_eq!(try_resolve_local("open melovchevs.com"), None);
        assert_eq!(
            try_resolve_local("open github.com"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://github.com".into(),
            }))
        );
        assert_eq!(
            try_resolve_local("open www.example.com"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://www.example.com".into(),
            }))
        );
        assert_eq!(
            try_resolve_local("open https://example.org"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://example.org".into(),
            }))
        );
        assert_eq!(
            try_resolve_local("open localhost:3000"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "http://localhost:3000".into(),
            }))
        );
        assert_eq!(try_resolve_local("open localhost:abc"), None);
    }

    #[test]
    fn resolves_expanded_settings_deep_links() {
        let cases = [
            ("open storage settings", "ms-settings:storagesense"),
            ("storage settings", "ms-settings:storagesense"),
            ("open notification settings", "ms-settings:notifications"),
            ("notifications settings", "ms-settings:notifications"),
            ("open privacy settings", "ms-settings:privacy"),
            ("privacy settings.", "ms-settings:privacy"),
            ("open date and time settings", "ms-settings:dateandtime"),
            ("time settings", "ms-settings:dateandtime"),
            (
                "open personalization settings",
                "ms-settings:personalization",
            ),
            ("default apps", "ms-settings:defaultapps"),
            ("please open default apps", "ms-settings:defaultapps"),
            ("open vpn settings", "ms-settings:network-vpn"),
            ("vpn settings", "ms-settings:network-vpn"),
            ("open printer settings", "ms-settings:printers"),
            ("printers settings", "ms-settings:printers"),
            ("open about settings", "ms-settings:about"),
            ("about pc", "ms-settings:about"),
        ];

        for (input, target) in cases {
            assert_eq!(
                try_resolve_local(input),
                Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                    target: target.into(),
                })),
                "unexpected resolution for {input:?}"
            );
        }
    }

    #[test]
    fn resolves_expanded_browser_system_media_and_snap_commands() {
        let press_cases = [
            ("reopen tab", "ctrl+shift+t"),
            ("reopen closed tab", "ctrl+shift+t"),
            ("Reopen last tab.", "ctrl+shift+t"),
            ("hard refresh", "ctrl+shift+r"),
            ("hard reload", "ctrl+shift+r"),
            ("fullscreen", "f11"),
            ("toggle full screen", "f11"),
            ("page up", "pageup"),
            ("page down", "pagedown"),
            ("task view", "win+tab"),
            ("open task view", "win+tab"),
            ("quick settings", "win+a"),
            ("open quick settings", "win+a"),
        ];
        for (input, combo) in press_cases {
            assert_eq!(
                try_resolve_local(input),
                Some(FastPathPlan::Single(ActionCommand::Press {
                    combo: combo.into(),
                })),
                "unexpected press resolution for {input:?}"
            );
        }

        for input in ["next song", "skip track"] {
            assert_eq!(
                try_resolve_local(input),
                Some(FastPathPlan::Single(ActionCommand::MediaKey {
                    action: MediaAction::Next,
                })),
                "unexpected next media resolution for {input:?}"
            );
        }

        for input in ["previous song", "prev song", "last song", "last track"] {
            assert_eq!(
                try_resolve_local(input),
                Some(FastPathPlan::Single(ActionCommand::MediaKey {
                    action: MediaAction::Prev,
                })),
                "unexpected prev media resolution for {input:?}"
            );
        }

        assert_eq!(
            try_resolve_local("snap window left"),
            Some(FastPathPlan::Single(ActionCommand::WindowSnap {
                direction: SnapDirection::Left,
            }))
        );
        assert_eq!(
            try_resolve_local("snap window right"),
            Some(FastPathPlan::Single(ActionCommand::WindowSnap {
                direction: SnapDirection::Right,
            }))
        );

        let compound = try_resolve_local("snap window left, then reopen closed tab").unwrap();
        assert_eq!(
            compound,
            FastPathPlan::Sequence {
                steps: vec![
                    FastPathStep {
                        guard: LocalGuard::None,
                        command: ActionCommand::WindowSnap {
                            direction: SnapDirection::Left,
                        },
                        delay_ms: 300,
                    },
                    FastPathStep {
                        guard: LocalGuard::None,
                        command: ActionCommand::Press {
                            combo: "ctrl+shift+t".into(),
                        },
                        delay_ms: 0,
                    },
                ],
                done_summary:
                    "Executed (local): window_snap \"left\"; Executed (local): press ctrl+shift+t"
                        .into(),
            }
        );
    }

    #[test]
    fn guards_ambiguous_variants_of_expanded_commands() {
        let non_matches = [
            "open the privacy policy",
            "click next song",
            "storage settings?",
            "reopen closed tab?",
            "check vpn status",
            "show me the printers on screen",
            "fullscreen video on youtube",
            "snap window left and write a note",
            "find default apps in the menu",
        ];
        for input in non_matches {
            assert_eq!(
                try_resolve_local(input),
                None,
                "expected None for ambiguous phrase {input:?}"
            );
        }
    }

    #[test]
    fn play_in_spotify_uses_deterministic_sequence_and_blocks_stopwords() {
        let plan = try_resolve_local("play Dooron Dooron on Spotify").expect("spotify plan");
        let (steps, summary) = plan.into_steps();
        assert_eq!(steps.len(), 5);
        assert_eq!(
            steps[0].command,
            ActionCommand::LaunchApp {
                target: "Spotify".into()
            }
        );
        assert_eq!(
            steps[1].command,
            ActionCommand::FocusWindow {
                title: "Spotify".into()
            }
        );
        assert_eq!(
            steps[2].command,
            ActionCommand::Press {
                combo: "ctrl+k".into()
            }
        );
        assert_eq!(
            steps[3].command,
            ActionCommand::Type {
                text: "Dooron Dooron".into()
            }
        );
        assert_eq!(steps[2].guard, LocalGuard::SpotifyRenderer);
        assert_eq!(steps[3].guard, LocalGuard::SpotifySearch);
        assert_eq!(
            steps[4].guard,
            LocalGuard::SpotifyResults("Dooron Dooron".into())
        );
        assert!(!summary.starts_with("Playing"));
        assert!(try_resolve_local("play abc{ENTER} on spotify").is_none());
        assert_eq!(
            steps[4].command,
            ActionCommand::Press {
                combo: "shift+enter".into()
            }
        );
        assert!(summary.contains("Dooron Dooron"));

        assert_eq!(try_resolve_local("play something on spotify"), None);
        assert_eq!(try_resolve_local("open and"), None);
        assert_eq!(try_resolve_local("launch it"), None);
    }

    #[test]
    fn broad_google_and_app_typo_fast_paths() {
        assert_eq!(
            try_resolve_local("google rust async tokio"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://www.google.com/search?q=rust+async+tokio".into()
            }))
        );
        assert_eq!(
            try_resolve_local("search for zerodrag windows"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://www.google.com/search?q=zerodrag+windows".into()
            }))
        );
        assert_eq!(
            try_resolve_local("open spofity"),
            Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "Spotify".into()
            }))
        );
        assert_eq!(
            try_resolve_local("launch vs code"),
            Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                target: "code".into()
            }))
        );
    }

    #[test]
    fn windows_settings_and_system_tools_resolve_locally() {
        let cases = [
            ("night light", "ms-settings:nightlight"),
            ("startup apps", "ms-settings:startupapps"),
            ("power settings", "ms-settings:powersleep"),
            ("open taskbar settings", "ms-settings:taskbar"),
            ("dark mode settings", "ms-settings:colors"),
            ("microphone privacy", "ms-settings:privacy-microphone"),
            ("windows defender", "windowsdefender:"),
            ("device manager", "devmgmt.msc"),
            ("disk management", "diskmgmt.msc"),
            ("open services", "services.msc"),
            ("disk cleanup", "cleanmgr.exe"),
            ("resource monitor", "resmon.exe"),
            ("snipping tool", "ms-screenclip:"),
        ];
        for (input, target) in cases {
            assert_eq!(
                try_resolve_local(input),
                Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                    target: target.into(),
                })),
                "unexpected resolution for {input:?}"
            );
        }
    }

    #[test]
    fn broadened_browser_window_and_folder_fast_paths_resolve_locally() {
        let press_cases = [
            ("zoom in", "ctrl+equal"),
            ("zoom out", "ctrl+minus"),
            ("reset zoom", "ctrl+0"),
            ("new incognito window", "ctrl+shift+n"),
            ("new window", "ctrl+n"),
            ("browser history", "ctrl+h"),
            ("browser downloads", "ctrl+j"),
            ("bookmark this page", "ctrl+d"),
            ("show bookmarks", "ctrl+shift+b"),
            ("tab 3", "ctrl+3"),
            ("first tab", "ctrl+1"),
            ("close window", "alt+f4"),
            ("previous app", "alt+shift+tab"),
            ("new virtual desktop", "win+ctrl+d"),
            ("close virtual desktop", "win+ctrl+f4"),
            ("print page", "ctrl+p"),
            ("save as", "ctrl+shift+s"),
            ("rename", "f2"),
            ("emoji picker", "win+period"),
        ];
        for (input, combo) in press_cases {
            assert_eq!(
                try_resolve_local(input),
                Some(FastPathPlan::Single(ActionCommand::Press {
                    combo: combo.into(),
                })),
                "unexpected press resolution for {input:?}"
            );
        }
        for (input, target) in [
            ("open downloads", "downloads"),
            ("open documents", "documents"),
            ("open desktop", "desktop"),
            ("open pictures", "pictures"),
            ("open videos", "videos"),
            ("open music", "music"),
        ] {
            assert_eq!(
                try_resolve_local(input),
                Some(FastPathPlan::Single(ActionCommand::LaunchApp {
                    target: target.into(),
                })),
                "unexpected folder resolution for {input:?}"
            );
        }
    }

    #[test]
    fn gmail_views_and_recipient_compose_resolve_locally_while_replies_use_planner() {
        assert_eq!(
            try_resolve_local("open sent mail"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com/mail/u/0/#sent".into(),
            }))
        );
        assert_eq!(
            try_resolve_local("open drafts"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com/mail/u/0/#drafts".into(),
            }))
        );
        assert_eq!(
            try_resolve_local("open unread emails"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com/mail/u/0/#search/is%3Aunread".into(),
            }))
        );
        assert_eq!(
            try_resolve_local("compose email to alice@example.com about Q4 roadmap"),
            Some(FastPathPlan::Single(ActionCommand::OpenUrl {
                url: "https://mail.google.com/mail/?view=cm&fs=1&to=alice%40example.com&su=Q4+roadmap".into(),
            }))
        );
        assert_eq!(try_resolve_local("reply to alice saying sounds good"), None);
        assert_eq!(
            try_resolve_local("prompt antigravity to add feature of live monitoring"),
            None
        );
    }
}
