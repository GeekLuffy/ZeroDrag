use std::pin::Pin;
use std::time::Duration;

use async_trait::async_trait;
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use bytes::Bytes;
use futures_util::{SinkExt, Stream, StreamExt};
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

use crate::{ModelProvider, ProviderError, ProviderKind};

pub const DEFAULT_GEMINI_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
pub const DEFAULT_GEMINI_MODEL: &str = "gemini-3.5-flash-lite";
pub const SUPPORTED_GEMINI_MODELS: [&str; 8] = [
    "gemini-3.5-flash-lite",
    "gemini-3.6-flash",
    "gemini-3.8-flash",
    "gemini-4-hydrogen",
    "gemini-4-carbon",
    "gemini-4-neon",
    "gemini-4-live",
    "gemini-live-duplex-1",
];
pub const GEMINI_LIVE_WS_URL: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";

/// Maps deprecated legacy model IDs to current supported Gemini models.
pub fn normalize_gemini_model(model: &str) -> String {
    let trimmed = model.trim();
    if trimmed.is_empty() || trimmed == "gemini-2.5-flash" || trimmed == "gemini-2.0-flash" {
        DEFAULT_GEMINI_MODEL.to_string()
    } else {
        trimmed.to_string()
    }
}

const API_KEY_HEADER: &str = "x-goog-api-key";

/// Redacts API keys and sensitive header/query fragments from error messages.
pub fn sanitize_error(message: &str, api_key: &str) -> String {
    let mut sanitized = message.to_string();

    if !api_key.trim().is_empty() {
        sanitized = sanitized.replace(api_key, "[REDACTED]");
    }

    sanitized = redact_query_param(&sanitized, "key=");
    sanitized = redact_header_value(&sanitized, "x-goog-api-key");
    sanitized = redact_google_key_prefix(&sanitized);
    sanitized
}

fn redact_query_param(input: &str, param_prefix: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(idx) = rest.find(param_prefix) {
        let (before, after_start) = rest.split_at(idx);
        out.push_str(before);
        out.push_str(param_prefix);
        out.push_str("[REDACTED]");

        let val_start = &after_start[param_prefix.len()..];
        let end_offset = val_start
            .find(|c: char| c == '&' || c.is_whitespace() || c == '"' || c == '\'' || c == ')')
            .unwrap_or(val_start.len());
        rest = &val_start[end_offset..];
    }

    out.push_str(rest);
    out
}

fn redact_header_value(input: &str, header_name: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let needle = header_name.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;

    while let Some(rel_idx) = lower[cursor..].find(&needle) {
        let idx = cursor + rel_idx;
        out.push_str(&input[cursor..idx + needle.len()]);
        let after = &input[idx + needle.len()..];

        let sep_len = if let Some(stripped) = after.strip_prefix(':') {
            out.push(':');
            let ws_len = stripped.len() - stripped.trim_start().len();
            out.push_str(&stripped[..ws_len]);
            1 + ws_len
        } else if after.starts_with('=') {
            out.push('=');
            1
        } else {
            cursor = idx + needle.len();
            continue;
        };

        out.push_str("[REDACTED]");
        let val_part = &after[sep_len..];
        let end_offset = val_part
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',' || c == '}')
            .unwrap_or(val_part.len());
        cursor = idx + needle.len() + sep_len + end_offset;
    }

    out.push_str(&input[cursor..]);
    out
}

