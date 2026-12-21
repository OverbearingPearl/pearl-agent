//! Stories for a fixed line's worktree at the runner level: a row that wrote
//! files commits them on its line whichever way the row ended, and nothing is
//! merged behind the human's back.

#![cfg(not(windows))]

use pearl_core::{NodeState, Queue};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use rstest::rstest;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "tester")
        .env("GIT_AUTHOR_EMAIL", "tester@example.com")
        .env("GIT_COMMITTER_NAME", "tester")
        .env("GIT_COMMITTER_EMAIL", "tester@example.com")
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("a.txt"), "base").unwrap();
    git(dir.path(), &["add", "a.txt"]);
    git(dir.path(), &["commit", "-qm", "base"]);
    dir
}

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
async fn given_a_row_that_writes_then_fails_when_it_settles_then_its_work_is_committed() {
    let dir = repo();
    let root = dir.path();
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
    let status = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&status.stdout).trim().is_empty(),
        "the failed row's work was left uncommitted: {}",
        String::from_utf8_lossy(&status.stdout)
    );
    let log = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["log", "-1", "--format=%s"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&log.stdout).contains("write and fail"),
        "no commit named the row: {}",
        String::from_utf8_lossy(&log.stdout)
    );
}
