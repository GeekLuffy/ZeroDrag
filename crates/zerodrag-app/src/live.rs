use std::time::Duration;

use zerodrag_llm::gemini::{GeminiLiveSession, LiveServerEvent};

const LIVE_CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const LIVE_SETUP_TIMEOUT: Duration = Duration::from_secs(4);
const LIVE_TRANSCRIPT_TIMEOUT: Duration = Duration::from_secs(5);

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
        self.session.as_ref().is_some_and(|s| !s.is_closed())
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

        let result = self.attempt(api_key, live_model, pcm16).await;
        if let Err(error) = &result {
            self.disconnect();
            if retry_transport(error) {
                let retry = self.attempt(api_key, live_model, pcm16).await;
                if retry.is_err() {
                    self.disconnect();
                }
                return retry;
            }
        }
        result
    }

    async fn attempt(&mut self, key: &str, model: &str, pcm16: &[i16]) -> Result<String, String> {
        tokio::time::timeout(LIVE_CONNECT_TIMEOUT, self.ensure_connected(key, model))
            .await
            .map_err(|_| "Live connection/setup timed out".to_string())??;
        tokio::time::timeout(LIVE_TRANSCRIPT_TIMEOUT, self.turn(pcm16))
            .await
            .map_err(|_| "Live transcription timed out".to_string())?
    }

    async fn turn(&mut self, pcm16: &[i16]) -> Result<String, String> {
        // Stream 200ms PCM16 chunks (3200 samples @ 16kHz) matching full-duplex cadence,
        // then signal audioStreamEnd so server VAD finalizes immediately.
        let send_result = if let Some(session) = self.session.as_mut() {
            let mut result = Ok(());
            for chunk in pcm16.chunks(3_200) {
                if let Err(e) = session.send_audio_pcm16(chunk).await {
                    result = Err(e);
                    break;
                }
            }
            if result.is_ok() {
                result = session.send_audio_stream_end().await;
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
        // A finished transcript is not a turn boundary. Only reuse the socket
        // after the corresponding completion event has actually been consumed.
        let session = self.session.as_mut().ok_or("live session closed")?;
        while let Some(event) = session.next_event().await {
            match event? {
                LiveServerEvent::InputTranscription { text, .. } if !text.is_empty() => {
                    transcript = merge_transcript_chunk(&transcript, &text);
                }
                LiveServerEvent::ServerContent {
                    turn_complete: true,
                    ..
                } => {
                    return Ok(crate::planner::normalize_transcript(&transcript));
                }
                _ => {}
            }
        }
        Err("live session closed".into())
    }
}

fn retry_transport(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    [
        "broken pipe",
        "connection reset",
        "live session closed",
        "os error 109",
        "os error 10054",
    ]
    .iter()
    .any(|pattern| lower.contains(pattern))
}

#[test]
fn retry_only_transport_failures() {
    assert!(retry_transport("IO: Broken pipe"));
    assert!(retry_transport("live session closed"));
    assert!(!retry_transport("quota exceeded"));
    assert!(!retry_transport("Live transcription timed out"));
}

fn merge_transcript_chunk(current: &str, incoming: &str) -> String {
    if incoming.is_empty() {
        return current.to_string();
    }
    if current.is_empty() {
        return incoming.to_string();
    }
    // Cumulative / full-replacement update (exact or case-insensitive prefix match).
    if incoming.starts_with(current) {
        return incoming.to_string();
    }
    let current_lower = current.trim_start().to_lowercase();
    let incoming_lower = incoming.trim_start().to_lowercase();
    if !current_lower.is_empty() && incoming_lower.starts_with(&current_lower) {
        return incoming.to_string();
    }
    // Skip redundant/stale chunk already at the end of current.
    let incoming_trimmed = incoming.trim();
    if !incoming_trimmed.is_empty() && current.trim_end().ends_with(incoming_trimmed) {
        return current.to_string();
    }
    // Deduplicate word-boundary overlap between current's suffix and incoming's prefix.
    let cur_bytes = current.len();
    let inc_bytes = incoming.len();
    let max_overlap = cur_bytes.min(inc_bytes);
    let mut best_overlap = 0;
    for len in (1..=max_overlap).rev() {
        if current.is_char_boundary(cur_bytes - len) && incoming.is_char_boundary(len) {
            let cur_suf = &current[cur_bytes - len..];
            let inc_pre = &incoming[..len];
            let starts_on_boundary = len == cur_bytes
                || current[..cur_bytes - len]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace);
            let ends_on_boundary = len == inc_bytes
                || incoming[len..]
                    .chars()
                    .next()
                    .is_some_and(char::is_whitespace);
            if cur_suf == inc_pre && starts_on_boundary && ends_on_boundary {
                best_overlap = len;
                break;
            }
        }
    }
    if best_overlap > 0 {
        let mut merged = String::with_capacity(cur_bytes + inc_bytes - best_overlap);
        merged.push_str(current);
        merged.push_str(&incoming[best_overlap..]);
        return merged;
    }
    // Append with a single space unless whitespace or closing punctuation already separates them.
    let mut merged = String::with_capacity(cur_bytes + inc_bytes + 1);
    merged.push_str(current);
    let ends_with_ws = current.chars().next_back().is_some_and(char::is_whitespace);
    let starts_with_ws = incoming.chars().next().is_some_and(char::is_whitespace);
    let starts_with_punct = incoming.chars().next().is_some_and(|c| {
        matches!(
            c,
            '.' | ',' | '!' | '?' | ':' | ';' | ')' | ']' | '}' | '\''
        )
    });
    if !ends_with_ws && !starts_with_ws && !starts_with_punct {
        merged.push(' ');
    }
    merged.push_str(incoming);
    merged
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

    #[test]
    fn merge_transcript_chunk_handles_prefixes_spaces_and_overlap() {
        assert_eq!(merge_transcript_chunk("", "hello"), "hello");
        assert_eq!(merge_transcript_chunk("hello", ""), "hello");
        assert_eq!(
            merge_transcript_chunk("open you", "open youtube"),
            "open youtube"
        );
        assert_eq!(
            merge_transcript_chunk("open youtube", "Open YouTube please"),
            "Open YouTube please"
        );
        assert_eq!(merge_transcript_chunk("hello", "world"), "hello world");
        assert_eq!(merge_transcript_chunk("hello ", "world"), "hello world");
        assert_eq!(merge_transcript_chunk("hello", " world"), "hello world");
        assert_eq!(merge_transcript_chunk("hello", ", world"), "hello, world");
        assert_eq!(
            merge_transcript_chunk("hello world", "world"),
            "hello world"
        );
        assert_eq!(
            merge_transcript_chunk("hello world", "world peace"),
            "hello world peace"
        );
        // Sub-word overlap must not merge words incorrectly.
        assert_eq!(merge_transcript_chunk("hello", "low"), "hello low");
    }
}
