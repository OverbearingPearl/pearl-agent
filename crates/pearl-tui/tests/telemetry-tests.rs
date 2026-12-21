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

#[rstest]
fn given_a_billed_launch_when_the_telemetry_key_is_pressed_then_the_screen_holds_its_readings() {
    let mut app = billed_app();
    app.handle_key(key(KeyCode::Char('d')));
    assert!(app.telemetry, "d did not open the dashboard");
    let drawn = screen(&app, 140, 45);
    let lower = drawn.to_lowercase();
    for needle in [
        "telemetry",
        "spend",
        "windows",
        "flow",
        "cache",
        "context",
        "memory",
        "42m",
        "queue",
        "house & model",
        "deepseek-chat",
        "price",
        "top tasks",
        "recent bills",
    ] {
        assert!(
            lower.contains(needle),
            "the dashboard is missing {needle:?}:\n{drawn}"
        );
    }
    assert!(
        drawn.contains("$0.15/M"),
        "the dashboard is missing the rate card:\n{drawn}"
    );
    assert!(
        drawn.contains('█') || drawn.contains('▁') || drawn.contains('▇'),
        "the spend curve drew no blocks:\n{drawn}"
    );
    // The whole screen is the dashboard: the queue's legend is not under it.
    assert!(
        !drawn.contains("? keys"),
        "the dashboard left the main legend on screen:\n{drawn}"
    );
}

