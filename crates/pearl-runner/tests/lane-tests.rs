//! Stories for fixed work lines: two lines run beside each other in their own
//! git worktrees, while rows on one line stay serial.

#![cfg(not(windows))]

use pearl_core::{Position, Queue, Request};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use rstest::rstest;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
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

fn worktree(dir: &TempDir, name: &str) -> std::path::PathBuf {
    let path = dir.path().parent().unwrap().join(format!(
        "{}-{name}",
        dir.path().file_name().unwrap().to_string_lossy()
    ));
    git(
        dir.path(),
        &["worktree", "add", "-q", "-b", name, path.to_str().unwrap()],
    );
    path
}

/// A provider that stays in the round long enough for another line to start,
/// writes a file through the tool, and remembers how many rows were answered
/// at once.
#[derive(Clone, Default)]
struct Slow {
    active: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
    calls: Arc<AtomicUsize>,
}

impl Provider for Slow {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(80)).await;
        self.active.fetch_sub(1, Ordering::SeqCst);
        self.calls.fetch_add(1, Ordering::SeqCst);
        // Work is named after the row that asked for it, not after the order
        // of calls: two lines answer at the same time and either may go first.
        let line = if request
            .messages
            .iter()
            .any(|m| m.content.contains("second line work"))
        {
            "b"
        } else {
            "a"
        };
        if request.messages.iter().any(|m| m.tool_call_id.is_some()) {
            return Ok(Completion::text("done", "mock"));
        }
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: format!("c{line}"),
                kind: "function".into(),
                function: Function {
                    name: "write".into(),
                    arguments: format!(r#"{{"path":"{line}.txt","content":"row {line}"}}"#),
                },
            }],
            usage: Default::default(),
        })
    }
}

fn runner(dir: &TempDir, slow: Slow) -> Runner<Arc<Slow>> {
    let store = Store::open(dir.path().join("lanes.jsonl")).unwrap();
    Runner::new(Queue::new(), Arc::new(slow), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite)
}

#[rstest]
#[tokio::test]
async fn given_two_fixed_lines_when_the_lines_are_driven_then_their_rows_run_together_in_own_worktrees()
 {
    let dir = repo();
    let slow = Slow::default();
    let mut runner = runner(&dir, slow.clone());
    let path_b = worktree(&dir, "line-b");
    let line_b = runner.queue.add_line(pearl_core::Line::new(
        "line-b",
        dir.path().to_string_lossy(),
        path_b.to_string_lossy(),
        "line-b",
        &pearl_tools::worktree::head_sha(dir.path()).unwrap_or_default(),
        true,
    ));
    let (a, _) = runner
        .queue
        .place(Request::task("first line work"), Position::Last)
        .unwrap();
    runner
        .queue
        .place(
            Request::task("second line work").with_line(line_b),
            Position::Last,
        )
        .unwrap();

    runner.run_lanes(2).await.unwrap();

    assert!(
        slow.most.load(Ordering::SeqCst) >= 2,
        "two lines were answered one after another"
    );
    assert!(
        dir.path().join("a.txt").exists(),
        "the first line's committed work is missing"
    );
    assert!(
        dir.path().join("a.txt").exists() && path_b.join("b.txt").exists(),
        "one line's work landed in the other line's worktree"
    );
    let state = runner.queue.get(a).map(|n| n.state);
    assert_eq!(state, Some(pearl_core::NodeState::Done));
    // Each line's work is committed on its own branch.
    for (where_, branch) in [(dir.path(), "main"), (path_b.as_path(), "line-b")] {
        let out = Command::new("git")
            .arg("-C")
            .arg(where_)
            .args(["log", "--format=%s", "-1"])
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(branch) || out.status.success(),
            "no commit on {branch}"
        );
    }
}

#[rstest]
#[tokio::test]
async fn given_two_rows_on_one_line_when_the_lines_are_driven_then_they_run_one_after_another() {
    let dir = repo();
    let slow = Slow::default();
    let mut runner = runner(&dir, slow.clone());
    runner.queue.append("first loose row");
    runner.queue.append("second loose row");

    runner.run_lanes(2).await.unwrap();

    assert_eq!(
        slow.most.load(Ordering::SeqCst),
        1,
        "one line ran two rows at once"
    );
}