fn redact_google_key_prefix(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(idx) = rest.find("AIza") {
        let (before, candidate) = rest.split_at(idx);
        let token_len = candidate
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
            .count();

        if token_len >= 20 {
            out.push_str(before);
            out.push_str("[REDACTED]");
            rest = &candidate[token_len..];
        } else {
            out.push_str(before);
            out.push_str("AIza");
            rest = &candidate[4..];
        }
    }

    out.push_str(rest);
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GenerateContentRequest {
    pub contents: Vec<Content>,
    #[serde(rename = "systemInstruction", skip_serializing_if = "Option::is_none")]
    pub system_instruction: Option<Content>,
    #[serde(rename = "generationConfig", skip_serializing_if = "Option::is_none")]
    pub generation_config: Option<GenerationConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Content {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    pub parts: Vec<Part>,
}

impl Content {
    pub fn user(parts: Vec<Part>) -> Self {
        Self {
            role: Some("user".to_string()),
            parts,
        }
    }

    pub fn system(text: impl Into<String>) -> Self {
        Self {
            role: None,
            parts: vec![Part::text(text)],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Part {
    Text {
        text: String,
    },
    InlineData {
        #[serde(rename = "inlineData")]
        inline_data: InlineData,
    },
}

impl Part {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    pub fn jpeg(jpeg_bytes: &[u8]) -> Self {
        Self::InlineData {
            inline_data: InlineData {
                mime_type: "image/jpeg".to_string(),
                data: BASE64.encode(jpeg_bytes),
            },
        }
    }

    pub fn wav(wav_bytes: &[u8]) -> Self {
        Self::InlineData {
            inline_data: InlineData {
                mime_type: "audio/wav".to_string(),
                data: BASE64.encode(wav_bytes),
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InlineData {
    #[serde(rename = "mimeType")]
    pub mime_type: String,
    pub data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GenerationConfig {
    #[serde(rename = "thinkingConfig", skip_serializing_if = "Option::is_none")]
    pub thinking_config: Option<PlannerThinking>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(rename = "maxOutputTokens", skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum PlannerThinking {
    Budget {
        #[serde(rename = "thinkingBudget")]
        budget: u32,
    },
    Level {
        #[serde(rename = "thinkingLevel")]
        level: String,
    },
}

/// Returns `true` only for Gemini 3.x models known to accept `thinkingLevel: "minimal"`.
/// Newer models (e.g. `gemini-3.8-flash`, `gemini-4-*`) reject `"minimal"` with HTTP 400.
fn supports_minimal_thinking(id: &str) -> bool {
    id.starts_with("gemini-3.5-flash-lite")
        || id.starts_with("gemini-3.1-flash-lite")
        || id.starts_with("gemini-3.0-flash")
        || id.starts_with("gemini-3-flash")
}

pub fn fast_thinking(model: &str) -> Option<PlannerThinking> {
    let id = model
        .trim()
        .trim_start_matches("models/")
        .to_ascii_lowercase();
    if id.starts_with("gemini-2.5-flash") {
        return Some(PlannerThinking::Budget { budget: 0 });
    }
    if id.starts_with("gemini-3") || id.starts_with("gemini-4") {
        let level = if supports_minimal_thinking(&id) {
            "minimal"
        } else {
            "low"
        };
        return Some(PlannerThinking::Level {
            level: level.into(),
        });
    }
    None
}

pub fn recovery_thinking(model: &str) -> Option<PlannerThinking> {
    let id = model
        .trim()
        .trim_start_matches("models/")
        .to_ascii_lowercase();
    if id.starts_with("gemini-2.5-flash") {
        return Some(PlannerThinking::Budget { budget: 512 });
    }
    if id.starts_with("gemini-3") || id.starts_with("gemini-4") {
        let level = if supports_minimal_thinking(&id) {
            "low"
        } else {
            "medium"
        };
        return Some(PlannerThinking::Level {
            level: level.into(),
        });
    }
    None
}

#[test]
fn planner_thinking_wire_format() {
    for (model, expected) in [
        ("gemini-2.5-flash", serde_json::json!({"thinkingBudget":0})),
        (
            DEFAULT_GEMINI_MODEL,
            serde_json::json!({"thinkingLevel":"minimal"}),
        ),
        (
            "models/gemini-3.5-flash-lite",
            serde_json::json!({"thinkingLevel":"minimal"}),
        ),
        (
            "gemini-3.6-flash",
            serde_json::json!({"thinkingLevel":"low"}),
        ),
        (
            "gemini-3.8-flash",
            serde_json::json!({"thinkingLevel":"low"}),
        ),
        (
            "gemini-4-hydrogen",
            serde_json::json!({"thinkingLevel":"low"}),
        ),
        (
            "gemini-4-carbon",
            serde_json::json!({"thinkingLevel":"low"}),
        ),
        ("gemini-4-neon", serde_json::json!({"thinkingLevel":"low"})),
    ] {
        let cfg = GenerationConfig {
            thinking_config: fast_thinking(model),
            temperature: None,
            max_output_tokens: None,
        };
        assert_eq!(
            serde_json::to_value(cfg).unwrap()["thinkingConfig"],
            expected,
            "model={model}"
        );
    }
    assert_eq!(
        recovery_thinking("gemini-3.8-flash"),
        Some(PlannerThinking::Level {
            level: "medium".into()
        })
    );
    assert_eq!(
        recovery_thinking("gemini-4-carbon"),
        Some(PlannerThinking::Level {
            level: "medium".into()
        })
    );
    assert_eq!(
        recovery_thinking("gemini-3.5-flash-lite"),
        Some(PlannerThinking::Level {
            level: "low".into()
        })
    );
    assert!(fast_thinking("gemini-2.5-pro").is_none());
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GeminiUsage {
    pub prompt_tokens: u64,
    pub candidates_tokens: u64,
    pub cached_tokens: u64,
}

#[derive(Debug, Deserialize)]
struct UsageMetadata {
    #[serde(rename = "promptTokenCount", default)]
    prompt_token_count: u64,
    #[serde(rename = "candidatesTokenCount", default)]
    candidates_token_count: u64,
    #[serde(rename = "cachedContentTokenCount", default)]
    cached_content_token_count: u64,
}

#[derive(Debug, Deserialize)]
struct StreamGenerateContentResponse {
    #[serde(default)]
    candidates: Vec<Candidate>,
    #[serde(default)]
    error: Option<serde_json::Value>,
    #[serde(rename = "usageMetadata", default)]
    usage_metadata: Option<UsageMetadata>,
}

#[derive(Debug, Deserialize)]
struct Candidate {
    content: Option<ResponseContent>,
}

#[derive(Debug, Deserialize)]
struct ResponseContent {
    #[serde(default)]
    parts: Vec<ResponsePart>,
}

#[derive(Debug, Deserialize)]
struct ResponsePart {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    thought: bool,
}

fn is_loopback_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://127.0.0.1")
        || lower.starts_with("http://localhost")
        || lower.starts_with("http://[::1]")
}

fn build_gemini_http(
    base_url: &str,
    api_key: &str,
    read_timeout: Duration,
) -> Result<reqwest::Client, ProviderError> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(read_timeout);
    if is_loopback_url(base_url) {
        builder = builder.no_proxy();
    }
    builder
        .build()
        .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), api_key)))
}

/// Google Gemini REST SSE client using `streamGenerateContent?alt=sse`
/// with `x-goog-api-key` header authentication.
#[derive(Debug, Clone)]
pub struct GeminiClient {
    http: reqwest::Client,
    api_key: String,
    base_url: String,
    model: String,
    last_usage: std::sync::Arc<std::sync::Mutex<Option<GeminiUsage>>>,
    read_timeout: Duration,
}

impl GeminiClient {
    pub fn new(
        api_key: impl Into<String>,
        model: impl Into<String>,
    ) -> Result<Self, ProviderError> {
        let api_key = api_key.into();
        if api_key.trim().is_empty() {
            return Err(ProviderError::MissingKey("Google Gemini".to_string()));
        }

        let read_timeout = Duration::from_secs(60);
        let http = build_gemini_http(DEFAULT_GEMINI_BASE_URL, &api_key, read_timeout)?;

        Ok(Self {
            http,
            api_key,
            base_url: DEFAULT_GEMINI_BASE_URL.to_string(),
            model: normalize_gemini_model(&model.into()),
            last_usage: std::sync::Arc::new(std::sync::Mutex::new(None)),
            read_timeout,
        })
    }

    /// Returns and clears the most recent `usageMetadata` reported by `stream_generate`.
    pub fn take_last_usage(&self) -> Option<GeminiUsage> {
        self.last_usage.lock().ok().and_then(|mut g| g.take())
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_string();
        if is_loopback_url(&self.base_url)
            && let Ok(http) = build_gemini_http(&self.base_url, &self.api_key, self.read_timeout)
        {
            self.http = http;
        }
        self
    }

    /// Sets the idle read timeout (resets whenever response bytes arrive).
    pub fn with_read_timeout(mut self, timeout: Duration) -> Self {
        let timeout = timeout.max(Duration::from_secs(1));
        self.read_timeout = timeout;
        if let Ok(http) = build_gemini_http(&self.base_url, &self.api_key, timeout) {
            self.http = http;
        }
        self
    }

    pub fn stream_endpoint_url(&self) -> String {
        format!(
            "{}/models/{}:streamGenerateContent?alt=sse",
            self.base_url, self.model
        )
    }

    pub fn build_stream_request(
        &self,
        payload: &GenerateContentRequest,
    ) -> Result<reqwest::Request, ProviderError> {
        let url = self.stream_endpoint_url();
        let mut headers = HeaderMap::new();
        let key_val = HeaderValue::from_str(&self.api_key)
            .map_err(|_| ProviderError::Transport("invalid API key header value".to_string()))?;
        headers.insert(HeaderName::from_static(API_KEY_HEADER), key_val);
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        self.http
            .post(&url)
            .headers(headers)
            .json(payload)
            .build()
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &self.api_key)))
    }

    pub async fn stream_generate_with_usage(
        &self,
        payload: &GenerateContentRequest,
    ) -> Result<
        (
            Pin<Box<dyn Stream<Item = Result<String, ProviderError>> + Send>>,
            std::sync::Arc<std::sync::Mutex<Option<GeminiUsage>>>,
        ),
        ProviderError,
    > {
        let usage = std::sync::Arc::new(std::sync::Mutex::new(None));
        let request = self.build_stream_request(payload)?;
        let api_key = self.api_key.clone();

        let response = self
            .http
            .execute(request)
            .await
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &api_key)))?;

        let status = response.status();
        if !status.is_success() {
            let body = response
                .text()
                .await
                .unwrap_or_else(|_| String::from("<unreadable error body>"));
            return Err(ProviderError::Transport(format!(
                "Gemini HTTP {status}: {}",
                sanitize_error(&body, &api_key)
            )));
        }

        let stream = Box::pin(SseLineStream::new(
            response.bytes_stream(),
            api_key,
            std::sync::Arc::clone(&usage),
        ));
        Ok((stream, usage))
    }

    pub async fn stream_generate(
        &self,
        payload: &GenerateContentRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<String, ProviderError>> + Send>>, ProviderError>
    {
        if let Ok(mut g) = self.last_usage.lock() {
            *g = None;
        }
        let request = self.build_stream_request(payload)?;
        let api_key = self.api_key.clone();

        let response = self
            .http
            .execute(request)
            .await
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &api_key)))?;

        let status = response.status();
        if !status.is_success() {
            let body = response
                .text()
                .await
                .unwrap_or_else(|_| String::from("<unreadable error body>"));
            return Err(ProviderError::Transport(format!(
                "Gemini HTTP {status}: {}",
                sanitize_error(&body, &api_key)
            )));
        }

        let byte_stream = response.bytes_stream();
        let text_stream = SseLineStream::new(
            byte_stream,
            api_key,
            std::sync::Arc::clone(&self.last_usage),
        );
        Ok(Box::pin(text_stream))
    }

    pub fn interactions_endpoint_url(&self) -> String {
        format!("{}/interactions", self.base_url)
    }

    pub fn build_interaction_request(
        &self,
        payload: &CreateInteractionRequest,
    ) -> Result<reqwest::Request, ProviderError> {
        let url = self.interactions_endpoint_url();
        let mut headers = HeaderMap::new();
        let key_val = HeaderValue::from_str(&self.api_key)
            .map_err(|_| ProviderError::Transport("invalid API key header value".to_string()))?;
        headers.insert(HeaderName::from_static(API_KEY_HEADER), key_val);
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        self.http
            .post(&url)
            .headers(headers)
            .json(payload)
            .build()
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &self.api_key)))
    }

    /// Calls Google's unified Interactions API (`POST /v1beta/interactions`).
    pub async fn create_interaction(
        &self,
        payload: &CreateInteractionRequest,
    ) -> Result<String, ProviderError> {
        let request = self.build_interaction_request(payload)?;
        let api_key = self.api_key.clone();

        let response = self
            .http
            .execute(request)
            .await
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &api_key)))?;

        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &api_key)))?;

        if !status.is_success() {
            return Err(ProviderError::Transport(format!(
                "Gemini HTTP {status}: {}",
                sanitize_error(&body, &api_key)
            )));
        }

        parse_interaction_output_text(&body, &api_key)
    }

    pub fn models_endpoint_url(&self) -> String {
        format!("{}/models", self.base_url)
    }

    pub fn build_models_request(&self) -> Result<reqwest::Request, ProviderError> {
        let url = self.models_endpoint_url();
        let mut headers = HeaderMap::new();
        let key_val = HeaderValue::from_str(&self.api_key)
            .map_err(|_| ProviderError::Transport("invalid API key header value".to_string()))?;
        headers.insert(HeaderName::from_static(API_KEY_HEADER), key_val);

        self.http
            .get(&url)
            .headers(headers)
            .build()
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &self.api_key)))
    }

    /// Zero-token dry-ping verifying the Gemini API key against `/models`.
    pub async fn verify_key(&self) -> Result<Vec<String>, ProviderError> {
        let request = self.build_models_request()?;
        let api_key = self.api_key.clone();
        let response = self
            .http
            .execute(request)
            .await
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &api_key)))?;

        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &api_key)))?;

        if !status.is_success() {
            return Err(ProviderError::Transport(format!(
                "Gemini HTTP {status}: {}",
                sanitize_error(&body, &api_key)
            )));
        }

        parse_models_list_json(&body, &api_key)
    }

    pub async fn complete_with_image(
        &self,
        prompt: &str,
        jpeg_bytes: &[u8],
    ) -> Result<String, ProviderError> {
        let req = GenerateContentRequest {
            contents: vec![Content::user(vec![
                Part::text(prompt),
                Part::jpeg(jpeg_bytes),
            ])],
            system_instruction: None,
            generation_config: None,
        };

        let mut stream = self.stream_generate(&req).await?;
        let mut out = String::new();
        while let Some(chunk) = stream.next().await {
            out.push_str(&chunk?);
        }
        Ok(out)
    }
}

