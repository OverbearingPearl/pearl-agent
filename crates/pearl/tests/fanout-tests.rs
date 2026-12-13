//! What a child's reading costs the parent.
//!
//! A wide search is cheap in a conversation of its own and expensive in the one
//! that has to carry it for the rest of the task: every later round pays for
//! every earlier output again. Fan-out exists so the reading happens somewhere
//! else and only the conclusion comes back. These stories are about the bill
//! that arrangement avoids, measured on the request the parent actually sends.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use pearl_core::{Queue, Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError, Usage};
use pearl_runner::{Policy, Runner};
use rstest::rstest;
use tempfile::TempDir;

// Fan-out stories measure the fan-in and the landing, not the sandbox.
// Some macOS hosts refuse `sandbox_apply` outright, so a WorkspaceWrite
// policy here would fail every child shell before the story began; the
// sandbox has its own tests in pearl-tools.

/// The shell's own way of printing a file. `cat` on Windows is an MSYS
/// program, and the sandbox cannot start one (ADR 19), so a story that asks
/// for it there measures the cage instead of the feature it names.
fn read_work() -> String {
    let verb = if cfg!(windows) { "type" } else { "cat" };
    format!(r#"{{"command":"{verb} work.txt"}}"#)
}

/// The parent asks for one child, then answers. The child reads the same file
/// twenty times before it answers. Both share the endpoint, so the story tells
/// them apart by the title the child was given.
struct Searcher {
    parent: Mutex<Vec<CompletionRequest>>,
    child_rounds: AtomicUsize,
    child_prompt: AtomicUsize,
}

impl Searcher {
    fn new() -> Self {
        Self {
            parent: Mutex::new(Vec::new()),
            child_rounds: AtomicUsize::new(0),
            child_prompt: AtomicUsize::new(0),
        }
    }
}

impl Provider for Searcher {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        let shown: usize = request.messages.iter().map(|m| m.content.len()).sum();
        // The child's own log holds its title and nothing else. The
        // parent's digest names the child too, so a substring match would
        // make the parent a child once the row exists.
        let is_child = request.messages.iter().any(|m| {
            m.role == pearl_provider::Role::User && m.content.trim() == "search the whole tree"
        });
        let mut done = if is_child {
            self.child_prompt.fetch_add(shown, Ordering::SeqCst);
            if self.child_rounds.fetch_add(1, Ordering::SeqCst) < 20 {
                Completion {
                    content: String::new(),
                    reasoning: None,
                    model: "mock".into(),
                    tool_calls: vec![pearl_provider::ToolCall {
                        id: "1".into(),
                        kind: "function".into(),
                        function: pearl_provider::Function {
                            name: "bash".into(),
                            arguments: read_work().into(),
                        },
                    }],
                    usage: Usage::default(),
                }
            } else {
                Completion::text("the answer is in src/lib.rs:12", "mock")
            }
        } else {
            self.parent.lock().unwrap().push(request);
            let asked = self.parent.lock().unwrap().iter().any(|r| {
                r.messages
                    .iter()
                    .any(|m| m.content.contains("src/lib.rs:12"))
            });
            if !asked {
                Completion {
                    content: String::new(),
                    reasoning: None,
                    model: "mock".into(),
                    tool_calls: vec![pearl_provider::ToolCall {
                        id: "f1".into(),
                        kind: "function".into(),
                        function: pearl_provider::Function {
                            name: "subagent".into(),
                            arguments: r#"{"titles":["search the whole tree"]}"#.into(),
                        },
                    }],
                    usage: Usage::default(),
                }
            } else {
                Completion::text("the task is done", "mock")
            }
        };
        done.usage = Usage {
            prompt_tokens: (shown / 4) as u32,
            completion_tokens: 20,
            cached_tokens: 0,
            ..Usage::default()
        };
        Ok(done)
    }
}

