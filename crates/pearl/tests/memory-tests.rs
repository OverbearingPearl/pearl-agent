//! Stories for what a long run holds in memory.
//! Every shell op keeps a before-snapshot so it can be taken back, and the
//! human watches `mem` on the status line while a run is under way. The
//! promise is both halves at once: the process does not grow with the number of
//! commands,
//! and the oldest op is still revertible to the exact bytes it started from.

use pearl_runner::{Policy, ToolRegistry};
use pearl_sandbox::Network;
use rstest::rstest;
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use tempfile::TempDir;

const MIB: u64 = 1024 * 1024;

/// The rows as text, the way the pane would read them. A macro because a
/// helper would have to name the drawing crate's row type, which this package
/// does not depend on and has no reason to.
macro_rules! rows_text {
    ($rows:expr) => {
        $rows
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<String>>()
            .join("\n")
    };
}

/// What the process holds, counted at the allocator.
///
/// `mem` on the status line is the kernel's figure, and a story that reads it
/// measures every other story in the same process too -- including pages the
/// allocator has freed and kept. Counting live bytes answers the question the
/// story is actually about: how much of a night does the window hold at once.
struct Held;

static LIVE: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);
/// How many times the allocator was asked for memory, whatever it then did
/// with it. A frame that lays a document out again is not visible in the bytes
/// held -- each piece is freed before the next -- only in how often it asks.
static ASKED: AtomicU64 = AtomicU64::new(0);

unsafe impl GlobalAlloc for Held {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ASKED.fetch_add(1, Ordering::SeqCst);
        let at = unsafe { System.alloc(layout) };
        if !at.is_null() {
            let live =
                LIVE.fetch_add(layout.size() as u64, Ordering::SeqCst) + layout.size() as u64;
            PEAK.fetch_max(live, Ordering::SeqCst);
        }
        at
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as u64, Ordering::SeqCst);
        unsafe { System.dealloc(at, layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, new: usize) -> *mut u8 {
        let moved = unsafe { System.realloc(at, layout, new) };
        if !moved.is_null() {
            LIVE.fetch_sub(layout.size() as u64, Ordering::SeqCst);
            let live = LIVE.fetch_add(new as u64, Ordering::SeqCst) + new as u64;
            PEAK.fetch_max(live, Ordering::SeqCst);
        }
        moved
    }
}

#[global_allocator]
static COUNTED: Held = Held;

/// Stories that read the process's memory read it for the whole process, so
/// they take bills: a story about memory may not race another story about
/// memory.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    GATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Start a measurement: what is held now, and the high-water mark since.
fn held() -> u64 {
    let now = LIVE.load(Ordering::SeqCst);
    PEAK.store(now, Ordering::SeqCst);
    now
}

/// What the measurement grew by at its highest point.
fn grew(from: u64) -> u64 {
    PEAK.load(Ordering::SeqCst).saturating_sub(from)
}

/// What the measurement still holds when it has settled. A walk's scratch
/// buffer is a peak -- it is freed before the call returns -- and a story
/// about what the window keeps is about the bytes still held, not the high
/// water mark of a reading pass.
fn still(from: u64) -> u64 {
    LIVE.load(Ordering::SeqCst).saturating_sub(from)
}

/// How often the allocator has been asked for memory so far.
fn asked() -> u64 {
    ASKED.load(Ordering::SeqCst)
}

#[rstest]
#[tokio::test]
async fn given_a_large_work_file_when_many_shell_ops_run_then_the_process_holds_no_copy_of_each() {
    let _log = alone();
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("big.bin"), vec![b'x'; 8 * MIB as usize]).unwrap();
    fs::write(dir.path().join("work.txt"), "original").unwrap();
    let mut tools = ToolRegistry::new(dir.path(), Policy::Full);

    let before = held();
    for i in 0..12 {
        let out = tools
            .call("bash", json!({"command": format!("echo {i} >> work.txt")}))
            .await;
        assert!(!out.is_error, "the command did not run: {}", out.content);
    }
    let after = grew(before);

    assert!(
        after < 32 * MIB,
        "something is holding a copy per op: mem grew {} MiB over 12 commands",
        after / MIB
    );
    assert!(
        fs::read_to_string(dir.path().join("work.txt"))
            .unwrap()
            .starts_with("original"),
        "the commands did not land"
    );
    assert_eq!(
        fs::metadata(dir.path().join("big.bin")).unwrap().len(),
        8 * MIB
    );
}