#[async_trait]
impl ModelProvider for GeminiClient {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gemini
    }

    async fn complete_line(&self, prompt: &str) -> Result<String, ProviderError> {
        let req = GenerateContentRequest {
            contents: vec![Content::user(vec![Part::text(prompt)])],
            system_instruction: None,
            generation_config: None,
        };

        let mut stream = self.stream_generate(&req).await?;
        let mut out = String::new();
        while let Some(chunk) = stream.next().await {
            out.push_str(&chunk?);
        }
        Ok(out.trim().to_string())
    }
}

struct SseLineStream<S> {
    inner: S,
    buffer: Vec<u8>,
    api_key: String,
    last_usage: std::sync::Arc<std::sync::Mutex<Option<GeminiUsage>>>,
    pending: std::collections::VecDeque<Result<String, ProviderError>>,
    finished: bool,
}

impl<S> SseLineStream<S> {
    fn new(
        inner: S,
        api_key: String,
        last_usage: std::sync::Arc<std::sync::Mutex<Option<GeminiUsage>>>,
    ) -> Self {
        Self {
            inner,
            buffer: Vec::new(),
            api_key,
            last_usage,
            pending: std::collections::VecDeque::new(),
            finished: false,
        }
    }

    fn feed_chunk(&mut self, chunk: &[u8]) {
        let mut tail = std::mem::take(&mut self.buffer);
        crate::feed_lines(&mut tail, chunk, |line| {
            match parse_gemini_sse_line_with_usage(line, &self.api_key) {
                Ok((Some(text), usage)) => {
                    if let Some(u) = usage
                        && let Ok(mut g) = self.last_usage.lock()
                    {
                        *g = Some(u);
                    }
                    if !text.is_empty() {
                        self.pending.push_back(Ok(text));
                    }
                }
                Ok((None, usage)) => {
                    if let Some(u) = usage
                        && let Ok(mut g) = self.last_usage.lock()
                    {
                        *g = Some(u);
                    }
                }
                Err(e) => {
                    self.pending.push_back(Err(e));
                    self.finished = true;
                    return false;
                }
            }
            !self.finished
        });
        self.buffer = tail;
    }
}

impl<S> Stream for SseLineStream<S>
where
    S: Stream<Item = Result<Bytes, reqwest::Error>> + Unpin,
{
    type Item = Result<String, ProviderError>;

    fn poll_next(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        use std::task::Poll;

        loop {
            if let Some(item) = self.pending.pop_front() {
                return Poll::Ready(Some(item));
            }
            if self.finished {
                return Poll::Ready(None);
            }

            match Pin::new(&mut self.inner).poll_next(cx) {
                Poll::Ready(Some(Ok(bytes))) => {
                    self.feed_chunk(&bytes);
                }
                Poll::Ready(Some(Err(e))) => {
                    let err_msg = sanitize_error(&e.to_string(), &self.api_key);
                    self.finished = true;
                    return Poll::Ready(Some(Err(ProviderError::Transport(err_msg))));
                }
                Poll::Ready(None) => {
                    if !self.buffer.is_empty() {
                        let mut tail = std::mem::take(&mut self.buffer);
                        if tail.last() == Some(&b'\r') {
                            tail.pop();
                        }
                        let line = String::from_utf8_lossy(&tail);
                        if !line.trim().is_empty() {
                            match parse_gemini_sse_line_with_usage(&line, &self.api_key) {
                                Ok((text, usage)) => {
                                    if let Some(u) = usage
                                        && let Ok(mut g) = self.last_usage.lock()
                                    {
                                        *g = Some(u);
                                    }
                                    if let Some(t) = text
                                        && !t.is_empty()
                                    {
                                        self.pending.push_back(Ok(t));
                                    }
                                }
                                Err(e) => {
                                    self.pending.push_back(Err(e));
                                }
                            }
                        }
                    }
                    self.finished = true;
                    if let Some(item) = self.pending.pop_front() {
                        return Poll::Ready(Some(item));
                    }
                    return Poll::Ready(None);
                }
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

pub fn parse_gemini_sse_line(line: &str, api_key: &str) -> Result<Option<String>, ProviderError> {
    parse_gemini_sse_line_with_usage(line, api_key).map(|(text, _)| text)
}

pub fn parse_gemini_sse_line_with_usage(
    line: &str,
    api_key: &str,
) -> Result<(Option<String>, Option<GeminiUsage>), ProviderError> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(':') {
        return Ok((None, None));
    }

    let Some(data) = trimmed.strip_prefix("data:") else {
        return Ok((None, None));
    };
    let json_str = data.trim();
    if json_str.is_empty() || json_str == "[DONE]" {
        return Ok((None, None));
    }

    let parsed: StreamGenerateContentResponse = serde_json::from_str(json_str)
        .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), api_key)))?;

    if let Some(err_val) = parsed.error {
        let msg = err_val
            .get("message")
            .and_then(|m| m.as_str())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| err_val.to_string());
        return Err(ProviderError::Transport(sanitize_error(&msg, api_key)));
    }

    let usage = parsed.usage_metadata.map(|u| GeminiUsage {
        prompt_tokens: u.prompt_token_count,
        candidates_tokens: u.candidates_token_count,
        cached_tokens: u.cached_content_token_count,
    });

    let mut combined = String::new();
    for candidate in parsed.candidates {
        if let Some(content) = candidate.content {
            for part in content.parts {
                if !part.thought
                    && let Some(text) = part.text
                {
                    combined.push_str(&text);
                }
            }
        }
    }

    let text = if combined.is_empty() {
        None
    } else {
        Some(combined)
    };
    Ok((text, usage))
}

