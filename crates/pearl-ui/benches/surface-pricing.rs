//! The price and spend hot paths, timed: a screen whose ledger holds thousands
//! of bills and hundreds of cards, and a report cache checked on an unchanged
//! screen.
//!
//! `make perf` reads `target/criterion/<name>/new/estimates.json`, so this
//! bench writes that file itself (`harness = false`, no criterion: the suite
//! runs offline and the crate is not vendored).

use std::time::Instant;

use pearl_core::Queue;
use pearl_ui::App;

/// Iterations per measurement: enough for a stable mean on a quiet machine.
const ROUNDS: u32 = 60;

fn main() {
    let app = ledger_app();
    let _ = pearl_ui::screen(&app, 140, 32);
    report("surface_ledger_screen", ROUNDS, || {
        let _ = pearl_ui::screen(&app, 140, 32);
    });
    report("surface_report_lines", ROUNDS, || {
        let _ = pearl_ui::report_lines(&app, 100);
    });
    report("surface_spend_exact", ROUNDS, || {
        let _ = app.spend_items_at(now_ms());
    });
    // The frame the loop draws once per tick is published to the feed for the
    // runner's `surface` tool. On a screen where nothing moved, the frame is
    // rebuilt but the report and list behind it are the same documents.
    let mut terminal = pearl_ui::test_terminal(140, 32);
    terminal
        .draw(|frame| pearl_ui::draw_for_test(&app, frame))
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let feed = pearl_ui::SurfaceFeed::new();
    feed.publish(&app, buffer);
    report("surface_feed_publish", ROUNDS, || {
        feed.publish(&app, buffer);
    });
}

/// A working list with sixty bills on the live row, a forty-kilobyte report,
/// 459 rate cards and 8,869 gauge bills: the shape of a long session's screen.
fn ledger_app() -> App {
    let queue = Queue::new();
    let mut newest = None;
    for n in 0..40 {
        let (id, _) = queue.append(format!(
            "row {n}: read the source and fix the failing story"
        ));
        queue.start(id).unwrap();
        for b in 0..60 {
            let bill = pearl_cost::Bill::reading(
                pearl_cost::Cost::round(1_000_000, 500, 100),
                1_000_000,
                format!("bash cargo test --package crate-{b}"),
            )
            .at(1_700_000_000_000)
            .house("deepseek")
            .model("deepseek-chat");
            queue.charge(id, bill);
        }
        let text = if n + 1 == 40 {
            "the answer line repeats the same measured words\n".repeat(40_000 / 48)
        } else {
            String::from("done")
        };
        queue.complete(id, text).unwrap();
        newest = Some(id);
    }
    let app = App::new(queue)
        .with_settings(pearl_settings::Settings::new("deepseek-chat"))
        .with_launch("https://api.deepseek.com")
        .with_cards(cards());
    if let Some(id) = newest {
        let _ = app.queue.focus_on(id);
    }
    let now = now_ms();
    let bills: Vec<pearl_cost::Bill> = (0..8_869)
        .map(|i| {
            pearl_cost::Bill::reading(
                pearl_cost::Cost::round(1_000_000, 500, 100),
                1_000_000,
                format!("bash cargo test --package crate-{i}"),
            )
            .at(now - i as i64 * 10_000)
            .house("deepseek")
            .model("deepseek-chat")
        })
        .collect();
    app.gauge.seed_bills(&bills, now);
    app
}

fn cards() -> Vec<pearl_price::Card> {
    let card = |house: &str, key: &str, prompt: u64| pearl_price::Card {
        house: house.into(),
        key: key.into(),
        currency: "USD".into(),
        rate: pearl_price::Rate {
            prompt,
            completion: prompt * 4,
            cached: prompt / 20,
        },
        overrides: Vec::new(),
        source: "bench".into(),
        checked_at: None,
        vision: false,
    };
    let mut cards = Vec::new();
    for i in 0..458 {
        let house = if i % 3 == 0 { "openrouter" } else { "other" };
        cards.push(card(house, &format!("vendor{i}/model-{i}"), 100 + i as u64));
    }
    cards.push(card("deepseek", "deepseek-chat", 150));
    cards
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

/// Time `body` `rounds` times after a warmup, write the mean in nanoseconds
/// where `ci/run-perf.sh` looks for it, and print the reading.
fn report(name: &str, rounds: u32, mut body: impl FnMut()) {
    for _ in 0..5 {
        body();
    }
    let started = Instant::now();
    for _ in 0..rounds {
        body();
    }
    let mean = started.elapsed().as_nanos() as f64 / f64::from(rounds);
    println!("{name:<32} {mean:>12.1} ns");
    let dir = workspace_root()
        .join("target/criterion")
        .join(name)
        .join("new");
    if std::fs::create_dir_all(&dir).is_ok() {
        let json = format!("{{\"mean\":{{\"point_estimate\":{mean}}}}}");
        let _ = std::fs::write(dir.join("estimates.json"), json);
    }
}

/// The workspace root, found by walking up from this package: `cargo bench`
/// runs the binary with the package as its working directory, and the reader
/// of these numbers looks under the workspace's own `target/`.
fn workspace_root() -> std::path::PathBuf {
    let mut dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    loop {
        if let Ok(text) = std::fs::read_to_string(dir.join("Cargo.toml")) {
            if text.contains("[workspace]") {
                return dir;
            }
        }
        if !dir.pop() {
            return std::path::PathBuf::from(".");
        }
    }
}
