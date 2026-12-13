//! balance --- the one number a house publishes about what is left.
//!
//! A balance is not a spend: it moves when someone recharges, when a credit
//! expires, when another tool spends the same key. It answers one question --
//! can this key keep going -- and nothing about what a model cost. That is
//! why the table here is keyed by house and never by model, and why a house
//! with no published balance endpoint has no row at all rather than a zero.

use serde_json::Value;

/// What the number a house returned means. Kept as the vendor's own words;
/// no conversion, no comparison between houses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Balance {
    pub house: String,
    /// The vendor's number, kept as text. A float here would already be an
    /// opinion about how much precision the answer has.
    pub value: String,
    /// `CNY`, `USD`, `credits`, or whatever the house calls it.
    pub unit: String,
    /// `account` or `key`: the scope the number covers.
    pub scope: &'static str,
}

/// The endpoint that answers with a balance for this house, using the same
/// inference key. Only houses that publish one are here. A balance URL is
/// deliberately not derived from the chat base: xAI's balance lives on a
/// management host and ofox's docs name a different domain from the catalog.
pub fn balance_url(house: &str) -> Option<&'static str> {
    match house {
        "deepseek" => Some("https://api.deepseek.com/user/balance"),
        "moonshot" => Some("https://api.moonshot.cn/v1/users/me/balance"),
        "siliconflow" => Some("https://api.siliconflow.cn/v1/user/info"),
        "ofox" => Some("https://api.ofox.ai/v1/user/balance"),
        "xiaomimimo" => Some("https://api.xiaomimimo.com/v1/platform/balance"),
        _ => None,
    }
}

/// Whether this house has a balance to show at all. The surface uses this to
/// stay silent rather than write `bal ?` for a house that never promised one.
pub fn supports(house: &str) -> bool {
    balance_url(house).is_some()
}

fn fixed_unit(house: &str) -> String {
    match house {
        "ofox" => String::from("USD"),
        _ => String::from("CNY"),
    }
}

/// Read one house's answer. The keys are searched wherever the house put them
/// -- DeepSeek at the top, the others under `data` -- because the shape is a
/// fact about the vendor, not about this program. An absent number is an
/// error, never a zero balance.
pub fn parse(house: &str, body: &str) -> Result<Balance, String> {
    let value: Value =
        serde_json::from_str(body).map_err(|e| format!("{house} did not answer with JSON: {e}"))?;
    if let Some(Value::Bool(false)) = find(&value, "is_available") {
        return Err(format!("{house} says the key cannot be used"));
    }
    let keys: &[&str] = match house {
        "deepseek" => &["total_balance", "balance"],
        "moonshot" => &["available_balance", "balance"],
        "siliconflow" => &["balance", "totalBalance"],
        "ofox" => &["balance", "available_balance"],
        "xiaomimimo" => &["total_available", "credit_available", "cash_balance"],
        _ => &[],
    };
    let found = keys
        .iter()
        .find_map(|key| find(&value, key).and_then(number))
        .ok_or_else(|| format!("{house}'s answer named no balance"))?;
    let unit = find(&value, "currency")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| fixed_unit(house));
    Ok(Balance {
        house: house.to_string(),
        value: found,
        unit,
        scope: "account",
    })
}

fn find<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map
            .get(key)
            .or_else(|| map.values().find_map(|v| find(v, key))),
        Value::Array(items) => items.iter().find_map(|v| find(v, key)),
        _ => None,
    }
}

