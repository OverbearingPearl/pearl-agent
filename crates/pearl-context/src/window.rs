//! window --- the context window a model actually has, and where work starts
//! compressing it.
//!
//! The human does not set this. A model's window is a fact about the model,
//! resolved here from the model id (and a house/model table) with a
//! conservative family fallback. The compression point is one fixed rule:
//! the earlier of ninety percent of the window and the window less the
//! twenty-thousand-token
//! safety reserve. A summary replaces older history at that point, leaving the
//! tail and the reserve for the next round.

/// The share of the window at which history starts compressing.
pub const COMPRESSION_PERCENT: u32 = 90;
/// The tokens kept free for the next answer and the next request.
pub const SAFETY_TOKENS: u32 = 20_000;
/// The fallback for a model id no table or family knows. Conservative on
/// purpose: an unknown model compresses early instead of overflowing late.
pub const DEFAULT_WINDOW: u32 = 128_000;

/// The context policy for one model call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextBudget {
    /// The model's context window, in tokens.
    pub window: u32,
    /// The estimated request size at which history is summarized.
    pub compress_at: u32,
    /// The headroom left under `window` by the fixed rule.
    pub safety: u32,
}

impl ContextBudget {
    /// The fixed policy for a window of `window` tokens.
    ///
    /// Compression starts at `min(90% of window, window - 20k)`. On a window
    /// larger than 200k the ninety-percent line comes first; between 20k and
    /// 200k the twenty-thousand reserve comes first. Tiny windows still get a
    /// usable fraction rather than a zero threshold.
    pub fn for_window(window: u32) -> Self {
        let window = window.max(1);
        let ninety = (u64::from(window) * u64::from(COMPRESSION_PERCENT) / 100) as u32;
        let safe = window.saturating_sub(SAFETY_TOKENS);
        let compress_at = if safe == 0 {
            ninety.max(1)
        } else {
            ninety.min(safe).max(1)
        };
        Self {
            window,
            compress_at,
            safety: window.saturating_sub(compress_at),
        }
    }

    /// The policy for a model id.
    pub fn for_model(model: &str) -> Self {
        Self::for_window(context_window_for_model(model))
    }

    /// Whether a request of `tokens` has reached the compression line.
    pub fn reached(&self, tokens: u32) -> bool {
        tokens >= self.compress_at
    }

    /// Whether a request of `tokens` is over the line and needs an alert.
    pub fn over(&self, tokens: u32) -> bool {
        tokens > self.compress_at
    }

    /// The share of the window that would be filled at `tokens`, capped at 999.
    pub fn percent(&self, tokens: u32) -> u32 {
        (u64::from(tokens) * 100 / u64::from(self.window.max(1))).min(999) as u32
    }
}

/// The context window for `(house, model)`, resolved without a user setting.
///
/// A known model id wins. Otherwise the house's own default is used, and only
/// an unknown house falls back to [`DEFAULT_WINDOW`]. Never zero, never a
/// number the human typed.
pub fn context_window(house: &str, model: &str) -> u32 {
    known_window_for_model(model).unwrap_or_else(|| {
        match house.trim().to_ascii_lowercase().as_str() {
            "anthropic" => 200_000,
            "google" | "gemini" | "google-vertex" | "google-vertex-anthropic" => 1_000_000,
            "xai" | "grok" => 256_000,
            "moonshot" | "kimi" => 256_000,
            "openai" => 128_000,
            "deepseek" | "dashscope" | "qwen" | "bigmodel" | "zhipu" => 128_000,
            _ => DEFAULT_WINDOW,
        }
    })
}

/// The context window for `model`, without a house to disambiguate an unknown
/// id. Known exact entries and model families are used; every unknown model
/// falls back to [`DEFAULT_WINDOW`].
pub fn context_window_for_model(model: &str) -> u32 {
    known_window_for_model(model).unwrap_or(DEFAULT_WINDOW)
}

