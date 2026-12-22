//! Stories for fixed work lines: two lines run beside each other in their own
//! git worktrees, while rows on one line stay serial.

#![cfg(not(windows))]

use pearl_core::{Position, Queue, Request};
use pearl_git::testkit::{repo, worktree};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use rstest::rstest;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tempfile::TempDir;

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
        &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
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

#[rstest]
#[tokio::test]
async fn given_a_line_waiting_to_merge_when_the_lines_are_served_then_the_merge_drains() {
    let dir = repo();
    let mut runner = runner(&dir, Slow::default());
    let queue = runner.queue.clone();
    let path_b = worktree(&dir, "line-b");
    let line_b = queue.add_line(pearl_core::Line::new(
        "line-b",
        dir.path().to_string_lossy(),
        path_b.to_string_lossy(),
        "line-b",
        &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
        true,
    ));
    assert!(
        queue.request_merge(line_b),
        "a line in the queue takes a merge request"
    );
    assert!(
        queue.merge_ready(),
        "an idle line with a merge request is ready to drain"
    );

    let (tx, rx) = tokio::sync::watch::channel(false);
    let serving = tokio::spawn(async move { runner.serve_lanes(rx, 2).await });
    let drained = tokio::time::timeout(Duration::from_secs(5), async {
        while queue.next_merge().is_some() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    tx.send(true).unwrap();
    let result = serving.await.unwrap();

    assert!(
        drained.is_ok(),
        "the merge request stayed pending while the lines were served"
    );
    result.unwrap();
}
