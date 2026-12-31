use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::{RwLock, mpsc};
use zerodrag_core::{AgentEvent, AgentLoop, AgentMode, SafetyDecision, SafetyGate};
use zerodrag_win::audio::{
    AudioConfig, EarlyPauseDetector, FrameSlicer, NoiseGateVad, VadEvent, VoiceState,
    WasapiCapture, WasapiCaptureHandle,
};
use zerodrag_win::capture::DxgiScreenCapture;
use zerodrag_win::hooks::SafetyHookState;
use zerodrag_win::input::WinInputInjector;
use zerodrag_win::uia::WinUiaProvider;
use zerodrag_win::vault;

use crate::planner::{MultiProviderPlanner, PlannerConfig};

const MIN_VOICE_SAMPLES: usize = 4_800; // 300 ms at 16 kHz (filters brief clicks/taps before API call)
const PTT_FRAME_LEN: usize = 320; // 20 ms at 16 kHz
const MIN_PTT_SAMPLES: usize = 1_600; // 100 ms at 16 kHz
const SILENCE_RMS_THRESHOLD: f32 = 0.00178; // ~ -55 dBFS
const MAX_UTTERANCE_SAMPLES: usize = 480_000; // 30s at 16 kHz

#[derive(Clone, Copy, serde::Serialize)]
pub struct MicLevel {
    rms: f32,
    threshold: f32,
    gain: f32,
}
static MIC_SINK: std::sync::OnceLock<Box<dyn Fn(MicLevel) + Send + Sync>> =
    std::sync::OnceLock::new();

pub fn set_mic_sink(sink: impl Fn(MicLevel) + Send + Sync + 'static) {
    let _ = MIC_SINK.set(Box::new(sink));
}

static LAST_RECORDED_ROUTINE: std::sync::OnceLock<Mutex<Option<zerodrag_core::Routine>>> =
    std::sync::OnceLock::new();

fn last_routine_slot() -> &'static Mutex<Option<zerodrag_core::Routine>> {
    LAST_RECORDED_ROUTINE.get_or_init(|| Mutex::new(None))
}

fn set_last_recorded_routine(routine: Option<zerodrag_core::Routine>) {
    if let Ok(mut guard) = last_routine_slot().lock() {
        *guard = routine;
    }
}

pub fn last_recorded_routine() -> Option<zerodrag_core::Routine> {
    last_routine_slot().lock().ok().and_then(|g| g.clone())
}

fn needs_rest(text: &str, pcm: &[i16], threshold: f32) -> bool {
    text.trim().is_empty() && has_enough_speech_energy(pcm, threshold)
}

#[test]
fn only_retry_empty_live_for_speech() {
    let speech = vec![6000; 8000];
    assert!(needs_rest(" ", &speech, 0.025));
    assert!(!needs_rest("go", &speech, 0.025));
    assert!(!needs_rest("", &vec![0; 8000], 0.025));
}

fn frame_rms(frame: &[i16]) -> f32 {
    if frame.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = frame
        .iter()
        .map(|&s| {
            let n = f64::from(s) / 32768.0;
            n * n
        })
        .sum();
    (sum_sq / frame.len() as f64).sqrt() as f32
}

/// Trims leading and trailing 20ms (320-sample) silent frames below -55 dBFS
/// (RMS ~0.00178) and returns `None` if all frames are silent or shorter than
/// 1,600 samples.
fn trim_and_check_speech(samples: &[i16]) -> Option<&[i16]> {
    if samples.len() < MIN_PTT_SAMPLES {
        return None;
    }
    let (frames, _) = samples.as_chunks::<PTT_FRAME_LEN>();
    let first = frames
        .iter()
        .position(|f| frame_rms(f) >= SILENCE_RMS_THRESHOLD)?;
    let last = frames
        .iter()
        .rposition(|f| frame_rms(f) >= SILENCE_RMS_THRESHOLD)?;
    let start = first * PTT_FRAME_LEN;
    let end = (last + 1) * PTT_FRAME_LEN;
    let trimmed = &samples[start..end];
    if trimmed.len() < MIN_PTT_SAMPLES {
        return None;
    }
    Some(trimmed)
}

/// Returns `true` only if an utterance has sustained energy above `threshold`
/// across enough 20ms frames to represent real speech (filtering clicks, coughs,
/// and brief background noises before calling the transcription API).
fn has_enough_speech_energy(samples: &[i16], threshold: f32) -> bool {
    const FRAME_LEN: usize = 320; // 20 ms at 16 kHz
    const MIN_ACTIVE_FRAMES: usize = 6; // >= 120 ms of active energy
    if samples.len() < MIN_VOICE_SAMPLES {
        return false;
    }
    let min_rms = threshold.max(0.015);
    let mut active_frames = 0usize;
    for chunk in samples.as_chunks::<FRAME_LEN>().0 {
        let sum_sq: f64 = chunk
            .iter()
            .map(|&s| {
                let n = f64::from(s) / 32768.0;
                n * n
            })
            .sum();
        let rms = (sum_sq / chunk.len() as f64).sqrt() as f32;
        if rms >= min_rms {
            active_frames += 1;
            if active_frames >= MIN_ACTIVE_FRAMES {
                return true;
            }
        }
    }
    false
}

const CONTEXT_TTL_SECS: u64 = 15;

fn is_followup_goal(goal: &str) -> bool {
    let lower = goal.trim().to_ascii_lowercase();
    const PREFIXES: &[&str] = &["open any", "play the", "click it", "close it", "do it"];
    if PREFIXES.iter().any(|p| lower.starts_with(p)) {
        return true;
    }
    const DEICTIC_WORDS: &[&str] = &[
        "it", "that", "this", "these", "those", "here", "there", "first", "second", "top", "last",
        "next", "prev", "previous", "back", "again", "more", "same", "another",
    ];
    lower.split_whitespace().any(|w| {
        let clean = w.trim_matches(|c: char| c.is_ascii_punctuation());
        DEICTIC_WORDS.contains(&clean)
    })
}

fn is_stateless_hardware_cmd(cmd: &zerodrag_core::ActionCommand) -> bool {
    matches!(
        cmd,
        zerodrag_core::ActionCommand::MediaKey { .. }
            | zerodrag_core::ActionCommand::SetVolume { .. }
            | zerodrag_core::ActionCommand::ToggleMute
    )
}

fn enrich_goal_with_context(
    goal: &str,
    last_context: Option<&(String, std::time::Instant)>,
) -> String {
    if let Some((ctx, at)) = last_context
        && at.elapsed() <= std::time::Duration::from_secs(CONTEXT_TTL_SECS)
        && !ctx.trim().is_empty()
        && is_followup_goal(goal)
    {
        format!("[Previous action: {ctx}]\n{goal}")
    } else {
        goal.to_string()
    }
}

fn normalize_alias_key(s: &str) -> &str {
    s.trim().trim_end_matches(['.', ',', '!', '?']).trim()
}

fn is_custom_alias_match(goal: &str, aliases: &std::collections::BTreeMap<String, String>) -> bool {
    let trimmed = normalize_alias_key(goal);
    if trimmed.is_empty() {
        return false;
    }
    aliases
        .keys()
        .any(|k| normalize_alias_key(k).eq_ignore_ascii_case(trimmed))
}

/// Preview only. Do not access the desktop, dispatch commands or contact a provider.
pub fn preview_local_steps(
    goal: String,
    aliases: std::collections::BTreeMap<String, String>,
) -> Option<usize> {
    let resolved = resolve_custom_alias(&goal, &aliases);
    let (goal, quit) = split_trailing_quit_self(&resolved);
    if quit || goal.is_empty() {
        return None;
    }
    if try_local_clock_reply(goal).is_some() {
        return Some(0);
    }
    match zerodrag_core::fast_path::try_resolve_local(goal)? {
        zerodrag_core::FastPathPlan::Single(_) => Some(1),
        zerodrag_core::FastPathPlan::Sequence { steps, .. } => Some(steps.len()),
    }
}

#[test]
fn preview_counts_resolved_actions_without_execution() {
    let aliases = std::collections::BTreeMap::from([("copy link".into(), "copy page url".into())]);
    assert_eq!(preview_local_steps("copy link".into(), aliases), Some(2));
    assert_eq!(
        preview_local_steps("mute".into(), Default::default()),
        Some(1)
    );
    assert_eq!(
        preview_local_steps("describe this screen".into(), Default::default()),
        None
    );
}

fn resolve_custom_alias(
    goal: &str,
    aliases: &std::collections::BTreeMap<String, String>,
) -> String {
    let trimmed = normalize_alias_key(goal);
    if let Some(target) = aliases
        .iter()
        .find(|(k, _)| normalize_alias_key(k).eq_ignore_ascii_case(trimmed))
        .map(|(_, v)| v)
    {
        target.clone()
    } else {
        goal.to_string()
    }
}

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Explicit standalone 1-word voice commands allowed without a verb.
const ALLOWED_SINGLE_WORD_COMMANDS: &[&str] = &[
    "stop",
    "cancel",
    "abort",
    "mute",
    "unmute",
    "pause",
    "play",
    "copy",
    "paste",
    "undo",
    "redo",
    "save",
    "refresh",
    "reload",
    "again",
    "louder",
    "quieter",
    "softer",
    "screenshot",
    "snip",
    "go",
    "ok",
    "yes",
    "no",
    "up",
    "down",
    "back",
    "next",
    "prev",
];