#[rstest]
fn given_a_launch_with_spend_when_the_dashboard_is_read_then_each_curve_names_its_scale_and_its_span()
 {
    let mut app = billed_app();
    app.handle_key(key(KeyCode::Char('d')));
    let drawn = screen(&app, 140, 45);

    // The spend chart and the flow curves share one axis: where the span
    // starts, where its middle falls, and the present at the right edge.
    assert!(
        drawn.contains("-5m"),
        "the spend chart lost its start:\n{drawn}"
    );
    assert!(
        drawn.contains("-2m30s"),
        "no chart says where the middle of the span falls:\n{drawn}"
    );

    // Each flow curve is scaled to its own peak and says what that peak is,
    // so a spike reads as an amount and not only as a taller glyph.
    let line_with = |needle: &str| -> String {
        drawn
            .lines()
            .find(|line| line.contains(needle))
            .unwrap_or_default()
            .to_string()
    };
    let tokens = line_with("tokens  ");
    assert!(
        tokens.contains("peak 11.0k"),
        "the tokens curve has no scale: {tokens:?}"
    );
    let latency = line_with("latency ");
    assert!(
        latency.contains("peak 1.2s"),
        "the latency curve has no scale: {latency:?}"
    );
    let cache = line_with("cache % ");
    assert!(
        cache.contains("peak 40%"),
        "the cache curve has no scale: {cache:?}"
    );

    // The middle mark follows the span Tab picks, as the ends do.
    app.handle_key(key(KeyCode::Tab));
    assert!(
        screen(&app, 140, 45).contains("-30m"),
        "the hour span lost its middle mark"
    );
    app.handle_key(key(KeyCode::Tab));
    assert!(
        screen(&app, 140, 45).contains("-12h"),
        "the day span lost its middle mark"
    );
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
fn given_streamed_rounds_when_the_dashboard_is_read_then_flow_names_ttft_and_tpot() {
    let mut app = measured_app();
    app.handle_key(key(KeyCode::Char('d')));
    let drawn = screen(&app, 140, 45);
    let timing_line = drawn
        .lines()
        .find(|line| line.contains("ttft") && line.contains("tpot"))
        .unwrap_or_default();
    assert!(
        timing_line.contains("1.0s"),
        "the flow card does not show the mean first-token wait: {timing_line:?}\n{drawn}"
    );
    assert!(
        timing_line.contains("40ms"),
        "the flow card does not show the per-token time: {timing_line:?}\n{drawn}"
    );
    for label in ["ttft", "tpot"] {
        assert!(
            drawn
                .lines()
                .filter(|line| line.contains(&format!("│ {label} ")))
                .count()
                >= 1,
            "the {label} curve is missing:\n{drawn}"
        );
    }
}

#[rstest]
fn given_only_whole_answers_when_the_dashboard_is_read_then_ttft_and_tpot_read_as_unmeasured() {
    let mut app = billed_app();
    app.handle_key(key(KeyCode::Char('d')));
    let drawn = screen(&app, 140, 45);
    let timing_line = drawn
        .lines()
        .find(|line| line.contains("ttft") && line.contains("tpot"))
        .unwrap_or_default();
    assert!(
        timing_line.matches('—').count() >= 2,
        "a dashboard without streamed rounds claimed timing numbers: {timing_line:?}\n{drawn}"
    );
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
fn given_the_dashboard_is_open_when_any_other_key_is_pressed_then_the_queue_returns() {
    let mut app = billed_app();
    app.handle_key(key(KeyCode::Char('d')));
    app.handle_key(key(KeyCode::Char('x')));
    assert!(!app.telemetry, "another key left the dashboard open");
    let drawn = screen(&app, 120, 30);
    assert!(
        !drawn.contains("recent bills"),
        "the dashboard stayed drawn after closing:\n{drawn}"
    );
}

#[rstest]
fn given_the_dashboard_is_open_when_tab_is_pressed_then_the_span_cycles() {
    let mut app = billed_app();
    app.handle_key(key(KeyCode::Char('d')));
    assert!(screen(&app, 120, 20).contains("last 5m"));
    app.handle_key(key(KeyCode::Tab));
    assert!(screen(&app, 120, 20).contains("last 1h"));
    assert!(screen(&app, 120, 20).contains("-1h"));
    app.handle_key(key(KeyCode::Tab));
    assert!(screen(&app, 120, 20).contains("last 24h"));
    app.handle_key(key(KeyCode::Tab));
    assert!(screen(&app, 120, 20).contains("last 5m"));
}

#[rstest]
#[case(Keys::Plain)]
#[case(Keys::Vim)]
#[case(Keys::Emacs)]
fn given_any_style_when_the_dashboard_is_scrolled_then_its_own_motion_keys_move_it(
    #[case] style: Keys,
) {
    let mut app = billed_app();
    app.handle_key(key(KeyCode::Char('\\')));
    while app.settings.keys() != style {
        app.settings.cycle_keys();
    }
    app.handle_key(key(KeyCode::Char('d')));
    let down = match style {
        Keys::Plain => key(KeyCode::Down),
        Keys::Vim => key(KeyCode::Char('j')),
        Keys::Emacs => chord(KeyCode::Char('n'), KeyModifiers::CONTROL),
    };
    let up = match style {
        Keys::Plain => key(KeyCode::Up),
        Keys::Vim => key(KeyCode::Char('k')),
        Keys::Emacs => chord(KeyCode::Char('p'), KeyModifiers::CONTROL),
    };
    app.handle_key(down);
    assert_eq!(app.telemetry_at, 1, "{style:?} could not scroll down");
    app.handle_key(up);
    assert_eq!(app.telemetry_at, 0, "{style:?} could not scroll up");
    assert!(app.telemetry, "a motion key closed the dashboard");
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

#[rstest]
fn given_a_trigger_that_is_a_short_fraction_when_the_dashboard_names_it_then_both_cards_say_the_same_fraction()
 {
    let mut app = billed_app();
    app.settings.apply("trigger 0.375").unwrap();
    app.handle_key(key(KeyCode::Char('d')));
    let drawn = screen(&app, 140, 45);
    let line = drawn
        .lines()
        .find(|line| line.contains("fold "))
        .unwrap_or_default();
    assert!(
        line.contains("fold ⅜"),
        "the model card did not spell the trigger as the setting's fraction: {line:?}\n{drawn}"
    );
    assert!(
        !line.contains("fold 37%"),
        "the model card rounded the trigger to a percentage nobody set: {line:?}\n{drawn}"
    );
}

#[rstest]
fn given_a_bill_older_than_a_day_when_the_dashboard_is_read_then_the_session_and_by_model_share_one_ledger()
 {
    let at = now();
    let mut app = billed_app();
    app.gauge.charge_at(
        Cost {
            up: 2_000,
            down: 100,
            rounds: 1,
            ms: 500,
            ..Cost::default()
        },
        at - 25 * 3_600_000,
    );
    app.handle_key(key(KeyCode::Char('d')));
    let drawn = screen(&app, 140, 45);
    let by_model = drawn
        .lines()
        .find(|line| line.contains("by model"))
        .unwrap_or_default();
    assert!(
        by_model.contains("4 rounds"),
        "the by-model ledger dropped an old session bill: {by_model:?}\n{drawn}"
    );
    let windows = drawn
        .lines()
        .find(|line| line.contains("windows "))
        .unwrap_or_default();
    assert!(
        windows.contains("24h"),
        "the windows row is missing: {windows:?}\n{drawn}"
    );
}

#[rstest]
fn given_many_charges_when_the_flow_curves_are_drawn_then_no_peak_is_cut() {
    let at = now();
    let gauge = Gauge::new();
    for i in 0..60 {
        gauge.charge_at(
            Cost {
                up: 50_000,
                down: 1_000,
                rounds: 1,
                ms: 1_000,
                ..Cost::default()
            },
            at - i * 5_000,
        );
    }
    let mut app = App::new(Queue::new())
        .with_gauge(gauge)
        .with_rate(card())
        .with_launch("https://api.deepseek.com");
    app.handle_key(key(KeyCode::Char('d')));
    let mut saw_peak = false;
    for width in [120, 140, 160, 180] {
        let drawn = screen(&app, width, 45);
        for line in drawn.lines().filter(|line| line.contains("peak ")) {
            saw_peak = true;
            assert!(
                !line.contains('…'),
                "a flow peak was cut at width {width}: {line:?}\n{drawn}"
            );
        }
    }
    assert!(saw_peak, "no flow peak was printed at any width");
}
