use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc;
use zerodrag_core::{AgentEvent, AgentLoop, AgentMode, SafetyGate};
use zerodrag_ui::dashboard::UiUpdate;
use zerodrag_win::audio::{
    AudioConfig, NoiseGateVad, VadEvent, VoiceState, WasapiCapture, WasapiCaptureHandle,
};
use zerodrag_win::capture::DxgiScreenCapture;
use zerodrag_win::hooks::SafetyHookState;
use zerodrag_win::input::WinInputInjector;
use zerodrag_win::uia::WinUiaProvider;
use zerodrag_win::vault;

use crate::planner::GeminiPlanner;

const MAX_AGENT_STEPS: usize = 12;
const MIN_VOICE_SAMPLES: usize = 1_600; // 100 ms at 16 kHz

/// Maps UI mode labels to [`AgentMode`].
pub fn parse_agent_mode(label: &str) -> AgentMode {
    match label {
        "Dry-Run" => AgentMode::DryRun,
        "Drive" => AgentMode::Drive,
        _ => AgentMode::Guide,
    }
}

/// Constructs a live [`AgentLoop`] backed by DXGI capture, STA UIA, Gemini, and `SendInput`.
pub fn build_live_agent(
    mode: AgentMode,
    api_key: &str,
    model: &str,
    safety_state: Arc<SafetyHookState>,
    events: mpsc::Sender<AgentEvent>,
) -> Result<AgentLoop<DxgiScreenCapture, WinUiaProvider, GeminiPlanner, WinInputInjector>, String> {
    let planner = GeminiPlanner::with_model(api_key, model)?;
    let screen = DxgiScreenCapture::new(0);
    let uia = WinUiaProvider::new().map_err(|e| format!("UIA init failed: {e}"))?;
    let injector = WinInputInjector::new(Arc::clone(&safety_state));

    Ok(AgentLoop {
        mode,
        screen,
        uia,
        planner,
        injector,
        gate: SafetyGate,
        abort_flag: Arc::new(AtomicBool::new(safety_state.is_aborted())),
        events,
        step_history: Vec::new(),
    })
}