/// Configuration for a Gemini Multimodal Live (`BidiGenerateContent`) session.
#[derive(Debug, Clone)]
pub struct LiveSetupConfig {
    pub model: String,
    pub system_instruction: Option<String>,
    pub response_modalities: Vec<String>,
    pub voice_name: Option<String>,
    pub tools: Vec<serde_json::Value>,
}

impl Default for LiveSetupConfig {
    fn default() -> Self {
        Self {
            model: format!("models/{DEFAULT_GEMINI_MODEL}"),
            system_instruction: None,
            response_modalities: vec!["TEXT".to_string()],
            voice_name: None,
            tools: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LiveContentPart {
    Text(String),
    AudioPcm { mime_type: String, data: Vec<u8> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveFunctionCall {
    pub id: Option<String>,
    pub name: String,
    pub args: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LiveServerEvent {
    SetupComplete,
    ServerContent {
        model_parts: Vec<LiveContentPart>,
        turn_complete: bool,
        interrupted: bool,
    },
    InputTranscription {
        text: String,
        finished: bool,
    },
    ToolCall {
        function_calls: Vec<LiveFunctionCall>,
    },
    ToolCallCancellation {
        ids: Vec<String>,
    },
    Unknown(serde_json::Value),
}

/// Builds the `BidiGenerateContent` initial `setup` JSON payload.
pub fn build_live_setup_message(config: &LiveSetupConfig) -> serde_json::Value {
    let mut gen_cfg = serde_json::Map::new();
    if !config.response_modalities.is_empty() {
        gen_cfg.insert(
            "responseModalities".to_string(),
            serde_json::json!(config.response_modalities),
        );
    }
    if let Some(voice) = &config.voice_name {
        gen_cfg.insert(
            "speechConfig".to_string(),
            serde_json::json!({
                "voiceConfig": {
                    "prebuiltVoiceConfig": {
                        "voiceName": voice
                    }
                }
            }),
        );
    }

    let mut setup = serde_json::Map::new();
    setup.insert("model".to_string(), serde_json::json!(config.model));
    if !gen_cfg.is_empty() {
        setup.insert(
            "generationConfig".to_string(),
            serde_json::Value::Object(gen_cfg),
        );
    }
    if let Some(sys) = &config.system_instruction {
        setup.insert(
            "systemInstruction".to_string(),
            serde_json::json!({
                "parts": [{ "text": sys }]
            }),
        );
    }
    if !config.tools.is_empty() {
        setup.insert("tools".to_string(), serde_json::json!(config.tools));
    }
    setup.insert("inputAudioTranscription".to_string(), serde_json::json!({}));

    serde_json::json!({ "setup": setup })
}

/// Builds a `realtimeInput` message for a PCM16 little-endian audio chunk.
pub fn build_pcm16_audio_message(pcm16_le: &[u8], sample_rate_hz: u32) -> serde_json::Value {
    serde_json::json!({
        "realtimeInput": {
            "mediaChunks": [{
                "mimeType": format!("audio/pcm;rate={sample_rate_hz}"),
                "data": BASE64.encode(pcm16_le),
            }]
        }
    })
}

/// Builds a `realtimeInput` message for a JPEG video/screen frame.
pub fn build_jpeg_frame_message(jpeg_bytes: &[u8]) -> serde_json::Value {
    serde_json::json!({
        "realtimeInput": {
            "mediaChunks": [{
                "mimeType": "image/jpeg",
                "data": BASE64.encode(jpeg_bytes),
            }]
        }
    })
}

/// Builds a `realtimeInput` message signaling end of the current audio stream.
pub fn build_audio_stream_end_message() -> serde_json::Value {
    serde_json::json!({
        "realtimeInput": {
            "audioStreamEnd": true
        }
    })
}

/// Parses a JSON text frame received from the Gemini Multimodal Live WebSocket
/// into one or more ordered `LiveServerEvent`s without dropping sibling fields.
pub fn parse_live_server_events(
    raw_json: &str,
    api_key: &str,
) -> Result<Vec<LiveServerEvent>, ProviderError> {
    let value: serde_json::Value = serde_json::from_str(raw_json)
        .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), api_key)))?;

    if value.get("setupComplete").is_some() {
        return Ok(vec![LiveServerEvent::SetupComplete]);
    }

    if let Some(sc) = value.get("serverContent") {
        let mut events = Vec::new();
        let turn_complete = sc
            .get("turnComplete")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let interrupted = sc
            .get("interrupted")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        if let Some(tr) = sc.get("inputTranscription")
            && let Some(text) = tr.get("text").and_then(|t| t.as_str())
        {
            let finished = tr
                .get("finished")
                .and_then(|f| f.as_bool())
                .unwrap_or(false)
                || turn_complete;
            events.push(LiveServerEvent::InputTranscription {
                text: text.to_string(),
                finished,
            });
        } else if let Some(tr) = sc.get("interimInputTranscription")
            && let Some(text) = tr.get("text").and_then(|t| t.as_str())
        {
            events.push(LiveServerEvent::InputTranscription {
                text: text.to_string(),
                finished: turn_complete,
            });
        }

        let mut model_parts = Vec::new();
        if let Some(parts) = sc
            .get("modelTurn")
            .and_then(|mt| mt.get("parts"))
            .and_then(|p| p.as_array())
        {
            for part in parts {
                if part
                    .get("thought")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    continue;
                }
                if let Some(text) = part.get("text").and_then(|t| t.as_str()) {
                    model_parts.push(LiveContentPart::Text(text.to_string()));
                } else if let Some(inline) = part.get("inlineData") {
                    let mime_type = inline
                        .get("mimeType")
                        .and_then(|m| m.as_str())
                        .unwrap_or("audio/pcm")
                        .to_string();
                    if let Some(b64) = inline.get("data").and_then(|d| d.as_str()) {
                        let decoded = BASE64.decode(b64).map_err(|e| {
                            ProviderError::Transport(sanitize_error(&e.to_string(), api_key))
                        })?;
                        model_parts.push(LiveContentPart::AudioPcm {
                            mime_type,
                            data: decoded,
                        });
                    }
                }
            }
        }

        if interrupted || !model_parts.is_empty() || events.is_empty() {
            events.push(LiveServerEvent::ServerContent {
                model_parts,
                turn_complete,
                interrupted,
            });
        }

        return Ok(events);
    }

    if let Some(tc) = value.get("toolCall") {
        let mut function_calls = Vec::new();
        if let Some(calls) = tc.get("functionCalls").and_then(|c| c.as_array()) {
            for call in calls {
                let Some(name) = call
                    .get("name")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                else {
                    continue;
                };
                let id = call.get("id").and_then(|v| v.as_str()).map(String::from);
                let args = call.get("args").cloned().unwrap_or(serde_json::Value::Null);
                function_calls.push(LiveFunctionCall {
                    id,
                    name: name.to_string(),
                    args,
                });
            }
        }
        return Ok(vec![LiveServerEvent::ToolCall { function_calls }]);
    }

    if let Some(cancel) = value.get("toolCallCancellation") {
        let ids = cancel
            .get("ids")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        return Ok(vec![LiveServerEvent::ToolCallCancellation { ids }]);
    }

    Ok(vec![LiveServerEvent::Unknown(value)])
}

/// Parses a JSON text frame received from the Gemini Multimodal Live WebSocket.
pub fn parse_live_server_event(
    raw_json: &str,
    api_key: &str,
) -> Result<LiveServerEvent, ProviderError> {
    let mut events = parse_live_server_events(raw_json, api_key)?;
    if events.len() > 1
        && let Some(idx) = events.iter().position(|ev| {
            matches!(
                ev,
                LiveServerEvent::ServerContent {
                    interrupted: true,
                    ..
                }
            ) || matches!(
                ev,
                LiveServerEvent::ServerContent { model_parts, .. } if !model_parts.is_empty()
            )
        })
    {
        return Ok(events.swap_remove(idx));
    }
    Ok(events
        .into_iter()
        .next()
        .unwrap_or(LiveServerEvent::Unknown(serde_json::Value::Null)))
}

/// WebSocket client for Gemini Multimodal Live (`BidiGenerateContent`).
pub struct GeminiLiveClient {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    api_key: String,
}

impl GeminiLiveClient {
    pub async fn connect(
        api_key: impl Into<String>,
        config: &LiveSetupConfig,
    ) -> Result<Self, ProviderError> {
        Self::connect_with_url(GEMINI_LIVE_WS_URL, api_key, config).await
    }

