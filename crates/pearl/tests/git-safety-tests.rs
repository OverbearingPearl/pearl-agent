//! Git safety: row commits are scoped, pending lines get worktrees.

#![cfg(not(windows))]
//! A row commits its own paths, never unrelated work already in the tree;
//! a pending line gets its own linked worktree when its first row runs.

use pearl_core::{Line, Position, Queue, Request};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use rstest::rstest;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

struct Scripted {
    calls: AtomicUsize,
    write: Option<&'static str>,
}

impl Provider for Scripted {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0
            && let Some(path) = self.write
        {
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: Function { name: "write".into(), arguments: format!(r#"{{"path":"{path}","content":"row work"}}"#) },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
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
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("base.txt"), "base").unwrap();
    git(dir.path(), &["add", "base.txt"]);
    git(dir.path(), &["commit", "-qm", "base"]);
    dir
}

#[rstest]
#[tokio::test]
async fn given_unrelated_dirty_work_when_a_row_changes_nothing_then_no_commit_is_made() {
    let dir = repo();
    std::fs::write(dir.path().join("base.txt"), "human work in progress").unwrap();
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    let queue = Queue::new();
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(queue.clone(), Scripted { calls: AtomicUsize::new(0), write: None }, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = queue.append("hello");
    runner.run().await.unwrap();
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), head, "an empty row committed the human's work");
    assert_eq!(std::fs::read_to_string(dir.path().join("base.txt")).unwrap(), "human work in progress");
}

#[rstest]
#[tokio::test]
async fn given_unrelated_dirty_work_when_a_row_writes_one_file_then_only_that_file_commits() {
    let dir = repo();
    std::fs::write(dir.path().join("base.txt"), "human work in progress").unwrap();
    let queue = Queue::new();
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(queue.clone(), Scripted { calls: AtomicUsize::new(0), write: Some("owned.txt") }, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = queue.append("write owned.txt");
    runner.run().await.unwrap();
    let files = git(dir.path(), &["show", "--name-only", "--pretty=format:", "HEAD"]);
    assert_eq!(files, "owned.txt");
    let status = git(dir.path(), &["status", "--porcelain"]);
    assert!(status.contains("base.txt"), "the human's dirty file was staged or committed: {status}");
}

#[rstest]
#[tokio::test]
async fn given_a_pending_line_when_its_first_row_runs_then_a_linked_worktree_is_created() {
    let dir = repo();
    let queue = Queue::new();
    let pending = queue.add_line(Line::new("auth", "", "", "pearl/auth", "", false));
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(queue.clone(), Scripted { calls: AtomicUsize::new(0), write: None }, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = queue.place(Request::task("inspect auth").with_line(pending), Position::Last).unwrap();
    runner.run().await.unwrap();
    let line = queue.line(pending).unwrap();
    assert!(!line.path.is_empty(), "pending line was not bound");
    assert!(Path::new(&line.path).is_dir(), "line worktree missing: {}", line.path);
    assert_eq!(line.branch, "pearl/auth");
    assert_eq!(git(Path::new(&line.path), &["branch", "--show-current"]), "pearl/auth");
    assert_eq!(queue.get(id).unwrap().state, pearl_core::NodeState::Done);
    std::fs::remove_dir_all(&line.path).ok();
}