fn is_noise_transcript(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_punctuation() || c.is_whitespace())
    {
        return true;
    }
    let mut words = trimmed.split_whitespace();
    if let Some(first) = words.next() {
        let second = words.next();
        let third = words.next();
        if second.is_none() {
            let clean = first.trim_matches(|c: char| c.is_ascii_punctuation());
            if clean.chars().count() <= 1 {
                return true;
            }
            let lower = clean.to_ascii_lowercase();
            if !ALLOWED_SINGLE_WORD_COMMANDS.contains(&lower.as_str()) {
                return true;
            }
        } else if third.is_none() {
            let w1 = first
                .trim_matches(|c: char| c.is_ascii_punctuation())
                .to_ascii_lowercase();
            let w2 = second
                .unwrap_or_default()
                .trim_matches(|c: char| c.is_ascii_punctuation())
                .to_ascii_lowercase();
            if matches!(
                (w1.as_str(), w2.as_str()),
                ("then", "also")
                    | ("and", "also")
                    | ("and", "then")
                    | ("so", "then")
                    | ("so", "also")
                    | ("also", "then")
                    | ("uh", "okay")
                    | ("um", "okay")
                    | ("um", "yes")
                    | ("uh", "yes")
            ) {
                return true;
            }
        }
    }
    false
}

/// Returns `true` when the user explicitly asks to exit ZeroDrag itself
/// (completely closing the window, tray icon, and background process).
pub fn is_quit_self_command(goal: &str) -> bool {
    let lower = goal
        .trim()
        .trim_end_matches(['.', '!', '?'])
        .trim()
        .to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "stop zero drag"
            | "stop zerodrag"
            | "close zero drag"
            | "close zerodrag"
            | "quit zero drag"
            | "quit zerodrag"
            | "exit zero drag"
            | "exit zerodrag"
            | "shut down zero drag"
            | "shut down zerodrag"
            | "shutdown zero drag"
            | "shutdown zerodrag"
            | "kill zero drag"
            | "kill zerodrag"
    )
}

/// Splits a trailing self-exit clause such as `"and then close zerodrag"` or
/// `"and after than close zerodrag"` from a compound goal so the primary goal runs
/// cleanly and ZeroDrag exits right after it completes.
pub fn split_trailing_quit_self(goal: &str) -> (&str, bool) {
    let trimmed = goal.trim().trim_end_matches(['.', '!', '?']).trim();
    if is_quit_self_command(trimmed) {
        return ("", true);
    }
    let lower = trimmed.to_ascii_lowercase();
    const CONNECTORS: &[&str] = &[
        " and after that ",
        " and after than ",
        ", after that ",
        ", after than ",
        " after that ",
        " after than ",
        ", and then ",
        " and then ",
        ", then ",
        " then ",
        ", and ",
    ];
    for conn in CONNECTORS {
        if let Some(pos) = lower.rfind(conn) {
            let head = trimmed[..pos].trim().trim_end_matches(',').trim();
            let tail = trimmed[pos + conn.len()..].trim();
            if !head.is_empty() && is_quit_self_command(tail) {
                return (head, true);
            }
        }
    }
    (goal.trim(), false)
}

/// Original target element metadata captured when a `click #ID` / `type #ID`
/// action requires user confirmation.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ConfirmTarget {
    pub name: String,
    pub control_type: String,
    pub bounds: [i32; 4],
    pub hwnd: Option<isize>,
}

fn local_timing(step: usize, started: std::time::Instant) -> UiEvent {
    let exec_ms = started.elapsed().as_millis() as u64;
    UiEvent::StepTiming {
        step,
        total_ms: exec_ms,
        capture_ms: 0,
        uia_ms: 0,
        llm_ms: 0,
        exec_ms,
        model_used: "Local".into(),
        fallback_used: false,
    }
}

async fn wait_if_paused(
    safety: &SafetyHookState,
    generation: u64,
    tx: &std::sync::mpsc::Sender<UiEvent>,
) {
    if !safety.pause_requested.load(Ordering::SeqCst) {
        return;
    }
    let _ = tx.send(UiEvent::RunPaused { paused: true });
    while safety.pause_requested.load(Ordering::SeqCst)
        && safety.abort_gen() == generation
        && !safety.is_aborted()
    {
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    let _ = tx.send(UiEvent::RunPaused { paused: false });
}

/// Structured event streamed from the Rust runtime to the Tauri WebView.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UiEvent {
    RunStarted,
    RunPaused {
        paused: bool,
    },
    StepTiming {
        step: usize,
        total_ms: u64,
        capture_ms: u64,
        uia_ms: u64,
        llm_ms: u64,
        exec_ms: u64,
        model_used: String,
        fallback_used: bool,
    },
    Status {
        message: String,
    },
    Executed {
        line: String,
    },
    Error {
        message: String,
    },
    Aborted {
        message: String,
    },
    Confirm {
        line: String,
        reason: String,
        tier: String,
        target: Option<ConfirmTarget>,
    },
    Quit,
}

/// Maps UI mode labels to [`AgentMode`].
pub fn parse_agent_mode(label: &str) -> AgentMode {
    match label {
        "Dry-Run" | "DryRun" => AgentMode::DryRun,
        "Background" => AgentMode::Background,
        "Drive" => AgentMode::Drive,
        _ => AgentMode::Guide,
    }
}

/// Constructs a live [`AgentLoop`] backed by DXGI capture, STA UIA, multi-provider LLM, and `SendInput`.
pub fn build_live_agent(
    mode: AgentMode,
    planner_config: Arc<RwLock<PlannerConfig>>,
    safety_state: Arc<SafetyHookState>,
    events: mpsc::Sender<AgentEvent>,
) -> Result<
    AgentLoop<DxgiScreenCapture, WinUiaProvider, MultiProviderPlanner, WinInputInjector>,
    String,
> {
    let planner = MultiProviderPlanner::new(planner_config);
    let user_cfg = crate::config::load_user_config();
    let effective_mode = if mode == AgentMode::Drive && user_cfg.background_mode {
        AgentMode::Background
    } else {
        mode
    };
    let screen = DxgiScreenCapture::new(0)
        .with_private_capture(user_cfg.private_capture)
        .with_excluded_apps(user_cfg.excluded_apps.clone());
    #[cfg(target_os = "linux")]
    let uia = WinUiaProvider::for_capture()?;
    #[cfg(not(target_os = "linux"))]
    let uia = WinUiaProvider::new().map_err(|e| format!("UIA init failed: {e}"))?;
    let injector = WinInputInjector::new(Arc::clone(&safety_state))
        .with_smooth_cursor(user_cfg.show_cursor_movement)
        .with_background_mode(effective_mode == AgentMode::Background);

    Ok(AgentLoop {
        mode: effective_mode,
        screen,
        uia,
        planner,
        injector,
        gate: SafetyGate,
        abort_flag: Arc::clone(&safety_state.aborted),
        events,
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
    })
}

struct PendingConfirm {
    line: String,
    tier: String,
    reason: String,
}

struct StepEventSink<'a> {
    agent_mode: AgentMode,
    last_action_ms: &'a AtomicU64,
    last_context: &'a mut Option<(String, std::time::Instant)>,
    succeeded: &'a mut bool,
    ui_tx: &'a std::sync::mpsc::Sender<UiEvent>,
    pending_confirms: Vec<PendingConfirm>,
    pending_executed_lines: Vec<String>,
}

impl<'a> StepEventSink<'a> {
    fn new(
        agent_mode: AgentMode,
        last_action_ms: &'a AtomicU64,
        last_context: &'a mut Option<(String, std::time::Instant)>,
        succeeded: &'a mut bool,
        ui_tx: &'a std::sync::mpsc::Sender<UiEvent>,
    ) -> Self {
        Self {
            agent_mode,
            last_action_ms,
            last_context,
            succeeded,
            ui_tx,
            pending_confirms: Vec::new(),
            pending_executed_lines: Vec::new(),
        }
    }

    fn handle_live(&mut self, ev: AgentEvent) {
        match ev {
            AgentEvent::PlannedAction { line, decision } => {
                append_log("PLAN", &format!("{line} ({decision:?})"));
                if let SafetyDecision::RequireConfirm { tier, reason } = decision {
                    self.pending_confirms.push(PendingConfirm {
                        line,
                        tier: format!("{tier:?}"),
                        reason,
                    });
                }
            }
            AgentEvent::ExecutedAction { line } => {
                let lower_line = line.to_ascii_lowercase();
                let is_meta_step = lower_line == "look"
                    || lower_line.starts_with("look ")
                    || lower_line.starts_with("expect_");
                if !is_meta_step {
                    self.pending_executed_lines.push(line.clone());
                }
                let stateless = is_meta_step
                    || lower_line.starts_with("media ")
                    || lower_line.starts_with("set_volume ")
                    || lower_line == "mute"
                    || lower_line.contains("volume_up")
                    || lower_line.contains("volume_down")
                    || lower_line.contains("volume_mute");
                if stateless {
                    *self.last_context = None;
                } else {
                    *self.last_context = Some((line.clone(), std::time::Instant::now()));
                }
                if self.agent_mode == AgentMode::Drive {
                    self.last_action_ms.store(now_epoch_ms(), Ordering::SeqCst);
                }
                append_log("EXEC", &line);
                let _ = self.ui_tx.send(UiEvent::Executed { line });
            }
            AgentEvent::Status(s) => {
                if s.starts_with("Done: ") {
                    *self.succeeded = true;
                }
                append_log("INFO", &s);
                let _ = self.ui_tx.send(UiEvent::Status { message: s });
            }
            AgentEvent::Error(s) => {
                append_log("ERR", &s);
                let _ = self.ui_tx.send(UiEvent::Error { message: s });
            }
            AgentEvent::Aborted(s) => {
                append_log("ABORT", &s);
                let _ = self.ui_tx.send(UiEvent::Aborted { message: s });
            }
            AgentEvent::ModeChanged(_) => {}
        }
    }

