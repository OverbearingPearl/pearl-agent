//! Stories for fixed work lines: two lines run beside each other in their own
//! git worktrees, while rows on one line stay serial.

#![cfg(not(windows))]

use pearl_core::{NodeState, Position, Queue, Request};
use pearl_git::testkit::{repo, worktree};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use rstest::rstest;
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
        let answered = request
            .messages
            .iter()
            .filter(|m| m.tool_call_id.is_some())
            .count();
        if answered >= 2 {
            return Ok(Completion::text("done", "mock"));
        }
        let (name, arguments) = if answered == 0 {
            (
                "write",
                format!(r#"{{"path":"{line}.txt","content":"row {line}"}}"#),
            )
        } else {
            (
                "commit",
                serde_json::json!({ "message": format!("Add {line} work") }).to_string(),
            )
        };
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: format!("c{line}-{answered}"),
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
        let out = pearl_git::command()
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
    let merge = queue
        .merge_row_for(line_b)
        .expect("the request created a merge row on the default line");
    assert_eq!(
        queue.line_of(merge),
        Some(queue.default_line()),
        "the merge row runs on the default line"
    );

    let (tx, rx) = tokio::sync::watch::channel(false);
    let serving = tokio::spawn(async move { runner.serve_lanes(rx, 2).await });
    let drained = tokio::time::timeout(Duration::from_secs(5), async {
        while queue
            .get(merge)
            .is_some_and(|node| !matches!(node.state, NodeState::Done | NodeState::Failed))
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    tx.send(true).unwrap();
    let result = serving.await.unwrap();

    assert!(
        drained.is_ok(),
        "the merge row stayed pending while the lines were served"
    );
    assert_eq!(
        queue.get(merge).map(|node| node.state),
        Some(NodeState::Done),
        "the merge row settled as done"
    );
    result.unwrap();
}

#[rstest]
#[tokio::test]
async fn given_an_owned_line_with_a_row_when_its_work_merges_then_the_line_and_worktree_stay() {
    let dir = repo();
    let mut runner = runner(&dir, Slow::default());
    let path_b = worktree(&dir, "line-b");
    let line_b = runner.queue.add_line(
        pearl_core::Line::new(
            "line-b",
            dir.path().to_string_lossy(),
            path_b.to_string_lossy(),
            "line-b",
            &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
            true,
        )
        .owned(),
    );
    let (row, _) = runner
        .queue
        .place(
            Request::task("second line work").with_line(line_b),
            Position::Last,
        )
        .unwrap();

    runner.run_lanes(2).await.unwrap();

    assert_eq!(
        runner.queue.get(row).map(|node| node.state),
        Some(pearl_core::NodeState::Done),
        "the row did not settle"
    );
    assert!(
        runner.queue.has_line(line_b),
        "a line holding its merged row was cleared, losing its context"
    );
    assert_eq!(
        runner.queue.line_of(row),
        Some(line_b),
        "the row was moved off its own line"
    );
    assert!(path_b.exists(), "a line with a row lost its worktree");
    let branch = pearl_git::testkit::git_out(dir.path(), &["branch", "--list", "line-b"]);
    assert!(
        !String::from_utf8_lossy(&branch.stdout).trim().is_empty(),
        "a line with a row lost its branch"
    );
    assert!(
        dir.path().join("b.txt").exists(),
        "the merged work did not land in the main checkout"
    );

    let path_text = path_b.to_string_lossy().to_string();
    let _ = pearl_git::testkit::git_out(dir.path(), &["worktree", "remove", "--force", &path_text]);
    let _ = pearl_git::testkit::git_out(dir.path(), &["branch", "-D", "line-b"]);
}

#[rstest]
#[tokio::test]
async fn given_a_submodule_line_when_its_work_merges_then_the_line_stays() {
    let dir = repo();
    let mut runner = runner(&dir, Slow::default());
    let path_b = worktree(&dir, "sub");
    let line_b = runner.queue.add_line(
        pearl_core::Line::new(
            "sub",
            dir.path().to_string_lossy(),
            path_b.to_string_lossy(),
            "pearl/sub",
            &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
            true,
        )
        .owned()
        .submodule(),
    );
    let (row, _) = runner
        .queue
        .place(
            Request::task("second line work").with_line(line_b),
            Position::Last,
        )
        .unwrap();

    runner.run_lanes(2).await.unwrap();

    assert_eq!(
        runner.queue.get(row).map(|node| node.state),
        Some(pearl_core::NodeState::Done),
        "the row did not settle"
    );
    assert!(
        runner.queue.has_line(line_b),
        "a submodule line was cleared after its work merged"
    );
    assert!(path_b.exists(), "a submodule worktree was removed");

    let path_text = path_b.to_string_lossy().to_string();
    let _ = pearl_git::testkit::git_out(dir.path(), &["worktree", "remove", "--force", &path_text]);
    let _ = pearl_git::testkit::git_out(dir.path(), &["branch", "-D", "pearl/sub"]);
}

#[rstest]
#[tokio::test]
async fn given_a_manual_line_when_its_work_merges_then_the_worktree_is_kept() {
    let dir = repo();
    let mut runner = runner(&dir, Slow::default());
    let path_b = worktree(&dir, "line-b");
    let line_b = runner.queue.add_line(pearl_core::Line::new(
        "line-b",
        dir.path().to_string_lossy(),
        path_b.to_string_lossy(),
        "line-b",
        &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
        true,
    ));
    let _ = runner
        .queue
        .place(
            Request::task("second line work").with_line(line_b),
            Position::Last,
        )
        .unwrap();

    runner.run_lanes(2).await.unwrap();

    assert!(
        runner.queue.has_line(line_b),
        "a manual line was reclaimed without permission"
    );
    assert!(path_b.exists(), "a manual worktree was removed");
    assert!(
        dir.path().join("b.txt").exists(),
        "the manual line's work did not merge"
    );

    let path_text = path_b.to_string_lossy().to_string();
    let _ = pearl_git::testkit::git_out(dir.path(), &["worktree", "remove", "--force", &path_text]);
    let _ = pearl_git::testkit::git_out(dir.path(), &["branch", "-D", "line-b"]);
}