    pub async fn connect_with_url(
        ws_url: &str,
        api_key: impl Into<String>,
        config: &LiveSetupConfig,
    ) -> Result<Self, ProviderError> {
        let api_key = api_key.into();
        if api_key.trim().is_empty() {
            return Err(ProviderError::MissingKey("Google Gemini".to_string()));
        }

        let mut request = ws_url
            .into_client_request()
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &api_key)))?;

        let header_val = HeaderValue::from_str(&api_key)
            .map_err(|_| ProviderError::Transport("invalid API key header value".to_string()))?;
        request
            .headers_mut()
            .insert(HeaderName::from_static(API_KEY_HEADER), header_val);

        let (ws, _) = tokio::time::timeout(Duration::from_secs(15), connect_async(request))
            .await
            .map_err(|_| {
                ProviderError::Transport("Gemini Live WebSocket connection timed out".to_string())
            })?
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &api_key)))?;

        let mut client = Self { ws, api_key };
        let setup_msg = build_live_setup_message(config);
        client.send_json(&setup_msg).await?;
        Ok(client)
    }

    async fn send_json(&mut self, value: &serde_json::Value) -> Result<(), ProviderError> {
        let text = serde_json::to_string(value)
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &self.api_key)))?;
        self.ws
            .send(Message::Text(text.into()))
            .await
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &self.api_key)))
    }

    pub async fn send_pcm16_audio(
        &mut self,
        pcm16_le: &[u8],
        sample_rate_hz: u32,
    ) -> Result<(), ProviderError> {
        let msg = build_pcm16_audio_message(pcm16_le, sample_rate_hz);
        self.send_json(&msg).await
    }

    pub async fn send_jpeg_frame(&mut self, jpeg_bytes: &[u8]) -> Result<(), ProviderError> {
        let msg = build_jpeg_frame_message(jpeg_bytes);
        self.send_json(&msg).await
    }

    pub async fn send_text(&mut self, text: &str) -> Result<(), ProviderError> {
        let msg = serde_json::json!({
            "clientContent": {
                "turns": [{
                    "role": "user",
                    "parts": [{ "text": text }]
                }],
                "turnComplete": true
            }
        });
        self.send_json(&msg).await
    }

    pub async fn send_tool_response(
        &mut self,
        function_responses: Vec<serde_json::Value>,
    ) -> Result<(), ProviderError> {
        let msg = serde_json::json!({
            "toolResponse": {
                "functionResponses": function_responses
            }
        });
        self.send_json(&msg).await
    }

    pub async fn next_event(&mut self) -> Result<Option<LiveServerEvent>, ProviderError> {
        while let Some(frame) = self.ws.next().await {
            let msg = frame.map_err(|e| {
                ProviderError::Transport(sanitize_error(&e.to_string(), &self.api_key))
            })?;
            match msg {
                Message::Text(text) => {
                    return parse_live_server_event(text.as_ref(), &self.api_key).map(Some);
                }
                Message::Binary(bin) => {
                    let text = std::str::from_utf8(bin.as_ref()).map_err(|e| {
                        ProviderError::Transport(sanitize_error(&e.to_string(), &self.api_key))
                    })?;
                    return parse_live_server_event(text, &self.api_key).map(Some);
                }
                Message::Ping(payload) => {
                    self.ws.send(Message::Pong(payload)).await.map_err(|e| {
                        ProviderError::Transport(sanitize_error(&e.to_string(), &self.api_key))
                    })?;
                }
                Message::Close(_) => return Ok(None),
                _ => {}
            }
        }
        Ok(None)
    }

    pub async fn close(&mut self) -> Result<(), ProviderError> {
        self.ws
            .close(None)
            .await
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &self.api_key)))
    }
}

