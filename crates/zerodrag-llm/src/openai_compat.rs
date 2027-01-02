use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use async_trait::async_trait;
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use bytes::Bytes;
use futures_util::{Stream, StreamExt};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};

use crate::{ModelProvider, ProviderError, ProviderKind};

pub fn default_base_url(kind: &ProviderKind) -> Option<&'static str> {
    match kind {
        ProviderKind::OpenAi => Some("https://api.openai.com/v1"),
        ProviderKind::DeepSeek => Some("https://api.deepseek.com/v1"),
        ProviderKind::Qwen => Some("https://dashscope-intl.aliyuncs.com/compatible-mode/v1"),
        ProviderKind::Glm => Some("https://open.bigmodel.cn/api/paas/v4"),
        ProviderKind::Kimi => Some("https://api.moonshot.ai/v1"),
        ProviderKind::OpenRouter => Some("https://openrouter.ai/api/v1"),
        ProviderKind::Ollama => Some("http://127.0.0.1:11434/v1"),
        ProviderKind::LmStudio => Some("http://127.0.0.1:1234/v1"),
        ProviderKind::Vllm => Some("http://127.0.0.1:8000/v1"),
        ProviderKind::OpenAiCompatible => Some("http://127.0.0.1:8000/v1"),
        ProviderKind::Gemini | ProviderKind::Anthropic => None,
    }
}

pub fn requires_api_key(kind: &ProviderKind) -> bool {
    matches!(
        kind,
        ProviderKind::OpenAi
            | ProviderKind::DeepSeek
            | ProviderKind::Qwen
            | ProviderKind::Glm
            | ProviderKind::Kimi
            | ProviderKind::OpenRouter
    )
}

fn sanitize_error(message: &str, api_key: Option<&str>) -> String {
    let mut sanitized = message.to_string();
    if let Some(key) = api_key
        && !key.trim().is_empty()
    {
        sanitized = sanitized.replace(key, "[REDACTED]");
    }
    redact_bearer_token(&sanitized)
}

fn redact_bearer_token(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let needle = "bearer ";
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;

    while let Some(rel_idx) = lower[cursor..].find(needle) {
        let idx = cursor + rel_idx;
        out.push_str(&input[cursor..idx + needle.len()]);
        out.push_str("[REDACTED]");
        let after = &input[idx + needle.len()..];
        let end_offset = after
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',')
            .unwrap_or(after.len());
        cursor = idx + needle.len() + end_offset;
    }

    out.push_str(&input[cursor..]);
    out
}

/// Chat message supporting standard OpenAI fields and DeepSeek's `reasoning_content`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatMessage {
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".to_string(),
            content: Some(content.into()),
            reasoning_content: None,
            tool_calls: None,
            tool_call_id: None,
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: Some(content.into()),
            reasoning_content: None,
            tool_calls: None,
            tool_call_id: None,
        }
    }

    pub fn assistant(content: impl Into<String>, reasoning_content: Option<String>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: Some(content.into()),
            reasoning_content,
            tool_calls: None,
            tool_call_id: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatCompletionRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
}

