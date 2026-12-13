//! refresh --- the two network acts money needs, both called explicitly.
//!
//! A balance is asked for when a house or a key comes into view, or when the
//! human asks again. A rate card is fetched only by the `price` command.
//! Neither happens behind a draw: a launch that has to reach the network to
//! put a number on the status line is a launch that depends on the network to
//! draw a screen (ADR 87).

use std::path::Path;

use anyhow::{Context, Result};

/// The public catalog OpenRouter publishes without a key. Prices are strings
/// per token, with ordered overrides for long context and UTC peak hours.
/// The raw body is kept on disk so a later reader can audit what was read.
pub const CATALOG: &str = "https://openrouter.ai/api/v1/models";

/// Fetch the catalog once and install the snapshot atomically. A response
/// with no readable card is refused rather than written over one that worked:
/// a bad number read as zero would make a paid request look free.
///
/// The directory is passed in, not found here. The crate knows nothing about
/// where the host keeps its config; it only knows what a snapshot is.
pub async fn refresh_catalog(dir: &Path) -> Result<usize> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .context("building the price client")?;
    let body = client
        .get(CATALOG)
        .send()
        .await
        .context("asking for the catalog")?
        .error_for_status()
        .context("the catalog refused the request")?
        .text()
        .await
        .context("reading the catalog")?;
    let cards = crate::price::load_openrouter(&body);
    if cards.is_empty() {
        return Err(anyhow::anyhow!(
            "the catalog answered, but no rate card could be read from it; the old snapshot was kept"
        ));
    }
    let count = cards.len();
    std::fs::create_dir_all(dir).context("creating the config directory")?;
    let final_path = dir.join("prices.json");
    let temp_path = dir.join("prices.json.tmp");
    std::fs::write(&temp_path, &body).context("writing the snapshot")?;
    std::fs::rename(&temp_path, &final_path).context("installing the snapshot")?;
    Ok(count)
}

/// The card in a snapshot that prices this model, when the snapshot has one.
/// A snapshot is read, never fetched, by the surface; refreshing it is the
/// explicit act that wrote it (ADR 87).
pub fn load_card(text: &str, model: &str) -> Option<crate::Card> {
    crate::price::load_openrouter(text)
        .into_iter()
        .find(|card| card.key.ends_with(model))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = r#"{"data":[{"id":"deepseek/deepseek-chat","pricing":{"prompt":"0.000001","completion":"0.000002"}}]}"#;

    #[test]
    fn given_a_snapshot_when_a_model_is_asked_for_then_its_card_is_found() {
        let card = load_card(BODY, "deepseek-chat").expect("no card was found");
        assert_eq!(card.key, "deepseek/deepseek-chat");
        assert_eq!(card.rate.prompt, 1000);
    }

    #[test]
    fn given_a_snapshot_without_the_model_when_it_is_asked_then_nothing_is_claimed() {
        assert!(load_card(BODY, "no-such-model").is_none());
    }
}
