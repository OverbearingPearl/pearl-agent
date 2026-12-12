//! Stories for the runner the surface starts.
//!
//! The surface and the runner are two holders of one queue. What these stories
//! pin is that the runner is given the queue the surface keeps: the bug they
//! rule out is a runner over a second, empty queue that never sees a task.

use std::time::Duration;

use std::sync::atomic::{AtomicUsize, Ordering};

use pearl_core::{NodeId, NodeState, Queue};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_tools::sandbox::Network;
use rstest::rstest;
use tempfile::TempDir;

struct Talker {
    round: AtomicUsize,
}

impl Provider for Talker {
    async fn complete(&self, _request: CompletionRequest) -> Result<Completion, ProviderError> {
        if self.round.fetch_add(1, Ordering::SeqCst) == 0 {
            return Ok(Completion::text(
                "I will answer.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                "mock",
            ));
        }
        Ok(Completion::text("answered by the runner", "mock"))
    }
}

async fn until(queue: &Queue, id: NodeId, want: NodeState) {
    for _ in 0..200 {
        if queue.get(id).map(|n| n.state) == Some(want) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let found = queue.get(id).map(|n| n.state);
    panic!("task never reached {want:?}: found {found:?}");
}

fn store(dir: &TempDir) -> Store {
    Store::open(dir.path().join("log.jsonl")).unwrap()
}

#[rstest]
#[tokio::test]
async fn given_a_runner_started_over_the_queue_when_a_task_is_placed_then_that_queue_shows_it_done()
{
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let (halt, handle) = pearl_agent::spawn_runner(
        dir.path().to_path_buf(),
        queue.clone(),
        Talker {
            round: AtomicUsize::new(0),
        },
        store(&dir),
        pearl_core::Settings::new("mock"),
        pearl_tools::Ops::new(),
        pearl_core::Gauge::new(),
        Network::Loopback,
    );

    let (id, _) = queue.append("ship it");
    until(&queue, id, NodeState::Done).await;
    assert_eq!(
        queue.get(id).unwrap().result.as_deref(),
        Some("answered by the runner")
    );

    halt.send(true).unwrap();
    handle.await.unwrap().unwrap();
}

#[rstest]
#[tokio::test]
async fn given_a_runner_when_halted_then_a_task_placed_afterwards_stays_queued() {
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let (halt, handle) = pearl_agent::spawn_runner(
        dir.path().to_path_buf(),
        queue.clone(),
        Talker {
            round: AtomicUsize::new(0),
        },
        store(&dir),
        pearl_core::Settings::new("mock"),
        pearl_tools::Ops::new(),
        pearl_core::Gauge::new(),
        Network::Loopback,
    );

    halt.send(true).unwrap();
    handle.await.unwrap().unwrap();

    let (id, _) = queue.append("too late");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(queue.get(id).unwrap().state, NodeState::Queued);
}

/// A model that asks for one shell command and then answers.
struct Drafter {
    round: AtomicUsize,
    command: &'static str,
}

impl Provider for Drafter {
    async fn complete(&self, _request: CompletionRequest) -> Result<Completion, ProviderError> {
        if self.round.fetch_add(1, Ordering::SeqCst) > 0 {
            return Ok(Completion::text("wrote it", "mock"));
        }
        Ok(Completion {
            content: String::from(
                "do the work.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
            ),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: "c0".into(),
                kind: "function".into(),
                function: Function {
                    name: "bash".into(),
                    arguments: format!(r#"{{"command": "{}"}}"#, self.command),
                },
            }],
            usage: Default::default(),
        })
    }
}

// The surface spawned its runner with `current_dir()`, so `pearl -C ../other`
// moved the log and the screen to that tree while every command a row ran
// stayed in the shell's -- the model grepped this repository for a question
// about another one, and the human watched a row work in the wrong place.
#[rstest]
#[tokio::test]
async fn given_a_runner_over_a_named_tree_when_its_row_runs_a_command_then_the_tree_is_where_it_writes()
 {
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    // The story is about the root a runner works in, not the sandbox it works
    // under. A host that refuses `sandbox_apply` fails every shell before the
    // write can happen, so the runner is given a plain shell for this count;
    // the confinement itself has its own stories.
    let mut runner = pearl_runner::Runner::new(
        queue.clone(),
        Drafter {
            round: AtomicUsize::new(0),
            command: "echo alpha > made-by-the-row.txt",
        },
        store(&dir),
        "mock",
    )
    .with_settings(pearl_core::Settings::new("mock"))
    .with_tools(dir.path().to_path_buf(), pearl_tools::sandbox::Policy::Full)
    .with_ops(pearl_tools::Ops::new())
    .with_gauge(pearl_core::Gauge::new());
    let (halt, stop) = tokio::sync::watch::channel(false);
    let handle = tokio::spawn(async move { runner.serve(stop).await });

    let (id, _) = queue.append("write the file");
    until(&queue, id, NodeState::Done).await;

    halt.send(true).unwrap();
    handle.await.unwrap().unwrap();
    assert!(
        dir.path().join("made-by-the-row.txt").exists(),
        "the row wrote outside the tree the runner was given"
    );
}
