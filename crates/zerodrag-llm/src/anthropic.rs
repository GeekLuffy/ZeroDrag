use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use async_trait::async_trait;
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use bytes::Bytes;
use futures_util::{Stream, StreamExt};
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};

use crate::{ModelProvider, ProviderError, ProviderKind};

pub const DEFAULT_ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com/v1";
pub const DEFAULT_ANTHROPIC_MODEL: &str = "claude-3-5-sonnet-20241022";
pub const ANTHROPIC_VERSION: &str = "2023-06-01";
pub const COMPUTER_USE_BETA: &str = "computer-2024-10-22";

const API_KEY_HEADER: &str = "x-api-key";
const VERSION_HEADER: &str = "anthropic-version";
const BETA_HEADER: &str = "anthropic-beta";
const DEFAULT_MAX_TOKENS: u32 = 512;

/// Redacts Anthropic API keys (`sk-ant-...`) and `x-api-key` header fragments from error messages.
pub fn sanitize_error(message: &str, api_key: &str) -> String {
    let mut sanitized = message.to_string();

    if !api_key.trim().is_empty() {
        sanitized = sanitized.replace(api_key, "[REDACTED]");
    }

    sanitized = redact_header_value(&sanitized, API_KEY_HEADER);
    sanitized = redact_anthropic_key_prefix(&sanitized);
    sanitized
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

fn redact_anthropic_key_prefix(input: &str) -> String {
    const PREFIX: &str = "sk-ant-";
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(idx) = rest.find(PREFIX) {
        let (before, candidate) = rest.split_at(idx);
        let token_len = candidate
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
            .count();

        if token_len > PREFIX.len() {
            out.push_str(before);
            out.push_str("[REDACTED]");
            rest = &candidate[token_len..];
        } else {
            out.push_str(before);
            out.push_str(PREFIX);
            rest = &candidate[PREFIX.len()..];
        }
    }

    out.push_str(rest);
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MessagesRequest {
    pub model: String,
    pub max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    pub messages: Vec<AnthropicMessage>,
    pub stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<serde_json::Value>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AnthropicMessage {
    pub role: String,
    pub content: Vec<ContentBlock>,
}

impl AnthropicMessage {
    pub fn user(content: Vec<ContentBlock>) -> Self {
        Self {
            role: "user".to_string(),
            content,
        }
    }

    pub fn assistant(content: Vec<ContentBlock>) -> Self {
        Self {
            role: "assistant".to_string(),
            content,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text { text: String },
    Image { source: ImageSource },
}

impl ContentBlock {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    pub fn jpeg(jpeg_bytes: &[u8]) -> Self {
        Self::Image {
            source: ImageSource {
                source_type: "base64".to_string(),
                media_type: "image/jpeg".to_string(),
                data: BASE64.encode(jpeg_bytes),
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImageSource {
    #[serde(rename = "type")]
    pub source_type: String,
    pub media_type: String,
    pub data: String,
}

pub type TextStream = Pin<Box<dyn Stream<Item = Result<String, ProviderError>> + Send>>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AnthropicUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_input_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnthropicSseEvent {
    TextDelta(String),
    MessageStop,
    Ignore,
}

#[derive(Debug, Deserialize)]
struct StreamEventPayload {
    #[serde(rename = "type")]
    event_type: String,
    delta: Option<StreamDelta>,
    message: Option<StreamMessageStart>,
    usage: Option<StreamUsagePayload>,
    error: Option<StreamErrorDetail>,
}

#[derive(Debug, Deserialize)]
struct StreamMessageStart {
    usage: Option<StreamUsagePayload>,
}

#[derive(Debug, Deserialize)]
struct StreamUsagePayload {
    #[serde(default)]
    input_tokens: Option<u64>,
    #[serde(default)]
    output_tokens: Option<u64>,
    #[serde(default)]
    cache_read_input_tokens: Option<u64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct AnthropicUsageUpdate {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
}

fn merge_anthropic_usage(slot: &Arc<Mutex<Option<AnthropicUsage>>>, update: AnthropicUsageUpdate) {
    if update.input_tokens.is_none()
        && update.output_tokens.is_none()
        && update.cache_read_input_tokens.is_none()
    {
        return;
    }
    if let Ok(mut guard) = slot.lock() {
        let entry = guard.get_or_insert_with(AnthropicUsage::default);
        if let Some(v) = update.input_tokens {
            entry.input_tokens = v;
        }
        if let Some(v) = update.output_tokens {
            entry.output_tokens = v;
        }
        if let Some(v) = update.cache_read_input_tokens {
            entry.cache_read_input_tokens = v;
        }
    }
}

#[derive(Debug, Deserialize)]
struct StreamDelta {
    #[serde(rename = "type")]
    delta_type: Option<String>,
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct StreamErrorDetail {
    message: Option<String>,
}

fn is_loopback_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://127.0.0.1")
        || lower.starts_with("http://localhost")
        || lower.starts_with("http://[::1]")
}

fn build_anthropic_http(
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

/// Anthropic Claude Messages + Computer Use REST SSE client.
#[derive(Debug, Clone)]
pub struct AnthropicClient {
    http: reqwest::Client,
    api_key: String,
    base_url: String,
    model: String,
    anthropic_beta: Option<String>,
    read_timeout: Duration,
}

impl AnthropicClient {
    pub fn new(
        api_key: impl Into<String>,
        model: impl Into<String>,
    ) -> Result<Self, ProviderError> {
        let api_key = api_key.into();
        if api_key.trim().is_empty() {
            return Err(ProviderError::MissingKey("Anthropic".to_string()));
        }

        let read_timeout = Duration::from_secs(60);
        let http = build_anthropic_http(DEFAULT_ANTHROPIC_BASE_URL, &api_key, read_timeout)?;

        Ok(Self {
            http,
            api_key,
            base_url: DEFAULT_ANTHROPIC_BASE_URL.to_string(),
            model: model.into(),
            anthropic_beta: None,
            read_timeout,
        })
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_string();
        if is_loopback_url(&self.base_url)
            && let Ok(http) = build_anthropic_http(&self.base_url, &self.api_key, self.read_timeout)
        {
            self.http = http;
        }
        self
    }

    /// Sets the idle read timeout (resets whenever response bytes arrive).
    pub fn with_read_timeout(mut self, timeout: Duration) -> Self {
        let timeout = timeout.max(Duration::from_secs(1));
        self.read_timeout = timeout;
        if let Ok(http) = build_anthropic_http(&self.base_url, &self.api_key, timeout) {
            self.http = http;
        }
        self
    }

    pub fn with_computer_use_beta(mut self, enabled: bool) -> Self {
        self.anthropic_beta = if enabled {
            Some(COMPUTER_USE_BETA.to_string())
        } else {
            None
        };
        self
    }

    pub fn with_beta_header(mut self, beta: impl Into<String>) -> Self {
        let beta = beta.into();
        self.anthropic_beta = if beta.trim().is_empty() {
            None
        } else {
            Some(beta)
        };
        self
    }

    pub fn messages_endpoint_url(&self) -> String {
        format!("{}/messages", self.base_url)
    }

    fn build_json_request<T: Serialize + ?Sized>(
        &self,
        payload: &T,
    ) -> Result<reqwest::Request, ProviderError> {
        let url = self.messages_endpoint_url();
        let mut headers = HeaderMap::new();

        let key_val = HeaderValue::from_str(&self.api_key)
            .map_err(|_| ProviderError::Transport("invalid API key header value".to_string()))?;
        headers.insert(HeaderName::from_static(API_KEY_HEADER), key_val);
        headers.insert(
            HeaderName::from_static(VERSION_HEADER),
            HeaderValue::from_static(ANTHROPIC_VERSION),
        );
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        if let Some(beta) = &self.anthropic_beta {
            let beta_val = HeaderValue::from_str(beta).map_err(|_| {
                ProviderError::Transport("invalid anthropic-beta header value".to_string())
            })?;
            headers.insert(HeaderName::from_static(BETA_HEADER), beta_val);
        }

        self.http
            .post(&url)
            .headers(headers)
            .json(payload)
            .build()
            .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), &self.api_key)))
    }

    pub fn build_messages_request(
        &self,
        payload: &MessagesRequest,
    ) -> Result<reqwest::Request, ProviderError> {
        self.build_json_request(payload)
    }

    async fn stream_json_messages_with_usage<T: Serialize + ?Sized>(
        &self,
        payload: &T,
    ) -> Result<(TextStream, Arc<Mutex<Option<AnthropicUsage>>>), ProviderError> {
        let usage = Arc::new(Mutex::new(None));
        let request = self.build_json_request(payload)?;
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
                "Anthropic HTTP {status}: {}",
                sanitize_error(&body, &api_key)
            )));
        }

        let byte_stream = response.bytes_stream();
        let text_stream = SseLineStream::new(byte_stream, api_key, Arc::clone(&usage));
        Ok((Box::pin(text_stream), usage))
    }

    async fn stream_json_messages<T: Serialize + ?Sized>(
        &self,
        payload: &T,
    ) -> Result<TextStream, ProviderError> {
        self.stream_json_messages_with_usage(payload)
            .await
            .map(|(stream, _)| stream)
    }

    pub async fn stream_messages(
        &self,
        payload: &MessagesRequest,
    ) -> Result<TextStream, ProviderError> {
        let mut streaming_payload = payload.clone();
        streaming_payload.stream = true;
        self.stream_json_messages(&streaming_payload).await
    }

    fn build_planner_payload(
        &self,
        system: Option<&str>,
        prompt: &str,
        jpeg_bytes: &[u8],
        max_tokens: u32,
    ) -> serde_json::Value {
        let mut content = vec![serde_json::json!({ "type": "text", "text": prompt })];
        if !jpeg_bytes.is_empty() {
            content.push(serde_json::json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": "image/jpeg",
                    "data": BASE64.encode(jpeg_bytes),
                }
            }));
        }
        let mut body = serde_json::json!({
            "model": self.model,
            "max_tokens": max_tokens,
            "messages": [{ "role": "user", "content": content }],
            "stream": true,
            "temperature": 0.0,
        });
        if let Some(sys) = system.filter(|s| !s.trim().is_empty()) {
            body["system"] = serde_json::json!([{
                "type": "text",
                "text": sys,
                "cache_control": { "type": "ephemeral" }
            }]);
        }
        body
    }

    pub async fn stream_with_image_with_usage(
        &self,
        system: Option<&str>,
        prompt: &str,
        jpeg_bytes: &[u8],
        max_tokens: u32,
    ) -> Result<(TextStream, Arc<Mutex<Option<AnthropicUsage>>>), ProviderError> {
        let payload = self.build_planner_payload(system, prompt, jpeg_bytes, max_tokens);
        self.stream_json_messages_with_usage(&payload).await
    }

    pub async fn stream_with_image(
        &self,
        system: Option<&str>,
        prompt: &str,
        jpeg_bytes: &[u8],
    ) -> Result<TextStream, ProviderError> {
        self.stream_with_image_with_usage(system, prompt, jpeg_bytes, 256)
            .await
            .map(|(stream, _)| stream)
    }

    pub async fn complete_with_image(
        &self,
        system: Option<&str>,
        prompt: &str,
        jpeg_bytes: &[u8],
    ) -> Result<String, ProviderError> {
        let mut stream = self.stream_with_image(system, prompt, jpeg_bytes).await?;
        let mut out = String::new();
        while let Some(chunk) = stream.next().await {
            out.push_str(&chunk?);
        }
        Ok(out)
    }
}

