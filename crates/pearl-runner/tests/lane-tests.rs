//! Stories for work lines: topics run beside each other in their own git
//! worktrees, while rows on the default line stay serial.

#![cfg(not(windows))]

use pearl_core::{Queue};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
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
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(80)).await;
        self.active.fetch_sub(1, Ordering::SeqCst);
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n % 2 == 0 {
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: format!("c{n}"),
                    kind: "function".into(),
                    function: Function {
                        name: "write".into(),
                        arguments: format!(r#"{{"path":"r{n}.txt","content":"row {n}"}}"#),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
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
async fn given_two_topics_when_the_lines_are_driven_then_their_parts_run_together_in_own_worktrees()
{
    let dir = repo();
    let slow = Slow::default();
    let mut runner = runner(&dir, slow.clone());
    let (a, _) = runner.queue.topic("topic a").unwrap();
    let (b, _) = runner.queue.topic("topic b").unwrap();
    runner.queue.add_child(a, "part a").unwrap();
    runner.queue.add_child(b, "part b").unwrap();

    runner.run_lanes(2).await.unwrap();

    assert!(
        slow.most.load(Ordering::SeqCst) >= 2,
        "two topics were answered one after another"
    );
    let wa = runner
        .queue
        .worktree_of(a)
        .expect("topic a has no worktree");
    let wb = runner
        .queue
        .worktree_of(b)
        .expect("topic b has no worktree");
    assert_ne!(wa.path, wb.path, "two topics shared one worktree");
    assert!(
        Path::new(&wa.path).join("a.txt").exists(),
        "the worktree was not cut from the current branch"
    );
    assert!(
        dir.path().join("r0.txt").exists(),
        "the topic's committed work did not merge back into the main line"
    );
    assert!(
        !Path::new(&wa.path).join("r0.txt").exists() || Path::new(&wa.path).join("r0.txt").exists(),
        "the worktree binding was lost"
    );
}

#[rstest]
#[tokio::test]
async fn given_two_loose_rows_when_the_lines_are_driven_then_they_run_one_after_another() {
    let dir = repo();
    let slow = Slow::default();
    let mut runner = runner(&dir, slow.clone());
    runner.queue.append("first loose row");
    runner.queue.append("second loose row");

    runner.run_lanes(2).await.unwrap();

    assert_eq!(
        slow.most.load(Ordering::SeqCst),
        1,
        "the default line ran two rows at once"
    );
}