    fn flush(
        mut self,
        cached_elements: &[zerodrag_core::UiElement],
        last_fg_hwnd: Option<isize>,
        routine_recorder: &mut Option<zerodrag_core::RoutineRecorder>,
    ) {
        if let Some(recorder) = routine_recorder.as_mut() {
            for line in self.pending_executed_lines.drain(..) {
                if let Ok(cmd) = zerodrag_core::parse_action_line(&line) {
                    let hit = match &cmd {
                        zerodrag_core::ActionCommand::ClickElement { id }
                        | zerodrag_core::ActionCommand::TypeElement { id, .. } => {
                            id.checked_sub(1).and_then(|idx| cached_elements.get(idx))
                        }
                        zerodrag_core::ActionCommand::InvokeElement { name } => {
                            cached_elements.iter().find(|el| el.name == *name)
                        }
                        _ => None,
                    };
                    recorder.record(&cmd, hit);
                }
            }
        } else {
            self.pending_executed_lines.clear();
        }

        for pending in self.pending_confirms.drain(..) {
            let target = resolve_confirm_target(&pending.line, cached_elements, last_fg_hwnd);
            let _ = self.ui_tx.send(UiEvent::Confirm {
                line: pending.line,
                reason: pending.reason,
                tier: pending.tier,
                target,
            });
        }
    }
}

fn resolve_confirm_target(
    line: &str,
    cached_elements: &[zerodrag_core::UiElement],
    last_fg_hwnd: Option<isize>,
) -> Option<ConfirmTarget> {
    match zerodrag_core::parse_action_line(line) {
        Ok(
            zerodrag_core::ActionCommand::ClickElement { id }
            | zerodrag_core::ActionCommand::TypeElement { id, .. },
        ) => id
            .checked_sub(1)
            .and_then(|idx| cached_elements.get(idx))
            .map(|el| ConfirmTarget {
                name: el.name.clone(),
                control_type: el.control_type.clone(),
                bounds: el.bounds,
                hwnd: last_fg_hwnd,
            }),
        _ => None,
    }
}

async fn drive_step_with_live_events<F, T>(
    step_fut: F,
    event_rx: &mut mpsc::Receiver<AgentEvent>,
    sink: &mut StepEventSink<'_>,
) -> T
where
    F: std::future::Future<Output = T>,
{
    tokio::pin!(step_fut);
    let mut rx_open = true;
    let res = loop {
        tokio::select! {
            biased;
            ev = event_rx.recv(), if rx_open => match ev {
                Some(ev) => sink.handle_live(ev),
                None => rx_open = false,
            },
            res = &mut step_fut => break res,
        }
    };
    while let Ok(ev) = event_rx.try_recv() {
        sink.handle_live(ev);
    }
    res
}

