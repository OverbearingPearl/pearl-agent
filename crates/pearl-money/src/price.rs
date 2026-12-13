//! price --- a rate card, and the arithmetic that prices a bill.
//!
//! Token counts are facts the endpoint reported. Money is not: it needs a
//! rate, a currency, a date and the conditions under which the rate applied.
//! Nothing here invents a rate. A card comes from a source and says when it
//! was checked; without one the surface shows tokens and says no more.

use serde_json::Value;

/// A price per token in billionths of the vendor's currency. Integers,
/// because a displayed amount that is wrong in the fourth decimal is still a
/// claim about money. OpenRouter publishes strings for exactly this reason.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rate {
    pub prompt: u64,
    pub completion: u64,
    pub cached: u64,
}

/// One conditional rate. A condition that names more than one field requires
/// all of them; price fields left out inherit the card's base rate, as
/// OpenRouter's overrides do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Override {
    pub min_prompt_tokens: Option<u64>,
    /// Bit zero is Sunday, matching `utc_days` in OpenRouter's catalog.
    pub days: u8,
    pub start: Option<u32>,
    pub end: Option<u32>,
    pub rate: Rate,
    pub has_prompt: bool,
    pub has_completion: bool,
    pub has_cached: bool,
}

/// One model's rate card. `key` is the model id as the source names it; a
/// card never claims to price a house it did not come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub key: String,
    pub currency: String,
    pub rate: Rate,
    pub overrides: Vec<Override>,
    pub source: String,
    pub checked_at: Option<String>,
}

impl Override {
    fn applies(&self, at: i64, up: u64) -> bool {
        if self.min_prompt_tokens.is_some_and(|min| up <= min) {
            return false;
        }
        if self.days != 0 {
            let (day, clock) = utc(at);
            if self.days & (1 << day) == 0 {
                return false;
            }
            if let (Some(start), Some(end)) = (self.start, self.end) {
                if !between(clock, start, end) {
                    return false;
                }
            }
        } else if let (Some(start), Some(end)) = (self.start, self.end) {
            if !between(utc(at).1, start, end) {
                return false;
            }
        }
        true
    }
}

/// Half-open UTC windows, including ones that cross midnight.
fn between(clock: u32, start: u32, end: u32) -> bool {
    if start == end {
        return false;
    }
    if start < end {
        start <= clock && clock < end
    } else {
        clock >= start || clock < end
    }
}

/// The weekday and HHMM clock of a millisecond stamp, in UTC. Vendors that
/// publish peak hours in their own time zone put the offset into the card;
/// this program never reads the machine's local time into a money decision.
fn utc(at: i64) -> (u8, u32) {
    let days = at.div_euclid(86_400_000);
    let day = (days + 4).rem_euclid(7) as u8; // 1970-01-01 was a Thursday.
    let seconds = at.rem_euclid(86_400_000) / 1000;
    let clock = ((seconds / 3600) * 100 + (seconds % 3600) / 60) as u32;
    (day, clock)
}

/// The rate that applied to this request: the last matching override wins,
/// field by field, with the base filling what it left out.
pub fn rate_at(card: &Card, at: i64, up: u64) -> Rate {
    let mut rate = card.rate;
    for rule in &card.overrides {
        if !rule.applies(at, up) {
            continue;
        }
        if rule.has_prompt {
            rate.prompt = rule.rate.prompt;
        }
        if rule.has_completion {
            rate.completion = rule.rate.completion;
        }
        if rule.has_cached {
            rate.cached = rule.rate.cached;
        }
    }
    rate
}

/// Money the endpoint reported, said in the shape the eye can compare with
/// an estimate. No card is needed and no arithmetic is done: this is what the
/// vendor said it charged, in USD.
pub fn actual(nano: u64) -> String {
    let digits = if nano < 10_000_000 { 6 } else { 4 };
    format!("actual {:.*} USD", digits, nano as f64 / 1e9)
}

