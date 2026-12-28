//! The lane ladder, timed: one queue, one log and one host carrying
//! 1, 2, 4 and then 8 lines of work while a human keeps typing.
//!
//! `make perf` reads `target/criterion/<name>/new/estimates.json`, so this
//! bench writes that file itself (`harness = false`, no criterion: the suite
//! runs offline and the crate is not vendored). The estimate it stores is the
//! **p99**, because the target the halve pass holds is a p99 and a mean hides
//! the frames that dropped. The ladder prints the median and the spread beside
//! it.
//!
//! Every rung is walked once per pass and the passes are repeated, interleaved:
//! the reading kept is the middle pass, not the best one, and the two passes on
//! either side of it are printed. A ladder whose passes disagree by more than
//! the gap it is judged against has not measured anything yet.
//!
//! Two key classes are timed: `j`, which only moves a cursor over rows already
//! laid out, and a wide glyph typed into the draft, which lays the draft out
//! again at its caret and wraps it there. The second is what a person actually
//! presses while the fleet runs.
//!
//! Each rung walks one pass that is thrown away before its measured ones: the
//! first walk of a rung builds the repo and the worktrees, starts the runner
//! and touches that lane count's pages for the first time, and it showed up as
//! the one-line rung's first pass at 0.053–0.063 ms against 0.037 ms after. A
//! whole warm-up ladder before the run was tried first and did not remove it:
//! the cost is per rung, not per process. The discarded passes print with a `#`
//! so what was dropped stays visible.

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

/// Passes over the whole ladder, unless `LANE_LADDER_REPEATS` says otherwise.
/// Each pass walks every rung, so a machine that warms up or takes a stray load
/// moves all rungs together instead of one of them, and the middle pass — not
/// the best one — is the reading the budget is compared against.
const REPEATS: usize = 5;

/// Passes the one-line rung keeps: a single line has nothing to race against,
/// so its passes already agree within a few per cent and the extra two pay for
/// nothing. The fleet rungs — l2, l4, l8 — take all [`REPEATS`], because that
/// is where the spread was wider than the gap the rung is judged against.
const SOLO_REPEATS: usize = 3;

/// Passes the 8 line rung keeps: typing eight lines' worth of draft with the
/// fleet in flight is the widest reading the ladder has, so it takes more
/// passes than the rest before its median is a number to budget from.
const L8_REPEATS: usize = 9;

/// Rounds of the typing key class inside one pass, each on a fresh draft. One
/// round is 200 keystrokes and a p99 read off 200 is already a thin sample;
/// pooling the rounds puts several of them behind one number.
const TYPE_ROUNDS: usize = 5;

/// The spread a fleet rung has to come in under before its median is read as
/// the number a budget can be set against.
const SPREAD_TARGET_PCT: f64 = 15.0;

/// Walk one unmeasured ladder first, unless `LANE_LADDER_WARMUP=0` says the
/// run is too short to pay for it.
fn warmup_enabled() -> bool {
    std::env::var("LANE_LADDER_WARMUP")
        .ok()
        .map(|v| v.trim() != "0")
        .unwrap_or(true)
}

/// Frames sampled while the lanes are in flight, capped so a stalled run ends.
const FRAMES: usize = 400;

/// Frames sampled with every line placed and no runner yet: the floor a draw
/// pays for the lanes alone.
const IDLE: usize = 50;

/// The glyph the draft key class types: wide enough to take two cells, so the
/// draft wraps at the caret instead of only appending to its end. A cursor
/// move has nothing behind it and cannot stand in for typing.
const WIDE: char = '汉';

