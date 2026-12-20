use std::time::Duration;

use zerodrag_llm::gemini::{GeminiLiveSession, LiveServerEvent};

const LIVE_CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const LIVE_SETUP_TIMEOUT: Duration = Duration::from_secs(4);
const LIVE_TRANSCRIPT_TIMEOUT: Duration = Duration::from_secs(8);

/// Maintains a persistent Gemini Live WebSocket session across utterances,
/// reconnecting only on credential/model changes or transport failures.
pub struct PersistentLiveSession {
    session: Option<GeminiLiveSession>,
    api_key: String,
    live_model: String,
}

impl Default for PersistentLiveSession {
    fn default() -> Self {
        Self::new()
    }
}

impl PersistentLiveSession {
    pub fn new() -> Self {
        Self {
            session: None,
            api_key: String::new(),
            live_model: String::new(),
        }
    }

    pub fn is_connected(&self) -> bool {
        self.session.is_some()
    }

    pub fn disconnect(&mut self) {
        self.session = None;
        self.api_key.clear();
        self.live_model.clear();
    }

    fn matches_credentials(&self, api_key: &str, live_model: &str) -> bool {
        self.api_key == api_key && self.live_model == live_model
    }

    pub async fn ensure_connected(
        &mut self,
        api_key: &str,
        live_model: &str,
    ) -> Result<(), String> {
        if self.is_connected() && self.matches_credentials(api_key, live_model) {
            return Ok(());
        }

        self.disconnect();

        let mut session = tokio::time::timeout(
            LIVE_CONNECT_TIMEOUT,
            GeminiLiveSession::connect(api_key, live_model),
        )
        .await
        .map_err(|_| "Gemini Live connect timed out".to_string())??;

        // Wait briefly for SetupComplete before streaming audio.
        let mut setup_complete = false;
        let setup_deadline = tokio::time::Instant::now() + LIVE_SETUP_TIMEOUT;
        while tokio::time::Instant::now() < setup_deadline {
            let remaining = setup_deadline.saturating_duration_since(tokio::time::Instant::now());
            match tokio::time::timeout(remaining, session.next_event()).await {
                Ok(Some(Ok(LiveServerEvent::SetupComplete))) => {
                    setup_complete = true;
                    break;
                }
                Ok(Some(Err(e))) => return Err(e),
                Ok(None) => return Err("Gemini Live closed before setupComplete".to_string()),
                Err(_) => break,
                _ => continue,
            }
        }
        if !setup_complete {
            return Err("Gemini Live setup timed out".to_string());
        }

        self.session = Some(session);
        self.api_key = api_key.to_string();
        self.live_model = live_model.to_string();
        Ok(())
    }

    pub async fn transcribe(
        &mut self,
        api_key: &str,
        live_model: &str,
        pcm16: &[i16],
    ) -> Result<String, String> {
        if pcm16.is_empty() {
            return Ok(String::new());
        }

        self.ensure_connected(api_key, live_model).await?;

        // Stream 200ms PCM16 chunks (3200 samples @ 16kHz) matching full-duplex cadence.
        let send_result = if let Some(session) = self.session.as_mut() {
            let mut result = Ok(());
            for chunk in pcm16.chunks(3_200) {
                if let Err(e) = session.send_audio_pcm16(chunk).await {
                    result = Err(e);
                    break;
                }
            }
            result
        } else {
            return Err("Gemini Live session unavailable".to_string());
        };
        if let Err(e) = send_result {
            self.disconnect();
            return Err(e);
        }

        let mut transcript = String::new();
        let deadline = tokio::time::Instant::now() + LIVE_TRANSCRIPT_TIMEOUT;
        while tokio::time::Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            let event = match self.session.as_mut() {
                Some(session) => tokio::time::timeout(remaining, session.next_event()).await,
                None => break,
            };
            match event {
                Ok(Some(Ok(LiveServerEvent::InputTranscription { text, finished }))) => {
                    if !text.is_empty() {
                        if text.starts_with(&transcript) || transcript.is_empty() {
                            transcript = text;
                        } else {
                            transcript.push_str(&text);
                        }
                    }
                    if finished && !transcript.trim().is_empty() {
                        return Ok(crate::planner::normalize_transcript(&transcript));
                    }
                }
                Ok(Some(Ok(LiveServerEvent::ServerContent { turn_complete, .. }))) => {
                    if turn_complete && !transcript.trim().is_empty() {
                        return Ok(crate::planner::normalize_transcript(&transcript));
                    }
                }
                Ok(Some(Err(e))) => {
                    self.disconnect();
                    return Err(e);
                }
                Ok(None) => {
                    self.disconnect();
                    break;
                }
                Err(_) => {
                    self.disconnect();
                    break;
                }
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_and_default_start_disconnected() {
        let s1 = PersistentLiveSession::new();
        let s2 = PersistentLiveSession::default();
        assert!(!s1.is_connected());
        assert!(!s2.is_connected());
    }

    #[test]
    fn disconnect_clears_credentials() {
        let mut session = PersistentLiveSession {
            session: None,
            api_key: "key-1".to_string(),
            live_model: "model-a".to_string(),
        };
        assert!(session.matches_credentials("key-1", "model-a"));
        session.disconnect();
        assert!(!session.is_connected());
        assert!(!session.matches_credentials("key-1", "model-a"));
        assert!(session.api_key.is_empty());
        assert!(session.live_model.is_empty());
    }

    #[test]
    fn detects_credential_mismatch() {
        let session = PersistentLiveSession {
            session: None,
            api_key: "key-1".to_string(),
            live_model: "model-a".to_string(),
        };
        assert!(session.matches_credentials("key-1", "model-a"));
        assert!(!session.matches_credentials("key-2", "model-a"));
        assert!(!session.matches_credentials("key-1", "model-b"));
        assert!(!session.matches_credentials("key-2", "model-b"));
    }

    #[test]
    fn empty_pcm16_short_circuits_without_connecting() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build tokio test runtime");
        let mut session = PersistentLiveSession::new();
        let result = rt.block_on(session.transcribe("invalid-key", "invalid-model", &[]));
        assert_eq!(result, Ok(String::new()));
        assert!(!session.is_connected());
    }
}