fn number(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn given_the_deepseek_answer_when_it_is_read_then_the_total_is_kept_as_text() {
        let body = r#"{"is_available":true,"total_balance":"110.00","granted_balance":"10.00","topped_up_balance":"100.00"}"#;
        let got = parse("deepseek", body).unwrap();
        assert_eq!(got.value, "110.00");
        assert_eq!(got.unit, "CNY");
    }

    #[test]
    fn given_an_unavailable_key_when_the_answer_is_read_then_it_is_not_a_zero_balance() {
        let body = r#"{"is_available":false,"total_balance":"0.00"}"#;
        assert!(parse("deepseek", body).is_err());
    }

    #[test]
    fn given_a_key_with_no_credit_when_the_answer_is_read_then_zero_is_read_as_zero() {
        assert_eq!(
            parse("deepseek", r#"{"total_balance":"0"}"#).unwrap().value,
            "0"
        );
    }

    #[test]
    fn given_a_house_with_no_endpoint_when_it_is_asked_then_it_stays_silent() {
        assert!(!supports("openai"));
        assert!(supports("deepseek"));
    }

    #[test]
    fn given_the_nested_moonshot_answer_when_it_is_read_then_the_available_number_is_found() {
        let body = r#"{"code":0,"data":{"available_balance":42.13,"voucher_balance":1,"cash_balance":41.13}}"#;
        assert_eq!(parse("moonshot", body).unwrap().value, "42.13");
    }

    #[test]
    fn given_a_vendor_currency_when_it_is_read_then_it_wins_over_the_default() {
        let body = r#"{"data":{"balance":7.5,"currency":"SGD"}}"#;
        assert_eq!(parse("ofox", body).unwrap().unit, "SGD");
    }
}

/// The last answer a fetch gave, and what has happened since. `Stale` keeps
/// the last successful number rather than erasing it: a failed refresh says
/// the number is unconfirmed, not that the account is empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BalanceState {
    /// This house publishes no balance endpoint, or no key was found.
    Unsupported,
    Pending,
    Ready(String),
    Stale(String),
    Failed,
}

/// A shared mailbox between the fetcher and the surface. The surface only
/// reads it while drawing; a billing round trip never holds a frame.
pub type Slot = std::sync::Arc<std::sync::Mutex<Option<(String, BalanceState, i64)>>>;

/// Five minutes from the last successful answer, not from the last draw. A
/// number that never goes stale would be a number nobody could trust.
pub const TTL_MS: i64 = 5 * 60_000;

