//! The lane ladder, timed: one queue, one log and one host carrying
//! 1, 2, 4 and then 8 lines of work while a human keeps typing.
//!
//! `make perf` reads `target/criterion/<name>/new/estimates.json`, so this
//! bench writes that file itself (`harness = false`, no criterion: the suite
//! runs offline and the crate is not vendored). The estimate it stores is the
//! **p99**, because the target the halve pass holds is a p99 and a mean hides
//! the frames that dropped. The ladder prints the mean and p50 beside it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use pearl_core::{Line, Position, Queue, Request, RowsShown};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use pearl_ui::{App, key, screen};

/// The lane counts the ladder walks: one line, then the fleet.
const LANES: [usize; 4] = [1, 2, 4, 8];

/// Frames sampled while the lanes are in flight, capped so a stalled run ends.
const FRAMES: usize = 400;

/// Frames sampled with every line placed and no runner yet: the floor a draw
/// pays for the lanes alone.
const IDLE: usize = 50;

/// A provider that streams a few thinking deltas slowly enough for the other
/// lines in the fleet to be in the round at the same time.
struct Streams;

impl Provider for Streams {
    async fn stream(
        &self,
        _request: CompletionRequest,
        on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        for n in 0..8 {
            on_delta(pearl_provider::Delta::Reasoning(format!(
                "thinking about step {n}"
            )));
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        Ok(Completion::text("done", "mock"))
    }
}

fn main() {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    println!(
        "# lane ladder: host={} cores={cores} frames={FRAMES}",
        std::env::consts::OS
    );
    println!(
        "{:<6} {:>10} {:>10} {:>10} {:>10} {:>10} {:>8} {:>5}",
        "lanes", "frame_p50", "frame_p99", "key_p50", "key_p99", "rss_mb", "threads", "ran"
    );
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(cores)
        .enable_all()
        .build()
        .expect("runtime");
    for lanes in LANES {
        measure(rt.handle(), lanes);
    }
}

/// Drive `lanes` lines of work and sample the glass while they run: each
/// reading is a key press and a full draw of the list the fleet is changing.
fn measure(rt: &tokio::runtime::Handle, lanes: usize) {
    let dir = pearl_git::testkit::repo();
    let queue = Queue::new();
    let head = pearl_git::worktree::head_sha(dir.path()).unwrap_or_default();
    let repo = dir.path().to_string_lossy().to_string();
    queue.set_default_line(&repo, &repo, "main", &head);
    let mut lines = vec![queue.default_line()];
    for n in 1..lanes {
        let name = format!("line-{n}");
        let path = pearl_git::testkit::worktree(&dir, &name);
        lines.push(queue.add_line(Line::new(
            &name,
            &repo,
            path.to_string_lossy(),
            &name,
            &head,
            true,
        )));
    }
    for (n, line) in lines.iter().enumerate() {
        let request = Request::task(format!("row {n}: fix the failing story")).with_line(*line);
        let _ = queue.place(request, Position::Last);
    }
    let store = Store::open(dir.path().join("lanes.jsonl")).expect("log");
    let mut runner = Runner::new(queue.clone(), Arc::new(Streams), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let mut app = App::new(queue.clone());
    // The same frame with the fleet sitting still: a draw whose cost does not
    // move when the runner starts is a draw paying for the lanes, not for the
    // work, and there is nothing to merge or defer about it.
    let mut idle = Vec::new();
    for _ in 0..IDLE {
        let started = Instant::now();
        let _ = screen(&app, 140, 32);
        idle.push(nanos(started));
    }
    let (idle_p50, idle_p99) = percentiles(&idle);
    // The draw's lines read, split: `view.lines()` clones every line out of
    // the tree and `shown_lines_in` walks the fence for the scope. Timed in
    // one view pass so neither number pays for the lock or the rows.
    let mut read_lines = Vec::new();
    let mut read_shown = Vec::new();
    for _ in 0..IDLE {
        let (lines_ns, shown_ns) = queue.with_view_rows(|view| {
            let started = Instant::now();
            let lines = view.lines();
            std::hint::black_box(&lines);
            let lines_ns = nanos(started);
            let started = Instant::now();
            let shown = view.shown_lines_in(RowsShown::All);
            std::hint::black_box(&shown);
            (lines_ns, nanos(started))
        });
        read_lines.push(lines_ns);
        read_shown.push(shown_ns);
    }
    let (lines_p50, lines_p99) = percentiles(&read_lines);
    let (shown_p50, shown_p99) = percentiles(&read_shown);
    let done = Arc::new(AtomicBool::new(false));
    let flag = done.clone();
    let work = rt.spawn(async move {
        let ran = runner.run_lanes(lanes).await;
        flag.store(true, Ordering::SeqCst);
        ran.map_err(|e| e.to_string())
    });

    let mut frames = Vec::new();
    let mut keys = Vec::new();
    // A key press and the draw it asks for, timed apart: a key that waits on
    // anything the fleet holds is a key in `press`, and a key that only pays
    // for the frame is a key in `drawn`.
    let mut press = Vec::new();
    let mut drawn = Vec::new();
    while frames.len() < FRAMES {
        let started = Instant::now();
        let _ = screen(&app, 140, 32);
        frames.push(nanos(started));

        let started = Instant::now();
        app.handle_key(key(crossterm::event::KeyCode::Char('j')));
        press.push(nanos(started));
        let started = Instant::now();
        let _ = screen(&app, 140, 32);
        drawn.push(nanos(started));
        keys.push(nanos(started));

        if done.load(Ordering::SeqCst) {
            break;
        }
    }
    let ran = rt.block_on(work).map_err(|e| e.to_string()).and_then(|r| r);

    let (frame_p50, frame_p99) = percentiles(&frames);
    let (key_p50, key_p99) = percentiles(&keys);
    let rss = pearl_tools::footprint::rss_bytes().map(|b| b as f64 / 1048576.0);
    println!(
        "{lanes:<6} {:>10.3} {:>10.3} {:>10.3} {:>10.3} {:>10} {:>8} {:>5}",
        ms(frame_p50),
        ms(frame_p99),
        ms(key_p50),
        ms(key_p99),
        rss.map(|m| format!("{m:.1}"))
            .unwrap_or_else(|| "None".into()),
        threads()
            .map(|n| n.to_string())
            .unwrap_or_else(|| "None".into()),
        ran.map(|n| n.to_string()).unwrap_or_else(|_| "err".into()),
    );
    let (press_p50, press_p99) = percentiles(&press);
    let (drawn_p50, drawn_p99) = percentiles(&drawn);
    println!(
        "   idle {:.3}/{:.3} ms   press {:.3}/{:.3} ms   draw {:.3}/{:.3} ms",
        ms(idle_p50),
        ms(idle_p99),
        ms(press_p50),
        ms(press_p99),
        ms(drawn_p50),
        ms(drawn_p99),
    );
    println!(
        "   view.lines {:.3}/{:.3} ms   shown_lines_in {:.3}/{:.3} ms",
        ms(lines_p50),
        ms(lines_p99),
        ms(shown_p50),
        ms(shown_p99),
    );
    report(&format!("lane_frame_time_l{lanes}"), frame_p99);
    report(&format!("lane_key_to_screen_l{lanes}"), key_p99);
}

fn nanos(started: Instant) -> u64 {
    started.elapsed().as_nanos() as u64
}

fn ms(nanos: u64) -> f64 {
    nanos as f64 / 1_000_000.0
}

/// The median and the 99th percentile of one sample, in nanoseconds.
fn percentiles(sample: &[u64]) -> (u64, u64) {
    if sample.is_empty() {
        return (0, 0);
    }
    let mut sorted = sample.to_vec();
    sorted.sort_unstable();
    let at = |q: f64| {
        let i = ((sorted.len() as f64 * q).ceil() as usize).saturating_sub(1);
        sorted[i.min(sorted.len() - 1)]
    };
    (at(0.50), at(0.99))
}

/// Threads this process holds now, or `None` where the OS is not asked yet.
fn threads() -> Option<usize> {
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = text.lines().find(|l| l.starts_with("Threads:"))?;
        line.split_whitespace().nth(1)?.parse().ok()
    }
    #[cfg(target_os = "macos")]
    {
        // `ps` is not always reachable from a sandboxed run, so the kernel is
        // asked directly: `task_threads` fills a list this process owns.
        unsafe extern "C" {
            static mut mach_task_self_: u32;
            fn task_threads(target: u32, list: *mut *mut u32, count: *mut u32) -> i32;
            fn vm_deallocate(target: u32, address: usize, size: usize) -> i32;
        }
        let mut list: *mut u32 = std::ptr::null_mut();
        let mut count: u32 = 0;
        let kr = unsafe {
            let port = *std::ptr::addr_of!(mach_task_self_);
            task_threads(port, &mut list, &mut count)
        };
        if kr != 0 {
            return None;
        }
        if !list.is_null() {
            unsafe {
                let port = *std::ptr::addr_of!(mach_task_self_);
                vm_deallocate(port, list as usize, count as usize * 4);
            }
        }
        Some(count as usize)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

/// Write one reading where `ci/run-perf.sh` looks for it, and print it. The
/// stored estimate is a p99, which is what a budget on this axis means.
fn report(name: &str, ns: u64) {
    println!("{name:<32} {:>12} ns (p99)", ns);
    let dir = workspace_root()
        .join("target/criterion")
        .join(name)
        .join("new");
    if std::fs::create_dir_all(&dir).is_ok() {
        let json = format!("{{\"mean\":{{\"point_estimate\":{ns}}}}}");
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
