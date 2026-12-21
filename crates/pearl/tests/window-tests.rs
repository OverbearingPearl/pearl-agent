//! Stories for spend as an interval rather than a total. A total written on a
//! screen says nothing about how long it took to accumulate; these windows
//! name their own span and count only the bills that fell inside it.

use pearl_core::{Queue};
use pearl_cost::{Cost};
use pearl_gauge::{Gauge};
use pearl_gwt::gwt;
use pearl_price::{Card, Rate};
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
        vision: false,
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
        let app = App::new(Queue::new()).with_gauge(gauge).with_rate(card());
        let lines = app.spend_items_at(NOW).join("⋮ ");
        assert!(lines.contains("5m/1h≈$"), "the equal windows did not fold together: {lines}");
        assert!(lines.contains("⋮ 1d≈$"), "the day window lost the older bill: {lines}");
        assert!(!lines.contains("5m ↑"), "the old bill fell into five minutes: {lines}");
    }
}

gwt! {
    given "a rate card and a cached prompt"
    when "the spend windows are read"
    then "each window carries a one-glyph estimate priced with the cache split" {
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
        let lines = app.spend_items_at(NOW).join("⋮ ");
        assert_eq!(
            lines, "5m/1h/1d≈$0.0015",
            "the cache split is not in the estimate: {lines}"
        );
    }
}

gwt! {
    given "no rate card and no reported cost"
    when "the spend windows are read"
    then "no meter row is drawn to repeat the token total" {
        let gauge = Gauge::new();
        gauge.charge_at(bill(1_000, 100), NOW - MINUTE);
        let app = App::new(Queue::new()).with_gauge(gauge);
        let lines = app.spend_items_at(NOW).join("⋮ ");
        assert!(lines.is_empty(), "unpriced tokens were shown again: {lines}");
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
        vision: false,
    }
}

/// A config with two rows, one on each house, is what `m` cycles. The launch
/// endpoint is DeepSeek's so the empty-endpoint first row names `deepseek`.
fn two_house_settings() -> pearl_settings::Settings {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config");
    std::fs::write(
        &path,
        "candidate - deepseek-flash\ncandidate https://openrouter.ai/api/v1 deepseek-flash\nchoose 1\n",
    )
    .unwrap();
    let s = pearl_settings::Settings::new("deepseek-flash");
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
        let lines = app.spend_items_at(NOW).join("⋮ ");
        assert!(lines.contains("¥"), "the deepseek row was priced in dollars: {lines}");
        assert!(!lines.contains('$'), "the openrouter card leaked in: {lines}");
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
        let before = app.spend_items_at(NOW).join("⋮ ");
        assert!(before.contains('¥'), "first row should be deepseek: {before}");
        app.settings.cycle_model();
        let after = app.spend_items_at(NOW).join("⋮ ");
        assert!(after.contains('$'), "second row should be openrouter: {after}");
        assert!(!after.contains('¥'), "the old house price stayed on the line: {after}");
    }
}

gwt! {
    given "bills that all fall inside five minutes"
    when "the spend windows are read"
    then "one line names all three spans instead of repeating the number" {
        let gauge = Gauge::new();
        gauge.charge_at(bill(3_000, 120), NOW - 1_000);
        gauge.charge_at(bill(2_000, 60), NOW - 2_000);
        let app = App::new(Queue::new()).with_gauge(gauge).with_rate(card());
        let lines = app.spend_items_at(NOW).join("⋮ ");
        assert_eq!(
            lines, "5m/1h/1d≈$0.00086",
            "the three equal windows were not folded: {lines}"
        );
        assert!(!lines.contains(" 1h "), "a span was repeated: {lines}");
    }
}

gwt! {
    given "a bill older than a day"
    when "the spend windows are read"
    then "no window claims it" {
        let gauge = Gauge::new();
        gauge.charge_at(bill(9_000, 900), NOW - 25 * HOUR);
        let app = App::new(Queue::new()).with_gauge(gauge);
        let lines = app.spend_items_at(NOW).join("⋮ ");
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
        let lines = app.spend_items_at(NOW).join("⋮ ");
        assert_eq!(lines, "5m/1h/1d$0.00012", "no actual: {lines}");
        assert!(!lines.contains('≈'), "an estimate was invented: {lines}");
    }
}

gwt! {
    given "a bill billed by deepseek and a row switched to openrouter"
    when "the spend windows are read on the openrouter row"
    then "the deepseek bill is left out rather than priced in dollars" {
        let gauge = Gauge::new();
        // A bill that names its payer stays with that payer's price.
        gauge.charge_for(bill(1_000, 100), NOW - MINUTE, "deepseek");
        let mut usd = card();
        usd.house = String::from("openrouter");
        usd.key = String::from("deepseek-flash");
        let mut cny = cny_card();
        cny.key = String::from("deepseek-flash");
        let app = App::new(Queue::new())
            .with_gauge(gauge)
            .with_settings(two_house_settings())
            .with_launch("https://api.deepseek.com")
            .with_cards(vec![cny, usd]);
        app.settings.cycle_model(); // to the openrouter row
        let lines = app.spend_items_at(NOW).join("⋮ ");
        assert!(lines.is_empty(), "a deepseek bill was priced on openrouter: {lines}");
    }
}

