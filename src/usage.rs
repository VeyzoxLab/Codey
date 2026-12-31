//! Token usage tracking and approximate per-model cost estimation.

use serde_json::{Value, json};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
    pub reasoning_tokens: u64,
    pub estimated: bool,
}

impl TokenUsage {
    pub fn is_empty(&self) -> bool {
        self.input_tokens == 0 && self.output_tokens == 0
    }
    pub fn add(&mut self, other: &TokenUsage) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.cached_tokens = self.cached_tokens.saturating_add(other.cached_tokens);
        self.reasoning_tokens = self.reasoning_tokens.saturating_add(other.reasoning_tokens);
        self.estimated |= other.estimated;
    }
    pub fn total(&self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }
    pub fn to_json(&self, est_cost_usd: f64) -> Value {
        json!({
            "inputTokens": self.input_tokens,
            "outputTokens": self.output_tokens,
            "cachedTokens": self.cached_tokens,
            "reasoningTokens": self.reasoning_tokens,
            "totalTokens": self.total(),
            "estimated": self.estimated,
            "estCostUsd": est_cost_usd,
        })
    }
}

/// Fast UTF-8 byte-based fallback token estimator (~4 bytes/token).
pub fn estimate_tokens(text: &str) -> u64 {
    if text.is_empty() {
        0
    } else {
        (text.len() as u64).div_ceil(4)
    }
}

pub fn estimate_messages_tokens(system: &str, messages: &[Value]) -> u64 {
    let mut bytes = system.len() as u64;
    for m in messages {
        bytes += m["content"].to_string().len() as u64;
        if let Some(calls) = m["tool_calls"].as_array() {
            for c in calls {
                bytes += c.to_string().len() as u64;
            }
        }
    }
    bytes.div_ceil(4)
}

/// Approximate the prompt budget consumed by tool schemas sent to the model.
pub fn estimate_tools_tokens(tools: &[Value]) -> u64 {
    let mut bytes: u64 = 0;
    for tool in tools {
        bytes = bytes.saturating_add(tool.to_string().len() as u64 + 64);
    }
    bytes.div_ceil(4)
}

// Exact provider + model keys allow custom endpoints to price their aliases.
// Amounts are USD per million tokens. Overrides apply only to future calls.
pub fn configured_cost(pricing: &Value, provider: &str, model: &str, usage: &TokenUsage) -> f64 {
    let row = &pricing[provider][model];
    let rate = |key: &str| {
        row[key]
            .as_f64()
            .filter(|v| (0.0..=1_000_000.0).contains(v))
    };
    match (rate("input"), rate("output"), rate("cached")) {
        (Some(input), Some(output), Some(cached)) => charge(usage, input, output, cached),
        _ => estimate_cost_usd(provider, model, usage),
    }
}

/// Approximate USD cost per call using published list-price tiers (USD per 1M tokens).
/// Local providers always cost $0.0.
pub fn estimate_cost_usd(provider: &str, model: &str, usage: &TokenUsage) -> f64 {
    if matches!(provider, "ollama" | "lmstudio" | "vllm" | "openwebui" | "") {
        return 0.0;
    }
    let m = model.to_ascii_lowercase();
    let (in_per_m, out_per_m, cached_per_m) = if m.contains("opus") {
        (15.0, 75.0, 1.5)
    } else if m.contains("sonnet") || m.contains("claude-4") || m.contains("claude-3-7") {
        (3.0, 15.0, 0.3)
    } else if m.contains("haiku") {
        (0.8, 4.0, 0.08)
    } else if m.contains("gpt-5") && m.contains("mini") {
        (0.25, 2.0, 0.025)
    } else if m.contains("gpt-5")
        || m.contains("gpt-4.1") && !m.contains("mini") && !m.contains("nano")
    {
        (2.0, 8.0, 0.5)
    } else if m.contains("gpt-4o-mini") || m.contains("mini") || m.contains("nano") {
        (0.15, 0.6, 0.075)
    } else if m.contains("gpt-4o") || m.contains("o3") || m.contains("o4") || m.contains("codex") {
        (2.5, 10.0, 1.25)
    } else if m.contains("gemini") && m.contains("flash-lite") {
        (0.1, 0.4, 0.025)
    } else if m.contains("gemini") && m.contains("flash") {
        (0.3, 2.5, 0.075)
    } else if m.contains("gemini") && m.contains("pro") {
        (1.25, 10.0, 0.31)
    } else if m.contains("deepseek") && (m.contains("reasoner") || m.contains("r1")) {
        (0.55, 2.19, 0.14)
    } else if m.contains("deepseek") {
        (0.27, 1.1, 0.07)
    } else if m.contains("qwen") {
        (0.4, 1.2, 0.1)
    } else if m.contains("grok") {
        (3.0, 15.0, 0.75)
    } else if m.contains("llama") || m.contains("mistral-small") {
        (0.2, 0.6, 0.05)
    } else {
        (1.0, 3.0, 0.25)
    };
    charge(usage, in_per_m, out_per_m, cached_per_m)
}

fn charge(usage: &TokenUsage, in_per_m: f64, out_per_m: f64, cached_per_m: f64) -> f64 {
    let cached = usage.cached_tokens.min(usage.input_tokens);
    let uncached_in = usage.input_tokens - cached;
    let cost = (uncached_in as f64 * in_per_m
        + cached as f64 * cached_per_m
        + usage.output_tokens as f64 * out_per_m)
        / 1_000_000.0;
    (cost * 1_000_000.0).round() / 1_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pricing_and_fallback() {
        let u = TokenUsage {
            input_tokens: 1_000_000,
            output_tokens: 100_000,
            cached_tokens: 500_000,
            reasoning_tokens: 0,
            estimated: false,
        };
        assert_eq!(estimate_cost_usd("ollama", "qwen3:8b", &u), 0.0);
        let rates = json!({"custom":{"alias":{"input":2,"output":4,"cached":0.5}}});
        assert_eq!(configured_cost(&rates, "custom", "alias", &u), 1.65);
        assert_eq!(
            configured_cost(&rates, "other", "alias", &u),
            estimate_cost_usd("other", "alias", &u)
        );
        assert_eq!(
            configured_cost(
                &json!({"custom":{"alias":{"input":-1}}}),
                "custom",
                "alias",
                &u
            ),
            estimate_cost_usd("custom", "alias", &u)
        );
        let claude = estimate_cost_usd("anthropic", "claude-sonnet-4-6", &u);
        assert!((claude - (1.5 + 0.15 + 1.5)).abs() < 0.001);
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("abcde"), 2);
    }
}
