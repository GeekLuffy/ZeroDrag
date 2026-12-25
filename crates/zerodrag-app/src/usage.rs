use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const MAX_RECENT_EVENTS: usize = 40;
/// Approximate token count for a single 1280px desktop JPEG frame across vision APIs.
const IMAGE_FRAME_TOKENS_ESTIMATE: u64 = 258;
/// Estimated average cost saved per local fast-path command (avoided ~1,200 in / ~40 out turn).
const FAST_PATH_SAVED_MICRO_USD: u64 = 150;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ModelUsage {
    pub provider: String,
    pub calls: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
    pub cost_micro_usd: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UsageEvent {
    pub timestamp_ms: u64,
    pub kind: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micro_usd: u64,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UsageLedger {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
    pub llm_calls: u64,
    pub fast_path_saved: u64,
    pub frames_skipped: u64,
    pub estimated_cost_micro_usd: u64,
    pub estimated_saved_micro_usd: u64,
    pub per_model: BTreeMap<String, ModelUsage>,
    pub recent: Vec<UsageEvent>,
}

static USAGE_STORE: OnceLock<Mutex<UsageLedger>> = OnceLock::new();

#[cfg(not(target_os = "linux"))]
pub fn usage_file_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("ZeroDrag").join("logs").join("usage.json")
}
#[cfg(target_os = "linux")]
pub fn usage_file_path() -> PathBuf {
    crate::linux::log_dir().join("usage.json")
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn store() -> &'static Mutex<UsageLedger> {
    USAGE_STORE.get_or_init(|| {
        let loaded = std::fs::read_to_string(usage_file_path())
            .ok()
            .and_then(|s| serde_json::from_str::<UsageLedger>(&s).ok())
            .unwrap_or_default();
        Mutex::new(loaded)
    })
}

fn persist(ledger: &UsageLedger) {
    let Ok(json) = serde_json::to_string_pretty(ledger) else {
        return;
    };
    let path = usage_file_path();
    let write_fn = move || {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    };
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn_blocking(write_fn);
    } else {
        write_fn();
    }
}

/// Rough token estimate (~4 chars per token) for streaming calls that omit `usageMetadata`.
pub fn estimate_text_tokens(text: &str) -> u64 {
    let chars = text.chars().count() as u64;
    if chars == 0 { 0 } else { chars.div_ceil(4) }
}

/// Published per-1M-token USD pricing converted to `(input_micro_usd_per_mtok, output_micro_usd_per_mtok)`.
/// Local loopback engines (`ollama`, `lmstudio`, `vllm`) always return `(0, 0)`.
pub fn model_rate_micro_usd_per_mtok(provider: &str, model: &str) -> (u64, u64) {
    let p = provider.to_ascii_lowercase();
    let m = model.to_ascii_lowercase();
    if matches!(p.as_str(), "ollama" | "lmstudio" | "vllm")
        || m.contains("local")
        || m.contains("qwen2.5-vl")
    {
        return (0, 0);
    }
    if p.contains("gemini") || m.contains("gemini") {
        if m.contains("pro") {
            return (1_250_000, 10_000_000);
        }
        return (100_000, 400_000);
    }
    if p.contains("anthropic") || m.contains("claude") {
        if m.contains("haiku") {
            return (800_000, 4_000_000);
        }
        return (3_000_000, 15_000_000);
    }
    if p.contains("deepseek") || m.contains("deepseek") {
        return (270_000, 1_100_000);
    }
    if p.contains("openai") || m.contains("gpt-") {
        if m.contains("mini") || m.contains("nano") {
            return (150_000, 600_000);
        }
        return (2_500_000, 10_000_000);
    }
    (200_000, 800_000)
}

#[allow(dead_code)]
pub fn estimate_cost_micro_usd(
    provider: &str,
    model: &str,
    input_tokens: u64,
    output_tokens: u64,
) -> u64 {
    estimate_cost_micro_usd_with_cache(provider, model, input_tokens, 0, output_tokens)
}

pub fn estimate_cost_micro_usd_with_cache(
    provider: &str,
    model: &str,
    input_tokens: u64,
    cached_tokens: u64,
    output_tokens: u64,
) -> u64 {
    let (in_rate, out_rate) = model_rate_micro_usd_per_mtok(provider, model);
    let p = provider.to_ascii_lowercase();
    let cached_rate = if p.contains("anthropic") {
        in_rate / 10
    } else if p.contains("gemini") {
        in_rate / 4
    } else {
        in_rate / 2
    };
    let cached = cached_tokens.min(input_tokens);
    let uncached = input_tokens.saturating_sub(cached);
    let in_cost =
        (uncached.saturating_mul(in_rate) + cached.saturating_mul(cached_rate)) / 1_000_000;
    let out_cost = output_tokens.saturating_mul(out_rate) / 1_000_000;
    in_cost.saturating_add(out_cost)
}