/// A one-shot request from the human. The loop sets it; the driver takes it,
/// so pressing the key twice during a fetch asks once, not twice.
#[derive(Debug, Clone, Default)]
pub struct Signal(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Signal {
    pub fn request(&self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn take(&self) -> bool {
        self.0.swap(false, std::sync::atomic::Ordering::SeqCst)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    house: String,
    key: String,
    at: i64,
    value: Option<String>,
}

/// Whether a new selection is a different target. A model change inside one
/// house is not: three DeepSeek models share one balance and one cache entry.
/// A new house, or a new key for the same house, is.
pub fn changed(before: Option<(&str, &str)>, house: &str, key: &str) -> bool {
    before.is_none_or(|(h, k)| h != house || k != key)
}

/// The instant a published reading is stamped with. A fresh answer is stamped
/// with the instant it arrived, so a refresh sets the age back to `now`. A
/// failed refresh keeps the last success's stamp, so the age grows while the
/// number stands still and the `~` says it is unconfirmed. Stamping a success
/// with the previous instant made a five-minute reading grow to 6m, 7m, ...
fn publish_stamp(fresh: bool, asked: i64, previous: i64) -> i64 {
    if fresh || previous == 0 {
        asked
    } else {
        previous
    }
}

/// Whether a refresh is due now. Kept separate from `Fetcher` so the rule can
/// be proven without a clock, a key or a network.
pub fn due(at: Option<i64>, now: i64, forced: bool) -> bool {
    forced || at.is_none_or(|at| now.saturating_sub(at) >= TTL_MS)
}

/// Answers the question the fetcher asks of the host: which house is selected
/// now, and which key does that row use. `None` means no key was found, which
/// is a valid answer and not an error.
pub type Resolve = std::sync::Arc<dyn Fn() -> (String, Option<String>) + Send + Sync>;

/// The off-loop fetch. One task per target at a time; a late answer from a
/// target that has since changed is dropped rather than written into a new
/// house's status line.
#[derive(Clone)]
pub struct Fetcher {
    slot: Slot,
    signal: Signal,
    resolve: Resolve,
    target: std::sync::Arc<std::sync::Mutex<Option<Target>>>,
    generation: std::sync::Arc<std::sync::atomic::AtomicU64>,
    in_flight: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl std::fmt::Debug for Fetcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Fetcher")
    }
}

impl Fetcher {
    pub fn new(slot: Slot, signal: Signal, resolve: Resolve) -> Self {
        Self {
            slot,
            signal,
            resolve,
            target: std::sync::Arc::new(std::sync::Mutex::new(None)),
            generation: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            in_flight: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    pub fn signal(&self) -> Signal {
        self.signal.clone()
    }

    pub fn slot(&self) -> Slot {
        self.slot.clone()
    }

    fn publish(&self, house: &str, state: BalanceState, at: i64) {
        *self.slot.lock().unwrap() = Some((house.to_string(), state, at));
    }

    /// Look at the selected row. A new house or key discards the old reading
    /// and fetches at once; the same target is fetched only when its TTL has
    /// passed or the human pressed the refresh key.
    pub fn observe(&self, now: i64) {
        let (house, key) = (self.resolve)();
        let forced = self.signal.take();
        let mut target = self.target.lock().unwrap();
        let new_target = changed(
            target.as_ref().map(|t| (t.house.as_str(), t.key.as_str())),
            &house,
            key.as_deref().unwrap_or(""),
        );
        if new_target {
            self.generation
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            // A late answer from the old target is now discarded, so it must
            // not keep the new target from starting its own fetch.
            self.in_flight
                .store(false, std::sync::atomic::Ordering::SeqCst);
            // Only a house with a key and a published endpoint becomes a
            // target. Leaving a target behind for an unsupported house makes
            // the next tick see `due(None)` and fire a fetch that can only
            // fail -- turning a house with no balance into `bal ?`.
            *target = None;
            if key.is_none() || !supports(&house) {
                self.publish(&house, BalanceState::Unsupported, now);
                return;
            }
            *target = key.as_deref().map(|key| Target {
                house: house.clone(),
                key: key.to_string(),
                at: 0,
                value: None,
            });
            self.publish(&house, BalanceState::Pending, now);
        }
        let Some(t) = target.as_ref() else {
            return;
        };
        if self.in_flight.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let last = (t.at != 0).then_some(t.at);
        if !due(last, now, forced || new_target) {
            return;
        }
        self.launch(t, forced || new_target);
    }

    fn launch(&self, target: &Target, first: bool) {
        let generation = self
            .generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.in_flight
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let house = target.house.clone();
        let key = target.key.clone();
        let value = target.value.clone();
        let at = target.at;
        let slot = self.slot.clone();
        let target_slot = self.target.clone();
        let in_flight = self.in_flight.clone();
        let current = self.generation.clone();
        let _ = first;
        tokio::spawn(async move {
            let asked = now_millis();
            let (state, stamp) = match crate::balance::fetch(&house, &key).await {
                Ok(balance) => {
                    let said = crate::money(&balance.value, &balance.unit);
                    if let Some(t) = target_slot.lock().unwrap().as_mut() {
                        if t.house == house && t.key == key {
                            t.at = asked;
                            t.value = Some(said.clone());
                        }
                    }
                    (BalanceState::Ready(said), publish_stamp(true, asked, at))
                }
                Err(_) => match value {
                    Some(said) => (BalanceState::Stale(said), publish_stamp(false, asked, at)),
                    None => (BalanceState::Failed, publish_stamp(false, asked, at)),
                },
            };
            if current.load(std::sync::atomic::Ordering::SeqCst) == generation.wrapping_add(1) {
                *slot.lock().unwrap() = Some((house, state, stamp));
            }
            in_flight.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }
}

/// Ask one house for its balance with the inference key, with a short timeout
/// so a DNS failure cannot hold a frame. The key is never stored or logged.
pub async fn fetch(house: &str, key: &str) -> Result<Balance, String> {
    let Some(url) = balance_url(house) else {
        return Err(format!("{house} has no balance endpoint"));
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .map_err(|e| e.to_string())?;
    let sent = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        client.get(url).bearer_auth(key).send(),
    )
    .await
    .map_err(|_| String::from("the balance endpoint timed out"))?
    .map_err(|e| e.to_string())?;
    if !sent.status().is_success() {
        return Err(format!("the balance endpoint said {}", sent.status()));
    }
    let body = sent.text().await.map_err(|e| e.to_string())?;
    parse(house, &body)
}

/// Run the observation loop off the surface. One tick a second is enough for
/// a key press to feel immediate and a five-minute TTL to stay honest.
pub fn spawn_driver(fetcher: Fetcher) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
        loop {
            tick.tick().await;
            fetcher.observe(now_millis());
        }
    });
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod fetcher_tests {
    use super::*;

    #[test]
    fn given_another_model_in_the_same_house_when_the_selection_changes_then_it_is_the_same_target()
    {
        assert!(!changed(Some(("deepseek", "sk-1")), "deepseek", "sk-1"));
    }

    #[test]
    fn given_another_house_when_the_selection_changes_then_the_old_reading_is_discarded() {
        assert!(changed(Some(("deepseek", "sk-1")), "moonshot", "sk-1"));
    }

    #[test]
    fn given_another_key_for_the_same_house_when_it_changes_then_it_is_a_new_target() {
        assert!(changed(Some(("deepseek", "sk-1")), "deepseek", "sk-2"));
    }

    #[test]
    fn given_a_fresh_answer_when_it_is_published_then_the_age_starts_again() {
        // The reading was five minutes old when the refresh was asked for.
        // Success must stamp it now, not with the instant it replaced.
        let asked = 1000 + TTL_MS;
        assert_eq!(publish_stamp(true, asked, 1000), asked);
        assert_eq!(publish_stamp(false, asked, 1000), 1000);
    }

    #[test]
    fn given_a_fresh_answer_when_five_minutes_have_not_passed_then_no_fetch_is_due() {
        assert!(!due(Some(1000), 1000 + TTL_MS - 1, false));
    }

    #[test]
    fn given_an_old_answer_when_the_ttl_passes_then_a_fetch_is_due() {
        assert!(due(Some(1000), 1000 + TTL_MS, false));
    }

    #[test]
    fn given_a_fresh_answer_when_the_human_refreshes_then_a_fetch_is_due() {
        assert!(due(Some(1000), 1001, true));
    }

    #[test]
    fn given_no_answer_when_the_driver_looks_then_a_fetch_is_due() {
        assert!(due(None, 1000, false));
    }

    #[test]
    fn given_a_refresh_request_when_it_is_taken_then_it_is_not_taken_twice() {
        let signal = Signal::default();
        signal.request();
        assert!(signal.take());
        assert!(!signal.take());
    }

    #[test]
    fn given_a_supported_house_when_answered_then_the_slot_holds_the_value() {
        let body = r#"{"is_available":true,"total_balance":"110.00","currency":"CNY"}"#;
        let balance = parse("deepseek", body).unwrap();
        let slot: Slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        *slot.lock().unwrap() = Some((
            String::from("deepseek"),
            BalanceState::Ready(crate::money(&balance.value, &balance.unit)),
            1000,
        ));
        let (house, state, at) = slot.lock().unwrap().clone().unwrap();
        assert_eq!(house, "deepseek");
        assert_eq!(state, BalanceState::Ready(String::from("¥110")));
        assert_eq!(at, 1000);
    }

    #[test]
    fn given_an_unsupported_house_when_two_ticks_pass_then_it_never_turns_into_a_failed_balance() {
        // A dashscope row with a key has no balance endpoint. The first tick
        // marks it Unsupported; without a target the second tick has nothing
        // to fetch, so the status line stays silent instead of showing `bal ?`.
        let slot: Slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let fetcher = Fetcher::new(
            slot.clone(),
            Signal::default(),
            std::sync::Arc::new(|| (String::from("dashscope"), Some(String::from("sk-test")))),
        );
        fetcher.observe(1000);
        fetcher.observe(2000);
        let (house, state, _) = slot.lock().unwrap().clone().unwrap();
        assert_eq!(house, "dashscope");
        assert_eq!(
            state,
            BalanceState::Unsupported,
            "an unsupported house must stay silent, not become a failed balance"
        );
    }

    #[test]
    fn given_a_house_with_no_key_when_two_ticks_pass_then_it_never_turns_into_a_failed_balance() {
        let slot: Slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let fetcher = Fetcher::new(
            slot.clone(),
            Signal::default(),
            std::sync::Arc::new(|| (String::from("deepseek"), None)),
        );
        fetcher.observe(1000);
        fetcher.observe(2000);
        let (_, state, _) = slot.lock().unwrap().clone().unwrap();
        assert_eq!(state, BalanceState::Unsupported);
    }
}
