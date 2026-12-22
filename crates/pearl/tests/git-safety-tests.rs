//! Git safety: a row commits its own paths, never unrelated work already in
//! the tree; a pending line gets its own linked worktree when its first row
//! runs.

#![cfg(not(windows))]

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
    plan: Vec<(&'static str, String)>,
}

impl Scripted {
    fn text() -> Self {
        Self { calls: AtomicUsize::new(0), plan: Vec::new() }
    }

    fn doing(plan: Vec<(&'static str, String)>) -> Self {
        Self { calls: AtomicUsize::new(0), plan }
    }
}

impl Provider for Scripted {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let at = self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some((name, arguments)) = self.plan.get(at) {
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: format!("call-{at}"),
                    kind: "function".into(),
                    function: Function { name: (*name).into(), arguments: arguments.clone() },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

fn write_args(path: &str) -> String {
    format!(r#"{{"path":"{path}","content":"row work"}}"#)
}

fn bash_args(command: &str) -> String {
    serde_json::json!({ "command": command }).to_string()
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

fn worktree_status(dir: &Path) -> String {
    git(dir, &["status", "--porcelain"]).lines().filter(|line| !line.contains("pearl-log")).collect::<Vec<_>>().join("\n")
}

fn runner(queue: &Queue, dir: &Path, scripted: Scripted) -> Runner<Scripted> {
    let store = Store::open(dir.join("pearl-log.jsonl")).unwrap();
    Runner::new(queue.clone(), scripted, store, "mock").with_settings(Settings::new("mock")).with_tools(dir, Policy::WorkspaceWrite)
}

#[rstest]
#[tokio::test]
async fn given_unrelated_dirty_work_when_a_row_changes_nothing_then_no_commit_is_made() {
    let dir = repo();
    std::fs::write(dir.path().join("base.txt"), "human work in progress").unwrap();
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    let queue = Queue::new();
    let mut runner = runner(&queue, dir.path(), Scripted::text());
    let (id, _) = queue.append("hello");
    runner.run().await.unwrap();
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), head, "an empty row committed the human's work");
    assert_eq!(std::fs::read_to_string(dir.path().join("base.txt")).unwrap(), "human work in progress");
    assert_eq!(queue.get(id).unwrap().changed, Some(0));
}

#[rstest]
#[tokio::test]
async fn given_unrelated_dirty_work_when_a_row_writes_one_file_then_only_that_file_commits() {
    let dir = repo();
    std::fs::write(dir.path().join("base.txt"), "human work in progress").unwrap();
    let queue = Queue::new();
    let mut runner = runner(&queue, dir.path(), Scripted::doing(vec![("write", write_args("owned.txt"))]));
    let (id, _) = queue.append("write owned.txt");
    runner.run().await.unwrap();
    let files = git(dir.path(), &["show", "--name-only", "--pretty=format:", "HEAD"]);
    assert_eq!(files, "owned.txt");
    let status = worktree_status(dir.path());
    assert!(status.contains("base.txt"), "the human's dirty file was staged or committed: {status}");
    assert_eq!(queue.get(id).unwrap().state, pearl_core::NodeState::Done);
}

#[rstest]
#[tokio::test]
async fn given_unrelated_staged_work_when_a_row_writes_one_file_then_the_staged_file_stays_staged() {
    let dir = repo();
    std::fs::write(dir.path().join("base.txt"), "human staged work").unwrap();
    git(dir.path(), &["add", "base.txt"]);
    let queue = Queue::new();
    let mut runner = runner(&queue, dir.path(), Scripted::doing(vec![("write", write_args("owned.txt"))]));
    queue.append("write owned.txt");
    runner.run().await.unwrap();
    let files = git(dir.path(), &["show", "--name-only", "--pretty=format:", "HEAD"]);
    assert_eq!(files, "owned.txt", "a staged file outside the row entered the row commit");
    assert_eq!(git(dir.path(), &["diff", "--cached", "--name-only"]), "base.txt");
    assert!(worktree_status(dir.path()).starts_with("M  base.txt"));
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_writes_more_than_eight_files_when_it_ends_then_every_file_commits() {
    let dir = repo();
    let command = "for i in 1 2 3 4 5 6 7 8 9 10 11 12; do echo x > f$i.txt; done";
    let queue = Queue::new();
    let mut runner = runner(&queue, dir.path(), Scripted::doing(vec![("bash", bash_args(command))]));
    let (id, _) = queue.append("write twelve files");
    runner.run().await.unwrap();
    let files = git(dir.path(), &["show", "--name-only", "--pretty=format:", "HEAD"]);
    let mut names: Vec<&str> = files.lines().filter(|l| !l.is_empty()).collect();
    names.sort();
    let mut expected: Vec<String> = (1..=12).map(|i| format!("f{i}.txt")).collect();
    expected.sort();
    assert_eq!(names, expected.iter().map(String::as_str).collect::<Vec<_>>(), "a row commit stopped at the display cap");
    assert_eq!(worktree_status(dir.path()), "");
    assert_eq!(queue.get(id).unwrap().changed, Some(12));
}

#[rstest]
#[tokio::test]
async fn given_a_pre_dirty_file_when_bash_changes_it_then_that_file_commits_and_other_dirty_files_stay() {
    let dir = repo();
    std::fs::write(dir.path().join("base.txt"), "human line\n").unwrap();
    std::fs::write(dir.path().join("other.txt"), "unrelated\n").unwrap();
    let queue = Queue::new();
    let mut runner = runner(&queue, dir.path(), Scripted::doing(vec![("bash", bash_args("echo row line >> base.txt"))]));
    queue.append("append to base");
    runner.run().await.unwrap();
    let files = git(dir.path(), &["show", "--name-only", "--pretty=format:", "HEAD"]);
    assert_eq!(files, "base.txt");
    let status = worktree_status(dir.path());
    assert!(status.contains("other.txt"), "an unrelated file was swept into the commit: {status}");
    assert!(!status.contains("base.txt"), "the row's change to the pre-dirty file was left behind: {status}");
}

#[rstest]
#[tokio::test]
async fn given_a_failing_command_that_wrote_a_file_when_the_row_ends_then_the_file_commits() {
    let dir = repo();
    let queue = Queue::new();
    let mut runner = runner(&queue, dir.path(), Scripted::doing(vec![("bash", bash_args("echo partial > partial.txt; exit 3"))]));
    queue.append("write then fail");
    runner.run().await.unwrap();
    let files = git(dir.path(), &["show", "--name-only", "--pretty=format:", "HEAD"]);
    assert_eq!(files, "partial.txt");
    assert_eq!(worktree_status(dir.path()), "");
}

#[rstest]
#[tokio::test]
async fn given_unrelated_dirty_work_when_the_commit_tool_is_called_then_only_the_row_paths_commit() {
    let dir = repo();
    std::fs::write(dir.path().join("base.txt"), "human work in progress").unwrap();
    let queue = Queue::new();
    let mut runner = runner(&queue, dir.path(), Scripted::doing(vec![("write", write_args("owned.txt")), ("commit", String::from("{}"))]));
    queue.append("write and commit");
    runner.run().await.unwrap();
    let files = git(dir.path(), &["show", "--name-only", "--pretty=format:", "HEAD"]);
    assert_eq!(files, "owned.txt", "the commit tool swept unrelated work");
    let status = worktree_status(dir.path());
    assert!(status.contains("base.txt"), "the human's dirty file was committed by the commit tool: {status}");
}

#[rstest]
#[tokio::test]
async fn given_a_pending_line_when_its_first_row_runs_then_a_linked_worktree_is_created() {
    let dir = repo();
    let queue = Queue::new();
    let pending = queue.add_line(Line::new("auth", "", "", "pearl/auth", "", false));
    let mut runner = runner(&queue, dir.path(), Scripted::text());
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
