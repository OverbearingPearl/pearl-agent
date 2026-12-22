//! Key to screen, timed: how long the surface takes from a key press to the
//! frame the human sees.
//!
//! `make perf` reads `target/criterion/<name>/new/estimates.json`, so this
//! bench writes that file itself (`harness = false`, no criterion: the suite
//! runs offline and the crate is not vendored). The measurement is a keystroke
//! and a full draw at a terminal's size, with the queue holding the rows a
//! working session holds.

use std::time::Instant;

use pearl_core::{NodeId, Queue};
use pearl_ui::{App, key, screen};

/// Iterations per measurement: enough for a stable mean on a quiet machine.
const ROUNDS: u32 = 60;

fn main() {
    let mut app = working_app(40);
    report("surface_key_to_screen", || {
        app.handle_key(key(crossterm::event::KeyCode::Char('j')));
        let _ = screen(&app, 140, 32);
    });
}

/// A queue with `rows` settled rows, the focus on the newest: what a human
/// scrolling the list and typing is looking at.
fn working_app(rows: usize) -> App {
    let queue = Queue::new();
    queue.set_default_line(
        "/work/rust/pearl-agent",
        "/work/rust/pearl-agent",
        "main",
        "abc123",
    );
    let mut newest: Option<NodeId> = None;
    for n in 0..rows {
        let (id, _) = queue.append(format!(
            "row {n}: read the source and fix the failing story"
        ));
        queue.start(id).unwrap();
        queue.complete(id, "done").unwrap();
        newest = Some(id);
    }
    if let Some(id) = newest {
        let _ = queue.focus_on(id);
    }
    App::new(queue).with_line_repos(vec![("rust".into(), "/work/rust".into())])
}

/// Time `body` `ROUNDS` times after a warmup, write the mean in nanoseconds
/// where `ci/run-perf.sh` looks for it, and print the reading.
fn report(name: &str, mut body: impl FnMut()) {
    for _ in 0..5 {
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
    loop {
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