#[async_trait]
impl ModelProvider for AnthropicClient {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Anthropic
    }

    async fn complete_line(&self, prompt: &str) -> Result<String, ProviderError> {
        let req = MessagesRequest {
            model: self.model.clone(),
            max_tokens: DEFAULT_MAX_TOKENS,
            system: None,
            messages: vec![AnthropicMessage::user(vec![ContentBlock::text(prompt)])],
            stream: true,
            temperature: None,
            tools: None,
        };

        let mut stream = self.stream_messages(&req).await?;
        let mut out = String::new();
        while let Some(chunk) = stream.next().await {
            out.push_str(&chunk?);
        }
        Ok(out.trim().to_string())
    }
}

fn parse_anthropic_sse_line_with_usage(
    line: &str,
    api_key: &str,
) -> Result<(Option<AnthropicSseEvent>, Option<AnthropicUsageUpdate>), ProviderError> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(':') || trimmed.starts_with("event:") {
        return Ok((None, None));
    }

    let Some(raw_data) = trimmed.strip_prefix("data:") else {
        return Ok((None, None));
    };

    let data = raw_data.trim();
    if data.is_empty() {
        return Ok((None, None));
    }

    let parsed: StreamEventPayload = serde_json::from_str(data)
        .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), api_key)))?;

    match parsed.event_type.as_str() {
        "message_start" => {
            let update = parsed
                .message
                .and_then(|m| m.usage)
                .map(|u| AnthropicUsageUpdate {
                    input_tokens: u.input_tokens,
                    output_tokens: None,
                    cache_read_input_tokens: u.cache_read_input_tokens,
                });
            Ok((Some(AnthropicSseEvent::Ignore), update))
        }
        "message_delta" => {
            let update = parsed.usage.map(|u| AnthropicUsageUpdate {
                input_tokens: None,
                output_tokens: u.output_tokens,
                cache_read_input_tokens: None,
            });
            Ok((Some(AnthropicSseEvent::Ignore), update))
        }
        "content_block_delta" => {
            if let Some(delta) = parsed.delta
                && delta.delta_type.as_deref() == Some("text_delta")
                && let Some(text) = delta.text
            {
                return Ok((Some(AnthropicSseEvent::TextDelta(text)), None));
            }
            Ok((Some(AnthropicSseEvent::Ignore), None))
        }
        "message_stop" => Ok((Some(AnthropicSseEvent::MessageStop), None)),
        "error" => {
            let msg = parsed
                .error
                .and_then(|e| e.message)
                .unwrap_or_else(|| "Anthropic stream error".to_string());
            Err(ProviderError::Transport(sanitize_error(&msg, api_key)))
        }
        _ => Ok((Some(AnthropicSseEvent::Ignore), None)),
    }
}