/// What a billed request would have cost under this card, as the human reads
/// it: value, currency, and `est` so nobody mistakes arithmetic for an
/// invoice. `None` when the bill is empty or the card has no rate.
pub fn estimate(card: &Card, cost: &pearl_core::Cost, at: i64) -> Option<String> {
    if cost.rounds == 0 {
        return None;
    }
    if let Some(nano) = cost.actual_usd_nano {
        return Some(actual(nano));
    }
    let cached = u64::from(cost.cached).min(u64::from(cost.up));
    let fresh = u64::from(cost.up) - cached;
    let rate = rate_at(card, at, u64::from(cost.up));
    let nano = fresh
        .saturating_mul(rate.prompt)
        .saturating_add(cached.saturating_mul(rate.cached))
        .saturating_add(u64::from(cost.down).saturating_mul(rate.completion));
    if nano == 0 {
        return None;
    }
    // Below a cent, four decimals would round a real charge away. The line
    // grows one digit rather than claim a round task cost nothing.
    let digits = if nano < 10_000_000 { 6 } else { 4 };
    let amount = format!("{:.*}", digits, nano as f64 / 1e9);
    Some(format!("est {amount} {}", card.currency))
}

fn nano(value: &str) -> Option<u64> {
    let n: f64 = value.parse().ok()?;
    if !n.is_finite() || n < 0.0 {
        return None;
    }
    Some((n * 1e9).round() as u64)
}

/// Read the public OpenRouter catalog. Prices there are USD per token, as
/// strings, with conditional overrides for long context and UTC peak hours.
/// A malformed number is dropped rather than read as zero -- the one bad
/// value seen in the wild was `9m0.3`, and a zero would have made a paid
/// request look free.
pub fn load_openrouter(body: &str) -> Vec<Card> {
    let root: Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let Some(models) = root.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    models
        .iter()
        .filter_map(|model| {
            let key = model.get("id")?.as_str()?;
            let pricing = model.get("pricing")?;
            let prompt = nano(pricing.get("prompt")?.as_str()?)?;
            let completion = nano(pricing.get("completion")?.as_str()?)?;
            let cached = pricing
                .get("input_cache_read")
                .and_then(Value::as_str)
                .and_then(nano)
                .unwrap_or(prompt);
            let mut card = Card {
                key: key.to_string(),
                currency: String::from("USD"),
                rate: Rate {
                    prompt,
                    completion,
                    cached,
                },
                overrides: Vec::new(),
                source: String::from("openrouter /api/v1/models"),
                checked_at: None,
            };
            if let Some(list) = pricing.get("overrides").and_then(Value::as_array) {
                for rule in list {
                    if let Some(one) = read_override(rule) {
                        card.overrides.push(one);
                    }
                }
            }
            Some(card)
        })
        .collect()
}

