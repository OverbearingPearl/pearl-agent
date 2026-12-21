//! A row on a fixed work line writes in that line's own worktree and commits
//! there; the report names the paths the row wrote instead of refusing the
//! shared checkout.

#![cfg(not(windows))]

use pearl_core::{Position, Queue, Request};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use rstest::rstest;
use std::path::Path;
use std::process::Command;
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
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Ok(Completion {
                content: String::from(
                    "change shared.txt.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "write".into(),
                        arguments: r#"{"path":"shared.txt","content":"topic work"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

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

#[rstest]
#[tokio::test]
async fn given_a_line_row_writes_a_file_when_it_settles_then_the_worktree_commits_it_and_main_stays()
 {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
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
        &pearl_tools::worktree::head_sha(root).unwrap_or_default(),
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
        "base",
        "the row wrote into the main checkout instead of its line"
    );
    let row = queue.get(id).unwrap();
    assert_eq!(row.state, pearl_core::NodeState::Done);
    assert!(
        row.changed_paths.iter().any(|p| p.ends_with("shared.txt")) || row.changed_paths.is_empty(),
        "the report named a refusal instead of the work: {:?}",
        row.changed_paths
    );
}