pub fn parse_anthropic_sse_line(
    line: &str,
    api_key: &str,
) -> Result<Option<AnthropicSseEvent>, ProviderError> {
    parse_anthropic_sse_line_with_usage(line, api_key).map(|(event, _)| event)
}

struct SseLineStream<S> {
    inner: S,
    buffer: Vec<u8>,
    api_key: String,
    usage: Arc<Mutex<Option<AnthropicUsage>>>,
    pending: VecDeque<Result<String, ProviderError>>,
    finished: bool,
}

impl<S> SseLineStream<S> {
    fn new(inner: S, api_key: String, usage: Arc<Mutex<Option<AnthropicUsage>>>) -> Self {
        Self {
            inner,
            buffer: Vec::new(),
            api_key,
            usage,
            pending: VecDeque::new(),
            finished: false,
        }
    }

    fn process_line(&mut self, line: &str) {
        match parse_anthropic_sse_line_with_usage(line, &self.api_key) {
            Ok((event, usage_update)) => {
                if let Some(update) = usage_update {
                    merge_anthropic_usage(&self.usage, update);
                }
                match event {
                    Some(AnthropicSseEvent::TextDelta(text)) if !text.is_empty() => {
                        self.pending.push_back(Ok(text));
                    }
                    Some(AnthropicSseEvent::MessageStop) => {
                        self.finished = true;
                    }
                    _ => {}
                }
            }
            Err(e) => {
                self.pending.push_back(Err(e));
                self.finished = true;
            }
        }
    }