pub type EventStream = Pin<Box<dyn Stream<Item = Result<SseChunkEvent, ProviderError>> + Send>>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OpenAiUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cached_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SseChunkEvent {
    ContentDelta(String),
    ReasoningDelta(String),
    Done,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionChunk {
    #[serde(default)]
    choices: Vec<ChunkChoice>,
    #[serde(default)]
    usage: Option<ChunkUsage>,
    #[serde(default)]
    error: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct ChunkUsage {
    #[serde(default)]
    prompt_tokens: u64,
    #[serde(default)]
    completion_tokens: u64,
    #[serde(default)]
    prompt_tokens_details: Option<PromptTokensDetails>,
    #[serde(default)]
    prompt_cache_hit_tokens: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct PromptTokensDetails {
    #[serde(default)]
    cached_tokens: u64,
}

#[derive(Debug, Deserialize)]
struct ChunkChoice {
    delta: Option<ChunkDelta>,
}

#[derive(Debug, Deserialize)]
struct ChunkDelta {
    content: Option<String>,
    reasoning_content: Option<String>,
}

fn parse_sse_line_with_usage(
    line: &str,
    api_key: Option<&str>,
) -> Result<(Vec<SseChunkEvent>, Option<OpenAiUsage>), ProviderError> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(':') {
        return Ok((Vec::new(), None));
    }

    let Some(data) = trimmed.strip_prefix("data:") else {
        return Ok((Vec::new(), None));
    };
    let payload = data.trim();
    if payload.is_empty() {
        return Ok((Vec::new(), None));
    }
    if payload == "[DONE]" {
        return Ok((vec![SseChunkEvent::Done], None));
    }

    let chunk: ChatCompletionChunk = serde_json::from_str(payload)
        .map_err(|e| ProviderError::Transport(sanitize_error(&e.to_string(), api_key)))?;

    if let Some(err_val) = chunk.error {
        let msg = err_val
            .get("message")
            .and_then(|m| m.as_str())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| err_val.to_string());
        return Err(ProviderError::Transport(sanitize_error(&msg, api_key)));
    }

    let usage = chunk.usage.and_then(|u| {
        let cached_tokens = u
            .prompt_tokens_details
            .map(|d| d.cached_tokens)
            .filter(|&v| v > 0)
            .or(u.prompt_cache_hit_tokens)
            .unwrap_or(0);
        if u.prompt_tokens == 0 && u.completion_tokens == 0 && cached_tokens == 0 {
            None
        } else {
            Some(OpenAiUsage {
                prompt_tokens: u.prompt_tokens,
                completion_tokens: u.completion_tokens,
                cached_tokens,
            })
        }
    });

    let mut events = Vec::new();
    for choice in chunk.choices {
        if let Some(delta) = choice.delta {
            if let Some(reasoning) = delta.reasoning_content
                && !reasoning.is_empty()
            {
                events.push(SseChunkEvent::ReasoningDelta(reasoning));
            }
            if let Some(content) = delta.content
                && !content.is_empty()
            {
                events.push(SseChunkEvent::ContentDelta(content));
            }
        }
    }

    Ok((events, usage))
}

/// Parses a single SSE line from an OpenAI-compatible `/chat/completions` stream.
pub fn parse_sse_line(
    line: &str,
    api_key: Option<&str>,
) -> Result<Vec<SseChunkEvent>, ProviderError> {
    parse_sse_line_with_usage(line, api_key).map(|(events, _)| events)
}

fn supports_stream_usage_options(kind: &ProviderKind) -> bool {
    matches!(
        kind,
        ProviderKind::OpenAi
            | ProviderKind::DeepSeek
            | ProviderKind::OpenRouter
            | ProviderKind::Qwen
    )
}

fn is_loopback_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let after_scheme = lower
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(&lower);
    let authority = after_scheme
        .split(&['/', '?', '#'][..])
        .next()
        .unwrap_or("");
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or(authority);
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

fn default_read_timeout(base_url: &str) -> Duration {
    if is_loopback_url(base_url) {
        Duration::from_secs(180)
    } else {
        Duration::from_secs(60)
    }
}

fn build_http_client(
    base_url: &str,
    api_key: Option<&str>,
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

/// True for the error newer OpenAI models (including Azure deployments) return
/// when sent `max_tokens` instead of `max_completion_tokens`.
fn rejects_max_tokens(error_body: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(error_body).is_ok_and(|body| {
        body["error"]["code"] == "unsupported_parameter" && body["error"]["param"] == "max_tokens"
    })
}

fn with_max_completion_tokens<T: Serialize + ?Sized>(
    payload: &T,
) -> Result<serde_json::Value, ProviderError> {
    let mut value =
        serde_json::to_value(payload).map_err(|e| ProviderError::Transport(e.to_string()))?;
    if let Some(object) = value.as_object_mut()
        && let Some(limit) = object.remove("max_tokens")
    {
        object.insert("max_completion_tokens".to_string(), limit);
    }
    Ok(value)
}

/// OpenAI-compatible SSE client supporting OpenAI, DeepSeek, Qwen, GLM, Kimi,
/// OpenRouter, and local Ollama / LM Studio / vLLM endpoints.
#[derive(Debug, Clone)]
pub struct OpenAiCompatClient {
    http: reqwest::Client,
    kind: ProviderKind,
    base_url: String,
    api_key: Option<String>,
    model: String,
    extra_headers: Vec<(String, String)>,
    read_timeout: Duration,
    /// Set once the server rejects `max_tokens`; shared by clones.
    use_max_completion_tokens: Arc<AtomicBool>,
}

impl OpenAiCompatClient {
    pub fn new(
        kind: ProviderKind,
        api_key: Option<String>,
        model: impl Into<String>,
    ) -> Result<Self, ProviderError> {
        let base_url = default_base_url(&kind).ok_or(ProviderError::UnsupportedCapability(
            "provider is not OpenAI-compatible",
        ))?;

        let normalized_key = api_key.and_then(|k| {
            let trimmed = k.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        });

        if requires_api_key(&kind) && normalized_key.is_none() {
            return Err(ProviderError::MissingKey(format!("{kind:?}")));
        }

        let read_timeout = default_read_timeout(base_url);
        let http = build_http_client(base_url, normalized_key.as_deref(), read_timeout)?;

        Ok(Self {
            http,
            kind,
            base_url: base_url.to_string(),
            api_key: normalized_key,
            model: model.into(),
            extra_headers: Vec::new(),
            read_timeout,
            use_max_completion_tokens: Arc::default(),
        })
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        let was_loopback = is_loopback_url(&self.base_url);
        let used_default_timeout = self.read_timeout == default_read_timeout(&self.base_url);
        self.base_url = base_url.into().trim_end_matches('/').to_string();
        if used_default_timeout {
            self.read_timeout = default_read_timeout(&self.base_url);
        }
        if (is_loopback_url(&self.base_url) != was_loopback || used_default_timeout)
            && let Ok(http) =
                build_http_client(&self.base_url, self.api_key.as_deref(), self.read_timeout)
        {
            self.http = http;
        }
        self
    }

    /// Sets the idle read timeout (resets whenever response bytes arrive).
    pub fn with_read_timeout(mut self, timeout: Duration) -> Self {
        let timeout = timeout.max(Duration::from_secs(1));
        self.read_timeout = timeout;
        if let Ok(http) = build_http_client(&self.base_url, self.api_key.as_deref(), timeout) {
            self.http = http;
        }
        self
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.extra_headers.push((name.into(), value.into()));
        self
    }

    pub fn chat_endpoint_url(&self) -> String {
        format!("{}/chat/completions", self.base_url)
    }

    fn build_headers(&self) -> Result<HeaderMap, ProviderError> {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        if let Some(key) = &self.api_key {
            let auth_val = HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| {
                ProviderError::Transport("invalid API key header value".to_string())
            })?;
            headers.insert(AUTHORIZATION, auth_val);
        }

        for (name, value) in &self.extra_headers {
            let header_name = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| ProviderError::Transport(format!("invalid header name: {name}")))?;
            let header_val = HeaderValue::from_str(value).map_err(|_| {
                ProviderError::Transport(format!("invalid header value for {name}"))
            })?;
            headers.insert(header_name, header_val);
        }

        Ok(headers)
    }

    pub fn build_chat_request(
        &self,
        payload: &ChatCompletionRequest,
    ) -> Result<reqwest::Request, ProviderError> {
        let headers = self.build_headers()?;
        self.http
            .post(self.chat_endpoint_url())
            .headers(headers)
            .json(payload)
            .build()
            .map_err(|e| {
                ProviderError::Transport(sanitize_error(&e.to_string(), self.api_key.as_deref()))
            })
    }

    fn build_multimodal_payload(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        jpeg_bytes: &[u8],
        max_tokens: u32,
        include_usage: bool,
    ) -> serde_json::Value {
        let mut messages = Vec::with_capacity(2);
        if !system_prompt.is_empty() {
            messages.push(serde_json::json!({
                "role": "system",
                "content": system_prompt,
            }));
        }

        let user_content = if jpeg_bytes.is_empty() {
            serde_json::Value::String(user_prompt.to_string())
        } else {
            let data_url = format!("data:image/jpeg;base64,{}", BASE64.encode(jpeg_bytes));
            serde_json::json!([
                {
                    "type": "text",
                    "text": user_prompt,
                },
                {
                    "type": "image_url",
                    "image_url": {
                        "url": data_url,
                        "detail": "low",
                    },
                },
            ])
        };

        messages.push(serde_json::json!({
            "role": "user",
            "content": user_content,
        }));

        let mut payload = serde_json::json!({
            "model": self.model,
            "messages": messages,
            "stream": true,
            "temperature": 0.0,
            "max_tokens": max_tokens,
        });
        if include_usage && supports_stream_usage_options(&self.kind) {
            payload["stream_options"] = serde_json::json!({ "include_usage": true });
        }
        payload
    }

    async fn post_chat<T: Serialize + ?Sized>(
        &self,
        payload: &T,
    ) -> Result<reqwest::Response, ProviderError> {
        let headers = self.build_headers()?;
        let request = self
            .http
            .post(self.chat_endpoint_url())
            .headers(headers)
            .json(payload)
            .build()
            .map_err(|e| {
                ProviderError::Transport(sanitize_error(&e.to_string(), self.api_key.as_deref()))
            })?;

        self.http.execute(request).await.map_err(|e| {
            ProviderError::Transport(sanitize_error(&e.to_string(), self.api_key.as_deref()))
        })
    }

    async fn stream_json_request_with_usage<T: Serialize + Sync + ?Sized>(
        &self,
        payload: &T,
    ) -> Result<(EventStream, Arc<Mutex<Option<OpenAiUsage>>>), ProviderError> {
        let usage = Arc::new(Mutex::new(None));
        let api_key = self.api_key.clone();
        let mut renamed = self.use_max_completion_tokens.load(Ordering::Relaxed);

        let response = loop {
            let response = if renamed {
                self.post_chat(&with_max_completion_tokens(payload)?)
                    .await?
            } else {
                self.post_chat(payload).await?
            };

            let status = response.status();
            if status.is_success() {
                break response;
            }
            let body = response
                .text()
                .await
                .unwrap_or_else(|_| String::from("<unreadable error body>"));
            if !renamed && status == reqwest::StatusCode::BAD_REQUEST && rejects_max_tokens(&body) {
                renamed = true;
                self.use_max_completion_tokens
                    .store(true, Ordering::Relaxed);
                continue;
            }
            return Err(ProviderError::Transport(format!(
                "{:?} HTTP {status}: {}",
                self.kind,
                sanitize_error(&body, api_key.as_deref())
            )));
        };

        Ok((
            Box::pin(SseEventStream::new(
                response.bytes_stream(),
                api_key,
                Arc::clone(&usage),
            )),
            usage,
        ))
    }

    async fn stream_json_request<T: Serialize + Sync + ?Sized>(
        &self,
        payload: &T,
    ) -> Result<EventStream, ProviderError> {
        self.stream_json_request_with_usage(payload)
            .await
            .map(|(stream, _)| stream)
    }

    pub async fn stream_chat(
        &self,
        payload: &ChatCompletionRequest,
    ) -> Result<EventStream, ProviderError> {
        let mut streaming_payload = payload.clone();
        streaming_payload.stream = true;
        self.stream_json_request(&streaming_payload).await
    }

    pub async fn stream_line_with_image_with_usage(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        jpeg_bytes: &[u8],
        max_tokens: u32,
    ) -> Result<(EventStream, Arc<Mutex<Option<OpenAiUsage>>>), ProviderError> {
        let payload =
            self.build_multimodal_payload(system_prompt, user_prompt, jpeg_bytes, max_tokens, true);
        self.stream_json_request_with_usage(&payload).await
    }

    pub async fn stream_line_with_image(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        jpeg_bytes: &[u8],
    ) -> Result<EventStream, ProviderError> {
        let payload =
            self.build_multimodal_payload(system_prompt, user_prompt, jpeg_bytes, 256, false);
        self.stream_json_request(&payload).await
    }

    /// Streams a chat completion with an optional JPEG screenshot encoded using
    /// OpenAI's multimodal `content` array format, falling back to plain text
    /// content when `jpeg_bytes` is empty.
    pub async fn complete_line_with_image(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        jpeg_bytes: &[u8],
    ) -> Result<String, ProviderError> {
        let payload =
            self.build_multimodal_payload(system_prompt, user_prompt, jpeg_bytes, 256, false);
        let mut stream = self.stream_json_request(&payload).await?;
        let mut content = String::new();

        while let Some(item) = stream.next().await {
            match item? {
                SseChunkEvent::ContentDelta(text) => content.push_str(&text),
                SseChunkEvent::ReasoningDelta(_) => {}
                SseChunkEvent::Done => break,
            }
        }

        Ok(content.trim().to_string())
    }

    /// Streams a chat completion and returns the assembled assistant `ChatMessage`,
    /// preserving any `reasoning_content` (e.g. DeepSeek Reasoner) alongside `content`.
    pub async fn complete_chat(
        &self,
        messages: Vec<ChatMessage>,
    ) -> Result<ChatMessage, ProviderError> {
        let req = ChatCompletionRequest {
            model: self.model.clone(),
            messages,
            stream: true,
            temperature: None,
            max_tokens: None,
        };

        let mut stream = self.stream_chat(&req).await?;
        let mut content = String::new();
        let mut reasoning = String::new();

        while let Some(item) = stream.next().await {
            match item? {
                SseChunkEvent::ContentDelta(text) => content.push_str(&text),
                SseChunkEvent::ReasoningDelta(r) => reasoning.push_str(&r),
                SseChunkEvent::Done => break,
            }
        }

        let reasoning_content = if reasoning.is_empty() {
            None
        } else {
            Some(reasoning)
        };

        Ok(ChatMessage::assistant(content, reasoning_content))
    }
}

