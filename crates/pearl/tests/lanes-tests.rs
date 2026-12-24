//! Stories for work lines at the product level: work on two lines runs
//! together, while rows on one line still go one at a time.

use pearl_core::{Position, Queue, Request};
use pearl_git::testkit::{repo, worktree};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use rstest::rstest;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tempfile::TempDir;

/// A provider that stays in the round long enough for another line to start,
/// and remembers how many rows were being answered at once.
#[derive(Clone, Default)]
struct Slow {
    active: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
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
async fn given_two_loose_rows_when_the_lines_are_driven_then_they_run_one_after_another() {
    let dir = repo();
    let slow = Slow::default();
    let mut runner = runner(&dir, slow.clone());
    runner.queue.append("first loose row");
    runner.queue.append("second loose row");

    let ran = runner.run_lanes(2).await.unwrap();

    assert_eq!(ran, 2);
    assert_eq!(
        slow.most.load(Ordering::SeqCst),
        1,
        "the default line ran two rows at once"
    );
}

#[rstest]
#[tokio::test]
async fn given_two_fixed_lines_when_the_lines_are_driven_then_their_rows_run_together() {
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

    let ran = runner.run_lanes(2).await.unwrap();

    assert_eq!(ran, 2, "one of the two lines never ran");
    assert!(
        slow.most.load(Ordering::SeqCst) >= 2,
        "two fixed lines were answered one after another"
    );
    assert_eq!(
        runner.queue.get(a).map(|n| n.state),
        Some(pearl_core::NodeState::Done)
    );
}

#[rstest]
#[tokio::test]
async fn given_two_fixed_lines_and_one_lane_when_driven_then_they_run_one_after_another() {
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
    runner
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

    let ran = runner.run_lanes(1).await.unwrap();

    assert_eq!(ran, 2);
    assert_eq!(
        slow.most.load(Ordering::SeqCst),
        1,
        "one lane let two lines run at once"
    );
}

#[rstest]
fn given_a_zero_row_line_whose_commit_is_cherry_picked_when_cleanup_runs_then_the_line_and_worktree_are_gone()
 {
    let dir = repo();
    let path = worktree(&dir, "line-b");
    std::fs::write(path.join("b.txt"), "line work").unwrap();
    pearl_git::testkit::git(&path, &["add", "b.txt"]);
    pearl_git::testkit::git(&path, &["commit", "-qm", "line work"]);
    // Main has the same change under a different commit id: a cherry-pick,
    // which `git branch -d` cannot recognise on its own.
    std::fs::write(dir.path().join("b.txt"), "line work").unwrap();
    pearl_git::testkit::git(dir.path(), &["add", "b.txt"]);
    pearl_git::testkit::git(dir.path(), &["commit", "-qm", "picked line work"]);

    let queue = Queue::new();
    queue.set_default_line(
        &dir.path().to_string_lossy(),
        &dir.path().to_string_lossy(),
        "main",
        &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
    );
    let line = queue.add_line(pearl_core::Line::new(
        "line-b",
        dir.path().to_string_lossy(),
        path.to_string_lossy(),
        "line-b",
        "",
        true,
    ));

    assert_eq!(
        pearl_agent::cleanup_empty_lines(&queue),
        1,
        "the empty, fully cherry-picked line was not cleaned up"
    );
    assert!(
        !queue.has_line(line),
        "the cleaned line stayed in the queue"
    );
    assert!(!path.exists(), "the cleaned line's worktree stayed");
    assert!(
        !pearl_git::testkit::git_out(
            dir.path(),
            &["show-ref", "--verify", "--quiet", "refs/heads/line-b"]
        )
        .status
        .success(),
        "the cleaned line's branch stayed"
    );
}

#[rstest]
fn given_empty_mixed_lines_when_cleanup_runs_then_only_the_fully_merged_one_is_retired() {
    let dir = repo();
    let merged = worktree(&dir, "line-merged");
    let unmerged = worktree(&dir, "line-unmerged");
    std::fs::write(unmerged.join("side.txt"), "not in main").unwrap();
    pearl_git::testkit::git(&unmerged, &["add", "side.txt"]);
    pearl_git::testkit::git(&unmerged, &["commit", "-qm", "side work"]);
    let dirty = worktree(&dir, "line-dirty");
    std::fs::write(dirty.join("wip.txt"), "uncommitted").unwrap();

    let queue = Queue::new();
    queue.set_default_line(
        &dir.path().to_string_lossy(),
        &dir.path().to_string_lossy(),
        "main",
        &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
    );
    let merged_line = queue.add_line(pearl_core::Line::new(
        "line-merged",
        dir.path().to_string_lossy(),
        merged.to_string_lossy(),
        "line-merged",
        "",
        true,
    ));
    let unmerged_line = queue.add_line(pearl_core::Line::new(
        "line-unmerged",
        dir.path().to_string_lossy(),
        unmerged.to_string_lossy(),
        "line-unmerged",
        "",
        true,
    ));
    let dirty_line = queue.add_line(pearl_core::Line::new(
        "line-dirty",
        dir.path().to_string_lossy(),
        dirty.to_string_lossy(),
        "line-dirty",
        "",
        true,
    ));
    let submodule = queue.add_line(
        pearl_core::Line::new(
            "sub",
            dir.path().to_string_lossy(),
            "",
            "pearl/sub",
            "",
            false,
        )
        .owned()
        .submodule(),
    );
    let used = queue.add_line(pearl_core::Line::new(
        "used",
        dir.path().to_string_lossy(),
        "",
        "pearl/used",
        "",
        false,
    ));
    queue
        .place(Request::task("still here").with_line(used), Position::Last)
        .unwrap();

    assert_eq!(
        pearl_agent::cleanup_empty_lines(&queue),
        1,
        "cleanup did not retire exactly the finished empty line"
    );
    assert!(!queue.has_line(merged_line));
    assert!(!merged.exists(), "the merged line's clean worktree stayed");
    assert!(
        queue.has_line(unmerged_line),
        "cleanup dropped a line with unmerged commits"
    );
    assert!(unmerged.exists(), "cleanup removed an unmerged worktree");
    assert!(
        queue.has_line(dirty_line),
        "cleanup dropped a line with uncommitted work"
    );
    assert!(dirty.exists(), "cleanup removed a dirty worktree");
    assert!(
        queue.has_line(submodule),
        "cleanup dropped a submodule line"
    );
    assert!(queue.has_line(used), "cleanup dropped a line with a row");

    for path in [&unmerged, &dirty] {
        let text = path.to_string_lossy().to_string();
        let _ = pearl_git::testkit::git_out(dir.path(), &["worktree", "remove", "--force", &text]);
    }
}

#[rstest]
fn given_an_empty_submodule_sibling_when_cleanup_runs_then_it_retires_but_the_main_line_stays() {
    let dir = repo();
    let sibling_path = worktree(&dir, "sub-2");

    let queue = Queue::new();
    queue.set_default_line(
        &dir.path().to_string_lossy(),
        &dir.path().to_string_lossy(),
        "main",
        &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
    );
    let main_line = queue.add_line(
        pearl_core::Line::new(
            "sub",
            dir.path().to_string_lossy(),
            "",
            "pearl/sub",
            "",
            false,
        )
        .owned()
        .submodule(),
    );
    let sibling_line = queue.add_line(
        pearl_core::Line::new(
            "sub-2",
            dir.path().to_string_lossy(),
            sibling_path.to_string_lossy(),
            "sub-2",
            "",
            true,
        )
        .owned()
        .submodule(),
    );

    assert_eq!(
        pearl_agent::cleanup_empty_lines(&queue),
        1,
        "cleanup did not retire exactly the empty submodule sibling"
    );
    assert!(
        queue.has_line(main_line),
        "cleanup dropped the submodule's main line"
    );
    assert!(
        !queue.has_line(sibling_line),
        "cleanup kept an empty merged submodule sibling"
    );
    assert!(
        !sibling_path.exists(),
        "cleanup kept the submodule sibling's worktree"
    );
}

#[rstest]
fn given_a_freshly_forked_workline_when_the_live_sweep_runs_then_the_pending_line_stays() {
    let dir = repo();
    let repo_text = dir.path().to_string_lossy().to_string();
    let queue = Queue::new();
    queue.set_default_line(
        &repo_text,
        &repo_text,
        "main",
        &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
    );
    // `L` plans the worktree path and branch now; the runner creates both on
    // the first row. Until then the line has no directory and no git branch.
    let planned = pearl_core::Line::planned_worktree(&repo_text, "rust-2");
    let forked = queue.add_line(
        pearl_core::Line::workline("rust-2", &repo_text, &planned, "pearl/rust-2", "main")
            .owned()
            .planned(),
    );

    assert_eq!(
        pearl_runner::sweep_empty_lines(&queue),
        0,
        "the live sweep retired a freshly forked line before its first row could run"
    );
    assert!(
        queue.has_line(forked),
        "the workline created by L vanished from the queue"
    );
}

#[rstest]
fn given_a_planned_fork_abandoned_across_a_restart_when_launch_cleanup_runs_then_it_is_forgotten() {
    let dir = repo();
    let repo_text = dir.path().to_string_lossy().to_string();
    let queue = Queue::new();
    queue.set_default_line(
        &repo_text,
        &repo_text,
        "main",
        &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
    );
    // No draft survives a restart. A plan whose checkout was never created is
    // therefore an abandoned fork, not a line the human is still typing into.
    let planned = pearl_core::Line::planned_worktree(&repo_text, "rust-2");
    let forked = queue.add_line(
        pearl_core::Line::workline("rust-2", &repo_text, &planned, "pearl/rust-2", "main")
            .owned()
            .planned(),
    );

    assert_eq!(
        pearl_agent::cleanup_empty_lines(&queue),
        1,
        "launch cleanup kept a plan whose checkout never existed"
    );
    assert!(
        !queue.has_line(forked),
        "the abandoned plan stayed in the queue"
    );
    assert!(
        !std::path::Path::new(&planned).exists(),
        "launch cleanup created a worktree for an abandoned plan"
    );
}

#[rstest]
fn given_a_materialized_empty_line_whose_checkout_vanished_when_the_live_sweep_runs_then_it_retires()
 {
    let dir = repo();
    let repo_text = dir.path().to_string_lossy().to_string();
    let queue = Queue::new();
    queue.set_default_line(
        &repo_text,
        &repo_text,
        "main",
        &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
    );
    // The line was materialized once, so it is not a plan. Its worktree and
    // branch were both removed outside Pearl; it must not stay immortal.
    let planned = pearl_core::Line::planned_worktree(&repo_text, "rust-2");
    let stale = queue.add_line(
        pearl_core::Line::workline("rust-2", &repo_text, &planned, "pearl/rust-2", "main").owned(),
    );

    assert_eq!(
        pearl_runner::sweep_empty_lines(&queue),
        1,
        "the sweep left a line whose checkout and branch were both gone"
    );
    assert!(
        !queue.has_line(stale),
        "the vanished workline stayed in the queue"
    );
}