/// Spawns the background Tokio runtime that executes typed or spoken goals via `AgentLoop`,
/// plus the WASAPI + `NoiseGateVad` voice listener when a microphone is available.
pub fn spawn_runtime_workers(
    safety_state: Arc<SafetyHookState>,
    voice_enabled: Arc<AtomicBool>,
    active_mode: Arc<Mutex<String>>,
    planner_config: Arc<RwLock<PlannerConfig>>,
    ui_tx: std::sync::mpsc::Sender<UiEvent>,
) -> (
    mpsc::UnboundedSender<(String, String)>,
    Option<WasapiCaptureHandle>,
) {
    let user_cfg = crate::config::load_user_config();
    zerodrag_core::set_active_permission_mode(user_cfg.permission_mode);
    let audio_cfg = AudioConfig {
        vad_rms_threshold: user_cfg.vad_rms_threshold,
        endpoint_silence_ms: user_cfg.endpoint_silence_ms.clamp(300, 2500),
        barge_in_speech_ms: user_cfg.barge_in_speech_ms,
        ..AudioConfig::default()
    };
    let post_action_cooldown_ms = user_cfg.post_action_cooldown_ms;

    let (goal_tx, mut goal_rx) = mpsc::unbounded_channel::<(String, String)>();
    let (pcm_tx, mut pcm_rx) = mpsc::channel::<Vec<i16>>(64);

    let capture_handle = match WasapiCapture::spawn(audio_cfg.clone(), pcm_tx) {
        Ok(handle) => Some(handle),
        Err(err) => {
            let _ = ui_tx.send(UiEvent::Status {
                message: format!("Microphone unavailable (type commands below): {err}"),
            });
            voice_enabled.store(false, Ordering::SeqCst);
            None
        }
    };

    let worker_safety = Arc::clone(&safety_state);
    let voice_goal_tx = goal_tx.clone();
    let voice_safety = Arc::clone(&safety_state);
    let voice_ui_tx = ui_tx.clone();
    let voice_planner_config = Arc::clone(&planner_config);
    let last_action_ms = Arc::new(AtomicU64::new(0));
    let voice_last_action_ms = Arc::clone(&last_action_ms);

    std::thread::Builder::new()
        .name("zerodrag-agent-runtime".into())
        .spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            else {
                eprintln!("Failed to initialize ZeroDrag Tokio runtime");
                return;
            };

            rt.block_on(async move {
                // Voice VAD / Push-to-Talk -> Gemini transcription -> goal_tx task.
                let vad_audio_cfg = audio_cfg.clone();
                tokio::spawn(async move {
                    let mut early_detector =
                        EarlyPauseDetector::new(vad_audio_cfg.sample_rate_hz, 250, 0.005);
                    let mut vad = NoiseGateVad::new(vad_audio_cfg);
                    let mut slicer = FrameSlicer::new(320);
                    let mut live_session = crate::live::PersistentLiveSession::new();
                    let mut speech_buf: Vec<i16> = Vec::new();
                    let mut in_speech = false;
                    let mut pending_barge_in = false;
                    let mut ptt_buf: Vec<i16> = Vec::new();
                    let mut ptt_active = false;

                    let (stt_tx, mut stt_rx) = tokio::sync::watch::channel::<Option<Arc<Vec<i16>>>>(None);
                    let (warm_tx, mut warm_rx) = mpsc::channel::<()>(1);
                    let mut gain_control = zerodrag_win::audio::AutoGain::default();
                    let mut last_meter = std::time::Instant::now();
                    let threshold = audio_cfg.vad_rms_threshold;
                    let stt_ui_tx = voice_ui_tx.clone();
                    let stt_goal_tx = voice_goal_tx.clone();
                    let stt_mode = Arc::clone(&active_mode);
                    let stt_planner_config = Arc::clone(&voice_planner_config);
                    let stt_voice_enabled = Arc::clone(&voice_enabled);
                    tokio::spawn(async move {
                        loop {
                            let utterance = tokio::select! {
                                biased;
                                change = stt_rx.changed() => {
                                    if change.is_err() { break; }
                                    let Some(samples) = stt_rx.borrow_and_update().clone() else { continue };
                                    samples
                                }
                                Some(()) = warm_rx.recv() => {
                                    let cfg = crate::config::load_user_config();
                                    if (!cfg.live_voice_enabled || !live_session.is_connected())
                                        && let Ok(key) = vault::read_secret("gemini", "default")
                                    {
                                        if cfg.live_voice_enabled {
                                            tokio::select! {
                                                _ = tokio::time::timeout(std::time::Duration::from_secs(4),
                                                    live_session.ensure_connected(&key, &cfg.live_model)) => {}
                                                result = stt_rx.changed() => {
                                                    if result.is_err() { break; }
                                                    stt_rx.mark_changed();
                                                }
                                            }
                                        } else {
                                            let planner = stt_planner_config.read().await;
                                            let model = if planner.provider == zerodrag_llm::ProviderKind::Gemini
                                                && !planner.model.trim().is_empty() {
                                                planner.model.trim().to_owned()
                                            } else {
                                                zerodrag_llm::gemini::DEFAULT_GEMINI_MODEL.to_string()
                                            };
                                            drop(planner);
                                            crate::planner::prepare_transcription(&key, &model);
                                        }
                                    }
                                    continue;
                                }
                            };
                            let Ok(key) = vault::read_secret("gemini", "default") else {
                                let _ = stt_ui_tx.send(UiEvent::Status {
                                    message:
                                        "Heard speech — paste & verify a Gemini API key first."
                                            .to_string(),
                                });
                                continue;
                            };
                            let _ = stt_ui_tx.send(UiEvent::Status {
                                message: "Transcribing voice command...".to_string(),
                            });
                            let model = {
                                let cfg = stt_planner_config.read().await;
                                if cfg.provider == zerodrag_llm::ProviderKind::Gemini
                                    && !cfg.model.trim().is_empty()
                                {
                                    cfg.model.clone()
                                } else {
                                    zerodrag_llm::gemini::DEFAULT_GEMINI_MODEL.to_string()
                                }
                            };
                            let live_cfg = crate::config::load_user_config();
                            let live_voice_enabled = live_cfg.live_voice_enabled;
                            let live_model = live_cfg.live_model;
                            let transcribe_res = if live_voice_enabled {
                                match live_session.transcribe(&key, &live_model, &utterance).await {
                                    Ok(t) if needs_rest(&t, &utterance, threshold) => {
                                        crate::planner::transcribe_pcm16_with_model(&key,&model,&utterance).await
                                    }
                                    Ok(t) => Ok(t),
                                    Err(live_err) => {
                                        append_log(
                                            "WARN",
                                            &format!("Live WS fallback to REST: {live_err}"),
                                        );
                                        crate::planner::transcribe_pcm16_with_model(
                                            &key, &model, &utterance,
                                        )
                                        .await
                                    }
                                }
                            } else {
                                crate::planner::transcribe_pcm16_with_model(
                                    &key, &model, &utterance,
                                )
                                .await
                            };
                            if stt_rx.has_changed().unwrap_or(true) { continue; }
                            match transcribe_res {
                                Ok(goal)
                                    if !is_custom_alias_match(&goal, &live_cfg.custom_aliases)
                                        && is_noise_transcript(&goal) =>
                                {
                                    let idle_msg = if stt_voice_enabled.load(Ordering::SeqCst) {
                                        "Listening..."
                                    } else {
                                        "Ready"
                                    };
                                    let _ = stt_ui_tx.send(UiEvent::Status {
                                        message: idle_msg.to_string(),
                                    });
                                }
                                Ok(goal) => {
                                    let _ = stt_ui_tx.send(UiEvent::Status {
                                        message: format!("Heard: \"{goal}\""),
                                    });
                                    let mode = stt_mode
                                        .lock()
                                        .map(|m| m.clone())
                                        .unwrap_or_else(|_| "Guide".to_string());
                                    let _ = stt_goal_tx.send((goal, mode));
                                }
                                Err(err) => {
                                    let _ = stt_ui_tx.send(UiEvent::Status {
                                        message: format!("Voice skipped: {err}"),
                                    });
                                }
                            }
                        }
                    });

                    while let Some(samples) = pcm_rx.recv().await {
                        let rms = frame_rms(&samples);
                        let gain = gain_control.update(rms);
                        if last_meter.elapsed() >= std::time::Duration::from_millis(80) {
                            if let Some(sink) = MIC_SINK.get() {
                                sink(MicLevel {rms,threshold:threshold.max(vad.noise_floor()*2.5),gain});
                            }
                            last_meter = std::time::Instant::now();
                        }
                        let ptt_held = voice_safety.is_ptt_held();
                        let mut pending_utterance: Option<Vec<i16>> = None;

                        if ptt_held {
                            voice_safety.ptt_seen_by_audio.store(true, Ordering::SeqCst);
                            if !ptt_active {
                                ptt_active = true;
                                in_speech = false;
                                pending_barge_in = false;
                                vad.reset();
                                early_detector.reset();
                                slicer.clear();
                                speech_buf.clear();
                                ptt_buf.clear();
                                if voice_safety.agent_driving.load(Ordering::SeqCst) {
                                    voice_safety
                                        .abort_with(zerodrag_win::hooks::AbortReason::BargeIn);
                                }
                            }
                            let remaining = MAX_UTTERANCE_SAMPLES.saturating_sub(ptt_buf.len());
                            if remaining > 0 {
                                ptt_buf.extend(samples.iter().take(remaining).map(|&x| (f32::from(x)*gain) as i16));
                            }
                            continue;
                        } else if ptt_active {
                            ptt_active = false;
                            voice_safety.ptt_seen_by_audio.store(false, Ordering::SeqCst);
                            let utterance = std::mem::take(&mut ptt_buf);
                            if utterance.len() < MIN_PTT_SAMPLES {
                                let _ = voice_ui_tx.send(UiEvent::Status {
                                    message: "PTT: tap too short — hold Right Ctrl to speak."
                                        .to_string(),
                                });
                            } else if let Some(trimmed) = trim_and_check_speech(&utterance) {
                                pending_utterance = Some(trimmed.to_vec());
                            } else {
                                let idle_msg = if voice_enabled.load(Ordering::SeqCst) {
                                    "Listening..."
                                } else {
                                    "Ready"
                                };
                                let _ = voice_ui_tx.send(UiEvent::Status {
                                    message: idle_msg.to_string(),
                                });
                            }
                        } else if !voice_enabled.load(Ordering::SeqCst) {
                            vad.reset();
                            early_detector.reset();
                            slicer.clear();
                            speech_buf.clear();
                            in_speech = false;
                            pending_barge_in = false;
                            continue;
                        } else {
                            let vstate = if voice_safety.agent_driving.load(Ordering::SeqCst) {
                                VoiceState::Acting
                            } else {
                                VoiceState::Listening
                            };
                            let in_post_action_cooldown = || {
                                let last = voice_last_action_ms.load(Ordering::SeqCst);
                                last != 0
                                    && now_epoch_ms().saturating_sub(last) < post_action_cooldown_ms
                            };
                            'frames: for frame in slicer.push(&samples) {
                                for ev in vad.process_frame(&frame, vstate) {
                                    match ev {
                                        VadEvent::SpeechStart => {
                                            if in_post_action_cooldown() {
                                                vad.reset();
                                                early_detector.reset();
                                                in_speech = false;
                                                pending_barge_in = false;
                                                speech_buf.clear();
                                                continue;
                                            }
                                            in_speech = true;
                                            speech_buf.clear();
                                            let _ = voice_ui_tx.send(UiEvent::Status {
                                                message: "Listening: hearing speech...".to_string(),
                                            });
                                        }
                                        VadEvent::SpeechChunk(chunk) => {
                                            if in_speech {
                                                let remaining = MAX_UTTERANCE_SAMPLES
                                                    .saturating_sub(speech_buf.len());
                                                if remaining > 0 {
                                                    speech_buf.extend(chunk.iter().take(remaining).map(|&x| (f32::from(x)*gain) as i16));
                                                }
                                            }
                                        }
                                        VadEvent::BargeIn => {
                                            voice_safety.abort_with(zerodrag_win::hooks::AbortReason::BargeIn);
                                            early_detector.reset();
                                            pending_barge_in = true;
                                            in_speech = true;
                                            speech_buf.clear();
                                            let _ = voice_ui_tx.send(UiEvent::Status {
                                                message: "Barge-in: interrupted current action."
                                                    .to_string(),
                                            });
                                        }
                                        VadEvent::SpeechEnd => {
                                            in_speech = false;
                                            early_detector.reset();
                                            let Some(trimmed) = trim_and_check_speech(&speech_buf)
                                            else {
                                                speech_buf.clear();
                                                pending_barge_in = false;
                                                let _ = voice_ui_tx.send(UiEvent::Status {
                                                    message: "Listening...".to_string(),
                                                });
                                                continue;
                                            };
                                            if !has_enough_speech_energy(
                                                trimmed,
                                                audio_cfg.vad_rms_threshold,
                                            ) {
                                                speech_buf.clear();
                                                pending_barge_in = false;
                                                let _ = voice_ui_tx.send(UiEvent::Status {
                                                    message: "Listening...".to_string(),
                                                });
                                                continue;
                                            }
                                            pending_utterance = Some(trimmed.to_vec());
                                            speech_buf.clear();
                                            slicer.clear();
                                            break 'frames;
                                        }
                                    }
                                }
                                if in_speech && !in_post_action_cooldown()
                                    && early_detector.feed(&frame) == zerodrag_win::audio::EarlySignal::StartEarly
                                        && has_enough_speech_energy(&speech_buf, threshold) {
                                    // Warm the transport only. Resumed speech stays in this utterance.
                                    let _ = warm_tx.try_send(());
                                }
                            }
                        }

                        let Some(utterance) = pending_utterance else {
                            continue;
                        };
                        let was_barge_in = pending_barge_in;
                        pending_barge_in = false;
                        // Drop non-barge-in continuous speech while actively driving to avoid
                        // queueing stale utterances that only fire after the current task finishes.
                        if !was_barge_in && voice_safety.agent_driving.load(Ordering::SeqCst) {
                            continue;
                        }
                        // A slow network should not leave a backlog of obsolete commands.
                        stt_tx.send_replace(Some(Arc::new(utterance)));
                    }
                });

                // Goal execution loop with short-term cross-turn context memory.
                let mut last_context: Option<(String, std::time::Instant)> = None;
                let mut last_local_cmd: Option<(zerodrag_core::ActionCommand, std::time::Instant)> =
                    None;
                while let Some((raw_goal, mode_label)) = goal_rx.recv().await {
                    set_last_recorded_routine(None);
                    worker_safety.pause_requested.store(false, Ordering::SeqCst);
                    let _ = ui_tx.send(UiEvent::RunStarted);
                    let mut turn = 0;
                    let live_cfg = crate::config::load_user_config();
                    zerodrag_core::set_active_permission_mode(live_cfg.permission_mode);
                    let fast_path_enabled = live_cfg.fast_path_enabled;
                    let max_agent_steps = live_cfg.max_agent_steps;
                    let step_delay_ms = live_cfg.step_delay_ms;
                    let resolved = resolve_custom_alias(&raw_goal, &live_cfg.custom_aliases);
                    let (goal_slice, quit_after) = split_trailing_quit_self(&resolved);
                    if quit_after && goal_slice.is_empty() {
                        append_log("INFO", "Quit requested by user command");
                        let _ = ui_tx.send(UiEvent::Status {
                            message: "Shutting down ZeroDrag...".to_string(),
                        });
                        let _ = ui_tx.send(UiEvent::Quit);
                        break;
                    }
                    let goal = goal_slice.to_string();
                    let local_start = std::time::Instant::now();
                    if fast_path_enabled
                        && let Some(reply) =
                            try_local_clock_reply(&goal).or_else(|| try_local_math_reply(&goal))
                    {
                        let _ = ui_tx.send(local_timing(1, local_start));
                        append_log("EXEC", &format!("{reply} (local)"));
                        let _ = ui_tx.send(UiEvent::Executed {
                            line: format!("{reply} (local)"),
                        });
                        let _ = ui_tx.send(UiEvent::Status { message: format!("Done: {reply}") });
                        crate::usage::record_fast_path(&reply);
                        continue;
                    }
                    let start_gen = worker_safety.abort_gen();
                    worker_safety.reset();
                    let mode = parse_agent_mode(&mode_label);

                    let local_plan = if fast_path_enabled && mode != AgentMode::Guide {
                        if matches!(
                            goal.trim().to_ascii_lowercase().trim_end_matches(['.', '!']),
                            "again" | "do it again" | "one more time" | "a little more"
                        ) {
                            last_local_cmd
                                .as_ref()
                                .filter(|(_, at)| {
                                    at.elapsed() <= std::time::Duration::from_secs(CONTEXT_TTL_SECS)
                                })
                                .map(|(cmd, _)| zerodrag_core::FastPathPlan::Single(cmd.clone()))
                        } else {
                            zerodrag_core::fast_path::try_resolve_local(&goal)
                        }
                    } else {
                        None
                    };

                    if let Some(plan) = local_plan {
                        let effective_mode = if mode == AgentMode::Drive && live_cfg.background_mode
                        {
                            AgentMode::Background
                        } else {
                            mode
                        };
                        let mut injector = WinInputInjector::new(Arc::clone(&worker_safety))
                            .with_smooth_cursor(live_cfg.show_cursor_movement)
                            .with_background_mode(effective_mode == AgentMode::Background);
                        let gate = SafetyGate;
                        let (steps, done_summary) = plan.into_steps();
                        let total_steps = steps.len();
                        let mut completed = true;
                        let mut fallback_to_planner = false;

                        worker_safety.set_driving(effective_mode == AgentMode::Drive);

                        for (idx, step) in steps.into_iter().enumerate() {
                            wait_if_paused(&worker_safety, start_gen, &ui_tx).await;
                            if worker_safety.abort_gen() != start_gen || worker_safety.is_aborted() {
                                let _ = ui_tx.send(UiEvent::Aborted {
                                    message: worker_safety.abort_message().to_string(),
                                });
                                completed = false;
                                break;
                            }

                            let line =
                                zerodrag_core::fast_path::format_action_command(&step.command);
                            if let zerodrag_core::ActionCommand::Done { ref summary } = step.command
                            {
                                append_log("INFO", &format!("Done: {summary}"));
                                let _ = ui_tx.send(UiEvent::Status {
                                    message: format!("Done: {summary}"),
                                });
                                completed = false;
                                break;
                            }
                            if let Err(reason) =
                                check_fast_step_excluded(&step.command, &live_cfg.excluded_apps)
                            {
                                append_log("BLOCK", &format!("{line}: {reason}"));
                                let _ = ui_tx.send(UiEvent::Status { message: reason });
                                completed = false;
                                break;
                            }
                            match gate.evaluate_with_permission(
                                effective_mode,
                                live_cfg.permission_mode,
                                &step.command,
                            ) {
                                SafetyDecision::Allow => {
                                    let started = std::time::Instant::now();
                                    let result = injector.execute_local_step(&step).await;
                                    turn += 1;
                                    let _ = ui_tx.send(local_timing(turn, started));
                                    match result {
                                        Ok(()) => {
                                            if total_steps > 1 || is_stateless_hardware_cmd(&step.command) {
                                                last_local_cmd = None;
                                            } else if !matches!(
                                                step.command,
                                                zerodrag_core::ActionCommand::Done { .. }
                                                    | zerodrag_core::ActionCommand::AskUser { .. }
                                            ) {
                                                last_local_cmd = Some((
                                                    step.command.clone(),
                                                    std::time::Instant::now(),
                                                ));
                                            }
                                            if effective_mode == AgentMode::Drive {
                                                last_action_ms
                                                    .store(now_epoch_ms(), Ordering::SeqCst);
                                            }
                                            append_log("EXEC", &format!("{line} (local)"));
                                            let _ = ui_tx.send(UiEvent::Executed {
                                                line: format!("{line} (local)"),
                                            });
                                            if step.delay_ms > 0 && idx + 1 < total_steps
                                                && let Err(message) = injector.safe_delay(step.delay_ms).await
                                            {
                                                completed = false;
                                                let _ = ui_tx.send(UiEvent::Aborted { message });
                                                break;
                                            }
                                        }
                                        Err(err) => {
                                            append_log("ERR", &err);
                                            // Replanning the whole goal could repeat earlier side effects.
                                            if idx > 0 || worker_safety.abort_gen() != start_gen || worker_safety.is_aborted() {
                                                completed = false;
                                                let _ = ui_tx.send(UiEvent::Error {
                                                    message: format!("Stopped after {idx} of {total_steps} local actions: {err}"),
                                                });
                                                break;
                                            }
                                            let _ = ui_tx.send(UiEvent::Status {
                                                message: format!(
                                                    "Local fast-path failed ({err}); falling back to planner..."
                                                ),
                                            });
                                            completed = false;
                                            fallback_to_planner = true;
                                            break;
                                        }
                                    }
                                }
                                SafetyDecision::Block { reason } => {
                                    append_log("INFO", &reason);
                                    let _ = ui_tx.send(UiEvent::Status { message: reason });
                                    completed = false;
                                    break;
                                }
                                SafetyDecision::RequireConfirm { tier, reason } => {
                                    append_log("PLAN", &format!("{line} ({tier:?}: {reason})"));
                                    let _ = ui_tx.send(UiEvent::Confirm {
                                        line,
                                        reason,
                                        tier: format!("{tier:?}"),
                                        target: None,
                                    });
                                    completed = false;
                                    break;
                                }
                            }
                        }

                        worker_safety.set_driving(false);
                        if completed {
                            crate::usage::record_fast_path(&done_summary);
                            let lower_summary = done_summary.to_ascii_lowercase();
                            let stateless_local = lower_summary.contains("media")
                                || lower_summary.contains("playback")
                                || lower_summary.contains("volume")
                                || lower_summary.contains("mute")
                                || lower_summary.contains("stop")
                                || lower_summary.contains("pause");
                            if stateless_local {
                                last_context = None;
                            } else {
                                last_context =
                                    Some((done_summary.clone(), std::time::Instant::now()));
                            }
                            if total_steps > 1 {
                                append_log("INFO", &done_summary);
                            }
                            // Executed events update the activity feed. A terminal status
                            // also releases the dashboard's running state.
                            let _ = ui_tx.send(UiEvent::Status {
                                message: if total_steps == 1 {
                                    "Done: 1 local action".to_string()
                                } else {
                                    format!("Done: {total_steps} local actions. {done_summary}")
                                },
                            });
                        } else {
                            last_context = None;
                            last_local_cmd = None;
                        }
                        if !fallback_to_planner {
                            if completed && quit_after && !worker_safety.is_aborted() {
                                append_log("INFO", "Quit requested after goal completion");
                                let _ = ui_tx.send(UiEvent::Status {
                                    message: "Shutting down ZeroDrag...".to_string(),
                                });
                                let _ = ui_tx.send(UiEvent::Quit);
                                break;
                            }
                            continue;
                        }
                    }

                    let base_goal = enrich_goal_with_context(&goal, last_context.as_ref());
                    let _ = ui_tx.send(UiEvent::Status {
                        message: format!("Planning ({mode_label}): {goal}..."),
                    });

                    let (event_tx, mut event_rx) = mpsc::channel::<AgentEvent>(128);
                    let mut agent = match build_live_agent(
                        mode,
                        Arc::clone(&planner_config),
                        Arc::clone(&worker_safety),
                        event_tx,
                    ) {
                        Ok(a) => a,
                        Err(err) => {
                            let _ = ui_tx.send(UiEvent::Error {
                                message: format!("Agent init failed: {err}"),
                            });
                            continue;
                        }
                    };

                    worker_safety.set_driving(agent.mode == AgentMode::Drive);

                    let mut routine_recorder = None;
                    let mut succeeded = false;

                    let max_total_actions = max_agent_steps.saturating_mul(6).max(60);
                    let mut consumed = 0usize;
                    let mut turns_used = 0usize;
                    while turns_used < max_agent_steps && consumed < max_total_actions {
                        wait_if_paused(&worker_safety, start_gen, &ui_tx).await;
                        if worker_safety.abort_gen() != start_gen || worker_safety.is_aborted() {
                            agent.abort_flag.store(true, Ordering::SeqCst);
                            let _ = ui_tx.send(UiEvent::Aborted {
                                message: worker_safety.abort_message().to_string(),
                            });
                            break;
                        }
                        agent
                            .abort_flag
                            .store(worker_safety.is_aborted(), Ordering::SeqCst);
                        agent.last_step_timing = None;
                        agent.planner.begin_step();
                        let agent_mode = agent.mode;
                        let step_t0 = std::time::Instant::now();
                        let before = agent.step_history.len();
                        let mut sink = StepEventSink::new(
                            agent_mode,
                            &last_action_ms,
                            &mut last_context,
                            &mut succeeded,
                            &ui_tx,
                        );
                        let step_remaining = max_total_actions.saturating_sub(consumed).max(1);
                        let step_res = drive_step_with_live_events(
                            agent.run_step_with_context(
                                &base_goal,
                                step_remaining,
                                |title| {
                                    let target = if title.is_empty() { "desktop" } else { title };
                                    routine_recorder.get_or_insert_with(|| {
                                        zerodrag_core::RoutineRecorder::new(&goal, target)
                                    });
                                    if title.is_empty() {
                                        None
                                    } else {
                                        crate::config::format_app_note_context(
                                            &live_cfg.app_notes,
                                            title,
                                        )
                                    }
                                },
                            ),
                            &mut event_rx,
                            &mut sink,
                        )
                        .await;
                        let total_ms = step_t0.elapsed().as_millis();
                        let actions = agent.step_history.len().saturating_sub(before);
                        consumed = consumed.saturating_add(actions.max(1));
                        turns_used = turns_used.saturating_add(1);
                        turn += 1;
                        if actions > 1 {
                            append_log("BATCH", &format!("turn={turn} actions={actions}"));
                        }
                        let t = agent.last_step_timing.unwrap_or_default();
                        let (model_used, fallback_used) = agent.planner.answer();
                        let _ = ui_tx.send(UiEvent::StepTiming {
                            step: turn, total_ms: total_ms as u64,
                            capture_ms: t.capture_ms, uia_ms: t.uia_ms,
                            llm_ms: t.llm_ms, exec_ms: t.exec_ms,
                            model_used, fallback_used,
                        });
                        if let Some(t) = agent.last_step_timing.take() {
                            append_log(
                                "TIMING",
                                &format!(
                                    "turn={} total_ms={} capture_ms={} uia_ms={} llm_ms={} exec_ms={}",
                                    turn, total_ms, t.capture_ms, t.uia_ms, t.llm_ms, t.exec_ms
                                ),
                            );
                        } else {
                            append_log("TIMING", &format!("turn={} total_ms={}", turn, total_ms));
                        }
                        sink.flush(
                            &agent.cached_elements,
                            agent.last_fg_hwnd,
                            &mut routine_recorder,
                        );
                        match step_res {
                            Ok(true) => {
                                if turns_used >= max_agent_steps || consumed >= max_total_actions {
                                    let _ = ui_tx.send(UiEvent::Status {
                                        message: format!("Stopped at the {max_agent_steps}-step limit. Completion unverified."),
                                    });
                                    break;
                                }
                                let skip_delay = actions == 0
                                    || agent.step_history.last().is_some_and(|entry| {
                                        let raw = entry
                                            .split_once("] ")
                                            .map(|(_, l)| l)
                                            .unwrap_or(entry)
                                            .to_ascii_lowercase();
                                        raw.starts_with("wait ")
                                            || raw == "look"
                                            || raw.starts_with("look ")
                                            || raw.starts_with("expect_")
                                            || raw.starts_with("media ")
                                            || raw.starts_with("set_volume ")
                                            || raw == "mute"
                                            || raw.starts_with("clipboard_")
                                    });
                                if step_delay_ms > 0 && !skip_delay {
                                    let deadline = std::time::Instant::now()
                                        + std::time::Duration::from_millis(step_delay_ms);
                                    while std::time::Instant::now() < deadline {
                                        if worker_safety.abort_gen() != start_gen
                                            || worker_safety.is_aborted()
                                        {
                                            break;
                                        }
                                        let rem = deadline
                                            .saturating_duration_since(std::time::Instant::now())
                                            .min(std::time::Duration::from_millis(20));
                                        tokio::time::sleep(rem).await;
                                    }
                                }
                            }
                            Ok(false) => break,
                            Err(err) => {
                                append_log("ERR", &format!("Step error: {err}"));
                                let _ = ui_tx.send(UiEvent::Error {
                                    message: format!("Step error: {err}"),
                                });
                                break;
                            }
                        }
                    }

                    worker_safety.set_driving(false);
                    if succeeded
                        && !worker_safety.is_aborted()
                        && let Some(routine) = routine_recorder.and_then(|recorder| recorder.finish(true))
                    {
                        set_last_recorded_routine(Some(routine.clone()));
                        if let Err(err) = crate::config::save_routine(routine) {
                            append_log("WARN", &format!("Failed to save routine: {err}"));
                        }
                    }
                    if succeeded && quit_after && !worker_safety.is_aborted() {
                        append_log("INFO", "Quit requested after goal completion");
                        let _ = ui_tx.send(UiEvent::Status {
                            message: "Shutting down ZeroDrag...".to_string(),
                        });
                        let _ = ui_tx.send(UiEvent::Quit);
                        break;
                    }
                }
            });
        })
        .expect("failed to spawn zerodrag-agent-runtime thread");

    (goal_tx, capture_handle)
}