#[async_trait]
impl ModelProvider for OpenAiCompatClient {
    fn kind(&self) -> ProviderKind {
        self.kind.clone()
    }

    async fn complete_line(&self, prompt: &str) -> Result<String, ProviderError> {
        let msg = self.complete_chat(vec![ChatMessage::user(prompt)]).await?;
        Ok(msg.content.unwrap_or_default().trim().to_string())
    }
}

struct SseEventStream<S> {
    inner: S,
    buffer: Vec<u8>,
    api_key: Option<String>,
    usage: Arc<Mutex<Option<OpenAiUsage>>>,
    pending: VecDeque<Result<SseChunkEvent, ProviderError>>,
    finished: bool,
}

impl<S> SseEventStream<S> {
    fn new(inner: S, api_key: Option<String>, usage: Arc<Mutex<Option<OpenAiUsage>>>) -> Self {
        Self {
            inner,
            buffer: Vec::new(),
            api_key,
            usage,
            pending: VecDeque::new(),
            finished: false,
        }
    }

    fn push_line(&mut self, line: &str) {
        match parse_sse_line_with_usage(line, self.api_key.as_deref()) {
            Ok((events, usage)) => {
                if let Some(u) = usage
                    && let Ok(mut guard) = self.usage.lock()
                {
                    *guard = Some(u);
                }
                for ev in events {
                    let is_done = ev == SseChunkEvent::Done;
                    self.pending.push_back(Ok(ev));
                    if is_done {
                        self.finished = true;
                        break;
                    }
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
            self.push_line(line);
            !self.finished
        });
        self.buffer = tail;
    }
}

impl<S> Stream for SseEventStream<S>
where
    S: Stream<Item = Result<Bytes, reqwest::Error>> + Unpin,
{
    type Item = Result<SseChunkEvent, ProviderError>;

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
                    let msg = sanitize_error(&e.to_string(), self.api_key.as_deref());
                    self.finished = true;
                    return Poll::Ready(Some(Err(ProviderError::Transport(msg))));
                }
                Poll::Ready(None) => {
                    if !self.buffer.is_empty() {
                        let mut tail = std::mem::take(&mut self.buffer);
                        if tail.last() == Some(&b'\r') {
                            tail.pop();
                        }
                        let line = String::from_utf8_lossy(&tail);
                        if !line.trim().is_empty() {
                            self.push_line(&line);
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
    use futures_util::stream;

    #[test]
    fn supports_cloud_and_local_providers() {
        let cloud_kinds = [
            ProviderKind::OpenAi,
            ProviderKind::DeepSeek,
            ProviderKind::Qwen,
            ProviderKind::Glm,
            ProviderKind::Kimi,
            ProviderKind::OpenRouter,
        ];
        for kind in cloud_kinds {
            assert!(matches!(
                OpenAiCompatClient::new(kind.clone(), None, "test-model"),
                Err(ProviderError::MissingKey(_))
            ));
            let client =
                OpenAiCompatClient::new(kind, Some("sk-test-123".to_string()), "test-model")
                    .unwrap();
            let req = client
                .build_chat_request(&ChatCompletionRequest {
                    model: "test-model".to_string(),
                    messages: vec![ChatMessage::user("hi")],
                    stream: true,
                    temperature: None,
                    max_tokens: None,
                })
                .unwrap();
            assert_eq!(
                req.headers().get(AUTHORIZATION).unwrap().to_str().unwrap(),
                "Bearer sk-test-123"
            );
        }

        for local in [
            ProviderKind::Ollama,
            ProviderKind::LmStudio,
            ProviderKind::Vllm,
        ] {
            let client = OpenAiCompatClient::new(local, None, "local-model").unwrap();
            let req = client
                .build_chat_request(&ChatCompletionRequest {
                    model: "local-model".to_string(),
                    messages: vec![ChatMessage::user("hi")],
                    stream: true,
                    temperature: None,
                    max_tokens: None,
                })
                .unwrap();
            assert!(req.headers().get(AUTHORIZATION).is_none());
            assert!(req.url().as_str().ends_with("/chat/completions"));
        }

        assert!(matches!(
            OpenAiCompatClient::new(ProviderKind::Gemini, Some("k".into()), "m"),
            Err(ProviderError::UnsupportedCapability(_))
        ));
    }

    #[test]
    fn preserves_deepseek_reasoning_content() {
        let msg = ChatMessage::assistant("Final answer", Some("Step-by-step thought".into()));
        let json = serde_json::to_value(&msg).unwrap();
        assert_eq!(json["role"], "assistant");
        assert_eq!(json["content"], "Final answer");
        assert_eq!(json["reasoning_content"], "Step-by-step thought");

        let roundtrip: ChatMessage = serde_json::from_value(json).unwrap();
        assert_eq!(roundtrip, msg);
    }

    #[test]
    fn parses_sse_lines_including_reasoning_and_done() {
        assert!(parse_sse_line("", None).unwrap().is_empty());
        assert!(parse_sse_line(": keep-alive", None).unwrap().is_empty());

        let reasoning_line = r#"data: {"choices":[{"delta":{"reasoning_content":"Thinking..."}}]}"#;
        assert_eq!(
            parse_sse_line(reasoning_line, None).unwrap(),
            vec![SseChunkEvent::ReasoningDelta("Thinking...".to_string())]
        );

        let content_line = r#"data: {"choices":[{"delta":{"content":"Hello"}}]}"#;
        assert_eq!(
            parse_sse_line(content_line, None).unwrap(),
            vec![SseChunkEvent::ContentDelta("Hello".to_string())]
        );

        assert_eq!(
            parse_sse_line("data: [DONE]", None).unwrap(),
            vec![SseChunkEvent::Done]
        );
    }

    #[tokio::test]
    async fn sse_event_stream_handles_split_chunks_and_stops_on_done() {
        let chunks: Vec<Result<Bytes, reqwest::Error>> = vec![
            Ok(Bytes::from_static(
                b"data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"plan\"}}]}\n\ndata: {\"choi",
            )),
            Ok(Bytes::from_static(
                b"ces\":[{\"delta\":{\"content\":\"done!\"}}]}\r\ndata: [DONE]\n",
            )),
            Ok(Bytes::from_static(
                b"data: {\"choices\":[{\"delta\":{\"content\":\"ignored_after_done\"}}]}\n",
            )),
        ];

        let mut sse = SseEventStream::new(stream::iter(chunks), None, Arc::new(Mutex::new(None)));
        let mut collected = Vec::new();
        while let Some(ev) = sse.next().await {
            collected.push(ev.unwrap());
        }

        assert_eq!(
            collected,
            vec![
                SseChunkEvent::ReasoningDelta("plan".to_string()),
                SseChunkEvent::ContentDelta("done!".to_string()),
                SseChunkEvent::Done,
            ]
        );
    }

    #[tokio::test]
    async fn sse_event_stream_captures_usage_chunk() {
        let chunks: Vec<Result<Bytes, reqwest::Error>> = vec![
            Ok(Bytes::from_static(
                b"data: {\"choices\":[{\"delta\":{\"content\":\"click #2\"}}],\"usage\":null}\n\n",
            )),
            Ok(Bytes::from_static(
                b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":310,\"completion_tokens\":22,\"prompt_tokens_details\":{\"cached_tokens\":128}}}\n\n",
            )),
            Ok(Bytes::from_static(b"data: [DONE]\n\n")),
        ];

        let usage = Arc::new(Mutex::new(None));
        let mut sse = SseEventStream::new(stream::iter(chunks), None, Arc::clone(&usage));
        let mut collected = Vec::new();
        while let Some(ev) = sse.next().await {
            collected.push(ev.unwrap());
        }

        assert_eq!(
            collected,
            vec![
                SseChunkEvent::ContentDelta("click #2".to_string()),
                SseChunkEvent::Done,
            ]
        );
        assert_eq!(
            *usage.lock().unwrap(),
            Some(OpenAiUsage {
                prompt_tokens: 310,
                completion_tokens: 22,
                cached_tokens: 128,
            })
        );
    }

    #[test]
    fn redacts_api_keys_from_errors() {
        let secret = "sk-or-v1-secret-token-xyz";
        let raw = format!("error with Bearer {secret} and raw {secret}");
        let clean = sanitize_error(&raw, Some(secret));
        assert!(!clean.contains(secret));
        assert!(clean.contains("[REDACTED]"));
    }

    #[test]
    fn serializes_multimodal_image_payload_and_empty_fallback() {
        let client = OpenAiCompatClient::new(ProviderKind::Ollama, None, "llava").unwrap();
        let img = b"\xff\xd8\xff\xe0test";
        let payload =
            client.build_multimodal_payload("sys prompt", "what is this?", img, 256, true);
        assert_eq!(payload["model"], "llava");
        assert_eq!(payload["stream"], true);
        assert!(payload.get("stream_options").is_none());
        assert_eq!(payload["messages"][0]["role"], "system");
        assert_eq!(payload["messages"][0]["content"], "sys prompt");
        assert_eq!(payload["messages"][1]["role"], "user");
        let content = payload["messages"][1]["content"].as_array().unwrap();
        assert_eq!(content.len(), 2);
        assert_eq!(content[0]["type"], "text");
        assert_eq!(content[0]["text"], "what is this?");
        assert_eq!(content[1]["type"], "image_url");
        let url = content[1]["image_url"]["url"].as_str().unwrap();
        assert_eq!(
            url,
            format!("data:image/jpeg;base64,{}", BASE64.encode(img))
        );

        let text_only = client.build_multimodal_payload("", "plain text", &[], 1024, true);
        assert_eq!(text_only["max_tokens"], 1024);
        assert_eq!(text_only["messages"].as_array().unwrap().len(), 1);
        assert_eq!(text_only["messages"][0]["content"], "plain text");

        for kind in [
            ProviderKind::OpenAi,
            ProviderKind::DeepSeek,
            ProviderKind::OpenRouter,
            ProviderKind::Qwen,
        ] {
            let cloud = OpenAiCompatClient::new(kind, Some("sk-test".into()), "m").unwrap();
            let p = cloud.build_multimodal_payload("", "hi", &[], 256, true);
            assert_eq!(p["stream_options"]["include_usage"], true);
        }
        for kind in [
            ProviderKind::Ollama,
            ProviderKind::LmStudio,
            ProviderKind::Vllm,
            ProviderKind::OpenAiCompatible,
        ] {
            let local = OpenAiCompatClient::new(kind, None, "m").unwrap();
            let p = local.build_multimodal_payload("", "hi", &[], 256, true);
            assert!(p.get("stream_options").is_none());
        }
    }

    /// Loopback server that answers one canned response per connection and
    /// returns the JSON request bodies it received.
    async fn mock_chat_server(
        responses: Vec<(&'static str, &'static str)>,
    ) -> (String, tokio::task::JoinHandle<Vec<serde_json::Value>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let mut bodies = Vec::new();
            for (status, body) in responses {
                // Stop waiting if the client never sends the request, instead of hanging.
                let accept = tokio::time::timeout(Duration::from_secs(5), listener.accept());
                let Ok(accepted) = accept.await else {
                    break;
                };
                let (mut socket, _) = accepted.unwrap();
                let mut request = Vec::new();
                let mut buf = [0u8; 4096];
                let json = loop {
                    let n = socket.read(&mut buf).await.unwrap();
                    assert!(n > 0, "connection closed before the request body arrived");
                    request.extend_from_slice(&buf[..n]);
                    if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n")
                        && let Ok(json) = serde_json::from_slice(&request[end + 4..])
                    {
                        break json;
                    }
                };
                bodies.push(json);
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
            bodies
        });
        (base_url, server)
    }

    const MAX_TOKENS_REJECTED: &str = r#"{"error":{"message":"Unsupported parameter: 'max_tokens' is not supported with this model. Use 'max_completion_tokens' instead.","type":"invalid_request_error","param":"max_tokens","code":"unsupported_parameter"}}"#;
    const OK_STREAM: &str =
        "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n";

    fn mock_client(base_url: String) -> OpenAiCompatClient {
        OpenAiCompatClient::new(ProviderKind::OpenAiCompatible, None, "my-deployment")
            .unwrap()
            .with_base_url(base_url)
    }

    #[tokio::test]
    async fn retries_with_max_completion_tokens_and_remembers_it() {
        let (base_url, server) = mock_chat_server(vec![
            ("400 Bad Request", MAX_TOKENS_REJECTED),
            ("200 OK", OK_STREAM),
            ("200 OK", OK_STREAM),
        ])
        .await;
        let client = mock_client(base_url);

        let first = client.complete_line_with_image("sys", "hi", &[]).await;
        assert_eq!(first.unwrap(), "ok");
        // The app caches and clones clients, so a clone must not pay for the 400 again.
        let second = client
            .clone()
            .complete_line_with_image("sys", "hi", &[])
            .await;
        assert_eq!(second.unwrap(), "ok");

        let bodies = server.await.unwrap();
        assert_eq!(bodies[0]["max_tokens"], 256);
        assert!(bodies[0].get("max_completion_tokens").is_none());
        for body in &bodies[1..] {
            assert!(body.get("max_tokens").is_none());
            assert_eq!(body["max_completion_tokens"], 256);
            assert_eq!(body["messages"], bodies[0]["messages"]);
        }
    }

    #[tokio::test]
    async fn does_not_retry_other_bad_requests() {
        let (base_url, server) = mock_chat_server(vec![(
            "400 Bad Request",
            r#"{"error":{"message":"max_tokens is too large","param":"max_tokens","code":"invalid_value"}}"#,
        )])
        .await;

        let err = mock_client(base_url)
            .complete_line_with_image("sys", "hi", &[])
            .await
            .unwrap_err();

        assert!(err.to_string().contains("max_tokens is too large"));
        assert_eq!(server.await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn retries_only_once_when_the_rejection_repeats() {
        let (base_url, server) = mock_chat_server(vec![
            ("400 Bad Request", MAX_TOKENS_REJECTED),
            ("400 Bad Request", MAX_TOKENS_REJECTED),
        ])
        .await;

        let err = mock_client(base_url)
            .complete_line_with_image("sys", "hi", &[])
            .await
            .unwrap_err();

        assert!(err.to_string().contains("HTTP 400"));
        assert_eq!(server.await.unwrap().len(), 2);
    }
}
