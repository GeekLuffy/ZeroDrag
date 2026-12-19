use std::time::Duration;

use zerodrag_llm::gemini::{GeminiLiveSession, LiveServerEvent};

const LIVE_CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const LIVE_TRANSCRIPT_TIMEOUT: Duration = Duration::from_secs(8);

/// Attempts a full-duplex WebSocket voice transcription over `GeminiLiveSession`.
/// Callers fall back seamlessly to REST `transcribe_pcm16_with_model` on error.
pub async fn try_live_transcribe(
    api_key: &str,
    live_model: &str,
    pcm16: &[i16],
) -> Result<String, String> {
    if pcm16.is_empty() {
        return Ok(String::new());
    }
    let mut session = tokio::time::timeout(
        LIVE_CONNECT_TIMEOUT,
        GeminiLiveSession::connect(api_key, live_model),
    )
    .await
    .map_err(|_| "Gemini Live connect timed out".to_string())??;

    // Wait briefly for SetupComplete before streaming audio.
    let setup_deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    while tokio::time::Instant::now() < setup_deadline {
        match tokio::time::timeout(Duration::from_secs(4), session.next_event()).await {
            Ok(Some(Ok(LiveServerEvent::SetupComplete))) => break,
            Ok(Some(Err(e))) => return Err(e),
            Ok(None) => return Err("Gemini Live closed before setupComplete".to_string()),
            _ => continue,
        }
    }

    // Stream 200ms PCM16 chunks (3200 samples @ 16kHz) matching full-duplex cadence.
    for chunk in pcm16.chunks(3_200) {
        session.send_audio_pcm16(chunk).await?;
    }

    let mut transcript = String::new();
    let deadline = tokio::time::Instant::now() + LIVE_TRANSCRIPT_TIMEOUT;
    while tokio::time::Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, session.next_event()).await {
            Ok(Some(Ok(LiveServerEvent::InputTranscription { text, finished }))) => {
                transcript = text;
                if finished && !transcript.trim().is_empty() {
                    return Ok(crate::planner::normalize_transcript(&transcript));
                }
            }
            Ok(Some(Ok(LiveServerEvent::ServerContent { turn_complete, .. }))) => {
                if turn_complete && !transcript.trim().is_empty() {
                    return Ok(crate::planner::normalize_transcript(&transcript));
                }
            }
            Ok(Some(Err(e))) => return Err(e),
            Ok(None) | Err(_) => break,
            _ => continue,
        }
    }

    let cleaned = crate::planner::normalize_transcript(&transcript);
    if cleaned.is_empty() {
        Err("Gemini Live returned no transcript before timeout".to_string())
    } else {
        Ok(cleaned)
    }
}