#[rstest]
#[tokio::test]
async fn given_a_wide_search_sent_to_a_child_when_the_parent_asks_again_then_its_prompt_carries_the_conclusion_and_not_the_reading()
 {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("work.txt"), "x".repeat(4_000)).unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let mut runner = Runner::new(queue.clone(), Searcher::new(), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::Full);
    queue.append("find where the answer lives");

    runner.run().await.unwrap();

    let asked = runner.provider().parent.lock().unwrap();
    let last = asked.last().expect("the parent never asked again");
    let text: String = last
        .messages
        .iter()
        .map(|m| m.content.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("src/lib.rs:12"),
        "the parent never read what the child concluded:\n{text}"
    );
    assert!(
        !text.contains(&"x".repeat(200)),
        "the parent's prompt carries the child's reading"
    );
    // The child read eighty thousand characters to find one line. A parent
    // that had done that reading itself would carry it into every later round.
    let child = runner.provider().child_prompt.load(Ordering::SeqCst);
    let parent: usize = last.messages.iter().map(|m| m.content.len()).sum();
    assert!(
        child > 40_000,
        "the child did not do the reading: {child} characters"
    );
    assert!(
        parent < child / 10,
        "the parent carries {parent} characters against the child's {child}"
    );
}

/// A child that reads until it has spent its rounds, then answers on the next
/// stretch. The parent asks for it once and answers what came back.
struct Tired {
    seen: AtomicUsize,
    answer_at: usize,
}

impl Provider for Tired {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        let is_child = request.messages.iter().any(|m| {
            m.role == pearl_provider::Role::User && m.content.trim() == "look at the tree"
        });
        if !is_child {
            let heard = request
                .messages
                .iter()
                .any(|m| m.content.contains("look at the tree"));
            if heard {
                return Ok(Completion::text("PARENT-DONE", "mock"));
            }
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![pearl_provider::ToolCall {
                    id: "f1".into(),
                    kind: "function".into(),
                    function: pearl_provider::Function {
                        name: "subagent".into(),
                        arguments: r#"{"titles":["look at the tree"]}"#.into(),
                    },
                }],
                usage: Usage::default(),
            });
        }
        if self.seen.fetch_add(1, Ordering::SeqCst) < self.answer_at {
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![pearl_provider::ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: pearl_provider::Function {
                        name: "bash".into(),
                        arguments: r#"{"command":"echo step >> work.txt"}"#.into(),
                    },
                }],
                usage: Usage::default(),
            });
        }
        Ok(Completion::text("CHILD-DONE", "mock"))
    }
}