#[cfg(not(target_os = "linux"))]
pub fn log_file_path() -> std::path::PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("ZeroDrag").join("logs").join("zerodrag.log")
}
#[cfg(target_os = "linux")]
pub fn log_file_path() -> std::path::PathBuf {
    crate::linux::log_dir().join("zerodrag.log")
}

static LOG_WRITER: std::sync::OnceLock<Mutex<Option<std::io::BufWriter<std::fs::File>>>> =
    std::sync::OnceLock::new();

pub fn redact_for_log(message: &str) -> String {
    let trimmed = message.trim_start();
    let lower = trimmed.to_ascii_lowercase();
    for prefix in ["type ", "type_el ", "clipboard_write "] {
        if lower.starts_with(prefix) {
            let payload_len = trimmed.len().saturating_sub(prefix.len());
            return format!("{prefix}[redacted {payload_len} chars]");
        }
    }
    message.to_string()
}

pub fn append_log(tag: &str, message: &str) {
    use std::io::Write;

    let safe_msg = redact_for_log(message);
    let writer_mutex = LOG_WRITER.get_or_init(|| Mutex::new(None));
    let Ok(mut guard) = writer_mutex.lock() else {
        return;
    };
    if guard.is_none() {
        let log_file = log_file_path();
        if let Some(dir) = log_file.parent()
            && std::fs::create_dir_all(dir).is_ok()
        {
            let mut opts = std::fs::OpenOptions::new();
            opts.create(true).append(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            if let Ok(file) = opts.open(log_file) {
                *guard = Some(std::io::BufWriter::new(file));
            }
        }
    }
    if let Some(writer) = guard.as_mut() {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let _ = writeln!(writer, "[{ms}] [{tag}] {safe_msg}");
        let _ = writer.flush();
    }
}

pub fn clear_disk_log() {
    use std::io::Write;

    let writer_mutex = LOG_WRITER.get_or_init(|| Mutex::new(None));
    let Ok(mut guard) = writer_mutex.lock() else {
        return;
    };
    if let Some(mut writer) = guard.take() {
        let _ = writer.flush();
    }
    let log_file = log_file_path();
    if let Some(dir) = log_file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let _ = opts.open(log_file);
}

pub fn tail_disk_log(max_lines: usize) -> Vec<String> {
    if max_lines == 0 {
        return Vec::new();
    }
    let Ok(content) = std::fs::read_to_string(log_file_path()) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = content
        .lines()
        .filter(|l| !l.trim().is_empty())
        .rev()
        .take(max_lines)
        .map(str::to_string)
        .collect();
    lines.reverse();
    lines
}

fn try_local_clock_reply(goal: &str) -> Option<String> {
    let norm = goal
        .trim()
        .trim_end_matches(['?', '.', '!'])
        .trim()
        .to_ascii_lowercase();
    let wants_time = matches!(
        norm.as_str(),
        "what time is it" | "what's the time" | "whats the time" | "current time" | "time"
    );
    let wants_date = matches!(
        norm.as_str(),
        "what date is it"
            | "what's the date"
            | "whats the date"
            | "what is today's date"
            | "today's date"
            | "current date"
            | "date"
    );
    if !wants_time && !wants_date {
        return None;
    }

    #[cfg(windows)]
    {
        #[repr(C)]
        struct SystemTimeWin {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            milliseconds: u16,
        }
        unsafe extern "system" {
            fn GetLocalTime(lp: *mut SystemTimeWin);
        }
        let mut st = SystemTimeWin {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        unsafe { GetLocalTime(&mut st) };
        let (h12, ampm) = match st.hour {
            0 => (12, "AM"),
            1..=11 => (st.hour, "AM"),
            12 => (12, "PM"),
            _ => (st.hour - 12, "PM"),
        };
        if wants_date {
            Some(format!(
                "Done: Today is {:04}-{:02}-{:02}.",
                st.year, st.month, st.day
            ))
        } else {
            Some(format!("Done: It is {h12}:{:02} {ampm}.", st.minute))
        }
    }
    #[cfg(target_os = "linux")]
    {
        let format = if wants_date {
            "+Done: Today is %Y-%m-%d."
        } else {
            "+Done: It is %I:%M %p."
        };
        let output = std::process::Command::new("/usr/bin/date")
            .env("LC_ALL", "C")
            .arg(format)
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = wants_date;
        None
    }
}

fn format_math_value(val: f64) -> String {
    if (val - val.round()).abs() < 1e-9 && val.abs() < 1e15 {
        format!("{}", val.round() as i64)
    } else {
        let s = format!("{val:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn eval_arith_expr(input: &str) -> Option<f64> {
    struct Parser<'a> {
        bytes: &'a [u8],
        pos: usize,
        has_op: bool,
    }
    impl<'a> Parser<'a> {
        fn skip_ws(&mut self) {
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
        }
        fn peek(&mut self) -> Option<u8> {
            self.skip_ws();
            self.bytes.get(self.pos).copied()
        }
        fn parse_expr(&mut self) -> Option<f64> {
            let mut left = self.parse_term()?;
            while let Some(op @ (b'+' | b'-')) = self.peek() {
                self.pos += 1;
                self.has_op = true;
                let right = self.parse_term()?;
                left = if op == b'+' {
                    left + right
                } else {
                    left - right
                };
            }
            Some(left)
        }
        fn parse_term(&mut self) -> Option<f64> {
            let mut left = self.parse_unary()?;
            while let Some(op @ (b'*' | b'/' | b'x')) = self.peek() {
                self.pos += 1;
                self.has_op = true;
                let right = self.parse_unary()?;
                if op == b'/' {
                    if right.abs() < 1e-12 {
                        return None;
                    }
                    left /= right;
                } else {
                    left *= right;
                }
            }
            Some(left)
        }
        fn parse_unary(&mut self) -> Option<f64> {
            match self.peek()? {
                b'-' => {
                    self.pos += 1;
                    Some(-self.parse_unary()?)
                }
                b'+' => {
                    self.pos += 1;
                    self.parse_unary()
                }
                _ => self.parse_primary(),
            }
        }
        fn parse_primary(&mut self) -> Option<f64> {
            if self.peek()? == b'(' {
                self.pos += 1;
                let val = self.parse_expr()?;
                if self.peek() != Some(b')') {
                    return None;
                }
                self.pos += 1;
                return Some(val);
            }
            self.skip_ws();
            let start = self.pos;
            let mut saw_dot = false;
            while self.pos < self.bytes.len() {
                let b = self.bytes[self.pos];
                if b.is_ascii_digit() {
                    self.pos += 1;
                } else if b == b'.' && !saw_dot {
                    saw_dot = true;
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if self.pos == start {
                return None;
            }
            std::str::from_utf8(&self.bytes[start..self.pos])
                .ok()?
                .parse::<f64>()
                .ok()
        }
    }

    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
        has_op: false,
    };
    let val = parser.parse_expr()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() || !parser.has_op || !val.is_finite() {
        return None;
    }
    Some(val)
}

fn try_local_math_reply(goal: &str) -> Option<String> {
    let mut s = goal
        .trim()
        .trim_end_matches(['?', '.', '!'])
        .trim()
        .to_ascii_lowercase();
    for prefix in [
        "what is ",
        "what's ",
        "whats ",
        "calculate ",
        "compute ",
        "how much is ",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim().to_string();
            break;
        }
    }
    if s.is_empty() || s.len() > 80 {
        return None;
    }
    if let Some((pct_part, base_part)) = s
        .split_once("% of ")
        .or_else(|| s.split_once(" percent of "))
    {
        let pct: f64 = pct_part.trim().parse().ok()?;
        let base: f64 = base_part.trim().parse().ok()?;
        let val = (pct / 100.0) * base;
        if val.is_finite() {
            return Some(format!("Done: {}", format_math_value(val)));
        }
        return None;
    }
    let normalized = s
        .replace('×', "*")
        .replace('÷', "/")
        .replace(" times ", " * ")
        .replace(" multiplied by ", " * ")
        .replace(" divided by ", " / ")
        .replace(" plus ", " + ")
        .replace(" minus ", " - ");
    let val = eval_arith_expr(&normalized)?;
    Some(format!("Done: {}", format_math_value(val)))
}

fn check_fast_step_excluded_against_windows(
    cmd: &zerodrag_core::ActionCommand,
    excluded_apps: &[String],
    windows: &[zerodrag_core::WindowInfo],
) -> Result<(), String> {
    let matches_excluded = |text: &str| {
        let lower = text.trim().to_ascii_lowercase();
        !lower.is_empty()
            && excluded_apps.iter().any(|app| {
                let key = app.trim().to_ascii_lowercase();
                !key.is_empty() && lower.contains(&key)
            })
    };
    match cmd {
        zerodrag_core::ActionCommand::FocusWindow { title }
        | zerodrag_core::ActionCommand::CloseWindow { title } => {
            if matches_excluded(title) {
                return Err(format!(
                    "Blocked: window '{title}' matches an excluded app."
                ));
            }
        }
        zerodrag_core::ActionCommand::Press { .. }
        | zerodrag_core::ActionCommand::Type { .. }
        | zerodrag_core::ActionCommand::Scroll { .. }
        | zerodrag_core::ActionCommand::Click { .. }
        | zerodrag_core::ActionCommand::DoubleClick { .. }
        | zerodrag_core::ActionCommand::RightClick { .. }
        | zerodrag_core::ActionCommand::Drag { .. }
        | zerodrag_core::ActionCommand::DragPath { .. }
        | zerodrag_core::ActionCommand::InvokeElement { .. } => {
            if let Some(fg) = windows.iter().find(|w| w.is_foreground)
                && (matches_excluded(&fg.title) || matches_excluded(&fg.process_name))
            {
                return Err("Blocked: foreground app is in excluded apps list.".to_string());
            }
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn check_fast_step_excluded(
    cmd: &zerodrag_core::ActionCommand,
    excluded_apps: &[String],
) -> Result<(), String> {
    if excluded_apps.is_empty() {
        return Ok(());
    }
    let needs_fg_check = matches!(
        cmd,
        zerodrag_core::ActionCommand::Press { .. }
            | zerodrag_core::ActionCommand::Type { .. }
            | zerodrag_core::ActionCommand::Scroll { .. }
            | zerodrag_core::ActionCommand::Click { .. }
            | zerodrag_core::ActionCommand::DoubleClick { .. }
            | zerodrag_core::ActionCommand::RightClick { .. }
            | zerodrag_core::ActionCommand::Drag { .. }
            | zerodrag_core::ActionCommand::DragPath { .. }
            | zerodrag_core::ActionCommand::InvokeElement { .. }
    );
    let windows: Vec<_> = if needs_fg_check {
        zerodrag_win::uia::foreground_window_info()
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    check_fast_step_excluded_against_windows(cmd, excluded_apps, &windows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timing_event_serializes_for_webview() {
        let event = UiEvent::StepTiming {
            step: 2,
            total_ms: 2050,
            capture_ms: 80,
            uia_ms: 50,
            llm_ms: 1900,
            exec_ms: 20,
            model_used: "backup".into(),
            fallback_used: true,
        };
        assert_eq!(
            serde_json::to_value(event).unwrap(),
            serde_json::json!({
                "kind":"step_timing","step":2,"total_ms":2050,"capture_ms":80,"uia_ms":50,
                "llm_ms":1900,"exec_ms":20,"model_used":"backup","fallback_used":true
            })
        );
    }

    #[tokio::test]
    async fn stop_interrupts_paused_run() {
        let safety = SafetyHookState::default();
        safety.pause_requested.store(true, Ordering::SeqCst);
        let (tx, rx) = std::sync::mpsc::channel();
        let stop = async {
            tokio::task::yield_now().await;
            safety.aborted.store(true, Ordering::SeqCst);
        };
        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            tokio::join!(wait_if_paused(&safety, safety.abort_gen(), &tx), stop);
        })
        .await
        .unwrap();
        assert!(matches!(
            rx.try_recv(),
            Ok(UiEvent::RunPaused { paused: true })
        ));
        assert!(matches!(
            rx.try_recv(),
            Ok(UiEvent::RunPaused { paused: false })
        ));
    }

    #[test]
    fn parses_agent_modes_cleanly() {
        assert_eq!(parse_agent_mode("Guide"), AgentMode::Guide);
        assert_eq!(parse_agent_mode("Dry-Run"), AgentMode::DryRun);
        assert_eq!(parse_agent_mode("DryRun"), AgentMode::DryRun);
        assert_eq!(parse_agent_mode("Background"), AgentMode::Background);
        assert_eq!(parse_agent_mode("Drive"), AgentMode::Drive);
        assert_eq!(parse_agent_mode("unknown"), AgentMode::Guide);
    }

    #[test]
    fn filters_short_and_punctuation_noise_transcripts() {
        assert!(is_noise_transcript(""));
        assert!(is_noise_transcript("   "));
        assert!(is_noise_transcript("..."));
        assert!(is_noise_transcript("?!"));
        assert!(is_noise_transcript("a"));
        assert!(is_noise_transcript("uh"));
        assert!(is_noise_transcript("I."));
        assert!(!is_noise_transcript("copy"));
        assert!(!is_noise_transcript("open notepad"));
        assert!(!is_noise_transcript("go"));
        assert!(!is_noise_transcript("ok"));
        assert!(!is_noise_transcript("up"));
        assert!(!is_noise_transcript("no"));
        assert!(is_noise_transcript("msconfig"));
        assert!(is_noise_transcript("notepad"));
        assert!(is_noise_transcript("cmd"));
        assert!(is_noise_transcript("gen"));
    }

    #[test]
    fn enrich_goal_prepends_recent_context_only() {
        let fresh = (
            "open_url \"https://daily.dev\"".to_string(),
            std::time::Instant::now(),
        );
        let enriched = enrich_goal_with_context("open any post", Some(&fresh));
        assert!(enriched.contains("[Previous action: open_url \"https://daily.dev\"]"));
        assert!(enriched.ends_with("open any post"));
        assert_eq!(
            enrich_goal_with_context("open any post", None),
            "open any post"
        );
        assert_eq!(
            enrich_goal_with_context("open spotify", Some(&fresh)),
            "open spotify"
        );
    }

    #[test]
    fn detects_quit_self_commands() {
        assert!(is_quit_self_command("Stop zero drag"));
        assert!(is_quit_self_command("stop zerodrag."));
        assert!(is_quit_self_command("Close Zero Drag!"));
        assert!(is_quit_self_command("quit zerodrag"));
        assert!(is_quit_self_command("exit zero drag"));
        assert!(is_quit_self_command("shut down zerodrag"));
        assert!(!is_quit_self_command("stop"));
        assert!(!is_quit_self_command("cancel"));
        assert!(!is_quit_self_command("close spotify"));
        assert!(!is_quit_self_command("open task manager"));
    }

    #[test]
    fn splits_trailing_quit_self_clauses() {
        assert_eq!(split_trailing_quit_self("close zerodrag"), ("", true));
        assert_eq!(
            split_trailing_quit_self(
                "play duro duro by paresh pahuja in spotify and after than close zerodrag"
            ),
            ("play duro duro by paresh pahuja in spotify", true)
        );
        assert_eq!(
            split_trailing_quit_self("open calculator and then quit zero drag."),
            ("open calculator", true)
        );
        assert_eq!(
            split_trailing_quit_self("open notepad, then exit zerodrag"),
            ("open notepad", true)
        );
        assert_eq!(
            split_trailing_quit_self("open calculator and close spotify"),
            ("open calculator and close spotify", false)
        );
    }

    #[test]
    fn filters_short_or_low_energy_noise_before_transcription() {
        // Too short (< 300ms).
        assert!(!has_enough_speech_energy(&vec![6000; 2_000], 0.025));
        // Long enough, but silent / quiet hum.
        assert!(!has_enough_speech_energy(&vec![200; 8_000], 0.025));
        // Single transient spike followed by silence (e.g., desk tap / mic bump).
        let mut spike = vec![0i16; 8_000];
        for s in &mut spike[..640] {
            *s = 10_000;
        }
        assert!(!has_enough_speech_energy(&spike, 0.025));
        // Sustained speech-like energy (>= 120ms active across >= 300ms).
        let mut speech = vec![0i16; 8_000];
        for s in &mut speech[..3_200] {
            *s = 4_000;
        }
        assert!(has_enough_speech_energy(&speech, 0.025));
    }

    #[test]
    fn trim_and_check_speech_trims_silence_and_rejects_short_or_quiet() {
        // Pure silence is rejected.
        assert_eq!(trim_and_check_speech(&vec![0i16; 3_200]), None);
        // Near-silence below -55 dBFS (~58 amplitude) is rejected.
        assert_eq!(trim_and_check_speech(&vec![20i16; 3_200]), None);
        // Too short (< 1600 samples) is rejected even if loud.
        assert_eq!(trim_and_check_speech(&vec![4_000i16; 1_280]), None);
        // Speech surrounded by leading and trailing silent frames is trimmed.
        let mut buf = vec![0i16; 320 * 2]; // 2 leading silent frames
        buf.extend(std::iter::repeat_n(3_000i16, 320 * 6)); // 6 active frames (1920 samples)
        buf.extend(std::iter::repeat_n(0i16, 320 * 3)); // 3 trailing silent frames
        let trimmed = trim_and_check_speech(&buf).expect("expected speech slice");
        assert_eq!(trimmed.len(), 320 * 6);
        assert!(trimmed.iter().all(|&s| s == 3_000));
        // Active region shorter than 1600 samples after trimming is rejected.
        let mut brief = vec![0i16; 320 * 4];
        brief.extend(std::iter::repeat_n(3_000i16, 320 * 2));
        brief.extend(std::iter::repeat_n(0i16, 320 * 4));
        assert_eq!(trim_and_check_speech(&brief), None);
    }

    #[test]
    fn resolve_custom_alias_trims_trailing_punctuation_and_matches_case_insensitively() {
        let mut aliases = std::collections::BTreeMap::new();
        aliases.insert("mail".to_string(), "open gmail".to_string());
        aliases.insert("notes.".to_string(), "open notepad".to_string());
        assert_eq!(resolve_custom_alias("mail.", &aliases), "open gmail");
        assert_eq!(resolve_custom_alias("  MAIL! ", &aliases), "open gmail");
        assert_eq!(resolve_custom_alias("mail?,", &aliases), "open gmail");
        assert_eq!(resolve_custom_alias("notes", &aliases), "open notepad");
        assert_eq!(resolve_custom_alias("other.", &aliases), "other.");
        assert!(is_custom_alias_match("mail.", &aliases));
        assert!(is_custom_alias_match("notes?", &aliases));
        assert!(!is_custom_alias_match("unknown.", &aliases));
    }

    #[test]
    fn fast_step_excluded_blocks_excluded_foreground_and_window_targets() {
        let excluded = vec!["1password".to_string(), "bitwarden".to_string()];
        let fg_1p = vec![zerodrag_core::WindowInfo {
            hwnd: 1,
            title: "1Password".to_string(),
            process_name: "1Password.exe".to_string(),
            bounds: [0, 0, 800, 600],
            is_foreground: true,
        }];
        assert!(
            check_fast_step_excluded_against_windows(
                &zerodrag_core::ActionCommand::Press {
                    combo: "ctrl+c".into()
                },
                &excluded,
                &fg_1p,
            )
            .is_err()
        );
        assert!(
            check_fast_step_excluded_against_windows(
                &zerodrag_core::ActionCommand::FocusWindow {
                    title: "Bitwarden Vault".into()
                },
                &excluded,
                &[],
            )
            .is_err()
        );
        assert!(
            check_fast_step_excluded_against_windows(
                &zerodrag_core::ActionCommand::LaunchApp {
                    target: "notepad".into()
                },
                &excluded,
                &fg_1p,
            )
            .is_ok()
        );
    }

    #[test]
    fn local_math_reply_evaluates_arithmetic_and_percentages() {
        assert_eq!(try_local_math_reply("24 * 18"), Some("Done: 432".into()));
        assert_eq!(
            try_local_math_reply("what is 15% of 240?"),
            Some("Done: 36".into())
        );
        assert_eq!(
            try_local_math_reply("calculate (10 + 5) * 2 / 3"),
            Some("Done: 10".into())
        );
        assert_eq!(
            try_local_math_reply("what's 7.5 + 2.25"),
            Some("Done: 9.75".into())
        );
        assert_eq!(try_local_math_reply("10 / 0"), None);
        assert_eq!(try_local_math_reply("42"), None);
        assert_eq!(try_local_math_reply("open calculator"), None);
    }

    #[test]
    fn live_step_events_stream_mid_step_and_buffer_confirm_targets() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        rt.block_on(async {
            let (event_tx, mut event_rx) = mpsc::channel::<AgentEvent>(16);
            let (ui_tx, ui_rx) = std::sync::mpsc::channel::<UiEvent>();
            let last_action_ms = AtomicU64::new(0);
            let mut last_context = None;
            let mut succeeded = false;
            let mut sink = StepEventSink::new(
                AgentMode::Drive,
                &last_action_ms,
                &mut last_context,
                &mut succeeded,
                &ui_tx,
            );

            let step_res = drive_step_with_live_events(
                async {
                    event_tx
                        .send(AgentEvent::Status("Streaming line 1".into()))
                        .await
                        .unwrap();
                    event_tx
                        .send(AgentEvent::ExecutedAction {
                            line: "click #1".into(),
                        })
                        .await
                        .unwrap();
                    event_tx
                        .send(AgentEvent::ExecutedAction {
                            line: "look".into(),
                        })
                        .await
                        .unwrap();
                    event_tx
                        .send(AgentEvent::ExecutedAction {
                            line: "expect_text \"Saved\" 500".into(),
                        })
                        .await
                        .unwrap();
                    event_tx
                        .send(AgentEvent::PlannedAction {
                            line: "click #2".into(),
                            decision: SafetyDecision::RequireConfirm {
                                tier: zerodrag_core::RiskTier::Tier3Critical,
                                reason: "Irreversible action".into(),
                            },
                        })
                        .await
                        .unwrap();

                    // Yield once while the step is still in flight so select! drains live events.
                    tokio::task::yield_now().await;

                    // Live events arrive before step_fut completes; RequireConfirm stays buffered.
                    let mid_step: Vec<UiEvent> = ui_rx.try_iter().collect();
                    assert_eq!(mid_step.len(), 4);
                    assert!(matches!(
                        &mid_step[0],
                        UiEvent::Status { message } if message == "Streaming line 1"
                    ));
                    assert!(matches!(
                        &mid_step[1],
                        UiEvent::Executed { line } if line == "click #1"
                    ));
                    assert!(matches!(
                        &mid_step[2],
                        UiEvent::Executed { line } if line == "look"
                    ));
                    assert!(matches!(
                        &mid_step[3],
                        UiEvent::Executed { line } if line == "expect_text \"Saved\" 500"
                    ));

                    // Emit a final event right before resolving (no yield) to verify post-step drain.
                    event_tx
                        .send(AgentEvent::Status("Done: all set".into()))
                        .await
                        .unwrap();
                    Ok::<bool, String>(false)
                },
                &mut event_rx,
                &mut sink,
            )
            .await;

            assert_eq!(step_res, Ok(false));

            let post_drain: Vec<UiEvent> = ui_rx.try_iter().collect();
            assert_eq!(post_drain.len(), 1);
            assert!(matches!(
                &post_drain[0],
                UiEvent::Status { message } if message == "Done: all set"
            ));

            let elements = vec![
                zerodrag_core::UiElement {
                    name: "Open".into(),
                    control_type: "Button".into(),
                    bounds: [0, 0, 100, 30],
                    is_enabled: true,
                    is_password: false,
                },
                zerodrag_core::UiElement {
                    name: "Delete".into(),
                    control_type: "Button".into(),
                    bounds: [10, 20, 30, 40],
                    is_enabled: true,
                    is_password: false,
                },
            ];
            let mut recorder = Some(zerodrag_core::RoutineRecorder::new("open item", "Explorer"));
            sink.flush(&elements, Some(77), &mut recorder);

            assert!(succeeded);
            assert!(last_action_ms.load(Ordering::SeqCst) > 0);
            assert!(last_context.is_none());

            let flushed: Vec<UiEvent> = ui_rx.try_iter().collect();
            assert_eq!(flushed.len(), 1);
            match &flushed[0] {
                UiEvent::Confirm {
                    line,
                    reason,
                    tier,
                    target,
                } => {
                    assert_eq!(line, "click #2");
                    assert_eq!(reason, "Irreversible action");
                    assert_eq!(tier, "Tier3Critical");
                    let target = target.as_ref().expect("resolved ConfirmTarget");
                    assert_eq!(target.name, "Delete");
                    assert_eq!(target.control_type, "Button");
                    assert_eq!(target.bounds, [10, 20, 30, 40]);
                    assert_eq!(target.hwnd, Some(77));
                }
                other => panic!("expected UiEvent::Confirm, got {other:?}"),
            }

            let routine = recorder
                .expect("recorder")
                .finish(true)
                .expect("recorded routine");
            assert_eq!(routine.steps.len(), 1);
            assert_eq!(routine.steps[0].action, zerodrag_core::RoutineAction::Click);
            assert_eq!(routine.steps[0].name, "Open");
        });
    }

    #[test]
    fn step_event_sink_updates_context_and_forwards_error_and_abort() {
        let (ui_tx, ui_rx) = std::sync::mpsc::channel::<UiEvent>();
        let last_action_ms = AtomicU64::new(0);
        let mut last_context = None;
        let mut succeeded = false;
        let mut sink = StepEventSink::new(
            AgentMode::Guide,
            &last_action_ms,
            &mut last_context,
            &mut succeeded,
            &ui_tx,
        );

        sink.handle_live(AgentEvent::ExecutedAction {
            line: "open_url \"https://example.com\"".into(),
        });
        sink.handle_live(AgentEvent::Error("click failed".into()));
        sink.handle_live(AgentEvent::Aborted("Emergency stop".into()));
        drop(sink);

        assert_eq!(
            last_context.as_ref().map(|(l, _)| l.as_str()),
            Some("open_url \"https://example.com\"")
        );
        assert_eq!(last_action_ms.load(Ordering::SeqCst), 0);
        assert!(!succeeded);

        let events: Vec<UiEvent> = ui_rx.try_iter().collect();
        assert_eq!(events.len(), 3);
        assert!(matches!(
            &events[0],
            UiEvent::Executed { line } if line == "open_url \"https://example.com\""
        ));
        assert!(matches!(
            &events[1],
            UiEvent::Error { message } if message == "click failed"
        ));
        assert!(matches!(
            &events[2],
            UiEvent::Aborted { message } if message == "Emergency stop"
        ));
    }
}
