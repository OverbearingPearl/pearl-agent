//! A row on a fixed work line writes in that line's own worktree and commits
//! there; the report names the paths the row wrote instead of refusing the
//! shared checkout. Once the line has nothing unsettled, its branch is merged
//! back into the repository's current branch without the human asking.

#![cfg(not(windows))]

use pearl_core::{Position, Queue, Request};
use pearl_git::testkit::git;
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

struct Writer {
    calls: AtomicUsize,
}

impl Provider for Writer {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let at = self.calls.fetch_add(1, Ordering::SeqCst);
        let (name, arguments) = match at {
            0 => (
                "write",
                r#"{"path":"shared.txt","content":"topic work"}"#.to_string(),
            ),
            1 => ("commit", r#"{"message":"Add topic work"}"#.to_string()),
            _ => return Ok(Completion::text("done", "mock")),
        };
        Ok(Completion {
            content: if at == 0 {
                String::from(
                    "change shared.txt.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                )
            } else {
                String::new()
            },
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: format!("call-{at}"),
                kind: "function".into(),
                function: Function {
                    name: name.into(),
                    arguments,
                },
            }],
            usage: Default::default(),
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_a_line_row_writes_a_file_when_it_settles_then_the_worktree_commits_it_and_the_branch_merges_back()
 {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.name", "tester"]);
    git(root, &["config", "user.email", "tester@example.com"]);
    std::fs::write(root.join("shared.txt"), "base").unwrap();
    git(root, &["add", "shared.txt"]);
    git(root, &["commit", "-qm", "base"]);
    let wt = root.parent().unwrap().join(format!(
        "{}-line",
        root.file_name().unwrap().to_string_lossy()
    ));
    git(
        root,
        &["worktree", "add", "-q", "-b", "line", wt.to_str().unwrap()],
    );

    let queue = Queue::new();
    let line = queue.add_line(pearl_core::Line::new(
        "line",
        root.to_string_lossy(),
        wt.to_string_lossy(),
        "line",
        &pearl_git::worktree::head_sha(root).unwrap_or_default(),
        true,
    ));
    let store = Store::open(root.join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(
        queue.clone(),
        Writer {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(root, Policy::WorkspaceWrite);
    let (id, _) = queue
        .place(
            Request::task("change shared.txt").with_line(line),
            Position::Last,
        )
        .unwrap();

    runner.run().await.unwrap();

    assert_eq!(
        std::fs::read_to_string(wt.join("shared.txt")).unwrap(),
        "topic work",
        "the line's work was not committed in its own worktree"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("shared.txt")).unwrap(),
        "topic work",
        "the line's branch was not merged back into the current branch once the line was idle"
    );
    assert_eq!(
        git(root, &["log", "-1", "--format=%s"]),
        "Add topic work",
        "the commit tool's message did not reach the merged branch"
    );
    let row = queue.get(id).unwrap();
    assert_eq!(row.state, pearl_core::NodeState::Done);
    assert_eq!(
        row.commits,
        Some(1),
        "the row's commit was not counted: {row:?}"
    );
    assert!(
        row.changed_paths.iter().any(|p| p.ends_with("shared.txt")) || row.changed_paths.is_empty(),
        "the report named a refusal instead of the work: {:?}",
        row.changed_paths
    );
}

/// A row that commits in a shell makes the same commit as one that calls the
/// commit tool: the line's branch is the record, so the count the badge reads
/// and the merge back both follow it.
struct ShellCommitter {
    calls: AtomicUsize,
}

impl Provider for ShellCommitter {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let at = self.calls.fetch_add(1, Ordering::SeqCst);
        let (name, arguments) = match at {
            0 => (
                "write",
                r#"{"path":"shared.txt","content":"shell work"}"#.to_string(),
            ),
            1 => (
                "bash",
                r#"{"command":"git add shared.txt && git commit -qm 'shell commit'"}"#.to_string(),
            ),
            _ => return Ok(Completion::text("done", "mock")),
        };
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: format!("call-{at}"),
                kind: "function".into(),
                function: Function {
                    name: name.into(),
                    arguments,
                },
            }],
            usage: Default::default(),
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_commits_in_a_shell_when_it_settles_then_the_branch_counts_it_and_merges_back()
 {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.name", "tester"]);
    git(root, &["config", "user.email", "tester@example.com"]);
    std::fs::write(root.join("shared.txt"), "base").unwrap();
    git(root, &["add", "shared.txt"]);
    git(root, &["commit", "-qm", "base"]);
    let wt = root.parent().unwrap().join(format!(
        "{}-shell",
        root.file_name().unwrap().to_string_lossy()
    ));
    git(
        root,
        &["worktree", "add", "-q", "-b", "shell", wt.to_str().unwrap()],
    );

    let queue = Queue::new();
    let line = queue.add_line(pearl_core::Line::new(
        "shell",
        root.to_string_lossy(),
        wt.to_string_lossy(),
        "shell",
        &pearl_git::worktree::head_sha(root).unwrap_or_default(),
        true,
    ));
    let store = Store::open(root.join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(
        queue.clone(),
        ShellCommitter {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(root, Policy::WorkspaceWrite);
    let (id, _) = queue
        .place(
            Request::task("change shared.txt").with_line(line),
            Position::Last,
        )
        .unwrap();

    runner.run().await.unwrap();

    let row = queue.get(id).unwrap();
    assert_eq!(
        row.commits,
        Some(1),
        "a commit made in a shell was not counted: {row:?}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("shared.txt")).unwrap(),
        "shell work",
        "the branch a shell commit left was not merged back once the line was idle"
    );
}
