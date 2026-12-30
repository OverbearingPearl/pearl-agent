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
    .with_retry_delays([])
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

struct Answers(&'static str);

impl Provider for Answers {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        Ok(Completion::text(self.0, "mock"))
    }
}

#[rstest]
#[tokio::test]
async fn given_a_workline_whose_submodules_are_empty_when_a_row_runs_then_they_are_checked_out() {
    let sub = pearl_git::testkit::repo();
    let sup = repo();
    let sub_text = sub.path().to_string_lossy().to_string();
    pearl_git::testkit::git(
        sup.path(),
        &["submodule", "add", "-q", &sub_text, "libs/sub"],
    );
    pearl_git::testkit::git(sup.path(), &["commit", "-qm", "add submodule"]);
    let head = pearl_git::worktree::head_sha(sup.path()).unwrap();
    let worktree = pearl_git::testkit::worktree(&sup, "family");

    let queue = Queue::new();
    queue.set_default_line(
        &sup.path().to_string_lossy(),
        &sup.path().to_string_lossy(),
        "main",
        &head,
    );
    let line = queue.add_line(pearl_core::Line::new(
        "family",
        sup.path().to_string_lossy(),
        worktree.to_string_lossy(),
        "family",
        "",
        true,
    ));
    let (id, _) = queue
        .place(
            pearl_core::Request::task("update the whole family").with_line(line),
            pearl_core::Position::Last,
        )
        .unwrap();
    let store = Store::open(sup.path().join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(queue.clone(), Answers("family updated"), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(sup.path(), Policy::WorkspaceWrite);

    runner.run().await.unwrap();

    assert_eq!(queue.get(id).unwrap().state, NodeState::Done);
    assert!(
        worktree.join("libs/sub/a.txt").is_file(),
        "the runner started a workline row while its submodule was still empty"
    );
}
