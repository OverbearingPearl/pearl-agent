//! Stories for a fixed line's worktree at the runner level: a row that wrote
//! files leaves them in its line's worktree for Pearl's commit tool, and
//! nothing is committed or merged behind the human's back.

#![cfg(not(windows))]

use pearl_core::{NodeState, Queue};
use pearl_git::testkit::repo_ignoring as repo;
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};

struct WritesThenFails {
    calls: AtomicUsize,
}

impl Provider for WritesThenFails {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: String::from("mock"),
                tool_calls: vec![ToolCall {
                    id: String::from("1"),
                    kind: String::from("function"),
                    function: Function {
                        name: String::from("write"),
                        arguments: r#"{"path":"shared.txt","content":"written work"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Err(ProviderError::Transport(String::from("network lost")))
    }
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_writes_then_fails_when_it_settles_then_its_work_is_kept_uncommitted() {
    let dir = repo();
    let root = dir.path();
    let before = pearl_git::worktree::head_sha(root).unwrap();
    let queue = Queue::new();
    let store = Store::open(root.join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(
        queue.clone(),
        WritesThenFails {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(root, Policy::WorkspaceWrite);
    let (id, _) = queue.append("write and fail");

    runner.run().await.unwrap();

    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Failed);
    assert_eq!(
        std::fs::read_to_string(root.join("shared.txt")).unwrap(),
        "written work",
        "the failed row's work was lost"
    );
    assert_eq!(
        pearl_git::worktree::head_sha(root).unwrap(),
        before,
        "the failed row committed its own work"
    );
    let status = pearl_git::command()
        .arg("-C")
        .arg(root)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&status.stdout).contains("shared.txt"),
        "the failed row's work was not left for the commit tool: {}",
        String::from_utf8_lossy(&status.stdout)
    );
    assert!(
        row.notices
            .iter()
            .any(|notice| notice.contains("left uncommitted")),
        "no notice said the work was left uncommitted: {:?}",
        row.notices
    );
}
