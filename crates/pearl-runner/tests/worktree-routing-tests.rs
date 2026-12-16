//! A row under a topic writes in the topic's tree, and the row after it
//! writes back in the launch root. A binding is not a mode switch.

use pearl_core::{NodeState, Queue};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::Runner;
use pearl_sandbox::Policy;
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

struct Writer {
    calls: AtomicUsize,
}

impl Provider for Writer {
    async fn complete(&self, _: CompletionRequest) -> Result<Completion, ProviderError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) % 2 == 0 {
            return Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: String::new(),
                tool_calls: vec![ToolCall {
                    id: String::from("1"),
                    kind: String::from("function"),
                    function: Function {
                        name: String::from("write"),
                        arguments: String::from(
                            "{\"path\":\"changed.txt\",\"content\":\"written\"}",
                        ),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

#[rstest]
#[tokio::test]
async fn given_a_topic_bound_to_a_worktree_when_its_row_writes_then_the_trunk_is_untouched() {
    let root = TempDir::new().unwrap();
    let tree = TempDir::new().unwrap();
    std::fs::write(root.path().join("changed.txt"), "trunk").unwrap();
    std::fs::write(tree.path().join("changed.txt"), "tree").unwrap();

    let queue = Queue::new();
    let store = Store::open(root.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(
        queue.clone(),
        Writer {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_tools(root.path(), Policy::WorkspaceWrite);
    let (topic, _) = queue.topic("in its own tree").unwrap();
    queue
        .bind_worktree(
            topic,
            tree.path().to_string_lossy(),
            root.path().to_string_lossy(),
        )
        .unwrap();
    let (row, _) = queue.add_child(topic, "change the file").unwrap();

    runner.run().await.unwrap();

    assert_eq!(queue.get(row).unwrap().state, NodeState::Done);
    assert_eq!(
        std::fs::read_to_string(tree.path().join("changed.txt")).unwrap(),
        "written",
        "the row wrote into the trunk instead of its topic's tree"
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("changed.txt")).unwrap(),
        "trunk",
        "a worktree row changed the shared trunk"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_worktree_row_when_a_bare_row_runs_then_the_hands_return_to_the_trunk() {
    let root = TempDir::new().unwrap();
    let tree = TempDir::new().unwrap();
    std::fs::write(root.path().join("changed.txt"), "trunk").unwrap();
    std::fs::write(tree.path().join("changed.txt"), "tree").unwrap();

    let queue = Queue::new();
    let store = Store::open(root.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(
        queue.clone(),
        Writer {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_tools(root.path(), Policy::WorkspaceWrite);
    let (topic, _) = queue.topic("in its own tree").unwrap();
    queue
        .bind_worktree(
            topic,
            tree.path().to_string_lossy(),
            root.path().to_string_lossy(),
        )
        .unwrap();
    let (inside, _) = queue.add_child(topic, "change the file inside").unwrap();
    let (outside, _) = queue.append("change the file outside");

    runner.run().await.unwrap();

    assert_eq!(queue.get(inside).unwrap().state, NodeState::Done);
    assert_eq!(queue.get(outside).unwrap().state, NodeState::Done);
    assert_eq!(
        std::fs::read_to_string(tree.path().join("changed.txt")).unwrap(),
        "written"
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("changed.txt")).unwrap(),
        "written",
        "the bare row wrote into the topic's tree"
    );
}