fn read_override(value: &Value) -> Option<Override> {
    let known = [
        "min_prompt_tokens",
        "utc_days",
        "utc_start",
        "utc_end",
        "prompt",
        "completion",
        "input_cache_read",
        "input_cache_write",
        "input_cache_write_1h",
    ];
    // An unfamiliar condition cannot be honoured. Skipping the whole override
    // is safer than applying a peak discount that was meant for another day.
    if value
        .as_object()?
        .keys()
        .any(|key| !known.contains(&key.as_str()))
    {
        return None;
    }
    let mut rule = Override::default();
    rule.min_prompt_tokens = value.get("min_prompt_tokens").and_then(Value::as_u64);
    if let Some(days) = value.get("utc_days").and_then(Value::as_array) {
        for day in days {
            let mask = match day.as_str().unwrap_or("") {
                "sunday" => 1,
                "monday" => 2,
                "tuesday" => 4,
                "wednesday" => 8,
                "thursday" => 16,
                "friday" => 32,
                "saturday" => 64,
                _ => 0,
            };
            rule.days |= mask;
        }
    }
    rule.start = value
        .get("utc_start")
        .and_then(Value::as_u64)
        .map(|n| n as u32);
    rule.end = value
        .get("utc_end")
        .and_then(Value::as_u64)
        .map(|n| n as u32);
    if let Some(v) = value.get("prompt").and_then(Value::as_str).and_then(nano) {
        rule.rate.prompt = v;
        rule.has_prompt = true;
    }
    if let Some(v) = value
        .get("completion")
        .and_then(Value::as_str)
        .and_then(nano)
    {
        rule.rate.completion = v;
        rule.has_completion = true;
    }
    if let Some(v) = value
        .get("input_cache_read")
        .and_then(Value::as_str)
        .and_then(nano)
    {
        rule.rate.cached = v;
        rule.has_cached = true;
    }
    Some(rule)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pearl_core::Cost;

    fn card() -> Card {
        Card {
            key: "deepseek/deepseek-v4.1-flash".into(),
            currency: String::from("USD"),
            rate: Rate {
                prompt: 150, // 0.15 USD per 1M tokens, per token here
                completion: 600,
                cached: 6,
            },
            overrides: vec![Override {
                days: 0b0011_1110, // Monday to Friday (Sunday is bit zero)
                start: Some(100),
                end: Some(400),
                rate: Rate {
                    prompt: 300,
                    completion: 1200,
                    cached: 12,
                },
                has_prompt: true,
                has_completion: true,
                has_cached: true,
                ..Override::default()
            }],
            source: "test".into(),
            checked_at: None,
        }
    }

    // 2026-12-14 02:00 UTC is a Monday in the peak window.
    const PEAK: i64 = 1797213600000;
    // 2026-12-14 12:00 UTC is the same Monday off peak.
    const OFF: i64 = 1797249600000;

    #[test]
    fn given_money_the_endpoint_reported_when_it_is_estimated_then_it_is_not_recomputed() {
        let cost = Cost {
            rounds: 1,
            up: 10_000,
            down: 1_000,
            actual_usd_nano: Some(123_000),
            ..Cost::default()
        };
        let said = estimate(&card(), &cost, OFF).unwrap();
        assert_eq!(said, "actual 0.000123 USD");
    }

    #[test]
    fn given_a_peak_hour_when_the_rate_is_read_then_the_override_wins() {
        assert_eq!(rate_at(&card(), PEAK, 1000).prompt, 300);
        assert_eq!(rate_at(&card(), OFF, 1000).prompt, 150);
    }

    #[test]
    fn given_a_weekend_when_the_rate_is_read_then_the_weekday_override_does_not_apply() {
        // 2026-12-12 02:00 UTC is a Saturday.
        assert_eq!(rate_at(&card(), 1797040800000, 1000).prompt, 150);
    }

    #[test]
    fn given_a_cached_prompt_when_the_estimate_is_read_then_the_two_halves_are_priced_apart() {
        let cost = Cost {
            up: 1000,
            down: 100,
            cached: 400,
            rounds: 1,
            ..Cost::default()
        };
        let said = estimate(&card(), &cost, OFF).unwrap();
        // 600 fresh at 0.15/M + 400 cached at 0.006/M + 100 out at 0.60/M
        assert!(said.starts_with("est 0.000152 USD"), "{said}");
    }

    #[test]
    fn given_a_bad_price_in_the_catalog_when_it_is_loaded_then_it_is_dropped() {
        let body = r#"{"data":[{"id":"a/b","pricing":{"prompt":"9m0.3","completion":"0.00001"}},{"id":"c/d","pricing":{"prompt":"0.000001","completion":"0.000002"}}]}"#;
        let cards = load_openrouter(body);
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].key, "c/d");
    }

    #[test]
    fn given_a_long_context_override_when_the_prompt_crosses_the_threshold_then_it_applies() {
        let body = r#"{"data":[{"id":"a/b","pricing":{"prompt":"0.000001","completion":"0.000002","overrides":[{"min_prompt_tokens":200000,"prompt":"0.000002"}]}}]}"#;
        let cards = load_openrouter(body);
        assert_eq!(rate_at(&cards[0], OFF, 200_000).prompt, 1_000);
        assert_eq!(rate_at(&cards[0], OFF, 200_001).prompt, 2_000);
    }

    #[test]
    fn given_an_unknown_condition_when_the_catalog_is_loaded_then_that_override_is_skipped() {
        let body = r#"{"data":[{"id":"a/b","pricing":{"prompt":"0.000001","completion":"0.000002","overrides":[{"prompt":"0.000009","new_condition":true}]}}]}"#;
        let cards = load_openrouter(body);
        assert!(cards[0].overrides.is_empty());
    }
}