fn push_event(ledger: &mut UsageLedger, ev: UsageEvent) {
    ledger.recent.insert(0, ev);
    if ledger.recent.len() > MAX_RECENT_EVENTS {
        ledger.recent.truncate(MAX_RECENT_EVENTS);
    }
}

pub fn record_llm_call(
    provider: &str,
    model: &str,
    input_text_tokens: u64,
    included_image: bool,
    output_tokens: u64,
    cached_tokens: u64,
) {
    let image_tokens = if included_image {
        IMAGE_FRAME_TOKENS_ESTIMATE
    } else {
        0
    };
    let input_tokens = input_text_tokens.saturating_add(image_tokens);
    let cost = estimate_cost_micro_usd_with_cache(
        provider,
        model,
        input_tokens,
        cached_tokens,
        output_tokens,
    );

    if let Ok(mut ledger) = store().lock() {
        ledger.llm_calls = ledger.llm_calls.saturating_add(1);
        ledger.input_tokens = ledger.input_tokens.saturating_add(input_tokens);
        ledger.output_tokens = ledger.output_tokens.saturating_add(output_tokens);
        ledger.cached_tokens = ledger.cached_tokens.saturating_add(cached_tokens);
        if !included_image {
            ledger.frames_skipped = ledger.frames_skipped.saturating_add(1);
        }
        ledger.estimated_cost_micro_usd = ledger.estimated_cost_micro_usd.saturating_add(cost);

        let entry = ledger
            .per_model
            .entry(model.to_string())
            .or_insert_with(|| ModelUsage {
                provider: provider.to_string(),
                ..ModelUsage::default()
            });
        entry.calls = entry.calls.saturating_add(1);
        entry.input_tokens = entry.input_tokens.saturating_add(input_tokens);
        entry.output_tokens = entry.output_tokens.saturating_add(output_tokens);
        entry.cached_tokens = entry.cached_tokens.saturating_add(cached_tokens);
        entry.cost_micro_usd = entry.cost_micro_usd.saturating_add(cost);

        push_event(
            &mut ledger,
            UsageEvent {
                timestamp_ms: now_epoch_ms(),
                kind: "llm".to_string(),
                model: model.to_string(),
                input_tokens,
                output_tokens,
                cost_micro_usd: cost,
                detail: if included_image {
                    "frame + text".to_string()
                } else {
                    "text only (frame skipped)".to_string()
                },
            },
        );
        persist(&ledger);
    }
}

pub fn record_fast_path(summary: &str) {
    if let Ok(mut ledger) = store().lock() {
        ledger.fast_path_saved = ledger.fast_path_saved.saturating_add(1);
        ledger.frames_skipped = ledger.frames_skipped.saturating_add(1);
        ledger.estimated_saved_micro_usd = ledger
            .estimated_saved_micro_usd
            .saturating_add(FAST_PATH_SAVED_MICRO_USD);
        let short: String = summary.chars().take(72).collect();
        push_event(
            &mut ledger,
            UsageEvent {
                timestamp_ms: now_epoch_ms(),
                kind: "fast_path".to_string(),
                model: "local".to_string(),
                input_tokens: 0,
                output_tokens: 0,
                cost_micro_usd: 0,
                detail: short,
            },
        );
        persist(&ledger);
    }
}

pub fn snapshot() -> UsageLedger {
    store().lock().map(|l| l.clone()).unwrap_or_default()
}

pub fn reset() -> UsageLedger {
    let fresh = UsageLedger::default();
    if let Ok(mut ledger) = store().lock() {
        *ledger = fresh.clone();
        persist(&ledger);
    }
    fresh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_tokens_and_local_zero_cost() {
        assert_eq!(estimate_text_tokens(""), 0);
        assert_eq!(estimate_text_tokens("abcd"), 1);
        assert_eq!(estimate_text_tokens("abcde"), 2);
        assert_eq!(estimate_cost_micro_usd("ollama", "llava", 10_000, 500), 0);
        assert_eq!(estimate_cost_micro_usd("lmstudio", "qwen", 10_000, 500), 0);
        assert!(estimate_cost_micro_usd("gemini", "gemini-2.5-flash", 1_000_000, 1_000_000) > 0);
    }

    #[test]
    fn pricing_distinguishes_flash_and_pro_tiers() {
        let flash = estimate_cost_micro_usd("gemini", "gemini-2.5-flash", 1_000_000, 0);
        let pro = estimate_cost_micro_usd("gemini", "gemini-2.5-pro", 1_000_000, 0);
        assert!(pro > flash);
    }
}
