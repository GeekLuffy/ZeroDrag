pub mod anthropic;
pub mod gemini;
pub mod openai_compat;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderKind {
    Gemini,
    OpenAi,
    Anthropic,
    DeepSeek,
    Qwen,
    Glm,
    Kimi,
    OpenRouter,
    Ollama,
    LmStudio,
    Vllm,
    OpenAiCompatible,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderPreset {
    pub kind: ProviderKind,
    pub display_name: String,
    pub default_base_url: String,
    pub requires_key: bool,
    pub recommended: bool,
    pub supports_live_chat: bool,
    pub note: String,
}

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("missing API key for {0}")]
    MissingKey(String),
    #[error("unsupported capability: {0}")]
    UnsupportedCapability(&'static str),
    #[error("transport error: {0}")]
    Transport(String),
}

#[async_trait]
pub trait ModelProvider: Send + Sync {
    fn kind(&self) -> ProviderKind;
    async fn complete_line(&self, prompt: &str) -> Result<String, ProviderError>;
}

/// Built-in provider presets (Gemini highlighted as primary recommended BYOK + Live Chat).
pub fn default_presets() -> Vec<ProviderPreset> {
    vec![
        ProviderPreset {
            kind: ProviderKind::Gemini,
            display_name: "Google Gemini".into(),
            default_base_url: "https://generativelanguage.googleapis.com/v1beta".into(),
            requires_key: true,
            recommended: true,
            supports_live_chat: true,
            note: "Recommended: fast, user-friendly, native Multimodal Live voice & screen chat"
                .into(),
        },
        ProviderPreset {
            kind: ProviderKind::OpenAi,
            display_name: "OpenAI".into(),
            default_base_url: "https://api.openai.com/v1".into(),
            requires_key: true,
            recommended: false,
            supports_live_chat: true,
            note: "Responses API + Realtime WebSocket".into(),
        },
        ProviderPreset {
            kind: ProviderKind::Anthropic,
            display_name: "Anthropic (Claude)".into(),
            default_base_url: "https://api.anthropic.com/v1".into(),
            requires_key: true,
            recommended: false,
            supports_live_chat: false,
            note: "Messages API + Computer Use".into(),
        },
        ProviderPreset {
            kind: ProviderKind::DeepSeek,
            display_name: "DeepSeek".into(),
            default_base_url: "https://api.deepseek.com/v1".into(),
            requires_key: true,
            recommended: false,
            supports_live_chat: false,
            note: "OpenAI-compatible (echoes reasoning_content)".into(),
        },
        ProviderPreset {
            kind: ProviderKind::Qwen,
            display_name: "Qwen (DashScope Intl)".into(),
            default_base_url: "https://dashscope-intl.aliyuncs.com/compatible-mode/v1".into(),
            requires_key: true,
            recommended: false,
            supports_live_chat: false,
            note: "OpenAI-compatible (Intl / Mainland region-matched)".into(),
        },
        ProviderPreset {
            kind: ProviderKind::Glm,
            display_name: "GLM (Zhipu AI)".into(),
            default_base_url: "https://open.bigmodel.cn/api/paas/v4".into(),
            requires_key: true,
            recommended: false,
            supports_live_chat: false,
            note: "OpenAI-compatible v4 endpoint".into(),
        },
        ProviderPreset {
            kind: ProviderKind::Kimi,
            display_name: "Kimi (Moonshot)".into(),
            default_base_url: "https://api.moonshot.ai/v1".into(),
            requires_key: true,
            recommended: false,
            supports_live_chat: false,
            note: "OpenAI-compatible endpoint".into(),
        },
        ProviderPreset {
            kind: ProviderKind::OpenRouter,
            display_name: "OpenRouter".into(),
            default_base_url: "https://openrouter.ai/api/v1".into(),
            requires_key: true,
            recommended: false,
            supports_live_chat: false,
            note: "Multi-vendor router".into(),
        },
        ProviderPreset {
            kind: ProviderKind::OpenAiCompatible,
            display_name: "OpenAI-compatible".into(),
            default_base_url: "http://127.0.0.1:8000/v1".into(),
            requires_key: false,
            recommended: false,
            supports_live_chat: false,
            note: "Custom endpoint. Use HTTPS for remote servers. A key is optional.".into(),
        },
        ProviderPreset {
            kind: ProviderKind::LmStudio,
            display_name: "LM Studio (Local)".into(),
            default_base_url: "http://127.0.0.1:1234/v1".into(),
            requires_key: false,
            recommended: false,
            supports_live_chat: false,
            note: "Discover models from the local server.".into(),
        },
        ProviderPreset {
            kind: ProviderKind::Ollama,
            display_name: "Ollama (Local)".into(),
            default_base_url: "http://127.0.0.1:11434/v1".into(),
            requires_key: false,
            recommended: false,
            supports_live_chat: false,
            note: "100% offline local models".into(),
        },
        ProviderPreset {
            kind: ProviderKind::Vllm,
            display_name: "vLLM (Local)".into(),
            default_base_url: "http://127.0.0.1:8000/v1".into(),
            requires_key: false,
            recommended: false,
            supports_live_chat: false,
            note: "Local vLLM OpenAI-compatible server".into(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gemini_is_recommended_with_live_chat() {
        let presets = default_presets();
        let gemini = presets
            .iter()
            .find(|p| p.kind == ProviderKind::Gemini)
            .unwrap();
        assert!(gemini.recommended);
        assert!(gemini.supports_live_chat);
    }

    #[test]
    fn includes_western_chinese_and_local_presets() {
        let presets = default_presets();
        assert!(presets.iter().any(|p| p.kind == ProviderKind::OpenAi));
        assert!(presets.iter().any(|p| p.kind == ProviderKind::DeepSeek));
        assert!(presets.iter().any(|p| p.kind == ProviderKind::Qwen));
        assert!(
            presets
                .iter()
                .any(|p| p.kind == ProviderKind::Ollama && !p.requires_key)
        );
    }
}

// Borrow complete lines directly. Assemble fragmented bytes before decoding UTF-8.
fn feed_lines(tail: &mut Vec<u8>, chunk: &[u8], mut emit: impl FnMut(&str) -> bool) {
    for part in chunk.split_inclusive(|&byte| byte == b'\n') {
        let Some(body) = part.strip_suffix(b"\n") else {
            tail.extend_from_slice(part);
            return;
        };
        let bytes = if tail.is_empty() {
            body
        } else {
            tail.extend_from_slice(body);
            tail.as_slice()
        };
        let line = bytes.strip_suffix(b"\r").unwrap_or(bytes);
        let keep_reading = emit(&String::from_utf8_lossy(line));
        tail.clear();
        if !keep_reading {
            break;
        }
    }
}

#[test]
fn stream_lines_survive_every_chunk_boundary() {
    let input = "data: caf\u{e9} \u{1f680}\r\n\nstop\nignored\n".as_bytes();
    for split in 0..=input.len() {
        let mut tail = Vec::new();
        let mut lines = Vec::new();
        for chunk in [&input[..split], &input[split..]] {
            feed_lines(&mut tail, chunk, |line| {
                lines.push(line.to_owned());
                line != "stop"
            });
            if lines.len() == 3 {
                break;
            }
        }
        assert_eq!(lines, ["data: caf\u{e9} \u{1f680}", "", "stop"]);
        assert!(tail.is_empty());
    }
}
