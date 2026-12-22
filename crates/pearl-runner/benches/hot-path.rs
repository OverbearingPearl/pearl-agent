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

/// Time `body` `ROUNDS` times after a warmup, write the mean in nanoseconds
/// where `ci/run-perf.sh` looks for it, and print the reading.
fn report(name: &str, mut body: impl FnMut()) {
    for _ in 0..20 {
        body();
    }
    let started = Instant::now();
    for _ in 0..ROUNDS {
        body();
    }
    let mean = started.elapsed().as_nanos() as f64 / f64::from(ROUNDS);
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
