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
