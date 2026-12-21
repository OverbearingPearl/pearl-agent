//! Stories for the telemetry dashboard: one key opens a full screen of the
//! readings the status row cannot hold, the keyboard style's own motion keys
//! scroll it, Tab moves the curves' span, and any other key puts it away.

use std::time::{SystemTime, UNIX_EPOCH};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{Queue};
use pearl_cost::{Cost};
use pearl_gauge::{Gauge};
use pearl_settings::{Keys};
use pearl_price::{Card, Rate};
use pearl_tui::{App, screen};
use rstest::rstest;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn chord(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn card() -> Card {
    Card {
        house: String::from("deepseek"),
        key: String::from("deepseek-chat"),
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

fn billed_app() -> App {
    let at = now();
    let gauge = Gauge::new();
    let queue = Queue::new();
    let (id, _) = queue.append("read the parser and explain every stage");
    queue.start(id).unwrap();
    queue.charge(id, Cost::round(10_000, 1_000, 1_200));
    queue.complete(id, "done").unwrap();
    gauge.charge_at(
        Cost {
            up: 10_000,
            down: 1_000,
            cached: 4_000,
            rounds: 2,
            ms: 2_400,
            ..Cost::default()
        },
        at - 60_000,
    );
    gauge.charge_at(
        Cost {
            up: 3_000,
            down: 200,
            cached: 1_000,
            rounds: 1,
            ms: 800,
            ..Cost::default()
        },
        at - 600_000,
    );
    gauge.spent_with_cache(13_000, 5_000);
    let mut app = App::new(queue)
        .with_gauge(gauge)
        .with_rate(card())
        .with_launch("https://api.deepseek.com");
    app.footprint = Some(String::from("42M"));
    app.place = Some(String::from("write:~/proj  git:main"));
    app
}

fn measured_app() -> App {
    let app = billed_app();
    let at = now();
    app.gauge.charge_at(
        Cost {
            up: 10_000,
            down: 1_000,
            ms: 41_000,
            ttft_ms: Some(1_000),
            gen_ms: Some(40_000),
            rounds: 1,
            ..Cost::default()
        },
        at - 10_000,
    );
    app
}

#[rstest]
fn given_streamed_rounds_when_the_status_bar_is_read_then_timing_stays_on_the_round() {
    // The session's mean ttft and tpot were two numbers with no task attached.
    // The reading a person acts on is the round in front of them: its wait and
    // its first-token time already sit on the round's own line, so the status
    // bar says nothing about timing.
    let app = measured_app();
    let drawn = screen(&app, 260, 24);
    let header = drawn.lines().next().unwrap_or_default();
    assert!(
        !header.contains("ttft") && !header.contains("tpot"),
        "the status bar still prints session timing:\n{header}"
    );
    assert!(
        drawn.contains("first"),
        "the live round stopped naming its first token:\n{drawn}"
    );
}

#[rstest]
fn given_no_streamed_round_when_the_status_bar_is_read_then_it_stays_quiet_about_timing() {
    let app = billed_app();
    let drawn = screen(&app, 170, 24);
    let header = drawn.lines().next().unwrap_or_default();
    assert!(
        !header.contains("ttft") && !header.contains("tpot"),
        "a fresh session printed timing it never measured:\n{header}"
    );
}

#[rstest]
fn given_a_footprint_and_a_bill_when_the_header_is_drawn_then_both_readings_are_protected() {
    let app = billed_app();
    let drawn = screen(&app, 130, 24);
    let first = drawn.lines().next().unwrap_or_default();
    assert!(
        first.contains("mem 42M"),
        "the footprint left the header:\n{first}"
    );
    assert!(
        first.contains("↑8.0k+5.0k"),
        "the bill left the header:\n{first}"
    );
}

#[rstest]
fn given_memory_and_a_fold_when_the_header_is_tight_then_both_stay_beside_the_keys() {
    let app = billed_app();
    let id = app.queue.view()[0].id;
    for _ in 0..12 {
        app.gauge.folded(id);
    }
    let drawn = screen(&app, 96, 24);
    let first = drawn.lines().next().unwrap_or_default();
    assert!(
        first.contains("(w|W)") && first.contains("(\\)"),
        "a keyed reading was lost before the footprint or the fold:\n{first}"
    );
    assert!(
        first.contains("mem 42M"),
        "the footprint was dropped at a width that still had room for it:\n{first}"
    );
    assert!(
        first.contains("folded 12x"),
        "the fold count was dropped at a width that still had room for it:\n{first}"
    );
    assert!(
        !first.contains('↑'),
        "the bill squeezed the footprint or the fold out:\n{first}"
    );
}

