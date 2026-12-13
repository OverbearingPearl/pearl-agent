//! price --- a rate card, and the arithmetic that prices a bill.
//!
//! Token counts are facts the endpoint reported. Money is not: it needs a
//! rate, a currency, a date and the conditions under which the rate applied.
//! Nothing here invents a rate. A card comes from a source and says when it
//! was checked; without one the surface shows tokens and says no more.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The public catalog OpenRouter publishes without a key. Prices are USD per
/// token as strings, with overrides for long context and UTC peak hours. It
/// prices only the `openrouter` house: a key sent to another vendor is not
/// charged these numbers.
pub const CATALOG_URL: &str = "https://openrouter.ai/api/v1/models";

/// A price per token in billionths of the vendor's currency. Integers,
/// because a displayed amount that is wrong in the fourth decimal is still a
/// claim about money. OpenRouter publishes strings for exactly this reason.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rate {
    pub prompt: u64,
    pub completion: u64,
    pub cached: u64,
}

/// One conditional rate. A condition that names more than one field requires
/// all of them; price fields left out inherit the card's base rate, as
/// OpenRouter's overrides do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Override {
    pub min_prompt_tokens: Option<u64>,
    /// Bit zero is Sunday, matching `utc_days` in OpenRouter's catalog.
    pub days: u8,
    pub start: Option<u32>,
    pub end: Option<u32>,
    /// Minutes east of UTC. Zero for OpenRouter's catalog, +480 for a vendor
    /// that names its peak hours in Beijing time. The clock and weekday in a
    /// condition are read in this zone, never in the machine's local time.
    pub tz_offset_minutes: i32,
    pub rate: Rate,
    pub has_prompt: bool,
    pub has_completion: bool,
    pub has_cached: bool,
}