/// Keystrokes of the draft class, one per sample: each one lays the draft out
/// again at the caret, so a row that grows a line every few keys is timed.
const TYPED: usize = 200;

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
    let repeats = repeats();
    // The run is as long as its longest rung: l8 takes more passes than the
    // rest, and the outer loop must not cut it short at `REPEATS`.
    let passes = LANES
        .iter()
        .map(|lanes| passes_for(*lanes, repeats))
        .max()
        .unwrap_or(repeats);
    let load = load_average();
    println!(
        "# lane ladder: host={} cores={cores} load={:.2} frames={FRAMES} repeats={passes}",
        std::env::consts::OS,
        load.unwrap_or(f64::NAN)
    );
    // A run on a busy box is not evidence about the code: the 8 lane p99 read
    // 8.75 ms at load 12 and 0.072 ms at load 1 on the same host. Say so at the
    // top of the output, where a reader can see it before the numbers.
    if let Some(load) = load {
        if load > cores as f64 {
            println!(
                "# CONTAMINATED: load {load:.2} > cores {cores} -- this run names itself, \
                 re-measure when the host is quiet"
            );
        }
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(cores)
        .enable_all()
        .build()
        .expect("runtime");
    println!(
        "{:<6} {:>10} {:>10} {:>10} {:>10} {:>10} {:>10} {:>8} {:>5}",
        "lanes",
        "frame_p50",
        "frame_p99",
        "key_p50",
        "key_p99",
        "type_p99",
        "rss_mb",
        "threads",
        "ran"
    );
    let mut readings = Vec::new();
    for pass in 0..passes {
        for lanes in LANES {
            let want = passes_for(lanes, repeats);
            if pass >= want {
                continue;
            }
            // The rung's own cold pass: measured, printed and dropped, so the
            // first pass a budget is compared against is already warm.
            if pass == 0 && warmup_enabled() {
                eprintln!("warmup, lanes {lanes}");
                let r = measure(rt.handle(), lanes);
                println!(
                    "# warmup lanes {lanes} frame_p99 {:.3} ms key_p99 {:.3} ms (discarded)",
                    ms(r.frame_p99),
                    ms(r.key_p99)
                );
            }
            eprintln!("pass {}/{want}, lanes {lanes}", pass + 1);
            readings.push(measure(rt.handle(), lanes));
        }
    }
    for lanes in LANES {
        report_lane(lanes, &readings);
    }
}

/// Passes a rung takes: the fleet gets the whole run, the one-line rung keeps
/// [`SOLO_REPEATS`] of it, and the 8 line rung — the rung whose type reading
/// was the width of the band it had to be judged in — takes [`L8_REPEATS`].
fn passes_for(lanes: usize, repeats: usize) -> usize {
    if lanes == 1 {
        repeats.min(SOLO_REPEATS).max(1)
    } else if lanes >= 8 {
        repeats.max(L8_REPEATS)
    } else {
        repeats.max(1)
    }
}