fn known_window_for_model(model: &str) -> Option<u32> {
    let raw = model.trim().to_ascii_lowercase();
    if raw.is_empty() {
        return None;
    }
    // A deployment may state its window after the last colon, e.g.
    // `deepseek-v4.1-flash:peft:262144`.
    if let Some(n) = raw.rsplit(':').next().and_then(|s| s.parse::<u32>().ok())
        && (4_096..=100_000_000).contains(&n)
    {
        return Some(n);
    }
    let base = raw
        .rsplit('/')
        .next()
        .unwrap_or(&raw)
        .split('@')
        .next()
        .unwrap_or(&raw)
        .trim();

    // Values copied from FreeHand's provider model table (the exact model
    // ids it keeps for GET /models omissions and its family fallbacks).
    const EXACT: &[(&str, u32)] = &[
        ("gpt-6.2-astra", 1_050_000),
        ("gpt-6.2-astra-pro", 922_000),
        ("gpt-6.2-sol", 1_050_000),
        ("gpt-6.2-sol-pro", 922_000),
        ("gpt-6.1-sol", 500_000),
        ("gpt-6.1-terra", 1_050_000),
        ("gpt-6-astra", 272_000),
        ("gpt-6-astra-fast", 1_050_000),
        ("gpt-6-astra-pro", 1_050_000),
        ("gpt-6-sol", 272_000),
        ("gpt-6-luna", 272_000),
        ("gpt-5.6-sol", 272_000),
        ("gpt-5.6-terra", 272_000),
        ("gpt-5.6-luna", 272_000),
        ("gpt-5.4", 400_000),
        ("gpt-5.2", 400_000),
        ("gpt-5.1", 400_000),
        ("gpt-5", 400_000),
        ("gpt-4.1-mini", 1_000_000),
        ("gpt-4.1-nano", 1_000_000),
        ("gpt-4.1", 1_000_000),
        ("gpt-4o-mini", 128_000),
        ("gpt-4o", 128_000),
        ("claude-fable-5-2", 1_000_000),
        ("claude-fable-5-1", 1_000_000),
        ("claude-fable-5", 1_000_000),
        ("claude-opus-5-5", 1_000_000),
        ("claude-opus-5", 1_000_000),
        ("claude-opus-4-8", 1_000_000),
        ("claude-opus-4-7", 1_000_000),
        ("claude-opus-4-6", 1_000_000),
        ("claude-opus-4-5", 200_000),
        ("claude-opus-4-1", 200_000),
        ("claude-opus-4", 200_000),
        ("claude-sonnet-5-5", 1_000_000),
        ("claude-sonnet-5", 1_000_000),
        ("claude-sonnet-4-6", 1_000_000),
        ("claude-sonnet-4-5", 200_000),
        ("claude-sonnet-4", 200_000),
        ("claude-haiku-5-5", 1_000_000),
        ("claude-haiku-4-5", 200_000),
        ("claude-3.7-sonnet", 200_000),
        ("gemini-4-neon", 1_048_576),
        ("gemini-4-hydrogen", 1_048_576),
        ("gemini-4-carbon", 1_048_576),
        ("gemini-4-argon", 1_048_576),
        ("gemini-4", 1_048_576),
        ("gemini-3.8-flash", 1_048_576),
        ("gemini-3.1-pro-preview", 1_048_576),
        ("gemini-3-pro-preview", 1_000_000),
        ("gemini-2.5-pro", 1_048_576),
        ("gemini-2.5-flash", 1_048_576),
        ("deepseek-v4.1-flash", 1_048_576),
        ("deepseek-v4-pro", 1_048_576),
        ("deepseek-v4-flash", 1_048_576),
        ("deepseek-flash", 1_000_000),
        ("deepseek-chat", 128_000),
        ("deepseek-reasoner", 128_000),
        ("deepseek-r1", 128_000),
        ("deepseek-v3.1", 128_000),
        ("deepseek-v3", 128_000),
        ("kimi-k3.1-pro", 1_048_576),
        ("kimi-k3", 1_048_576),
        ("kimi-k2.7-code", 262_144),
        ("kimi-k2.6", 262_144),
        ("qwen4-max", 1_000_000),
        ("qwen3.8-max", 1_000_000),
        ("qwen3.8-flash", 1_000_000),
        ("qwen3-coder", 262_144),
        ("glm-5.3", 1_048_576),
        ("glm-5.3-flash", 1_048_576),
        ("glm-5", 200_000),
        ("glm-4.7", 200_000),
        ("minimax-m3.1-flash", 1_048_576),
        ("minimax-m3", 1_000_000),
        ("mistral-large-4-0", 1_048_576),
        ("mistral-large-4", 1_048_576),
        ("devstral-2512", 262_144),
        ("gpt-oss-120b", 131_072),
        ("grok-4.7", 500_000),
        ("grok-4.6", 500_000),
        ("grok-4.5", 500_000),
        ("grok-4-7", 500_000),
        ("grok-4", 256_000),
    ];
    if let Some((_, window)) = EXACT.iter().find(|(name, _)| *name == base) {
        return Some(*window);
    }

    let has = |needle: &str| base.contains(needle);
    if has("gpt-6-astra") {
        Some(272_000)
    } else if has("gpt-6") {
        Some(1_050_000)
    } else if has("gpt-5.6") {
        Some(272_000)
    } else if has("gpt-5") {
        Some(400_000)
    } else if has("gpt-4.1") {
        Some(1_000_000)
    } else if has("gpt-4") || has("gpt-3.5") {
        Some(128_000)
    } else if base.starts_with("o1") || base.starts_with("o3") || base.starts_with("o4") {
        Some(200_000)
    } else if has("claude") {
        Some(if has("1m") { 1_000_000 } else { 200_000 })
    } else if has("gemini-1.5-pro") {
        Some(2_000_000)
    } else if has("gemini") {
        Some(1_048_576)
    } else if has("deepseek-flash") || has("deepseek-v4") {
        Some(1_048_576)
    } else if has("deepseek-r1") || has("deepseek-v3") {
        Some(128_000)
    } else if has("deepseek") {
        Some(128_000)
    } else if has("qwen3-coder") {
        Some(262_144)
    } else if has("qwen4") || has("qwen3.8") {
        Some(1_000_000)
    } else if has("qwen") {
        Some(128_000)
    } else if has("glm-5.3") {
        Some(1_048_576)
    } else if has("glm-5") {
        Some(200_000)
    } else if has("glm") {
        Some(128_000)
    } else if has("kimi-k3") {
        Some(1_048_576)
    } else if has("kimi") {
        Some(262_144)
    } else if has("grok-4-7") || has("grok-4.7") || has("grok-4.6") || has("grok-4.5") {
        Some(500_000)
    } else if has("grok") {
        Some(256_000)
    } else if has("llama-4") {
        Some(131_072)
    } else if has("llama") {
        Some(128_000)
    } else if has("mistral-large-4") {
        Some(1_048_576)
    } else if has("mistral") {
        Some(128_000)
    } else if has("minimax-m3") {
        Some(1_000_000)
    } else if has("minimax") {
        Some(204_800)
    } else {
        None
    }
}