/// Converts signed 16-bit PCM samples into little-endian bytes for Gemini Live.
pub fn pcm16_i16_to_le_bytes(pcm16: &[i16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(pcm16.len() * 2);
    for sample in pcm16 {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

fn format_live_model_name(model: &str) -> String {
    let trimmed = model.trim();
    if trimmed.is_empty() {
        format!("models/{DEFAULT_GEMINI_MODEL}")
    } else if trimmed.starts_with("models/") {
        trimmed.to_string()
    } else {
        format!("models/{trimmed}")
    }
}

fn is_critical_live_event(ev: &Result<LiveServerEvent, String>) -> bool {
    match ev {
        Err(_) => true,
        Ok(LiveServerEvent::SetupComplete)
        | Ok(LiveServerEvent::ToolCall { .. })
        | Ok(LiveServerEvent::ToolCallCancellation { .. }) => true,
        Ok(LiveServerEvent::InputTranscription { finished: true, .. }) => true,
        Ok(LiveServerEvent::ServerContent {
            turn_complete,
            interrupted,
            ..
        }) => *turn_complete || *interrupted,
        _ => false,
    }
}

async fn forward_live_event(
    in_tx: &tokio::sync::mpsc::Sender<Result<LiveServerEvent, String>>,
    ev: Result<LiveServerEvent, String>,
) -> bool {
    let critical = is_critical_live_event(&ev);
    match in_tx.try_send(ev) {
        Ok(()) => true,
        Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => false,
        Err(tokio::sync::mpsc::error::TrySendError::Full(ev)) => {
            if critical {
                tracing::warn!(
                    "Gemini Live inbound channel full; awaiting delivery of critical event"
                );
                in_tx.send(ev).await.is_ok()
            } else {
                tracing::warn!("Gemini Live inbound channel full; dropping non-critical event");
                true
            }
        }
    }
}

/// Full-duplex WebSocket session for Gemini Multimodal Live (`BidiGenerateContent`).
///
/// Decouples outbound audio/frame writes from inbound server event reads via a
/// background `tokio::select!` task so callers can stream PCM16/JPEG frames while
/// concurrently receiving `LiveServerEvent`s (including barge-in `interrupted` flags).
pub struct GeminiLiveSession {
    out_tx: tokio::sync::mpsc::Sender<serde_json::Value>,
    in_rx: tokio::sync::mpsc::Receiver<Result<LiveServerEvent, String>>,
}

impl GeminiLiveSession {
    pub fn is_closed(&self) -> bool {
        self.out_tx.is_closed() || self.in_rx.is_closed()
    }

    pub async fn connect(
        api_key: impl Into<String>,
        model: impl Into<String>,
    ) -> Result<Self, String> {
        let model_str = model.into();
        let config = LiveSetupConfig {
            model: format_live_model_name(&model_str),
            ..Default::default()
        };
        Self::connect_with_url(GEMINI_LIVE_WS_URL, api_key, &config).await
    }

    pub async fn connect_with_url(
        ws_url: &str,
        api_key: impl Into<String>,
        config: &LiveSetupConfig,
    ) -> Result<Self, String> {
        let client = GeminiLiveClient::connect_with_url(ws_url, api_key, config)
            .await
            .map_err(|e| e.to_string())?;
        let GeminiLiveClient { mut ws, api_key } = client;

        let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<serde_json::Value>(64);
        let (in_tx, in_rx) = tokio::sync::mpsc::channel::<Result<LiveServerEvent, String>>(64);

        tokio::spawn(async move {
            let mut activity = tokio::time::Instant::now();
            let mut heartbeat = tokio::time::interval(std::time::Duration::from_secs(15));
            heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            heartbeat.tick().await;
            loop {
                tokio::select! {
                    _ = heartbeat.tick() => {
                        if activity.elapsed().as_secs() >= 90 || in_tx.is_closed() {
                            break;
                        }
                        if !matches!(tokio::time::timeout(std::time::Duration::from_secs(3),
                            ws.send(Message::Ping(Default::default()))).await, Ok(Ok(()))) {
                            break;
                        }
                    }
                    maybe_out = out_rx.recv() => {
                        match maybe_out {
                            Some(msg) => {
                                activity = tokio::time::Instant::now();
                                let text = match serde_json::to_string(&msg) {
                                    Ok(t) => t,
                                    Err(e) => {
                                        let _ = in_tx.try_send(Err(sanitize_error(&e.to_string(), &api_key)));
                                        break;
                                    }
                                };
                                if let Err(e) = ws.send(Message::Text(text.into())).await {
                                    let _ = in_tx.try_send(Err(sanitize_error(&e.to_string(), &api_key)));
                                    break;
                                }
                            }
                            None => {
                                let _ = ws.close(None).await;
                                break;
                            }
                        }
                    }
                    maybe_in = ws.next() => {
                        match maybe_in {
                            Some(Ok(Message::Text(text))) => {
                                match parse_live_server_events(text.as_ref(), &api_key) {
                                    Ok(events) => {
                                        let mut closed = false;
                                        for ev in events {
                                            if !forward_live_event(&in_tx, Ok(ev)).await {
                                                closed = true;
                                                break;
                                            }
                                        }
                                        if closed {
                                            break;
                                        }
                                    }
                                    Err(e) => {
                                        if !forward_live_event(&in_tx, Err(e.to_string())).await {
                                            break;
                                        }
                                    }
                                }
                            }
                            Some(Ok(Message::Binary(bin))) => {
                                let parsed = std::str::from_utf8(bin.as_ref())
                                    .map_err(|e| {
                                        ProviderError::Transport(sanitize_error(&e.to_string(), &api_key))
                                            .to_string()
                                    })
                                    .and_then(|t| {
                                        parse_live_server_events(t, &api_key)
                                            .map_err(|e| e.to_string())
                                    });
                                match parsed {
                                    Ok(events) => {
                                        let mut closed = false;
                                        for ev in events {
                                            if !forward_live_event(&in_tx, Ok(ev)).await {
                                                closed = true;
                                                break;
                                            }
                                        }
                                        if closed {
                                            break;
                                        }
                                    }
                                    Err(e) => {
                                        if !forward_live_event(&in_tx, Err(e)).await {
                                            break;
                                        }
                                    }
                                }
                            }
                            Some(Ok(Message::Ping(payload))) => {
                                if let Err(e) = ws.send(Message::Pong(payload)).await {
                                    let _ = in_tx.try_send(Err(sanitize_error(&e.to_string(), &api_key)));
                                    break;
                                }
                            }
                            Some(Ok(Message::Close(frame))) => {
                                if let Some(cf) = frame {
                                    let reason = sanitize_error(cf.reason.as_ref(), &api_key);
                                    tracing::warn!(
                                        code = ?cf.code,
                                        reason = %reason,
                                        "Gemini Live WebSocket closed by server"
                                    );
                                    if cf.code
                                        != tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode::Normal
                                    {
                                        let _ = in_tx.try_send(Err(format!(
                                            "Gemini Live WebSocket closed ({:?}): {}",
                                            cf.code, reason
                                        )));
                                    }
                                } else {
                                    tracing::warn!(
                                        "Gemini Live WebSocket closed by server without close frame"
                                    );
                                }
                                break;
                            }
                            None => break,
                            Some(Ok(_)) => {}
                            Some(Err(e)) => {
                                let _ = in_tx.try_send(Err(sanitize_error(&e.to_string(), &api_key)));
                                break;
                            }
                        }
                    }
                }
            }
        });

        Ok(Self { out_tx, in_rx })
    }

    pub async fn send_audio_pcm16(&mut self, pcm16: &[i16]) -> Result<(), String> {
        let bytes = pcm16_i16_to_le_bytes(pcm16);
        let msg = build_pcm16_audio_message(&bytes, 16_000);
        self.out_tx
            .send(msg)
            .await
            .map_err(|_| "live session closed".to_string())
    }

    pub async fn send_audio_stream_end(&mut self) -> Result<(), String> {
        let msg = build_audio_stream_end_message();
        self.out_tx
            .send(msg)
            .await
            .map_err(|_| "live session closed".to_string())
    }

    pub async fn send_jpeg_frame(&mut self, jpeg: &[u8]) -> Result<(), String> {
        let msg = build_jpeg_frame_message(jpeg);
        self.out_tx
            .send(msg)
            .await
            .map_err(|_| "live session closed".to_string())
    }

    pub async fn send_text(&mut self, text: &str) -> Result<(), String> {
        let msg = serde_json::json!({
            "clientContent": {
                "turns": [{
                    "role": "user",
                    "parts": [{ "text": text }]
                }],
                "turnComplete": true
            }
        });
        self.out_tx
            .send(msg)
            .await
            .map_err(|_| "live session closed".to_string())
    }

    pub async fn send_tool_response(
        &mut self,
        function_responses: Vec<serde_json::Value>,
    ) -> Result<(), String> {
        let msg = serde_json::json!({
            "toolResponse": {
                "functionResponses": function_responses
            }
        });
        self.out_tx
            .send(msg)
            .await
            .map_err(|_| "live session closed".to_string())
    }

    /// Drains any stale inbound events currently buffered in `in_rx`.
    /// Returns the number of discarded events.
    pub fn drain_pending_events(&mut self) -> usize {
        let mut drained = 0;
        while self.in_rx.try_recv().is_ok() {
            drained += 1;
        }
        drained
    }

    pub async fn next_event(&mut self) -> Option<Result<LiveServerEvent, String>> {
        self.in_rx.recv().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_text_and_jpeg_inline_data_payload() {
        let req = GenerateContentRequest {
            contents: vec![Content::user(vec![
                Part::text("Describe this screen"),
                Part::jpeg(&[0xFF, 0xD8, 0xFF, 0xE0]),
            ])],
            system_instruction: Some(Content::system("Be concise.")),
            generation_config: Some(GenerationConfig {
                thinking_config: None,
                temperature: Some(0.2),
                max_output_tokens: Some(256),
            }),
        };

        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(json["contents"][0]["role"], "user");
        assert_eq!(
            json["contents"][0]["parts"][0]["text"],
            "Describe this screen"
        );
        assert_eq!(
            json["contents"][0]["parts"][1]["inlineData"]["mimeType"],
            "image/jpeg"
        );
        assert_eq!(
            json["contents"][0]["parts"][1]["inlineData"]["data"],
            BASE64.encode([0xFF, 0xD8, 0xFF, 0xE0])
        );
        assert_eq!(json["systemInstruction"]["parts"][0]["text"], "Be concise.");
        assert_eq!(json["generationConfig"]["maxOutputTokens"], 256);
    }

    #[test]
    fn uses_x_goog_api_key_header_and_never_query_param() {
        let secret = "AIzaSyTestSecretKey1234567890abcd";
        let client = GeminiClient::new(secret, DEFAULT_GEMINI_MODEL).unwrap();
        let req = GenerateContentRequest {
            contents: vec![Content::user(vec![Part::text("hello")])],
            system_instruction: None,
            generation_config: None,
        };

        let built = client.build_stream_request(&req).unwrap();
        let url_str = built.url().as_str();
        assert!(url_str.ends_with("/models/gemini-3.5-flash-lite:streamGenerateContent?alt=sse"));
        assert!(!url_str.contains(secret));
        assert!(!url_str.contains("key="));

        let header = built
            .headers()
            .get("x-goog-api-key")
            .expect("x-goog-api-key header must be present");
        assert_eq!(header.to_str().unwrap(), secret);
    }

    #[test]
    fn builds_live_setup_json_and_media_chunks() {
        let cfg = LiveSetupConfig {
            model: "models/gemini-2.5-flash-native-audio-preview-12-2025".to_string(),
            system_instruction: Some("Assist the user on Windows.".to_string()),
            response_modalities: vec!["TEXT".to_string()],
            voice_name: Some("Aoede".to_string()),
            tools: vec![serde_json::json!({ "functionDeclarations": [] })],
        };

        let setup = build_live_setup_message(&cfg);
        assert_eq!(
            setup["setup"]["model"],
            "models/gemini-2.5-flash-native-audio-preview-12-2025"
        );
        assert_eq!(
            setup["setup"]["generationConfig"]["responseModalities"][0],
            "TEXT"
        );
        assert_eq!(
            setup["setup"]["generationConfig"]["speechConfig"]["voiceConfig"]["prebuiltVoiceConfig"]
                ["voiceName"],
            "Aoede"
        );
        assert_eq!(
            setup["setup"]["systemInstruction"]["parts"][0]["text"],
            "Assist the user on Windows."
        );

        let audio = build_pcm16_audio_message(&[1, 2, 3, 4], 16000);
        assert_eq!(
            audio["realtimeInput"]["mediaChunks"][0]["mimeType"],
            "audio/pcm;rate=16000"
        );
        assert_eq!(
            audio["realtimeInput"]["mediaChunks"][0]["data"],
            BASE64.encode([1, 2, 3, 4])
        );

        let jpeg = build_jpeg_frame_message(&[0xFF, 0xD8]);
        assert_eq!(
            jpeg["realtimeInput"]["mediaChunks"][0]["mimeType"],
            "image/jpeg"
        );
    }

    #[test]
    fn parses_live_server_events_including_barge_in_and_tool_call() {
        let setup_ack = parse_live_server_event(r#"{"setupComplete":{}}"#, "k").unwrap();
        assert_eq!(setup_ack, LiveServerEvent::SetupComplete);

        let interrupted_json = r#"{
            "serverContent": {
                "interrupted": true,
                "turnComplete": false,
                "modelTurn": {
                    "parts": [{"text": "Hold on"}]
                }
            }
        }"#;
        let ev = parse_live_server_event(interrupted_json, "k").unwrap();
        assert_eq!(
            ev,
            LiveServerEvent::ServerContent {
                model_parts: vec![LiveContentPart::Text("Hold on".to_string())],
                turn_complete: false,
                interrupted: true,
            }
        );

        let tool_json = r#"{
            "toolCall": {
                "functionCalls": [{
                    "id": "call_1",
                    "name": "click_ui",
                    "args": {"x": 100, "y": 200}
                }]
            }
        }"#;
        let tool_ev = parse_live_server_event(tool_json, "k").unwrap();
        assert_eq!(
            tool_ev,
            LiveServerEvent::ToolCall {
                function_calls: vec![LiveFunctionCall {
                    id: Some("call_1".to_string()),
                    name: "click_ui".to_string(),
                    args: serde_json::json!({"x": 100, "y": 200}),
                }]
            }
        );
    }

    #[test]
    fn sanitizes_api_keys_from_errors() {
        let secret = "AIzaSySecretValue9999999999999999";
        let raw = format!(
            "request failed for url https://example.com?key=otherSecret123&alt=sse with x-goog-api-key: {secret} and raw {secret}"
        );
        let clean = sanitize_error(&raw, secret);
        assert!(!clean.contains(secret));
        assert!(!clean.contains("otherSecret123"));
        assert!(clean.contains("key=[REDACTED]"));
        assert!(clean.contains("x-goog-api-key: [REDACTED]"));
    }

    #[test]
    fn parses_gemini_sse_data_line() {
        let line =
            r#"data: {"candidates":[{"content":{"parts":[{"text":"Hello "},{"text":"world"}]}}]}"#;
        let parsed = parse_gemini_sse_line(line, "k").unwrap();
        assert_eq!(parsed, Some("Hello world".to_string()));
    }

    #[test]
    fn builds_models_verify_request_with_header_only() {
        let client = GeminiClient::new("AIzaSyVerifyTestKey1234567890", DEFAULT_GEMINI_MODEL)
            .expect("client");
        let req = client.build_models_request().expect("models request");
        assert_eq!(
            req.url().as_str(),
            "https://generativelanguage.googleapis.com/v1beta/models"
        );
        assert_eq!(
            req.headers().get("x-goog-api-key").unwrap(),
            "AIzaSyVerifyTestKey1234567890"
        );
    }

    #[test]
    fn parses_models_list_json_names() {
        let body = r#"{"models":[{"name":"models/gemini-3.5-flash-lite"},{"name":"models/gemini-4-hydrogen"}]}"#;
        let models = parse_models_list_json(body, "k").unwrap();
        assert_eq!(models, vec!["gemini-3.5-flash-lite", "gemini-4-hydrogen"]);
    }

    #[test]
    fn builds_interactions_api_request_and_parses_output() {
        let secret = "AIzaSyTestSecretKey1234567890abcd";
        let client = GeminiClient::new(secret, DEFAULT_GEMINI_MODEL).unwrap();
        let req = CreateInteractionRequest {
            model: DEFAULT_GEMINI_MODEL.to_string(),
            input: vec![InteractionInput::text("Open YouTube")],
            system_instruction: Some("Return one DSL line.".to_string()),
            store: Some(false),
            generation_config: Some(InteractionGenerationConfig {
                thinking_level: Some("minimal".to_string()),
                max_output_tokens: Some(128),
            }),
        };

        let built = client.build_interaction_request(&req).unwrap();
        assert_eq!(
            built.url().as_str(),
            "https://generativelanguage.googleapis.com/v1beta/interactions"
        );
        assert_eq!(built.headers().get("x-goog-api-key").unwrap(), secret);

        let sample_resp =
            r#"{"id":"int_123","outputs":[{"type":"text","text":"invoke \"YouTube\""}]}"#;
        let text = parse_interaction_output_text(sample_resp, secret).unwrap();
        assert_eq!(text, "invoke \"YouTube\"");
    }

    #[test]
    fn encodes_i16_pcm16_samples_to_little_endian_live_chunk() {
        let samples: [i16; 3] = [0x0102, -1, 0];
        let le_bytes = pcm16_i16_to_le_bytes(&samples);
        assert_eq!(le_bytes, vec![0x02, 0x01, 0xFF, 0xFF, 0x00, 0x00]);

        let msg = build_pcm16_audio_message(&le_bytes, 16_000);
        assert_eq!(
            msg["realtimeInput"]["mediaChunks"][0]["mimeType"],
            "audio/pcm;rate=16000"
        );
        assert_eq!(
            msg["realtimeInput"]["mediaChunks"][0]["data"],
            BASE64.encode(&le_bytes)
        );
    }

    #[test]
    fn normalizes_live_model_names() {
        assert_eq!(
            format_live_model_name("gemini-2.5-flash-native-audio-preview-12-2025"),
            "models/gemini-2.5-flash-native-audio-preview-12-2025"
        );
        assert_eq!(
            format_live_model_name("models/gemini-3.5-flash-lite"),
            "models/gemini-3.5-flash-lite"
        );
        assert_eq!(
            format_live_model_name("  "),
            format!("models/{DEFAULT_GEMINI_MODEL}")
        );
    }

    #[test]
    fn supported_models_include_live_presets_and_keep_rest_default() {
        assert_eq!(DEFAULT_GEMINI_MODEL, "gemini-3.5-flash-lite");
        assert!(SUPPORTED_GEMINI_MODELS.contains(&"gemini-4-live"));
        assert!(SUPPORTED_GEMINI_MODELS.contains(&"gemini-live-duplex-1"));
    }

    #[test]
    fn input_transcription_defaults_finished_to_false() {
        let json = r#"{
            "serverContent": {
                "inputTranscription": {
                    "text": "hello wor"
                }
            }
        }"#;
        let ev = parse_live_server_event(json, "k").unwrap();
        assert_eq!(
            ev,
            LiveServerEvent::InputTranscription {
                text: "hello wor".to_string(),
                finished: false,
            }
        );

        let finished_json = r#"{
            "serverContent": {
                "inputTranscription": {
                    "text": "hello world",
                    "finished": true
                }
            }
        }"#;
        let ev_done = parse_live_server_event(finished_json, "k").unwrap();
        assert_eq!(
            ev_done,
            LiveServerEvent::InputTranscription {
                text: "hello world".to_string(),
                finished: true,
            }
        );
    }

    #[test]
    fn live_model_turn_skips_thought_parts() {
        let json = r#"{
            "serverContent": {
                "modelTurn": {
                    "parts": [
                        {"text": "internal thought", "thought": true},
                        {"text": "visible reply"}
                    ]
                }
            }
        }"#;
        let ev = parse_live_server_event(json, "k").unwrap();
        assert_eq!(
            ev,
            LiveServerEvent::ServerContent {
                model_parts: vec![LiveContentPart::Text("visible reply".to_string())],
                turn_complete: false,
                interrupted: false,
            }
        );
    }

    #[test]
    fn live_tool_call_skips_entries_with_missing_or_blank_name() {
        let json = r#"{
            "toolCall": {
                "functionCalls": [
                    {"id": "bad_1", "args": {"x": 1}},
                    {"id": "bad_2", "name": "   ", "args": {"x": 2}},
                    {"id": "good_1", "name": "click_ui", "args": {"x": 10, "y": 20}}
                ]
            }
        }"#;
        let ev = parse_live_server_event(json, "k").unwrap();
        assert_eq!(
            ev,
            LiveServerEvent::ToolCall {
                function_calls: vec![LiveFunctionCall {
                    id: Some("good_1".to_string()),
                    name: "click_ui".to_string(),
                    args: serde_json::json!({"x": 10, "y": 20}),
                }]
            }
        );
    }

    #[tokio::test]
    async fn live_session_rejects_empty_api_key() {
        let res = GeminiLiveSession::connect("   ", DEFAULT_GEMINI_MODEL).await;
        assert!(res.is_err());
    }

    #[test]
    fn default_live_setup_uses_text_response_modality() {
        let cfg = LiveSetupConfig::default();
        assert_eq!(cfg.response_modalities, vec!["TEXT".to_string()]);
        let setup = build_live_setup_message(&cfg);
        assert_eq!(
            setup["setup"]["generationConfig"]["responseModalities"][0],
            "TEXT"
        );
    }

    #[test]
    fn build_audio_stream_end_message_matches_protocol() {
        let msg = build_audio_stream_end_message();
        assert_eq!(msg["realtimeInput"]["audioStreamEnd"], true);
    }

    #[test]
    fn parse_live_server_events_preserves_siblings_with_input_transcription() {
        let json = r#"{
            "serverContent": {
                "inputTranscription": {
                    "text": "stop that",
                    "finished": true
                },
                "interrupted": true,
                "modelTurn": {
                    "parts": [{"text": "Okay"}]
                }
            }
        }"#;
        let events = parse_live_server_events(json, "k").unwrap();
        assert_eq!(
            events,
            vec![
                LiveServerEvent::InputTranscription {
                    text: "stop that".to_string(),
                    finished: true,
                },
                LiveServerEvent::ServerContent {
                    model_parts: vec![LiveContentPart::Text("Okay".to_string())],
                    turn_complete: false,
                    interrupted: true,
                },
            ]
        );

        let single = parse_live_server_event(json, "k").unwrap();
        assert_eq!(
            single,
            LiveServerEvent::ServerContent {
                model_parts: vec![LiveContentPart::Text("Okay".to_string())],
                turn_complete: false,
                interrupted: true,
            }
        );
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateInteractionRequest {
    pub model: String,
    pub input: Vec<InteractionInput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_instruction: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation_config: Option<InteractionGenerationConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InteractionInput {
    Text { text: String },
    Image { data: String, mime_type: String },
    Audio { data: String, mime_type: String },
}

impl InteractionInput {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    pub fn jpeg(bytes: &[u8]) -> Self {
        Self::Image {
            data: BASE64.encode(bytes),
            mime_type: "image/jpeg".to_string(),
        }
    }

    pub fn wav(bytes: &[u8]) -> Self {
        Self::Audio {
            data: BASE64.encode(bytes),
            mime_type: "audio/wav".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InteractionGenerationConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct InteractionResponse {
    #[serde(default)]
    outputs: Vec<InteractionOutput>,
}

#[derive(Debug, Deserialize)]
struct InteractionOutput {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    text: Option<String>,
}

pub fn parse_interaction_output_text(body: &str, api_key: &str) -> Result<String, ProviderError> {
    let parsed: InteractionResponse = serde_json::from_str(body)
        .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), api_key)))?;
    let text = parsed
        .outputs
        .into_iter()
        .filter(|o| o.kind.is_empty() || o.kind == "text" || o.kind == "model_output")
        .filter_map(|o| o.text)
        .collect::<Vec<_>>()
        .join("");
    Ok(text)
}