/// Two rows on one house (DeepSeek), models only. `m` moves between them.
fn two_model_settings() -> pearl_settings::Settings {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config");
    std::fs::write(
        &path,
        "candidate - deepseek-flash\ncandidate - deepseek-reasoner\nchoose 1\n",
    )
    .unwrap();
    let s = pearl_settings::Settings::new("deepseek-flash");
    s.load(&path).unwrap();
    s
}

fn reasoner_card() -> Card {
    Card {
        key: String::from("deepseek-reasoner"),
        // Tenfold the flash rate, so a wrong card reads as a wrong amount.
        rate: pearl_price::Rate {
            prompt: 10_000,
            completion: 40_000,
            cached: 200,
        },
        ..cny_card()
    }
}

gwt! {
    given "a bill that named flash and a row switched to reasoner on the same house"
    when "the spend windows are read"
    then "the old bill keeps flash's price instead of borrowing reasoner's" {
        let charged = gauge_for_model(bill(1_000, 100), "deepseek", "deepseek-flash");
        let app = App::new(Queue::new())
            .with_gauge(charged)
            .with_settings(two_model_settings())
            .with_launch("https://api.deepseek.com")
            .with_cards(vec![cny_card(), reasoner_card()]);
        assert!(app.spend_items_at(NOW).join("⋮ ").contains("¥0.0014"));
        app.settings.cycle_model(); // now deepseek-reasoner
        let after = app.spend_items_at(NOW).join("⋮ ");
        assert!(after.contains("¥0.0014"), "flash's bill was repriced as reasoner: {after}");
        assert!(!after.contains("¥0.014"), "the reasoner rate leaked into the old bill: {after}");
    }
}

/// Seed one charged bill with an explicit house and model. The production
/// path captures both at request time; a story names them directly.
fn gauge_for_model(cost: Cost, house: &str, model: &str) -> Gauge {
    let gauge = Gauge::new();
    gauge.charge_for_model(cost, NOW - MINUTE, house, model);
    gauge
}

gwt! {
    given "a bill for flash restored from a previous launch's log"
    when "the model row is switched to reasoner and the windows are read"
    then "the restored bill still carries flash's price" {
        let gauge = Gauge::new();
        let bill = pearl_cost::Bill::doing(bill(1_000, 100), "answer")
            .at(NOW - MINUTE)
            .house("deepseek")
            .model("deepseek-flash");
        gauge.seed_bills(&[bill], NOW);
        let app = App::new(Queue::new())
            .with_gauge(gauge)
            .with_settings(two_model_settings())
            .with_launch("https://api.deepseek.com")
            .with_cards(vec![cny_card(), reasoner_card()]);
        app.settings.cycle_model();
        let after = app.spend_items_at(NOW).join("⋮ ");
        assert!(after.contains("¥0.0014"), "the restored bill lost its model: {after}");
    }
}

gwt! {
    given "a bill that landed in beijing peak hours and a draw after them"
    when "the spend windows are priced"
    then "the bill keeps the peak rate it was charged at" {
        let gauge = Gauge::new();
        // 2026-12-14 02:00 UTC = 10:00 Beijing Monday, inside the 09-12 peak.
        let peak = 1_797_213_600_000;
        gauge.charge_for(bill(1_000, 0), peak, "deepseek");
        let app = App::new(Queue::new())
            .with_gauge(gauge)
            .with_settings(two_house_settings())
            .with_launch("https://api.deepseek.com")
            .with_cards(vec![cny_card_with_peak()]);
        // Drawn at 12:00 UTC = 20:00 Beijing, off peak. The peak bill must
        // still read at the doubled rate: 1000 tokens at ¥2/M = ¥0.0020.
        let lines = app.spend_items_at(OFF).join("⋮ ");
        assert!(lines.contains("¥0.0020"), "the peak bill lost its rate: {lines}");
    }
}

fn cny_card_with_peak() -> Card {
    let mut card = cny_card();
    card.overrides = vec![pearl_price::Override {
        days: 0b0011_1110,
        start: Some(900),
        end: Some(1200),
        tz_offset_minutes: 480,
        rate: pearl_price::Rate {
            prompt: 2000,
            completion: 8000,
            cached: 40,
        },
        has_prompt: true,
        has_completion: true,
        has_cached: true,
        ..pearl_price::Override::default()
    }];
    card
}

const OFF: i64 = 1_797_249_600_000;
