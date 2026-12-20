//! Stories for the loop telling the surface what it is doing.
//!
//! A tool round can take seconds. What the human gets during those seconds is
//! the point of the project, so the act is recorded where the eye can reach it
//! while the work runs -- not only in the log afterwards. The stories therefore
//! watch the node during the run, which is when a person would be looking.

use pearl_core::Queue;
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::Runner;
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

/// A provider that asks for one tool and then answers. It takes time to answer,
/// because a model that replies instantly gives the eye nothing to catch: the
/// story is about the wait, so the wait has to be real.
struct OneTool {
    calls: AtomicUsize,
    tool: &'static str,
    args: String,
}

impl Provider for OneTool {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        tokio::time::sleep(Duration::from_millis(120)).await;
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: self.tool.into(),
                        arguments: self.args.clone(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("finished", "mock"))
    }
}

/// A command that keeps the tool busy until the test writes `go.txt`: the
/// story must see the act while the tool runs, not race a command that
/// finishes before the eye can sample it.
fn wait_for_go() -> String {
    // The file is the workspace's own `go.txt`, named the way the command's
    // directory already resolves it: an absolute path here was my idea and it
    // cost a cycle, because the quoting that reaches cmd through a JSON tool
    // call is not the quoting that leaves this file.
    if cfg!(windows) {
        // The bound is a ceiling, not the wait: the loop ends when the file
        // appears. cmd spends about a millisecond on each look, so twenty
        // million looks was three minutes of a runner's time whenever the
        // file was missed; four hundred is a few seconds.
        r#"{"command":"for /l %%i in (1,1,400) do @if exist go.txt exit /b 0"}"#.to_string()
    } else {
        r#"{"command":"while [ ! -f go.txt ]; do sleep 0.05; done"}"#.to_string()
    }
}

/// A command that returns at once: the story is about the wait for the model.
#[cfg(not(windows))]
const NOOP: &str = r#"{"command":"true"}"#;
#[cfg(windows)]
const NOOP: &str = r#"{"command":"rem"}"#;

/// Sample what the node says while the work runs, as an eye would.
/// The eye is another thread, like the surface's draw loop; on a
/// single-threaded runtime it is never polled and the story proves nothing.
fn watch(queue: &Queue) -> (Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let queue = queue.clone();
    let handle = tokio::spawn(async move {
        loop {
            for node in queue.view() {
                if let Some(act) = node.activity {
                    let mut seen = sink.lock().unwrap();
                    if seen.last() != Some(&act) {
                        seen.push(act);
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    });
    (seen, handle)
}

#[rstest]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn given_a_tool_that_takes_time_when_it_runs_then_the_task_names_the_act() {
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let provider = OneTool {
        calls: AtomicUsize::new(0),
        tool: "bash",
        args: wait_for_go(),
    };
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(queue.clone(), provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    a.queue.append("wait a moment");

    // The tool waits for this file; the eye gets the whole wait to look.
    let release = dir.path().join("go.txt");
    let opener = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        std::fs::write(&release, "").unwrap();
    });
    let (seen, eye) = watch(&queue);
    a.run().await.unwrap();
    eye.abort();
    opener.await.unwrap();

    let seen = seen.lock().unwrap();
    // The row names the tool and as much of the command as fits beside it.
    // What the eye is owed is that much: the tail of a command is the first
    // thing a narrow row drops, and a story that asked for the file's name
    // was asking for the part the row is allowed to lose.
    assert!(
        seen.iter()
            .any(|s| s.starts_with("bash ") && s.len() > "bash ".len()),
        "the running task never named its work: {seen:?}"
    );
}

#[rstest]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn given_a_task_waiting_on_the_model_when_it_waits_then_it_says_so() {
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let provider = OneTool {
        calls: AtomicUsize::new(0),
        tool: "bash",
        args: NOOP.to_string(),
    };
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(queue.clone(), provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    a.queue.append("think about it");

    let (seen, eye) = watch(&queue);
    a.run().await.unwrap();
    eye.abort();

    let seen = seen.lock().unwrap();
    assert!(
        seen.iter().any(|s| s.contains("asking the model")),
        "the wait for the model was silent: {seen:?}"
    );
}

#[rstest]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn given_a_command_that_starts_with_the_workspace_when_the_row_names_it_then_the_command_is_what_is_left()
 {
    // Every round of a real run opens with `cd <the workspace> && `, which
    // is the same forty characters each time and says what the status line
    // already says. Rows used to spend that room and clip the command: `bash cd
    // /Users/…/pearl && timeout 900 cargo` names no work at all.
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let command = format!(
        "cd {} && echo one >> work.txt",
        dir.path().canonicalize().unwrap().display()
    );
    let provider = OneTool {
        calls: AtomicUsize::new(0),
        tool: "bash",
        args: serde_json::json!({ "command": command }).to_string(),
    };
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(queue.clone(), provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    let (id, _) = queue.append("append one line");

    a.run().await.unwrap();

    let note = queue
        .get(id)
        .and_then(|node| node.bills.first().map(|bill| bill.note.clone()))
        .unwrap_or_default();
    assert_eq!(
        note, "bash echo one >> work.txt",
        "the row spent its room on the workspace it was already in"
    );
}

#[rstest]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn given_a_long_command_when_the_row_names_it_then_the_whole_of_it_survives() {
    // A cut that keeps only the head of a command keeps the program and loses
    // what it was told to do, and a cut at a fixed length loses it on a wide
    // pane where there was room. The line is the loop's to write; the pane,
    // which knows its width, is the only thing that may shorten it.
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let command = format!(
        "cargo test --all --quiet --tests -- --exact {}",
        "a_rather_long_story_name_that_goes_on_and_on"
    );
    let provider = OneTool {
        calls: AtomicUsize::new(0),
        tool: "bash",
        args: serde_json::json!({ "command": command }).to_string(),
    };
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(queue.clone(), provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    let (id, _) = queue.append("run the long one");

    a.run().await.unwrap();

    let note = queue
        .get(id)
        .and_then(|node| node.bills.first().map(|bill| bill.note.clone()))
        .unwrap_or_default();
    assert_eq!(
        note,
        format!("bash {command}"),
        "the row lost part of the command it ran: {note}"
    );
}

#[rstest]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn given_a_command_written_over_several_lines_when_the_row_names_it_then_it_is_one_line() {
    // A heredoc is written over as many lines as the text inside it needs, and
    // the row that names it is one line wide. The breaks were counted as no
    // column and drawn as breaks, so the row came out a column short for each
    // one and its bill stood to the left of every other round's. Nothing the
    // command says is lost: the breaks become the spaces that separate words.
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let command = "cat >> notes.txt <<'EOF'\nfirst line\nsecond line\nEOF\nwc -l notes.txt";
    let provider = OneTool {
        calls: AtomicUsize::new(0),
        tool: "bash",
        args: serde_json::json!({ "command": command }).to_string(),
    };
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(queue.clone(), provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    let (id, _) = queue.append("write the notes");

    a.run().await.unwrap();

    let note = queue
        .get(id)
        .and_then(|node| node.bills.first().map(|bill| bill.note.clone()))
        .unwrap_or_default();
    assert_eq!(
        note, "bash cat >> notes.txt <<'EOF' first line second line EOF wc -l notes.txt",
        "the row kept the command on one line by dropping part of it"
    );
}