/// Spawns the background Tokio runtime that executes typed or spoken goals via `AgentLoop`,
/// plus the WASAPI + `NoiseGateVad` voice listener when a microphone is available.
pub fn spawn_runtime_workers(
    safety_state: Arc<SafetyHookState>,
    voice_enabled: Arc<AtomicBool>,
    active_mode: Arc<Mutex<String>>,
    active_model: Arc<Mutex<String>>,
    ui_tx: std::sync::mpsc::Sender<UiUpdate>,
) -> (
    mpsc::UnboundedSender<(String, String)>,
    Option<WasapiCaptureHandle>,
) {
    let (goal_tx, mut goal_rx) = mpsc::unbounded_channel::<(String, String)>();
    let (pcm_tx, mut pcm_rx) = mpsc::channel::<Vec<i16>>(64);

    let capture_handle = match WasapiCapture::spawn(AudioConfig::default(), pcm_tx) {
        Ok(handle) => Some(handle),
        Err(err) => {
            let _ = ui_tx.send(UiUpdate::Status(format!(
                "Microphone unavailable (type commands below): {err}"
            )));
            voice_enabled.store(false, Ordering::SeqCst);
            None
        }
    };

    let worker_safety = Arc::clone(&safety_state);
    let voice_goal_tx = goal_tx.clone();
    let voice_safety = Arc::clone(&safety_state);
    let voice_ui_tx = ui_tx.clone();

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
                // Voice VAD -> Gemini transcription -> goal_tx task.
                tokio::spawn(async move {
                    let mut vad = NoiseGateVad::new(AudioConfig::default());
                    let mut speech_buf: Vec<i16> = Vec::new();
                    let mut in_speech = false;

                    while let Some(samples) = pcm_rx.recv().await {
                        if !voice_enabled.load(Ordering::SeqCst) {
                            speech_buf.clear();
                            in_speech = false;
                            continue;
                        }

                        let vstate = if voice_safety.agent_driving.load(Ordering::SeqCst) {
                            VoiceState::Acting
                        } else {
                            VoiceState::Listening
                        };
                        for ev in vad.process_frame(&samples, vstate) {
                            match ev {
                                VadEvent::SpeechStart => {
                                    in_speech = true;
                                    speech_buf.clear();
                                    let _ = voice_ui_tx.send(UiUpdate::Status(
                                        "Listening: hearing speech...".to_string(),
                                    ));
                                }
                                VadEvent::SpeechChunk(chunk) => {
                                    if in_speech {
                                        speech_buf.extend_from_slice(&chunk);
                                    }
                                }
                                VadEvent::BargeIn => {
                                    voice_safety.aborted.store(true, Ordering::SeqCst);
                                    let _ = voice_ui_tx.send(UiUpdate::Status(
                                        "Barge-in: interrupted current action.".to_string(),
                                    ));
                                }
                                VadEvent::SpeechEnd => {
                                    in_speech = false;
                                    if speech_buf.len() < MIN_VOICE_SAMPLES {
                                        speech_buf.clear();
                                        continue;
                                    }
                                    let utterance = std::mem::take(&mut speech_buf);
                                    let Ok(key) = vault::read_secret("gemini", "default") else {
                                        let _ = voice_ui_tx.send(UiUpdate::Status(
                                            "Heard speech — paste & verify a Gemini API key first."
                                                .to_string(),
                                        ));
                                        continue;
                                    };
                                    let Ok(planner) = GeminiPlanner::from_api_key(&key) else {
                                        continue;
                                    };
                                    let _ = voice_ui_tx
                                        .send(UiUpdate::VoiceState("Thinking".to_string()));
                                    let _ = voice_ui_tx.send(UiUpdate::Status(
                                        "Transcribing voice command...".to_string(),
                                    ));
                                    match planner.transcribe_pcm16(&utterance, 16_000).await {
                                        Ok(goal) => {
                                            let _ = voice_ui_tx.send(UiUpdate::Status(format!(
                                                "Heard: \"{goal}\""
                                            )));
                                            let mode = active_mode
                                                .lock()
                                                .map(|m| m.clone())
                                                .unwrap_or_else(|_| "Guide".to_string());
                                            let _ = voice_goal_tx.send((goal, mode));
                                        }
                                        Err(err) => {
                                            let _ = voice_ui_tx.send(UiUpdate::Status(format!(
                                                "Voice skipped: {err}"
                                            )));
                                            let _ = voice_ui_tx.send(UiUpdate::VoiceState(
                                                "Listening".to_string(),
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                    }
                });

                // Goal execution loop.
                while let Some((goal, mode_label)) = goal_rx.recv().await {
                    worker_safety.reset();
                    let mode = parse_agent_mode(&mode_label);
                    let Ok(api_key) = vault::read_secret("gemini", "default") else {
                        let _ = ui_tx.send(UiUpdate::Status(format!(
                            "Cannot run \"{goal}\" — paste & verify a Gemini API key first."
                        )));
                        continue;
                    };

                    let _ = ui_tx.send(UiUpdate::VoiceState("Thinking".to_string()));
                    let _ = ui_tx.send(UiUpdate::Status(format!(
                        "Planning ({mode_label}): {goal}..."
                    )));

                    let (event_tx, mut event_rx) = mpsc::channel::<AgentEvent>(32);
                    let selected_model = active_model
                        .lock()
                        .map(|m| m.clone())
                        .unwrap_or_else(|_| zerodrag_llm::gemini::DEFAULT_GEMINI_MODEL.to_string());
                    let mut agent = match build_live_agent(
                        mode,
                        &api_key,
                        &selected_model,
                        Arc::clone(&worker_safety),
                        event_tx,
                    ) {
                        Ok(a) => a,
                        Err(err) => {
                            let _ =
                                ui_tx.send(UiUpdate::Status(format!("Agent init failed: {err}")));
                            continue;
                        }
                    };

                    worker_safety
                        .agent_driving
                        .store(mode == AgentMode::Drive, Ordering::SeqCst);
                    let _ = ui_tx.send(UiUpdate::VoiceState("Acting".to_string()));

                    for _ in 0..MAX_AGENT_STEPS {
                        if worker_safety.is_aborted() {
                            let _ = ui_tx.send(UiUpdate::Status(
                                "Aborted by Esc×2 kill switch.".to_string(),
                            ));
                            break;
                        }
                        match agent.run_step(&goal).await {
                            Ok(true) => {
                                tokio::time::sleep(std::time::Duration::from_millis(350)).await;
                            }
                            Ok(false) => break,
                            Err(err) => {
                                let _ = ui_tx.send(UiUpdate::Status(format!("Step error: {err}")));
                                break;
                            }
                        }
                        while let Ok(ev) = event_rx.try_recv() {
                            match ev {
                                AgentEvent::PlannedAction { line, decision } => {
                                    append_log("PLAN", &format!("{line} ({decision:?})"));
                                    let _ = ui_tx.send(UiUpdate::Preview {
                                        action: line,
                                        risk: format!("{decision:?}"),
                                    });
                                }
                                AgentEvent::ExecutedAction { line } => {
                                    append_log("EXEC", &line);
                                    let _ =
                                        ui_tx.send(UiUpdate::Status(format!("Executed: {line}")));
                                }
                                AgentEvent::Status(s) | AgentEvent::Error(s) => {
                                    append_log("INFO", &s);
                                    let _ = ui_tx.send(UiUpdate::Status(s));
                                }
                                AgentEvent::Aborted(s) => {
                                    append_log("ABORT", &s);
                                    let _ = ui_tx.send(UiUpdate::Status(s));
                                }
                                AgentEvent::ModeChanged(_) => {}
                            }
                        }
                    }

                    worker_safety.agent_driving.store(false, Ordering::SeqCst);
                    let _ = ui_tx.send(UiUpdate::VoiceState("Listening".to_string()));
                }
            });
        })
        .expect("failed to spawn zerodrag-agent-runtime thread");

    (goal_tx, capture_handle)
}

fn append_log(tag: &str, message: &str) {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let log_dir = base.join("ZeroDrag").join("logs");
    if std::fs::create_dir_all(&log_dir).is_ok() {
        let log_file = log_dir.join("zerodrag.log");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_file)
        {
            use std::io::Write;
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let _ = writeln!(file, "[{secs}] [{tag}] {message}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_agent_modes_cleanly() {
        assert_eq!(parse_agent_mode("Guide"), AgentMode::Guide);
        assert_eq!(parse_agent_mode("Dry-Run"), AgentMode::DryRun);
        assert_eq!(parse_agent_mode("Drive"), AgentMode::Drive);
        assert_eq!(parse_agent_mode("unknown"), AgentMode::Guide);
    }

    #[test]
    fn build_live_agent_rejects_empty_api_key() {
        let (tx, _rx) = mpsc::channel(4);
        let state = SafetyHookState::new();
        let res = build_live_agent(
            AgentMode::Guide,
            "   ",
            zerodrag_llm::gemini::DEFAULT_GEMINI_MODEL,
            state,
            tx,
        );
        assert!(res.is_err());
    }
}