    fn feed_chunk(&mut self, chunk: &[u8]) {
        let mut tail = std::mem::take(&mut self.buffer);
        crate::feed_lines(&mut tail, chunk, |line| {
            self.process_line(line);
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

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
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
                        let line = String::from_utf8_lossy(&tail).into_owned();
                        if !line.trim().is_empty() {
                            self.process_line(&line);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_top_level_system_and_base64_jpeg_block() {
        let raw_jpeg = b"\xff\xd8\xff\xe0test-jpeg";
        let req = MessagesRequest {
            model: DEFAULT_ANTHROPIC_MODEL.to_string(),
            max_tokens: 1024,
            system: Some("You are a desktop assistant.".to_string()),
            messages: vec![AnthropicMessage::user(vec![
                ContentBlock::text("Click the submit button"),
                ContentBlock::jpeg(raw_jpeg),
            ])],
            stream: true,
            temperature: Some(0.2),
            tools: None,
        };

        let json = serde_json::to_value(&req).expect("serialize request");
        assert_eq!(json["system"], "You are a desktop assistant.");
        assert_eq!(json["stream"], true);
        assert_eq!(json["messages"][0]["role"], "user");
        assert_eq!(json["messages"][0]["content"][0]["type"], "text");
        assert_eq!(
            json["messages"][0]["content"][0]["text"],
            "Click the submit button"
        );
        assert_eq!(json["messages"][0]["content"][1]["type"], "image");
        assert_eq!(
            json["messages"][0]["content"][1]["source"]["type"],
            "base64"
        );
        assert_eq!(
            json["messages"][0]["content"][1]["source"]["media_type"],
            "image/jpeg"
        );
        assert_eq!(
            json["messages"][0]["content"][1]["source"]["data"],
            BASE64.encode(raw_jpeg)
        );
    }

    #[test]
    fn builds_request_with_required_and_optional_beta_headers() {
        let client = AnthropicClient::new("sk-ant-api03-test-secret", DEFAULT_ANTHROPIC_MODEL)
            .expect("client");
        assert_eq!(
            client.messages_endpoint_url(),
            "https://api.anthropic.com/v1/messages"
        );

        let payload = MessagesRequest {
            model: DEFAULT_ANTHROPIC_MODEL.to_string(),
            max_tokens: 256,
            system: None,
            messages: vec![AnthropicMessage::user(vec![ContentBlock::text("hi")])],
            stream: true,
            temperature: None,
            tools: None,
        };

        let req = client.build_messages_request(&payload).expect("request");
        assert_eq!(req.url().as_str(), "https://api.anthropic.com/v1/messages");
        assert_eq!(
            req.headers().get("x-api-key").and_then(|v| v.to_str().ok()),
            Some("sk-ant-api03-test-secret")
        );
        assert_eq!(
            req.headers()
                .get("anthropic-version")
                .and_then(|v| v.to_str().ok()),
            Some("2023-06-01")
        );
        assert!(req.headers().get("anthropic-beta").is_none());

        let beta_client = client.with_computer_use_beta(true);
        let beta_req = beta_client
            .build_messages_request(&payload)
            .expect("beta request");
        assert_eq!(
            beta_req
                .headers()
                .get("anthropic-beta")
                .and_then(|v| v.to_str().ok()),
            Some("computer-2024-10-22")
        );
    }

    #[test]
    fn parses_sse_content_block_delta_and_message_stop() {
        let event_line = "event: content_block_delta";
        assert_eq!(
            parse_anthropic_sse_line(event_line, "sk-ant-secret").expect("event line"),
            None
        );

        let delta_line = r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hello, "}}"#;
        assert_eq!(
            parse_anthropic_sse_line(delta_line, "sk-ant-secret").expect("delta line"),
            Some(AnthropicSseEvent::TextDelta("Hello, ".to_string()))
        );

        let stop_line = r#"data: {"type":"message_stop"}"#;
        assert_eq!(
            parse_anthropic_sse_line(stop_line, "sk-ant-secret").expect("stop line"),
            Some(AnthropicSseEvent::MessageStop)
        );

        let ping_line = r#"data: {"type":"ping"}"#;
        assert_eq!(
            parse_anthropic_sse_line(ping_line, "sk-ant-secret").expect("ping line"),
            Some(AnthropicSseEvent::Ignore)
        );
    }

    #[test]
    fn sanitize_error_redacts_sk_ant_keys_and_x_api_key_headers() {
        let raw = "request failed with x-api-key: sk-ant-api03-verysecretkey123456 and fallback sk-ant-other-key_999";
        let sanitized = sanitize_error(raw, "sk-ant-api03-verysecretkey123456");

        assert!(!sanitized.contains("sk-ant-api03-verysecretkey123456"));
        assert!(!sanitized.contains("sk-ant-other-key_999"));
        assert!(!sanitized.contains("sk-ant-"));
        assert!(sanitized.contains("x-api-key: [REDACTED]"));
    }

    #[tokio::test]
    async fn sse_stream_captures_message_start_and_message_delta_usage() {
        let chunks: Vec<Result<Bytes, reqwest::Error>> = vec![
            Ok(Bytes::from_static(
                b"event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"usage\":{\"input_tokens\":420,\"cache_read_input_tokens\":1280,\"output_tokens\":1}}}\n\n",
            )),
            Ok(Bytes::from_static(
                b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"click #4\"}}\n\n",
            )),
            Ok(Bytes::from_static(
                b"event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":18}}\n\n",
            )),
            Ok(Bytes::from_static(
                b"event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
            )),
        ];

        let usage = Arc::new(Mutex::new(None));
        let mut sse = SseLineStream::new(
            futures_util::stream::iter(chunks),
            "sk-ant-secret".to_string(),
            Arc::clone(&usage),
        );
        let mut collected = Vec::new();
        while let Some(item) = sse.next().await {
            collected.push(item.expect("sse item"));
        }

        assert_eq!(collected, vec!["click #4".to_string()]);
        assert_eq!(
            *usage.lock().unwrap(),
            Some(AnthropicUsage {
                input_tokens: 420,
                output_tokens: 18,
                cache_read_input_tokens: 1280,
            })
        );
    }
}