#[derive(Debug, Deserialize)]
struct ModelsListResponse {
    #[serde(default)]
    models: Vec<ModelEntry>,
}

#[derive(Debug, Deserialize)]
struct ModelEntry {
    name: String,
}

pub fn parse_models_list_json(body: &str, api_key: &str) -> Result<Vec<String>, ProviderError> {
    let parsed: ModelsListResponse = serde_json::from_str(body)
        .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), api_key)))?;
    Ok(parsed
        .models
        .into_iter()
        .map(|m| m.name.trim_start_matches("models/").to_string())
        .collect())
}

#[cfg(test)]
mod thought_filter_tests {
    use super::*;

    #[test]
    fn parse_gemini_sse_line_skips_thought_parts() {
        let line = r#"data: {"candidates":[{"content":{"parts":[{"text":"internal reasoning","thought":true},{"text":"click #42"}]}}]}"#;
        let out = parse_gemini_sse_line(line, "test-key").expect("valid sse");
        assert_eq!(out.as_deref(), Some("click #42"));

        let thought_only = r#"data: {"candidates":[{"content":{"parts":[{"text":"thinking only","thought":true}]}}]}"#;
        let out_empty = parse_gemini_sse_line(thought_only, "test-key").expect("valid sse");
        assert_eq!(out_empty, None);
    }

    #[test]
    fn parse_gemini_sse_line_with_usage_extracts_metadata() {
        let line = r#"data: {"candidates":[{"content":{"parts":[{"text":"done \"ok\""}]}}],"usageMetadata":{"promptTokenCount":1420,"candidatesTokenCount":12,"cachedContentTokenCount":800}}"#;
        let (text, usage) =
            parse_gemini_sse_line_with_usage(line, "test-key").expect("valid sse with usage");
        assert_eq!(text.as_deref(), Some("done \"ok\""));
        assert_eq!(
            usage,
            Some(GeminiUsage {
                prompt_tokens: 1420,
                candidates_tokens: 12,
                cached_tokens: 800,
            })
        );
    }
}