/// Waits for a row to be in a state, because the runner is a loop rather than
/// a call the surface waits on.
async fn until(queue: &Queue, id: pearl_core::NodeId, want: pearl_core::NodeState) {
    for _ in 0..2_000 {
        if queue.get(id).map(|n| n.state) == Some(want) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let found = queue.get(id).map(|n| n.state);
    panic!("row never reached {want:?}: found {found:?}");
}

#[rstest]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn given_a_child_working_beside_its_parent_when_the_screen_is_read_then_its_answer_reaches_the_eye()
 {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use pearl_tui::App;

    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let mut app = App::new(queue.clone());
    let mut runner = Runner::new(
        queue.clone(),
        Tired {
            seen: AtomicUsize::new(0),
            answer_at: 1,
        },
        Store::open(dir.path().join("log.jsonl")).unwrap(),
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::Full);
    let (_stop, stop_rx) = tokio::sync::watch::channel(false);
    let serving = tokio::spawn(async move { runner.serve(stop_rx).await });

    // What the person does: press append, type the request, confirm.
    app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
    for c in "split the work".chars() {
        app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    // The row waits for the hand that wrote it: a story that types and then
    // sits back is a story where nothing runs.
    app.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
    let parent = queue.view().first().expect("nothing was placed").id;
    assert_eq!(queue.get(parent).unwrap().title, "split the work");
    let child = {
        let mut found = None;
        for _ in 0..2_000 {
            if let Some(first) = queue.get(parent).and_then(|n| n.children.first().copied()) {
                found = Some(first);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        found.expect("the parent never asked for a child")
    };

    // No key in hand: a child with room to work runs to its answer, because
    // the point at which work stops is the row's to read, not a number the
    // loop counts up to and holds it at.
    until(&queue, child, pearl_core::NodeState::Done).await;
    queue.focus_on(child).unwrap();
    let settled = pearl_tui::render_to_string(&queue, 100, 30);
    assert!(
        !settled.contains("space"),
        "the row still asks for a key to go on:\n{settled}"
    );

    // The whole promise: the child answered, and the person can read it.
    let screen = pearl_tui::render_to_string(&queue, 100, 30);
    assert!(
        screen.contains("CHILD-DONE"),
        "the child's answer never reached the eye:\n{screen}"
    );
    assert!(
        dir.path().join("work.txt").exists(),
        "what the child wrote in its first stretch never landed"
    );
    drop(serving);
}

#[rstest]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn given_a_child_the_human_stopped_when_the_product_is_opened_again_then_space_still_goes_on()
{
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use pearl_tui::App;

    // The first launch: the person places a request, the parent splits it,
    // the child spends its rounds and stops where it stands.
    let dir = TempDir::new().unwrap();
    let log = dir.path().join("log.jsonl");
    let queue = Queue::new();
    let store = Store::open(&log).unwrap();
    let watching = pearl_agent::watch_queue(queue.clone(), store.clone());
    let mut app = App::new(queue.clone());
    let mut runner = Runner::new(
        queue.clone(),
        Tired {
            seen: AtomicUsize::new(0),
            answer_at: 1_000,
        },
        store.clone(),
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::Full);
    let (stop, stop_rx) = tokio::sync::watch::channel(false);
    let serving = tokio::spawn(async move { runner.serve(stop_rx).await });

    app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
    for c in "split the work".chars() {
        app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    // The row waits for the hand that wrote it: a story that types and then
    // sits back is a story where nothing runs.
    app.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
    let parent = queue.view().first().expect("nothing was placed").id;
    let child = {
        let mut found = None;
        for _ in 0..2_000 {
            if let Some(first) = queue.get(parent).and_then(|n| n.children.first().copied()) {
                found = Some(first);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        found.expect("the parent never asked for a child")
    };
    // The person stops the child where it stands, before it can answer and
    // after it has written what it wrote. The copy is made when the child's
    // first stretch begins, so the file is the evidence and not the state.
    until(&queue, child, pearl_core::NodeState::Running).await;
    let copy = pearl_runner::spawn::child_copy(dir.path(), child);
    for _ in 0..2_000 {
        if copy.join("work.txt").exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    queue.focus_on(child).unwrap();
    app.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
    until(&queue, child, pearl_core::NodeState::Paused).await;
    // The parent's own line finishes after the fan-in, and the watcher writes
    // the list on its next look: give it that look, so the record on disk is
    // the list as the person left it rather than a list mid-round.
    until(&queue, parent, pearl_core::NodeState::Done).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    // The person walks away. The record on disk is what the next launch has:
    // the list as it stood, and the child's own log and copy beside it.
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    watching.abort();
    let _ = watching.await;
    let _ = stop.send(true);
    let _ = serving.await;
    drop(app);
    drop(queue);
    drop(store);

    // The next launch: the list comes back from the log, and the stopped
    // child is still a stopped child, with its work on disk.
    let store = Store::open(&log).unwrap();
    let queue = Queue::new();
    pearl_agent::restore_queue(&store, &queue).unwrap();
    let back = queue
        .view()
        .into_iter()
        .find(|n| n.id == child)
        .expect("the child did not come back");
    assert_eq!(
        back.state,
        pearl_core::NodeState::Paused,
        "the stopped child did not come back stopped"
    );
    // A copy kept beside the trunk is the row's way back: the next stretch
    // lands against what it was given, so the copy has to have outlived the
    // launch (ADR 61).
    assert!(
        copy.join("work.txt").exists(),
        "the child's copy did not outlive the launch"
    );

    // What the person does: space on the row they left stopped.
    let mut app = App::new(queue.clone());
    queue.focus_on(child).unwrap();
    let mut runner = Runner::new(
        queue.clone(),
        Tired {
            seen: AtomicUsize::new(0),
            answer_at: 0,
        },
        store.clone(),
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::Full);
    let (_stop, stop_rx) = tokio::sync::watch::channel(false);
    let serving = tokio::spawn(async move { runner.serve(stop_rx).await });
    app.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
    until(&queue, child, pearl_core::NodeState::Done).await;

    let screen = pearl_tui::render_to_string(&queue, 100, 30);
    assert!(
        screen.contains("CHILD-DONE"),
        "the child's answer never reached the eye after the launch:\n{screen}"
    );
    assert!(
        dir.path().join("work.txt").exists(),
        "what the child wrote before the launch never landed"
    );
    assert!(
        !copy.exists(),
        "the copy stayed behind after the child landed"
    );
    drop(serving);
}