/// One model's rate card. `key` is the model id as the source names it and
/// `house` is the vendor whose money it prices. A card from one house must
/// never be used to price another: OpenRouter's USD list price is not what
/// DeepSeek charges a key sent to api.deepseek.com.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub house: String,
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
            let (day, clock) = clock_in(at, self.tz_offset_minutes);
            if self.days & (1 << day) == 0 {
                return false;
            }
            if let (Some(start), Some(end)) = (self.start, self.end) {
                if !between(clock, start, end) {
                    return false;
                }
            }
        } else if let (Some(start), Some(end)) = (self.start, self.end) {
            if !between(clock_in(at, self.tz_offset_minutes).1, start, end) {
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

/// The weekday and HHMM clock of a millisecond stamp in a named zone, given
/// as minutes east of UTC. Vendors that publish peak hours in their own time
/// zone put the offset into their override; this program never reads the
/// machine's local time into a money decision.
fn clock_in(at: i64, offset_minutes: i32) -> (u8, u32) {
    let shifted = at + i64::from(offset_minutes) * 60_000;
    let days = shifted.div_euclid(86_400_000);
    let day = (days + 4).rem_euclid(7) as u8; // 1970-01-01 was a Thursday.
    let seconds = shifted.rem_euclid(86_400_000) / 1000;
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
                house: String::from("openrouter"),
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

/// Read DeepSeek's own pricing page, which they publish as Markdown at
/// `api-docs.deepseek.com/.../pricing.md`. This is the authoritative price for
/// a key sent to `api.deepseek.com`, in CNY, with peak hours named in Beijing
/// time -- neither of which the OpenRouter catalog can say. The table lists
/// one model per column and six prices per model: cache hit / cache miss /
/// output, each at an off-peak and a peak rate. The base rate is the off-peak
/// one and two weekday overrides (09:00-12:00 and 14:00-18:00 Beijing) carry
/// the peak rates. Chinese public holidays are not expressible at request
/// time; on such a weekday the estimate will read peak where the vendor bills
/// off-peak, and the source says so.
pub fn load_deepseek(body: &str) -> Vec<Card> {
    // Drop the empty cells a leading/trailing `|` produces and trim the rest.
    let cells = |line: &str| -> Vec<String> {
        line.trim()
            .strip_prefix('|')
            .and_then(|l| l.strip_suffix('|'))
            .map(|l| l.split('|').map(|c| c.trim().to_string()).collect())
            .unwrap_or_default()
    };
    let rows: Vec<Vec<String>> = body.lines().map(cells).filter(|r| !r.is_empty()).collect();

    // The header row begins with the Chinese word for "model"; model names
    // occupy cells from index three on. A trailing footnote `(1)` is a marker,
    // not part of the model id.
    let header = rows.iter().find(|r| r.first().is_some_and(|c| c == "模型"));
    let Some(header) = header else {
        return Vec::new();
    };
    let names: Vec<String> = header
        .iter()
        .skip(3)
        .map(|name| strip_footnote(name))
        .filter(|name| !name.is_empty())
        .collect();
    if names.is_empty() {
        return Vec::new();
    }

    // Each price row names its kind in cell one and its window in cell two.
    // Values from cell three on line up with the model columns above.
    #[derive(Default, Clone, Copy)]
    struct Prices {
        prompt: Option<u64>,
        cached: Option<u64>,
        completion: Option<u64>,
    }
    let mut off = vec![Prices::default(); names.len()];
    let mut peak = vec![Prices::default(); names.len()];
    for row in &rows {
        if !row.first().is_some_and(|c| c.starts_with("价格")) || row.len() < 4 {
            continue;
        }
        let kind = row[1].as_str();
        let field = if kind.contains("缓存未命中") {
            "prompt"
        } else if kind.contains("缓存命中") {
            "cached"
        } else if kind.contains("输出") {
            "completion"
        } else {
            continue;
        };
        let target = if row[2].contains("高峰") {
            &mut peak
        } else if row[2].contains("空闲") {
            &mut off
        } else {
            continue;
        };
        for (i, value) in row.iter().skip(3).enumerate().take(names.len()) {
            let Some(nano) = cny_per_million(value) else {
                continue;
            };
            match field {
                "prompt" => target[i].prompt = Some(nano),
                "cached" => target[i].cached = Some(nano),
                "completion" => target[i].completion = Some(nano),
                _ => {}
            }
        }
    }

    names
        .into_iter()
        .enumerate()
        .filter_map(|(i, key)| {
            let base = off[i];
            let high = peak[i];
            // A card needs at least one rate; a half-read table is refused.
            let prompt = base.prompt?;
            let rate = Rate {
                prompt,
                completion: base.completion?,
                cached: base.cached.unwrap_or(prompt),
            };
            let peak_rate = Rate {
                prompt: high.prompt.unwrap_or(rate.prompt),
                completion: high.completion.unwrap_or(rate.completion),
                cached: high.cached.unwrap_or(rate.cached),
            };
            // DeepSeek names two peak windows, Beijing time, Monday to Friday.
            // Bit one through five are Monday through Friday (bit zero Sunday).
            let window = |start: u32, end: u32| Override {
                days: 0b0011_1110,
                start: Some(start),
                end: Some(end),
                tz_offset_minutes: 480,
                rate: peak_rate,
                has_prompt: true,
                has_completion: true,
                has_cached: true,
                ..Override::default()
            };
            Some(Card {
                house: String::from("deepseek"),
                key,
                currency: String::from("CNY"),
                rate,
                overrides: vec![window(900, 1200), window(1400, 1800)],
                source: String::from("deepseek /quick_start/pricing.md"),
                checked_at: None,
            })
        })
        .collect()
}

fn strip_footnote(name: &str) -> String {
    let name = name.trim();
    match name.find('(') {
        Some(i)
            if name.ends_with(')')
                && name[i + 1..name.len() - 1]
                    .chars()
                    .all(|c| c.is_ascii_digit()) =>
        {
            name[..i].trim().to_string()
        }
        _ => name.to_string(),
    }
}

/// A DeepSeek price is written in yuan per million tokens, e.g. `0.02元`.
/// The card stores billionths of a yuan per token, so a million tokens worth
/// of `0.02` yuan is 20 billionths each. A malformed cell is dropped, never
/// read as a free request.
fn cny_per_million(value: &str) -> Option<u64> {
    let number: String = value
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let n: f64 = number.parse().ok()?;
    if !n.is_finite() || n < 0.0 {
        return None;
    }
    Some((n * 1000.0).round() as u64)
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
            house: String::from("openrouter"),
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

    const DEEPSEEK_MD: &str = "\
## 模型细节
| 模型 | 模型 | 模型 | deepseek-flash(1) | deepseek-v4-pro |
| --- | --- | --- | --- | --- |
| 价格(2) | 百万tokens输入 / （缓存命中） | 空闲时段 | 0.02元 | 0.15元 |
| 价格(2) | 百万tokens输入 / （缓存命中） | 高峰时段 | 0.04元 | 0.30元 |
| 价格(2) | 百万tokens输入 / （缓存未命中） | 空闲时段 | 1元 | 4.5元 |
| 价格(2) | 百万tokens输入 / （缓存未命中） | 高峰时段 | 2元 | 9.0元 |
| 价格(2) | 百万tokens输出 | 空闲时段 | 4元 | 13.5元 |
| 价格(2) | 百万tokens输出 | 高峰时段 | 8元 | 27.0元 |
(1) 模型名请使用 `deepseek-flash`。
(2) 北京时间周一至周五 9:00 - 12:00、14:00 - 18:00 为高峰时段。
";

    #[test]
    fn given_deepseek_own_page_when_it_is_read_then_the_flash_card_is_in_cny() {
        let cards = load_deepseek(DEEPSEEK_MD);
        assert_eq!(cards.len(), 2, "both documented models get a card");
        let flash = cards.iter().find(|c| c.key == "deepseek-flash").unwrap();
        assert_eq!(flash.house, "deepseek");
        assert_eq!(flash.currency, "CNY");
        // 1 yuan per million prompt tokens off peak = 1000 billionths each.
        assert_eq!(flash.rate.prompt, 1000);
        assert_eq!(flash.rate.completion, 4000);
        assert_eq!(flash.rate.cached, 20);
    }

    #[test]
    fn given_deepseek_peak_hours_when_a_beijing_weekday_is_read_then_peak_wins() {
        let cards = load_deepseek(DEEPSEEK_MD);
        let flash = cards.iter().find(|c| c.key == "deepseek-flash").unwrap();
        // 2026-12-14 02:00 UTC = 10:00 Beijing, Monday, inside 09:00-12:00.
        assert_eq!(rate_at(flash, 1_797_213_600_000, 1000).prompt, 2000);
        // 2026-12-14 12:00 UTC = 20:00 Beijing, off peak.
        assert_eq!(rate_at(flash, 1_797_249_600_000, 1000).prompt, 1000);
        // 2026-12-12 02:00 UTC = 10:00 Beijing, Saturday: off peak.
        assert_eq!(rate_at(flash, 1_797_040_800_000, 1000).prompt, 1000);
    }
}