/// How many passes the ladder walks: `LANE_LADDER_REPEATS`, or [`REPEATS`]; a
/// number below one is one pass, because a run that keeps nothing measures
/// nothing.
fn repeats() -> usize {
    std::env::var("LANE_LADDER_REPEATS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .map(|n| n.max(1))
        .unwrap_or(REPEATS)
}

/// One pass over one rung: the p99s the ladder stores, and the readings the
/// detail lines print beside them.
struct Reading {
    lanes: usize,
    frame_p50: u64,
    frame_p99: u64,
    key_p50: u64,
    key_p99: u64,
    typed_p50: u64,
    typed_p99: u64,
    /// Per-round typed (p50, p99), in the order the rounds ran.
    rounds: Vec<(u64, u64)>,
    idle: (u64, u64),
    press: (u64, u64),
    drawn: (u64, u64),
    lines: (u64, u64),
    shown: (u64, u64),
    rss: Option<f64>,
    threads: Option<usize>,
    ran: Result<usize, String>,
    sampled: usize,
}

/// Drive `lanes` lines of work and sample the glass while they run: each
/// reading is a key press and a full draw of the list the fleet is changing.
fn measure(rt: &tokio::runtime::Handle, lanes: usize) -> Reading {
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
    // What the surface sets on resize: the draft wraps at this width, so a
    // wide glyph typed at the caret takes a line of its own instead of living
    // off the end of row one.
    app.set_draft_width(140 - 2);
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

    // The sample a p99 is read off: `FRAMES` frames while the fleet is in
    // flight. A pass that ends early — the runner finished, or the cap hit —
    // reads its p99 off a handful of frames, so the count is printed beside
    // the number and a short pass is not mistaken for a tight one.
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

        // One clock for the key and the frame it asks for: key-to-screen is
        // `press` plus `drawn`, and timing the draw alone would report a key
        // that queued behind a fleet as fast as one that did not.
        let pressed = Instant::now();
        app.handle_key(key(crossterm::event::KeyCode::Char('j')));
        press.push(nanos(pressed));
        let started = Instant::now();
        let _ = screen(&app, 140, 32);
        drawn.push(nanos(started));
        keys.push(nanos(pressed));

        if done.load(Ordering::SeqCst) {
            break;
        }
    }
    // The draft key class, measured with the fleet still in flight: a wide
    // glyph typed at the caret, one clock per keystroke for the key and the
    // frame it asks for. The draft is opened here rather than with a key so
    // the number is the typing, not the mode change. `j` moves a cursor and
    // has nothing behind it; this one lays a draft out again at the caret.
    // Rounds of the same key class, each on a fresh draft: a draft that only
    // grows would fold one long row for the late keystrokes and one short row
    // for the early ones, so the round resets it and the samples are pooled.
    let mut typed = Vec::new();
    // Each round's own p50/p99, kept beside the pooled numbers: pooling 3 x 200
    // keystrokes hides whether a wide p99 comes from one bad round or from a
    // draft that is slow at the same place every round.
    let mut rounds: Vec<(u64, u64)> = Vec::new();
    for _ in 0..TYPE_ROUNDS {
        app.mode = pearl_ui::Mode::Input(pearl_ui::Input::new(pearl_ui::InputKind::Append, ""));
        let start = typed.len();
        for _ in 0..TYPED {
            let pressed = Instant::now();
            app.handle_key(key(crossterm::event::KeyCode::Char(WIDE)));
            let _ = screen(&app, 140, 32);
            typed.push(nanos(pressed));
        }
        rounds.push(percentiles(&typed[start..]));
    }
    let (typed_p50, typed_p99) = percentiles(&typed);
    let ran = rt.block_on(work).map_err(|e| e.to_string()).and_then(|r| r);

    let (frame_p50, frame_p99) = percentiles(&frames);
    let (key_p50, key_p99) = percentiles(&keys);
    let rss = pearl_tools::footprint::rss_bytes().map(|b| b as f64 / 1048576.0);
    Reading {
        lanes,
        frame_p50,
        frame_p99,
        key_p50,
        key_p99,
        typed_p50,
        typed_p99,
        rounds,
        idle: (idle_p50, idle_p99),
        press: percentiles(&press),
        drawn: percentiles(&drawn),
        lines: (lines_p50, lines_p99),
        shown: (shown_p50, shown_p99),
        rss,
        threads: threads(),
        ran,
        sampled: frames.len(),
    }
}

