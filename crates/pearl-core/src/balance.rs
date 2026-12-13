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
