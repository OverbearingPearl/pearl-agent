//! Stories for spend as an interval rather than a total. A total written on a
//! screen says nothing about how long it took to accumulate; these windows
//! name their own span and count only the bills that fell inside it.

use pearl_core::{Cost, Gauge, Queue};
use pearl_gwt::gwt;
use pearl_money::{Card, Rate};
use pearl_tui::App;

const NOW: i64 = 1797249600000;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 3_600_000;

fn card() -> Card {
    Card {
        house: String::from("deepseek"),
        key: "deepseek/deepseek-chat".into(),
        currency: String::from("USD"),
        rate: Rate {
            prompt: 150,
            completion: 600,
            cached: 6,
        },
        overrides: Vec::new(),
        source: String::from("test card"),
        checked_at: None,
    }
}

fn bill(up: u32, down: u32) -> Cost {
    Cost {
        up,
        down,
        rounds: 1,
        ..Cost::default()
    }
}

gwt! {
    given "bills from a minute ago and two hours ago"
    when "the spend windows are read"
    then "each window names its span and counts only the bills inside it" {
        let gauge = Gauge::new();
        gauge.charge_at(bill(1_000, 100), NOW - MINUTE);
        gauge.charge_at(bill(2_000, 200), NOW - 2 * HOUR);
        let app = App::new(Queue::new()).with_gauge(gauge);
        let lines = app.spend_items_at(NOW).join(" | ");
        assert!(lines.contains("5m/1h ↑1.0k ↓100"), "the equal windows did not fold together: {lines}");
        assert!(lines.contains("1d ↑3.0k ↓300"), "the day window lost the older bill: {lines}");
        assert!(!lines.contains("5m ↑3.0k"), "the old bill fell into five minutes: {lines}");
    }
}

gwt! {
    given "a rate card and a cached prompt"
    when "the spend windows are read"
    then "each window carries an estimate with its currency and the cache split" {
        let gauge = Gauge::new();
        let cost = Cost {
            up: 10_000,
            down: 1_000,
            cached: 4_000,
            rounds: 1,
            ..Cost::default()
        };
        gauge.charge_at(cost, NOW - MINUTE);
        let app = App::new(Queue::new())
            .with_gauge(gauge)
            .with_rate(card());
        let lines = app.spend_items_at(NOW).join(" | ");
        assert!(
            lines.contains("5m/1h/1d ↑6.0k+4.0k ↓1.0k est"),
            "the cache split is not on the line: {lines}"
        );
        assert!(lines.contains("USD"), "the estimate has no unit: {lines}");
        assert!(lines.contains("est"), "no estimate was drawn: {lines}");
    }
}

gwt! {
    given "no rate card"
    when "the spend windows are read"
    then "the windows show tokens and no money" {
        let gauge = Gauge::new();
        gauge.charge_at(bill(1_000, 100), NOW - MINUTE);
        let app = App::new(Queue::new()).with_gauge(gauge);
        let lines = app.spend_items_at(NOW).join(" | ");
        assert!(lines.contains("5m/1h/1d ↑1.0k ↓100"), "{lines}");
        assert!(!lines.contains("est"), "money appeared without a price: {lines}");
    }
}

fn cny_card() -> Card {
    Card {
        house: String::from("deepseek"),
        key: String::from("deepseek-flash"),
        currency: String::from("CNY"),
        rate: Rate {
            prompt: 1000, // 1 yuan per million off peak
            completion: 4000,
            cached: 20,
        },
        overrides: Vec::new(),
        source: String::from("deepseek own page"),
        checked_at: None,
    }
}

/// A config with two rows, one on each house, is what `m` cycles. The launch
/// endpoint is DeepSeek's so the empty-endpoint first row names `deepseek`.
fn two_house_settings() -> pearl_core::Settings {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config");
    std::fs::write(
        &path,
        "candidate - deepseek-flash\ncandidate https://openrouter.ai/api/v1 deepseek-flash\nchoose 1\n",
    )
    .unwrap();
    let s = pearl_core::Settings::new("deepseek-flash");
    s.load(&path).unwrap();
    // The tempdir must outlive load only; load copies every line into knobs.
    s
}