/// Print one rung: the middle pass in the table row and the stored estimate,
/// then the spread and the raw passes beneath it. A reading whose spread is
/// wider than the gap it is judged against has not measured anything yet, so
/// the two passes on either side of the median are printed rather than hidden.
fn report_lane(lanes: usize, all: &[Reading]) {
    let here: Vec<&Reading> = all.iter().filter(|r| r.lanes == lanes).collect();
    if here.is_empty() {
        return;
    }
    let frames: Vec<u64> = here.iter().map(|r| r.frame_p99).collect();
    let keys: Vec<u64> = here.iter().map(|r| r.key_p99).collect();
    let (frame_p99, frame_lo, frame_hi) = median_spread(&frames);
    let (key_p99, key_lo, key_hi) = median_spread(&keys);
    let (frame_p50, ..) = median_spread(&here.iter().map(|r| r.frame_p50).collect::<Vec<_>>());
    let (key_p50, ..) = median_spread(&here.iter().map(|r| r.key_p50).collect::<Vec<_>>());
    let typed: Vec<u64> = here.iter().map(|r| r.typed_p99).collect();
    let (typed_p99, typed_lo, typed_hi) = median_spread(&typed);
    let (typed_p50, ..) = median_spread(&here.iter().map(|r| r.typed_p50).collect::<Vec<_>>());
    let middle = here[here.len() / 2];
    println!(
        "{lanes:<6} {:>10.3} {:>10.3} {:>10.3} {:>10.3} {:>10.3} {:>10} {:>8} {:>5}",
        ms(frame_p50),
        ms(frame_p99),
        ms(key_p50),
        ms(key_p99),
        ms(typed_p99),
        middle
            .rss
            .map(|m| format!("{m:.1}"))
            .unwrap_or_else(|| "None".into()),
        middle
            .threads
            .map(|n| n.to_string())
            .unwrap_or_else(|| "None".into()),
        middle
            .ran
            .as_ref()
            .map(|n| n.to_string())
            .unwrap_or_else(|_| "err".into()),
    );
    let frame_spread = spread_pct(frame_p99, frame_lo, frame_hi);
    let key_spread = spread_pct(key_p99, key_lo, key_hi);
    let typed_spread = spread_pct(typed_p99, typed_lo, typed_hi);
    println!(
        "   spread frame_p99 {:.3}..{:.3} ms (±{:.0}% {})   key_p99 {:.3}..{:.3} ms (±{:.0}% {})   type_p99 {:.3}..{:.3} ms (±{:.0}% {}, p50 {:.3})",
        ms(frame_lo),
        ms(frame_hi),
        frame_spread,
        band(frame_spread),
        ms(key_lo),
        ms(key_hi),
        key_spread,
        band(key_spread),
        ms(typed_lo),
        ms(typed_hi),
        typed_spread,
        band(typed_spread),
        ms(typed_p50),
    );
    println!(
        "   passes frame_p99 [{}]   key_p99 [{}]   type_p99 [{}]   frames sampled {}",
        passes(&frames),
        passes(&keys),
        passes(&typed),
        here.iter().map(|r| r.sampled).min().unwrap_or(0),
    );
    // Per round of the middle pass: a pooled p99 cannot say whether the outlier
    // is one bad round inside a pass or a draft that folds slowly every round.
    for (n, r) in middle.rounds.iter().enumerate() {
        println!(
            "     round {} type_p50 {:.3} ms  type_p99 {:.3} ms",
            n + 1,
            ms(r.0),
            ms(r.1)
        );
    }
    println!(
        "   idle {:.3}/{:.3} ms   press {:.3}/{:.3} ms   draw {:.3}/{:.3} ms",
        ms(middle.idle.0),
        ms(middle.idle.1),
        ms(middle.press.0),
        ms(middle.press.1),
        ms(middle.drawn.0),
        ms(middle.drawn.1),
    );
    println!(
        "   view.lines {:.3}/{:.3} ms   shown_lines_in {:.3}/{:.3} ms",
        ms(middle.lines.0),
        ms(middle.lines.1),
        ms(middle.shown.0),
        ms(middle.shown.1),
    );
    report(&format!("lane_frame_time_l{lanes}"), frame_p99);
    report(&format!("lane_key_to_screen_l{lanes}"), key_p99);
    report(&format!("lane_type_to_screen_l{lanes}"), typed_p99);
}

/// The middle pass of a rung, with the lowest and the highest pass beside it.
/// The median of a bare three passes is the middle one: the best pass is the
/// machine at its emptiest and the worst is a stray scheduler tick, and neither
/// is the number to compare a budget against.
fn median_spread(sample: &[u64]) -> (u64, u64, u64) {
    if sample.is_empty() {
        return (0, 0, 0);
    }
    let mut sorted = sample.to_vec();
    sorted.sort_unstable();
    (
        sorted[(sorted.len() - 1) / 2],
        sorted[0],
        sorted[sorted.len() - 1],
    )
}

/// `tight` while the passes agree closely enough that the median is the number,
/// `wide` while they do not: a wide row's median is a reading, not a budget.
fn band(spread: f64) -> &'static str {
    if spread <= SPREAD_TARGET_PCT {
        "tight"
    } else {
        "wide"
    }
}

/// Half the range of the passes as a share of the middle one: the band a
/// reading on this axis has to beat before the code behind it can be named.
fn spread_pct(median: u64, lo: u64, hi: u64) -> f64 {
    if median == 0 {
        return 0.0;
    }
    (hi - lo) as f64 / 2.0 / median as f64 * 100.0
}

/// The raw passes, in the order they ran.
fn passes(sample: &[u64]) -> String {
    sample
        .iter()
        .map(|ns| format!("{:.3}", ms(*ns)))
        .collect::<Vec<_>>()
        .join(" ")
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

/// The host's 1 minute load average, or `None` when the kernel will not say.
/// `getloadavg` is in libSystem on macOS and glibc on Linux, so this needs no
/// crate of its own.
fn load_average() -> Option<f64> {
    unsafe extern "C" {
        fn getloadavg(loadavg: *mut f64, nelem: i32) -> i32;
    }
    let mut sample = [0f64; 3];
    let got = unsafe { getloadavg(sample.as_mut_ptr(), 3) };
    if got >= 1 { Some(sample[0]) } else { None }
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
/// stored estimate is the p99 of the middle pass, which is what a budget on
/// this axis means: a budget set against this number is set against a repeat.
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