/// Read a real window out of a provider's context-overflow refusal.
///
/// Endpoints usually name the maximum in the message ("maximum context length
/// is 128000 tokens" or "210000 tokens > 200000 maximum"). The smallest token
/// count in the message that is plausibly a window is taken, so a request size
/// beside the ceiling does not become the ceiling. `None` when the message
/// names no number, or names one larger than the current budget.
pub fn window_from_overflow(message: &str, current: u32) -> Option<u32> {
    let mut best: Option<u32> = None;
    let mut digits = String::new();
    for ch in message.chars().chain(std::iter::once(' ')) {
        if ch.is_ascii_digit() {
            digits.push(ch);
            continue;
        }
        if !digits.is_empty() {
            if let Ok(n) = digits.parse::<u32>() {
                if (4_096..=100_000_000).contains(&n) {
                    best = Some(best.map_or(n, |b| b.min(n)));
                }
            }
            digits.clear();
        }
    }
    best.filter(|n| *n < current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_the_model_fact_not_a_knob() {
        assert_eq!(context_window_for_model("deepseek-chat"), 128_000);
        assert_eq!(context_window_for_model("deepseek-flash"), 1_000_000);
        assert_eq!(context_window_for_model("openai/gpt-6-astra"), 272_000);
        assert_eq!(context_window_for_model("claude-opus-4-8"), 1_000_000);
        assert_eq!(context_window_for_model("some-local-model"), DEFAULT_WINDOW);
        assert_eq!(context_window("anthropic", "opaque-local"), 200_000);
        assert_eq!(context_window("deepseek", "deepseek-flash"), 1_000_000);
    }

    #[test]
    fn compression_starts_at_ninety_percent_with_a_twenty_k_safety_floor() {
        // 128k: 90% = 115,200; window - 20k = 108,000 -> the reserve wins.
        let small = ContextBudget::for_window(128_000);
        assert_eq!(small.compress_at, 108_000);
        assert_eq!(small.safety, 20_000);
        // 200k: both rules meet at 180,000.
        assert_eq!(ContextBudget::for_window(200_000).compress_at, 180_000);
        // 1.05M: 90% is 945,000, below window - 20k, leaving 105k headroom.
        let large = ContextBudget::for_window(1_050_000);
        assert_eq!(large.compress_at, 945_000);
        assert_eq!(large.safety, 105_000);
        assert!(small.reached(108_000));
        assert!(!small.over(108_000));
        assert!(small.over(108_001));
    }

    #[test]
    fn a_quiet_overflow_names_the_window() {
        assert_eq!(
            window_from_overflow("maximum context length is 64000 tokens", 128_000),
            Some(64_000)
        );
        assert_eq!(
            window_from_overflow("210000 tokens > 200000 maximum", 1_000_000),
            Some(200_000)
        );
        assert_eq!(
            window_from_overflow("context length exceeded", 128_000),
            None
        );
    }
}
