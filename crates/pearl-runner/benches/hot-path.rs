//! The runner's hot path, timed: what a round of work costs before the wire.
//!
//! `make perf` reads `target/criterion/<name>/new/estimates.json`, so this
//! bench writes that file itself (`harness = false`, no criterion: the suite
//! runs offline and the crate is not vendored). Two paths are measured --
//! replaying a task's history into wire messages, which happens every round,
//! and placing a request in the queue, which happens on every key press.

use std::time::Instant;

use pearl_core::{Position, Queue, Request};
use pearl_log::{Entry, Role};

/// Iterations per measurement: enough for a stable mean on a quiet machine.
const ROUNDS: u32 = 200;

/// Passes over each path. One pass of 200 rounds was not enough: the same
/// `queue_place_request` read 329, 348, 372, 474 and 618.5 ns on one machine,
/// and 618.5 is what a single pass reported against a 580.8 ceiling. The rungs
/// of the lane ladder had the same problem and were given the same treatment --
/// several passes, a discarded first one, and the median reported.
const PASSES: usize = 5;

fn main() {
    let history = history(400);
    report("runner_replay_history", || {
        let _ = pearl_runner::replay(&history);
        std::hint::black_box(());
    });
    report("queue_place_request", || {
        let queue = Queue::new();
        let _ = queue.place(Request::task("a task the human typed"), Position::Last);
    });
}

/// A task's history at the size a long row reaches: system prompt at the top,
/// then rounds of thinking, answers and tool output.
fn history(rounds: usize) -> Vec<Entry> {
    let mut entries = vec![Entry::new(
        0,
        Role::System,
        "you work inside the workspace root",
    )];
    let mut seq = 1;
    for n in 0..rounds {
        entries.push(Entry::new(
            seq,
            Role::Assistant,
            format!("thinking about step {n}"),
        ));
        seq += 1;
        entries.push(Entry::new(
            seq,
            Role::Assistant,
            format!("step {n} of the work is done"),
        ));
        seq += 1;
        entries.push(Entry::new(
            seq,
            Role::Tool,
            format!("read crates/pearl-core/src/node.rs  {n} lines"),
        ));
        seq += 1;
    }
    entries
}

/// Time `body` [`PASSES`] times of [`ROUNDS`] iterations, discard the first
/// pass (the cold one: pages, allocator, the first touch of the plan), write
/// the median pass where `ci/run-perf.sh` looks for it, and print the reading
/// with the band the passes spanned.
fn report(name: &str, mut body: impl FnMut()) {
    let mut passes: Vec<f64> = Vec::with_capacity(PASSES);
    for pass in 0..PASSES {
        for _ in 0..20 {
            body();
        }
        let started = Instant::now();
        for _ in 0..ROUNDS {
            body();
        }
        let reading = started.elapsed().as_nanos() as f64 / f64::from(ROUNDS);
        if pass == 0 {
            eprintln!("# warmup {name:<32} {reading:>12.1} ns (discarded)");
            continue;
        }
        passes.push(reading);
    }
    let mut sorted = passes.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).expect("timings are finite"));
    let mean = sorted[sorted.len() / 2];
    let spread = (sorted[sorted.len() - 1] - sorted[0]) / 2.0 / mean * 100.0;
    let band = if spread <= 15.0 { "tight" } else { "wide" };
    let raw = passes
        .iter()
        .map(|ns| format!("{ns:.1}"))
        .collect::<Vec<_>>()
        .join(" ");
    println!("{name:<32} {mean:>12.1} ns  ±{spread:.0}% {band}  passes [{raw}]");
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
    while dir.join("target").is_dir() || dir.parent().is_some() {
        if let Ok(text) = std::fs::read_to_string(dir.join("Cargo.toml")) {
            if text.contains("[workspace]") {
                return dir;
            }
        }
        if !dir.pop() {
            break;
        }
    }
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}
