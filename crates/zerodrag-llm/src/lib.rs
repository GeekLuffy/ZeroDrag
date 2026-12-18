use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderKind {
    OpenAi,
    Anthropic,
    Gemini,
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

/// Built-in provider presets (Western, Chinese, OpenRouter, and Local).
pub fn default_presets() -> Vec<ProviderPreset> {
    vec![
        ProviderPreset {
            kind: ProviderKind::OpenAi,
            display_name: "OpenAI".into(),
            default_base_url: "https://api.openai.com/v1".into(),
            requires_key: true,
        },
        ProviderPreset {
            kind: ProviderKind::Anthropic,
            display_name: "Anthropic (Claude)".into(),
            default_base_url: "https://api.anthropic.com/v1".into(),
            requires_key: true,
        },
        ProviderPreset {
            kind: ProviderKind::Gemini,
            display_name: "Google Gemini".into(),
            default_base_url: "https://generativelanguage.googleapis.com/v1beta".into(),
            requires_key: true,
        },
        ProviderPreset {
            kind: ProviderKind::DeepSeek,
            display_name: "DeepSeek".into(),
            default_base_url: "https://api.deepseek.com/v1".into(),
            requires_key: true,
        },
        ProviderPreset {
            kind: ProviderKind::Qwen,
            display_name: "Qwen (DashScope Intl)".into(),
            default_base_url: "https://dashscope-intl.aliyuncs.com/compatible-mode/v1".into(),
            requires_key: true,
        },
        ProviderPreset {
            kind: ProviderKind::Glm,
            display_name: "GLM (Zhipu AI)".into(),
            default_base_url: "https://open.bigmodel.cn/api/paas/v4".into(),
            requires_key: true,
        },
        ProviderPreset {
            kind: ProviderKind::Kimi,
            display_name: "Kimi (Moonshot)".into(),
            default_base_url: "https://api.moonshot.ai/v1".into(),
            requires_key: true,
        },
        ProviderPreset {
            kind: ProviderKind::OpenRouter,
            display_name: "OpenRouter".into(),
            default_base_url: "https://openrouter.ai/api/v1".into(),
            requires_key: true,
        },
        ProviderPreset {
            kind: ProviderKind::Ollama,
            display_name: "Ollama (Local)".into(),
            default_base_url: "http://127.0.0.1:11434/v1".into(),
            requires_key: false,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn includes_western_chinese_and_local_presets() {
        let presets = default_presets();
        assert!(presets.iter().any(|p| p.kind == ProviderKind::OpenAi));
        assert!(presets.iter().any(|p| p.kind == ProviderKind::DeepSeek));
        assert!(presets.iter().any(|p| p.kind == ProviderKind::Qwen));
        assert!(presets.iter().any(|p| p.kind == ProviderKind::Ollama && !p.requires_key));
    }
}