fn noise(n: usize, seed: u32) -> String {
    let mut state = seed | 1;
    (0..n)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            char::from(33 + (state % 90) as u8)
        })
        .collect()
}

/// A snapshot as an older window wrote it: every row carrying its answer.
fn fat(snapshot: &str, answer: &str) -> String {
    let mut tree: serde_json::Value = serde_json::from_str(snapshot).unwrap();
    let nodes = tree["nodes"]
        .as_object_mut()
        .expect("a snapshot carries its nodes as an object");
    for (i, node) in nodes.values_mut().enumerate() {
        let varied: String = answer
            .bytes()
            .map(|b| char::from(33 + (b.wrapping_add((i as u8).wrapping_mul(37)) % 90)))
            .collect();
        node["result"] = json!(varied);
    }
    tree.to_string()
}

/// A provider that answers once, so the story is about the question and not
/// about the work.
struct Answerer;

impl pearl_provider::Provider for Answerer {
    async fn stream(
        &self,
        _request: pearl_provider::CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<pearl_provider::Completion, pearl_provider::ProviderError> {
        Ok(pearl_provider::Completion::text(
            "here is what I found",
            "mock",
        ))
    }
}

#[rstest]
#[tokio::test]
async fn given_a_night_of_list_snapshots_when_the_next_question_is_asked_then_the_window_does_not_hold_the_list()
 {
    let _log = alone();
    use pearl_core::Queue;
    use pearl_log::Role;
    use pearl_settings::Settings;

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("night.jsonl");
    let mut store = pearl_agent::log(&path, false, Network::Loopback).unwrap();

    let night = Queue::new();
    let answer = noise(10000, 0x7777_8888);
    let mut ids = vec![];
    for i in 0..24 {
        let (id, _) = night.append(format!("task {i}"));
        night.start(id).unwrap();
        night.complete(id, answer.clone()).unwrap();
        ids.push(id);
    }
    let (busy, _) = night.append("the one still running");
    night.start(busy).unwrap();
    for round in 0..40 {
        night
            .note(busy, format!("asking the model, pass {round}"))
            .unwrap();
        store.append_queue(fat(&night.snapshot(), &answer)).unwrap();
    }
    let _ = ids;
    store
        .append(Role::User, "and what did you find out?")
        .unwrap();
    let logged = fs::metadata(&path).unwrap().len();
    assert!(
        logged > 8 * MIB,
        "the fixture is not a night of work: {logged} bytes"
    );

    let mut runner = pearl_runner::Runner::new(Queue::new(), Answerer, store, "mock")
        .with_settings(Settings::new("mock"));
    runner.queue.append("summarize the night");

    let before = held();
    runner.run().await.unwrap();
    let after = grew(before);

    assert!(
        after < 4 * MIB,
        "asking one question cost {} MiB over a {} MiB log",
        after / MIB,
        logged / MIB
    );

    let view = runner.queue.view();
    let done = view
        .iter()
        .find(|t| t.title == "summarize the night")
        .expect("the task is gone");
    assert_eq!(done.result.as_deref(), Some("here is what I found"));
    assert_eq!(fs::metadata(&path).unwrap().len() >= logged, true);
}

/// A night that has been folded into one page: forty thousand messages of work
/// a summary already stands in for.
fn a_folded_night(path: &std::path::Path, body: &str) -> pearl_log::Store {
    use pearl_log::{Coverage, Role, Store};

    let mut store = Store::open(path).unwrap();
    store.append(Role::Launch, String::new()).unwrap();
    for i in 0..1_300 {
        store.append(Role::Tool, format!("{i} {body}")).unwrap();
    }
    let last = store
        .read_for_view()
        .unwrap()
        .last()
        .map(|entry| entry.seq)
        .unwrap_or(1);
    store
        .append_fold(
            String::from("the night folded into one page"),
            Coverage { first: 1, last },
        )
        .unwrap();
    store
}

/// A provider that remembers what it was asked, so the story can say what the
/// question saw as well as what it cost.
struct Note {
    seen: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl pearl_provider::Provider for Note {
    async fn stream(
        &self,
        request: pearl_provider::CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<pearl_provider::Completion, pearl_provider::ProviderError> {
        let words: Vec<String> = request.messages.iter().map(|m| m.content.clone()).collect();
        *self.seen.lock().unwrap() = words;
        Ok(pearl_provider::Completion::text("ok", "mock"))
    }
}

#[rstest]
#[tokio::test]
async fn given_a_folded_night_when_the_next_question_is_asked_then_the_window_does_not_hold_it() {
    let _log = alone();
    use pearl_core::Queue;
    use pearl_settings::Settings;

    let dir = TempDir::new().unwrap();
    let store = a_folded_night(
        &dir.path().join("night.jsonl"),
        &noise(8 * 1024, 0x5555_6666),
    );
    let log = std::fs::metadata(dir.path().join("night.jsonl"))
        .unwrap()
        .len();
    assert!(log > 8 * MIB, "the night is not the size the story needs");

    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let queue = Queue::new();
    let mut runner =
        pearl_runner::Runner::new(queue.clone(), Note { seen: seen.clone() }, store, "mock")
            .with_settings(Settings::new("mock"));

    let before = held();
    queue.append("what did the night come to?");
    runner.step().await.unwrap();
    let after = grew(before);

    assert!(
        after < 8 * MIB,
        "one question over a folded night cost {} MiB",
        after / MIB
    );
    let asked = seen.lock().unwrap().join("\n");
    assert!(
        asked.contains("the night folded into one page"),
        "the question was asked without the summary that stands in for the night"
    );
}
#[rstest]
#[tokio::test]
async fn given_a_large_file_when_it_is_rewritten_many_times_then_the_process_holds_no_copy_of_each()
{
    let _log = alone();
    let dir = TempDir::new().unwrap();
    let body = "line\n".repeat(400_000); // two megabytes
    fs::write(dir.path().join("big.txt"), &body).unwrap();
    let mut tools = ToolRegistry::new(dir.path(), Policy::WorkspaceWrite);

    let before = held();
    for i in 0..20 {
        let out = tools
            .call(
                "write",
                json!({"path": "big.txt", "content": format!("{body}edit {i}\n")}),
            )
            .await;
        assert!(!out.is_error, "the write did not run: {}", out.content);
    }
    let after = grew(before);
    assert!(
        after < 24 * MIB,
        "something is holding a copy per write: mem grew {} MiB",
        after / MIB
    );
    let now = fs::read_to_string(dir.path().join("big.txt")).unwrap();
    assert!(now.ends_with("edit 19\n"), "the last write did not land");
}

#[rstest]
#[tokio::test]
async fn given_a_night_of_tool_results_when_the_window_comes_back_then_the_list_comes_back_without_the_night()
 {
    let _log = alone();
    use pearl_core::Queue;
    use pearl_cost::{Bill, Cost};
    use pearl_log::Role;

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("night.jsonl");
    let mut store = pearl_agent::log(&path, false, Network::Loopback).unwrap();

    let night = Queue::new();
    for i in 0..9 {
        let (id, _) = night.append(format!("task {i}"));
        night.start(id).unwrap();
        let answer = format!("answer {i}");
        night.complete(id, answer.clone()).unwrap();
        store.in_task(Some(id.to_string()));
        store.append(Role::Assistant, answer).unwrap();
        let bill = Bill::doing(Cost::round(10, 5, 7), "asking the model");
        store
            .append(Role::Bill, serde_json::to_string(&bill).unwrap())
            .unwrap();
        store.in_task(None);
    }
    let body = noise(8192, 0x1111_2222);
    for i in 0..1_300 {
        store.append(Role::Tool, format!("{i} {body}")).unwrap();
    }
    store.append_queue(night.snapshot()).unwrap();
    let logged = fs::metadata(&path).unwrap().len();
    assert!(
        logged > 8 * MIB,
        "the fixture is not a night of work: {logged} bytes"
    );

    let queue = Queue::new();
    let before = held();
    pearl_agent::restore_queue(&store, &queue).unwrap();
    let after = grew(before);
    assert!(
        after < 4 * MIB,
        "coming back held {} MiB of a {} MiB night",
        after / MIB,
        logged / MIB
    );

    let view = queue.view();
    let task = view
        .iter()
        .find(|t| t.title == "task 3")
        .expect("the list did not come back");
    assert_eq!(task.result.as_deref(), Some("answer 3"));
    assert_eq!(
        task.bills.len(),
        1,
        "the bill for the round did not come back"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_night_of_tool_results_when_the_window_opens_then_the_ground_is_set_without_the_night()
 {
    let _log = alone();
    use pearl_log::Role;

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("night.jsonl");
    let mut store = pearl_agent::log(&path, false, Network::Loopback).unwrap();
    let body = noise(8192, 0x3333_4444);
    for i in 0..1_300 {
        store.append(Role::Tool, format!("{i} {body}")).unwrap();
    }
    let logged = fs::metadata(&path).unwrap().len();
    assert!(
        logged > 8 * MIB,
        "the fixture is not a night of work: {logged} bytes"
    );

    let before = held();
    let said = pearl_agent::ground(
        &store,
        dir.path(),
        Policy::WorkspaceWrite,
        Network::Loopback,
    )
    .unwrap();
    let after = grew(before);
    assert!(said, "the ground was not said on a log that never said it");
    assert!(
        after < 4 * MIB,
        "opening held {} MiB of a {} MiB night",
        after / MIB,
        logged / MIB
    );
}

#[rstest]
fn given_a_large_file_when_it_is_written_then_the_process_keeps_no_copy_of_it() {
    let _log = alone();
    let dir = TempDir::new().unwrap();
    let old = "old line\n".repeat(800_000);
    let new = "new line\n".repeat(800_000);
    std::fs::write(dir.path().join("big.txt"), &old).unwrap();
    let mut ws = pearl_tools::Workspace::new(dir.path());
    let before = held();
    ws.write("big.txt", &new).unwrap();
    let kept = LIVE.load(Ordering::SeqCst).saturating_sub(before);
    assert!(
        kept < 2 * MIB,
        "writing kept a copy of the file it replaced: held {kept} bytes after"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("big.txt")).unwrap(),
        new
    );
}

/// A provider that does one round of shell work and then answers, so a story
/// can count what a row costs rather than guess.
struct Rower {
    said: AtomicU64,
}

impl pearl_provider::Provider for Rower {
    async fn stream(
        &self,
        _request: pearl_provider::CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<pearl_provider::Completion, pearl_provider::ProviderError> {
        if self.said.fetch_add(1, Ordering::SeqCst) % 2 == 0 {
            return Ok(pearl_provider::Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![pearl_provider::ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: pearl_provider::Function {
                        name: "bash".into(),
                        arguments: r#"{"command":"echo one-more-line >> work.txt"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(pearl_provider::Completion::text(
            "I appended a line to work.txt and read what was there",
            "mock",
        ))
    }
}

#[rstest]
#[tokio::test]
async fn given_a_list_of_work_when_it_all_runs_then_the_window_grows_with_the_rows_and_not_the_steps()
 {
    let _log = alone();
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("work.txt"), "start\n").unwrap();
    let store = pearl_log::Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let queue = pearl_core::Queue::new();
    let mut runner = pearl_runner::Runner::new(
        queue.clone(),
        Rower {
            said: AtomicU64::new(0),
        },
        store,
        "mock",
    )
    .with_settings(pearl_settings::Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    for i in 0..20 {
        queue.append(format!("task {i}"));
    }
    let ran = runner.run().await.unwrap();
    assert_eq!(ran, 20, "the first twenty rows did not all run");
    let before = held();
    for i in 20..40 {
        queue.append(format!("task {i}"));
    }
    let ran = runner.run().await.unwrap();
    assert_eq!(ran, 20, "the second twenty rows did not all run");
    // What the window keeps once the run has settled, not the high-water mark
    // of a read pass: a walk holds a read buffer while it runs and frees it
    // before `run()` returns, and that transient is not the window growing.
    let after = still(before);
    // A settled row keeps its bounded handover line (ADR 172): about 0.4 KiB
    // on Unix, and the ceiling allows 1 KiB per row for it on any heap. The
    // Windows heap rounds each of the many small row allocations up more
    // generously than the Unix allocators do; the promise is still that twenty
    // rows cost kilobytes, not the whole transcript.
    let handovers = 20 * 1024;
    let ceiling = if cfg!(windows) {
        520 * 1024 + handovers
    } else {
        400 * 1024 + handovers
    };
    assert!(
        after < ceiling,
        "twenty more rows keep {after} bytes, which is the steps and not the rows"
    );
}

#[rstest]
fn given_an_answer_on_screen_when_the_same_screen_is_drawn_again_then_it_is_not_laid_out_again() {
    let _log = alone();
    let queue = pearl_core::Queue::new();
    let (id, _) = queue.append("summarize the project");
    queue.start(id).unwrap();
    let answer = "a paragraph of the answer, long enough to wrap more than once. ".repeat(500);
    queue.complete(id, &answer).unwrap();
    let app = pearl_ui::App::new(queue);

    let laid = pearl_ui::report_lines(&app, 100);
    assert!(
        laid.len() > 100,
        "the answer did not lay out into rows: {} rows",
        laid.len()
    );

    let before = asked();
    for _ in 0..10 {
        let again = pearl_ui::report_lines(&app, 100);
        assert_eq!(again.len(), laid.len());
    }
    let spent = asked() - before;
    assert!(
        spent < 200,
        "ten idle frames laid the answer out again: {spent} allocations"
    );
}

#[rstest]
fn given_many_work_lines_when_the_same_screen_is_drawn_again_then_the_lines_are_not_copied_again() {
    let _log = alone();
    let queue = pearl_core::Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    for i in 0..200 {
        queue.add_line(pearl_core::Line::new(
            format!("sub{i}"),
            format!("/work/rust/vendored/sub{i}"),
            format!("/work/rust/vendored/sub{i}"),
            format!("pearl/sub{i}"),
            "abc",
            true,
        ));
    }
    let (id, _) = queue.append("summarize the project");
    queue.start(id).unwrap();
    let answer = "a paragraph of the answer, long enough to wrap more than once. ".repeat(500);
    queue.complete(id, &answer).unwrap();
    let app = pearl_ui::App::new(queue);

    let laid = pearl_ui::report_lines(&app, 100);
    assert!(
        laid.len() > 100,
        "the answer did not lay out: {} rows",
        laid.len()
    );
    let before = asked();
    for _ in 0..10 {
        let again = pearl_ui::report_lines(&app, 100);
        assert_eq!(again.len(), laid.len());
    }
    let spent = asked() - before;
    assert!(
        spent < 200,
        "ten idle frames copied the work lines again: {spent} allocations"
    );
}

#[rstest]
fn given_an_answer_on_screen_when_the_task_says_more_then_the_rows_follow_it() {
    let _log = alone();
    let queue = pearl_core::Queue::new();
    let (id, _) = queue.append("summarize the project");
    queue.start(id).unwrap();
    queue
        .note(id, "the sandbox refused a write to /etc")
        .unwrap();
    let app = pearl_ui::App::new(queue.clone());

    let first = rows_text!(pearl_ui::report_lines(&app, 100));
    assert!(first.contains("the sandbox refused a write"), "{first}");

    queue
        .complete(id, "the first answer, in enough words to wrap")
        .unwrap();
    let second = rows_text!(pearl_ui::report_lines(&app, 100));
    assert!(
        second.contains("the first answer, in enough words to wrap"),
        "the rows did not follow the task:\n{second}"
    );

    let narrow = rows_text!(pearl_ui::report_lines(&app, 20));
    assert!(
        narrow.lines().count() > second.lines().count(),
        "a narrower window laid out the same rows:\n{narrow}"
    );
}

#[rstest]
fn given_a_table_too_wide_for_the_pane_when_the_answer_is_laid_out_then_the_table_is_drawn_and_not_its_pipes()
 {
    let _log = alone();
    let queue = pearl_core::Queue::new();
    let (id, _) = queue.append("report the numbers");
    queue.start(id).unwrap();
    let answer = "| axis | baseline | command |\n|---|---|---|\n| code | 32093 lines across 103 files | wc -l |\n| log | 6715640 bytes over 5980 entries | ls -l |";
    queue.complete(id, answer).unwrap();
    let app = pearl_ui::App::new(queue);

    let laid = rows_text!(pearl_ui::report_lines(&app, 40));
    assert!(
        !laid.contains("|---|"),
        "the dash row reached the glass:\n{laid}"
    );
    // The rows the answer made, not the chrome above it: the line row is the
    // pane's own and is fitted by its own rule.
    let answer_rows: Vec<&str> = laid.lines().filter(|l| !l.starts_with("line ")).collect();
    for line in &answer_rows {
        assert!(
            pearl_ui::fit::width_of(line) <= 40,
            "{line:?} runs past the pane"
        );
    }
    for column in ["axis", "baseline", "command", "code"] {
        assert!(laid.contains(column), "column {column} missing:\n{laid}");
    }
    assert!(
        laid.contains('…'),
        "nothing was cut and the table does not fit:\n{laid}"
    );
}

#[rstest]
fn given_many_work_lines_when_the_line_picker_steps_then_it_does_not_copy_the_lines() {
    let _log = alone();
    let queue = pearl_core::Queue::new();
    queue.set_default_line("/work/rust", "/work/rust", "main", "abc");
    for i in 0..200 {
        queue.add_line(pearl_core::Line::new(
            format!("sub{i}"),
            format!("/work/rust/vendored/sub{i}"),
            format!("/work/rust/vendored/sub{i}"),
            format!("pearl/sub{i}"),
            "abc",
            true,
        ));
    }
    queue.append("work");
    let mut app = pearl_ui::App::new(queue);
    app.handle_key(pearl_ui::key(crossterm::event::KeyCode::Char('l')));
    app.handle_key(pearl_ui::key(crossterm::event::KeyCode::Down));

    let before = asked();
    for _ in 0..10 {
        app.handle_key(pearl_ui::key(crossterm::event::KeyCode::Down));
    }
    let spent = asked() - before;
    // Each key still names itself for the usage table. Rebuilding the visible
    // rows used to add two more allocations per step on top of that.
    assert!(
        spent < 15,
        "ten line-picker steps rebuilt the visible rows: {spent} allocations"
    );
}

fn card_for(house: &str, key: &str, currency: &str, prompt: u64) -> pearl_price::Card {
    pearl_price::Card {
        house: house.into(),
        key: key.into(),
        currency: currency.into(),
        rate: pearl_price::Rate {
            prompt,
            completion: 600,
            cached: 6,
        },
        overrides: Vec::new(),
        source: String::from("test"),
        checked_at: None,
        vision: false,
    }
}

#[rstest]
fn given_a_report_with_sixty_billed_rounds_when_the_same_screen_is_drawn_again_then_the_bills_are_not_priced_again()
 {
    let _log = alone();
    let queue = pearl_core::Queue::new();
    let (id, _) = queue.append("summarize the project");
    queue.start(id).unwrap();
    for round in 0..60 {
        queue.charge(
            id,
            pearl_cost::Bill::reading(
                pearl_cost::Cost::round(1_000_000, 0, 500),
                1_000_000,
                format!("round {round}"),
            )
            .at(1_700_000_000_000 + i64::from(round))
            .house("deepseek")
            .model("deepseek-chat"),
        );
    }
    queue.complete(id, "the answer").unwrap();
    let app = pearl_ui::App::new(queue)
        .with_settings(pearl_settings::Settings::new("deepseek-chat"))
        .with_cards(vec![card_for("deepseek", "deepseek-chat", "USD", 150)]);
    // A rate card and a node with bills: the first draw lays the report out
    // and prices every round once.
    let laid = rows_text!(pearl_ui::report_lines(&app, 100));
    assert!(
        laid.contains("≈$0.15"),
        "the report was laid out without the bill's money:\n{laid}"
    );

    let before = asked();
    for _ in 0..10 {
        let again = pearl_ui::report_lines(&app, 100);
        assert_eq!(again.len(), laid.lines().count());
    }
    let spent = asked() - before;
    // Hashing the bill's own fields is allocation-free; pricing each of the
    // sixty rounds to discover the money did not move used to allocate for
    // every bill on every frame.
    assert!(
        spent < 200,
        "ten idle report frames priced the bills again: {spent} allocations"
    );
}

#[rstest]
fn given_a_long_ledger_with_many_cards_when_the_status_row_is_redrawn_then_the_bills_are_not_cloned_or_priced_again()
 {
    let _log = alone();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let gauge = pearl_gauge::Gauge::new();
    let cost = pearl_cost::Cost::round(1_000_000, 0, 0);
    for _ in 0..8_869 {
        gauge.charge_for_model(cost, now - 1_000, "deepseek", "deepseek-chat");
    }
    let mut cards = vec![card_for("deepseek", "deepseek-chat", "USD", 150)];
    for i in 0..458 {
        cards.push(card_for(
            &format!("house{i}"),
            &format!("model{i}"),
            "USD",
            150,
        ));
    }
    let app = pearl_ui::App::new(pearl_core::Queue::new())
        .with_launch("https://api.deepseek.com")
        .with_settings(pearl_settings::Settings::new("deepseek-chat"))
        .with_gauge(gauge)
        .with_cards(cards);
    let first = app.meter_items();
    assert!(
        !first.is_empty(),
        "the seeded ledger produced no spend line"
    );

    // The status row is read on every frame. Within one second the line is
    // held; even when the second turns, one pass prices each bill without
    // cloning it into three windows.
    let before = asked();
    for _ in 0..10 {
        assert_eq!(app.meter_items(), first);
    }
    let spent = asked() - before;
    assert!(
        spent < 200,
        "ten status frames re-read the ledger: {spent} allocations"
    );

    let before = asked();
    for _ in 0..10 {
        let items = app.spend_items_at(now);
        assert_eq!(items, first);
    }
    let spent = asked() - before;
    assert!(
        spent < 800,
        "ten explicit window readings cloned or priced the ledger again: {spent} allocations"
    );
}

#[rstest]
fn given_a_long_answer_on_the_glass_when_the_same_frame_is_published_again_then_the_feed_does_not_copy_it()
 {
    let _log = alone();
    let queue = pearl_core::Queue::new();
    let (id, _) = queue.append("summarize the project");
    queue.start(id).unwrap();
    let answer = "a paragraph of the answer, long enough to wrap more than once. ".repeat(500);
    queue.complete(id, &answer).unwrap();
    let app = pearl_ui::App::new(queue);

    let mut terminal = pearl_ui::test_terminal(140, 32);
    terminal
        .draw(|frame| pearl_ui::draw_for_test(&app, frame))
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let feed = pearl_ui::SurfaceFeed::new();
    feed.publish(&app, buffer);
    let report = feed.read("report").unwrap();
    assert!(
        report.len() > 30_000,
        "the long answer did not reach the feed's report: {} bytes",
        report.len()
    );

    let before = asked();
    for _ in 0..10 {
        feed.publish(&app, buffer);
    }
    let spent = asked() - before;
    assert!(
        spent < 60,
        "ten idle publishes copied the report or list again: {spent} allocations"
    );
}