gwt! {
    given "a deepseek card in yuan and an openrouter card in dollars for the same model name"
    when "the selected row is deepseek and the spend windows are read"
    then "the yuan card is used and the dollars card is never borrowed" {
        let gauge = Gauge::new();
        gauge.charge_at(bill(1_000, 100), NOW - MINUTE);
        let mut openrouter = card();
        openrouter.house = String::from("openrouter");
        let app = App::new(Queue::new())
            .with_gauge(gauge)
            .with_settings(two_house_settings())
            .with_launch("https://api.deepseek.com")
            .with_cards(vec![cny_card(), openrouter]);
        let lines = app.spend_items_at(NOW).join(" | ");
        assert!(lines.contains("CNY"), "the deepseek row was priced in dollars: {lines}");
        assert!(!lines.contains("USD"), "the openrouter card leaked in: {lines}");
    }
}

gwt! {
    given "two houses with a card each"
    when "the model row is switched and the spend windows are read again"
    then "the price follows the row to the other house" {
        let gauge = Gauge::new();
        gauge.charge_at(bill(1_000, 100), NOW - MINUTE);
        let mut usd = card();
        usd.house = String::from("openrouter");
        usd.key = String::from("deepseek/deepseek-flash");
        let app = App::new(Queue::new())
            .with_gauge(gauge)
            .with_settings(two_house_settings())
            .with_launch("https://api.deepseek.com")
            .with_cards(vec![cny_card(), usd]);
        let before = app.spend_items_at(NOW).join(" | ");
        assert!(before.contains("CNY"), "first row should be deepseek: {before}");
        app.settings.cycle_model();
        let after = app.spend_items_at(NOW).join(" | ");
        assert!(after.contains("USD"), "second row should be openrouter: {after}");
        assert!(!after.contains("CNY"), "the old house price stayed on the line: {after}");
    }
}

gwt! {
    given "bills that all fall inside five minutes"
    when "the spend windows are read"
    then "one line names all three spans instead of repeating the number" {
        let gauge = Gauge::new();
        gauge.charge_at(bill(3_000, 120), NOW - 1_000);
        gauge.charge_at(bill(2_000, 60), NOW - 2_000);
        let app = App::new(Queue::new()).with_gauge(gauge);
        let lines = app.spend_items_at(NOW).join(" | ");
        assert_eq!(
            lines, "5m/1h/1d ↑5.0k ↓180",
            "the three equal windows were not folded: {lines}"
        );
        assert!(!lines.contains("1h ↑"), "a span was repeated: {lines}");
    }
}

gwt! {
    given "a bill older than a day"
    when "the spend windows are read"
    then "no window claims it" {
        let gauge = Gauge::new();
        gauge.charge_at(bill(9_000, 900), NOW - 25 * HOUR);
        let app = App::new(Queue::new()).with_gauge(gauge);
        let lines = app.spend_items_at(NOW).join(" | ");
        assert!(lines.is_empty(), "an old bill was counted today: {lines}");
    }
}

gwt! {
    given "money the endpoint reported and no rate card"
    when "the spend windows are read"
    then "the line says actual rather than asking a snapshot to guess" {
        let gauge = Gauge::new();
        gauge.charge_at(
            Cost {
                up: 1_000,
                down: 100,
                rounds: 1,
                actual_usd_nano: Some(123_000),
                ..Cost::default()
            },
            NOW - MINUTE,
        );
        let app = App::new(Queue::new()).with_gauge(gauge);
        let lines = app.spend_items_at(NOW).join(" | ");
        assert!(lines.contains("actual 0.000123 USD"), "no actual: {lines}");
        assert!(!lines.contains("est "), "an estimate was invented: {lines}");
    }
}
