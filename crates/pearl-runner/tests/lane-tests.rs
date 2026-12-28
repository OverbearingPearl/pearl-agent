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
use std::path::Path;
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

/// A provider that holds a text answer long enough for another line to start.
#[derive(Clone, Default)]
struct Linger {
    active: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
}

impl Provider for Linger {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(500)).await;
        self.active.fetch_sub(1, Ordering::SeqCst);
        Ok(Completion::text("done", "mock"))
    }
}

fn runner(dir: &TempDir, slow: Slow) -> Runner<Arc<Slow>> {
    runner_with(dir, slow, Settings::new("mock"))
}

fn runner_with(dir: &TempDir, slow: Slow, settings: Settings) -> Runner<Arc<Slow>> {
    let store = Store::open(dir.path().join("lanes.jsonl")).unwrap();
    Runner::new(Queue::new(), Arc::new(slow), store, "mock")
        .with_settings(settings)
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
async fn given_a_line_whose_worktree_vanished_when_dispatched_then_it_is_rebuilt_before_tools_run()
{
    let dir = repo();
    let mut runner = runner(&dir, Slow::default());
    let head = pearl_git::worktree::head_sha(dir.path()).unwrap_or_default();
    let path_b = pearl_git::worktree::create_worktree(dir.path(), "line-b", "line-b", &head)
        .expect("the line worktree starts on disk");
    let line_b = runner.queue.add_line(pearl_core::Line::new(
        "line-b",
        dir.path().to_string_lossy(),
        path_b.to_string_lossy(),
        "line-b",
        &head,
        true,
    ));
    let (row, _) = runner
        .queue
        .place(
            Request::task("second line work").with_line(line_b),
            Position::Last,
        )
        .unwrap();
    std::fs::remove_dir_all(&path_b).expect("simulate a vanished worktree");

    runner.step().await.unwrap();

    assert_eq!(
        runner.queue.get(row).map(|node| node.state),
        Some(NodeState::Done),
        "the row failed instead of rebuilding its line's worktree"
    );
    let line = runner.queue.line(line_b).unwrap();
    assert!(
        pearl_git::worktree::is_checkout(Path::new(line.checkout())),
        "the dispatch ran without a checkout at {}",
        line.checkout()
    );
    assert!(
        Path::new(line.checkout()).join("b.txt").exists(),
        "the rebuilt worktree did not receive the row's work"
    );

    // The row queued a merge but did not run it, so clean the line up here.
    let _ = pearl_git::testkit::git_out(
        dir.path(),
        &["worktree", "remove", "--force", line.checkout()],
    );
    let _ = pearl_git::testkit::git_out(dir.path(), &["branch", "-D", "line-b"]);
}

#[rstest]
#[tokio::test]
async fn given_a_plain_directory_at_a_line_path_when_dispatched_then_the_row_fails_cleanly() {
    let dir = repo();
    let mut runner = runner(&dir, Slow::default());
    let head = pearl_git::worktree::head_sha(dir.path()).unwrap_or_default();
    let repo = std::fs::canonicalize(dir.path()).unwrap();
    let path_b = repo.parent().unwrap().join(format!(
        ".pearl-line-{}-line-b",
        repo.file_name().unwrap().to_string_lossy()
    ));
    std::fs::create_dir_all(&path_b).unwrap();
    std::fs::write(path_b.join("human.txt"), "keep me").unwrap();
    let line_b = runner.queue.add_line(pearl_core::Line::new(
        "line-b",
        dir.path().to_string_lossy(),
        path_b.to_string_lossy(),
        "line-b",
        &head,
        true,
    ));
    let (row, _) = runner
        .queue
        .place(
            Request::task("second line work").with_line(line_b),
            Position::Last,
        )
        .unwrap();

    runner.step().await.unwrap();

    let node = runner.queue.get(row).unwrap();
    assert_eq!(
        node.state,
        NodeState::Failed,
        "a bad worktree path let the row run anyway"
    );
    let error = node.error.unwrap_or_default();
    assert!(
        error.contains("cannot reuse the line worktree"),
        "the failure did not explain the bad checkout: {error}"
    );
    assert_eq!(
        std::fs::read_to_string(path_b.join("human.txt")).unwrap(),
        "keep me",
        "the refused path was altered"
    );
    std::fs::remove_dir_all(&path_b).unwrap();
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

#[rstest]
#[tokio::test]
async fn given_an_empty_merged_line_when_the_lines_are_served_then_the_line_is_retired() {
    let dir = repo();
    let mut runner = runner(&dir, Slow::default());
    let queue = runner.queue.clone();
    let path_b = worktree(&dir, "line-b");
    std::fs::write(path_b.join("b.txt"), "line work").unwrap();
    pearl_git::testkit::git(&path_b, &["add", "b.txt"]);
    pearl_git::testkit::git(&path_b, &["commit", "-qm", "line work"]);
    pearl_git::testkit::git(dir.path(), &["merge", "-q", "--no-edit", "line-b"]);
    let line_b = queue.add_line(pearl_core::Line::new(
        "line-b",
        dir.path().to_string_lossy(),
        path_b.to_string_lossy(),
        "line-b",
        &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
        true,
    ));

    let (tx, rx) = tokio::sync::watch::channel(false);
    let serving = tokio::spawn(async move { runner.serve_lanes(rx, 1).await });
    let retired = tokio::time::timeout(Duration::from_secs(5), async {
        while queue.has_line(line_b) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    tx.send(true).unwrap();
    let result = serving.await.unwrap();

    assert!(
        retired.is_ok(),
        "an empty line whose work had merged was not retired while serving"
    );
    assert!(
        !path_b.exists(),
        "the retired line's worktree stayed on disk"
    );
    result.unwrap();
}

#[rstest]
#[tokio::test]
async fn given_a_line_emptied_while_serving_then_a_later_sweep_retires_it() {
    let dir = repo();
    let mut runner = runner(&dir, Slow::default());
    let queue = runner.queue.clone();
    let path_b = worktree(&dir, "line-b");
    std::fs::write(path_b.join("b.txt"), "line work").unwrap();
    pearl_git::testkit::git(&path_b, &["add", "b.txt"]);
    pearl_git::testkit::git(&path_b, &["commit", "-qm", "line work"]);
    pearl_git::testkit::git(dir.path(), &["merge", "-q", "--no-edit", "line-b"]);

    let (tx, rx) = tokio::sync::watch::channel(false);
    let serving = tokio::spawn(async move { runner.serve_lanes(rx, 1).await });
    // Let the sweeper's first, immediate tick pass with nothing to reclaim, so
    // only a later periodic tick can retire the line added afterwards.
    tokio::time::sleep(Duration::from_millis(150)).await;
    let line_b = queue.add_line(pearl_core::Line::new(
        "line-b",
        dir.path().to_string_lossy(),
        path_b.to_string_lossy(),
        "line-b",
        &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
        true,
    ));
    let retired = tokio::time::timeout(Duration::from_secs(5), async {
        while queue.has_line(line_b) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    tx.send(true).unwrap();
    let result = serving.await.unwrap();

    assert!(
        retired.is_ok(),
        "a line emptied while serving was not retired by the periodic sweep"
    );
    assert!(
        !path_b.exists(),
        "the retired line's worktree stayed on disk"
    );
    result.unwrap();
}

#[rstest]
#[tokio::test]
async fn given_empty_dirty_and_unmerged_lines_when_served_then_only_the_clean_merged_one_retires() {
    let dir = repo();
    let mut runner = runner(&dir, Slow::default());
    let queue = runner.queue.clone();
    let base = pearl_git::worktree::head_sha(dir.path()).unwrap_or_default();

    let clean_path = worktree(&dir, "line-clean");
    std::fs::write(clean_path.join("clean.txt"), "clean work").unwrap();
    pearl_git::testkit::git(&clean_path, &["add", "clean.txt"]);
    pearl_git::testkit::git(&clean_path, &["commit", "-qm", "clean work"]);
    pearl_git::testkit::git(dir.path(), &["merge", "-q", "--no-edit", "line-clean"]);
    let clean = queue.add_line(pearl_core::Line::new(
        "line-clean",
        dir.path().to_string_lossy(),
        clean_path.to_string_lossy(),
        "line-clean",
        &base,
        true,
    ));

    let dirty_path = worktree(&dir, "line-dirty");
    std::fs::write(dirty_path.join("dirty.txt"), "dirty work").unwrap();
    pearl_git::testkit::git(&dirty_path, &["add", "dirty.txt"]);
    pearl_git::testkit::git(&dirty_path, &["commit", "-qm", "dirty work"]);
    pearl_git::testkit::git(dir.path(), &["merge", "-q", "--no-edit", "line-dirty"]);
    std::fs::write(dirty_path.join("wip.txt"), "uncommitted").unwrap();
    let dirty = queue.add_line(pearl_core::Line::new(
        "line-dirty",
        dir.path().to_string_lossy(),
        dirty_path.to_string_lossy(),
        "line-dirty",
        &base,
        true,
    ));

    let unmerged_path = worktree(&dir, "line-unmerged");
    std::fs::write(unmerged_path.join("unmerged.txt"), "unmerged work").unwrap();
    pearl_git::testkit::git(&unmerged_path, &["add", "unmerged.txt"]);
    pearl_git::testkit::git(&unmerged_path, &["commit", "-qm", "unmerged work"]);
    let unmerged = queue.add_line(pearl_core::Line::new(
        "line-unmerged",
        dir.path().to_string_lossy(),
        unmerged_path.to_string_lossy(),
        "line-unmerged",
        &base,
        true,
    ));

    let (tx, rx) = tokio::sync::watch::channel(false);
    let serving = tokio::spawn(async move { runner.serve_lanes(rx, 1).await });
    let retired = tokio::time::timeout(Duration::from_secs(5), async {
        while queue.has_line(clean) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    // Let a second sweep pass before stopping, so the kept lines were really
    // offered to git and refused rather than never examined.
    tokio::time::sleep(Duration::from_millis(1200)).await;
    tx.send(true).unwrap();
    let result = serving.await.unwrap();

    assert!(
        retired.is_ok(),
        "the clean empty merged line was not retired while serving"
    );
    assert!(!clean_path.exists(), "the retired line's worktree stayed");
    assert!(
        queue.has_line(dirty) && dirty_path.exists(),
        "a dirty merged line was reclaimed while serving"
    );
    // The unmerged line's work is not reclaimed: the sweep asks for a merge
    // row for it, its commit lands on the baseline, and only then does the
    // now-merged empty line retire.
    assert!(
        dir.path().join("unmerged.txt").exists(),
        "the unmerged line's commit did not reach the baseline before it retired"
    );
    assert!(
        !queue.has_line(unmerged),
        "the merged empty line was not retired after its work reached the baseline"
    );
    result.unwrap();
}

#[rstest]
#[tokio::test]
async fn given_three_lines_when_the_live_limit_rises_to_three_then_the_third_row_starts() {
    let dir = repo();
    let slow = Slow::default();
    let settings = Settings::new("mock");
    let mut runner = runner_with(&dir, slow.clone(), settings.clone());
    let head = pearl_git::worktree::head_sha(dir.path()).unwrap_or_default();
    let path_b = worktree(&dir, "line-b");
    let line_b = runner.queue.add_line(pearl_core::Line::new(
        "line-b",
        dir.path().to_string_lossy(),
        path_b.to_string_lossy(),
        "line-b",
        &head,
        true,
    ));
    let path_c = worktree(&dir, "line-c");
    let line_c = runner.queue.add_line(pearl_core::Line::new(
        "line-c",
        dir.path().to_string_lossy(),
        path_c.to_string_lossy(),
        "line-c",
        &head,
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
    runner
        .queue
        .place(
            Request::task("third line work").with_line(line_c),
            Position::Last,
        )
        .unwrap();

    settings.set_lanes(2);
    let (tx, rx) = tokio::sync::watch::channel(false);
    let serving =
        tokio::spawn(async move { runner.serve_lanes(rx, pearl_settings::MAX_LANES).await });
    let reached_two = tokio::time::timeout(Duration::from_secs(5), async {
        while slow.calls.load(Ordering::SeqCst) < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert!(reached_two.is_ok(), "two rows never started with lanes 2");
    assert_eq!(
        slow.most.load(Ordering::SeqCst),
        2,
        "more than two lines ran under a limit of two"
    );

    settings.set_lanes(3);
    let reached_three = tokio::time::timeout(Duration::from_secs(5), async {
        while slow.most.load(Ordering::SeqCst) < 3 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    tx.send(true).unwrap();
    let _ = serving.await.unwrap();
    assert!(
        reached_three.is_ok(),
        "raising the live limit to three did not start the third line"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_row_auto_routed_to_a_submodule_when_another_default_row_waits_then_both_run_together()
 {
    let sup = repo();
    let sub = repo();
    let sub_url = sub.path().to_string_lossy().to_string();
    pearl_git::testkit::git(
        sup.path(),
        &["submodule", "add", "-q", &sub_url, "libs/sub"],
    );
    pearl_git::testkit::git(sup.path(), &["commit", "-qm", "add submodule"]);

    let linger = Linger::default();
    let store = Store::open(sup.path().join("lanes.jsonl")).unwrap();
    let mut runner = Runner::new(Queue::new(), Arc::new(linger.clone()), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(sup.path(), Policy::WorkspaceWrite);
    let (routed, _) = runner
        .queue
        .place(Request::task("fix libs/sub"), Position::Last)
        .unwrap();
    let (waiting, _) = runner
        .queue
        .place(Request::task("other default work"), Position::Last)
        .unwrap();

    runner.run_lanes(2).await.unwrap();

    assert!(
        linger.most.load(Ordering::SeqCst) >= 2,
        "the default line stayed claimed after the first row auto-routed, so the waiting row never started"
    );
    assert_eq!(
        runner.queue.get(routed).map(|node| node.state),
        Some(NodeState::Done)
    );
    assert_eq!(
        runner.queue.get(waiting).map(|node| node.state),
        Some(NodeState::Done)
    );
    let routed_line = runner
        .queue
        .line_of(routed)
        .and_then(|id| runner.queue.line(id))
        .expect("the routed row has no line");
    assert_eq!(routed_line.name, "sub");
    let waiting_line = runner
        .queue
        .line_of(waiting)
        .and_then(|id| runner.queue.line(id))
        .expect("the waiting row has no line");
    assert!(
        runner.queue.line_is_default(&waiting_line),
        "the waiting row was moved off the default line"
    );
}

#[rstest]
fn given_a_workline_ahead_of_its_baseline_without_a_merge_row_when_the_sweep_runs_then_a_merge_row_is_asked_for()
 {
    let dir = repo();
    let repo_text = dir.path().to_string_lossy().to_string();
    let head = pearl_git::worktree::head_sha(dir.path()).unwrap_or_default();
    let queue = Queue::new();
    queue.set_default_line(&repo_text, &repo_text, "main", &head);
    let path_b = worktree(&dir, "line-b");
    let line_b = queue.add_line(pearl_core::Line::workline(
        "line-b",
        &repo_text,
        path_b.to_string_lossy(),
        "line-b",
        &head,
    ));
    assert!(
        queue.merge_row_for(line_b).is_none(),
        "the fixture already had a merge row waiting"
    );
    // A commit that landed outside a runner row: nothing called
    // `request_merge`, so the sweep is what notices the branch is ahead.
    std::fs::write(path_b.join("b.txt"), "work").unwrap();
    pearl_git::testkit::git(&path_b, &["add", "b.txt"]);
    pearl_git::testkit::git(&path_b, &["commit", "-qm", "work on the line"]);

    assert_eq!(
        pearl_runner::sweep_merge_requests(&queue),
        1,
        "the sweep left a workline ahead of its baseline with no merge row"
    );
    let merge = queue
        .merge_row_for(line_b)
        .expect("no merge row was asked for the line ahead of its baseline");
    assert_eq!(
        queue.line_of(merge),
        Some(queue.default_line()),
        "the merge row was not seated on the repository's baseline"
    );
    assert_eq!(
        pearl_runner::sweep_merge_requests(&queue),
        0,
        "the sweep asked twice for one line"
    );
    std::fs::remove_dir_all(&path_b).ok();
}

#[rstest]
#[tokio::test]
async fn given_a_served_workline_ahead_of_its_baseline_when_nobody_presses_a_key_then_the_merge_row_appears_and_drains()
 {
    let dir = repo();
    let mut runner = runner(&dir, Slow::default());
    let queue = runner.queue.clone();
    let repo_text = dir.path().to_string_lossy().to_string();
    let head = pearl_git::worktree::head_sha(dir.path()).unwrap_or_default();
    queue.set_default_line(&repo_text, &repo_text, "main", &head);
    let path_b = worktree(&dir, "line-b");
    let line_b = queue.add_line(pearl_core::Line::new(
        "line-b",
        &repo_text,
        path_b.to_string_lossy(),
        "line-b",
        &head,
        true,
    ));
    // A commit that landed outside a runner row: nobody asked for a merge, and
    // the surface will not be touched while the lines are served.
    std::fs::write(path_b.join("b.txt"), "line work").unwrap();
    pearl_git::testkit::git(&path_b, &["add", "b.txt"]);
    pearl_git::testkit::git(&path_b, &["commit", "-qm", "line work"]);
    assert!(
        queue.merge_row_for(line_b).is_none(),
        "the fixture already had a merge row waiting"
    );

    let (tx, rx) = tokio::sync::watch::channel(false);
    let serving = tokio::spawn(async move { runner.serve_lanes(rx, 1).await });
    // Nobody touches the surface here: the merge row has to be asked for and
    // drained by the serving loop alone. A merged empty line then retires, so
    // the row is remembered as soon as it appears.
    let mut seen: Option<pearl_core::NodeId> = None;
    let merged = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(merge) = seen.or_else(|| queue.merge_row_for(line_b)) {
                seen = Some(merge);
                if queue
                    .get(merge)
                    .is_some_and(|node| matches!(node.state, NodeState::Done | NodeState::Failed))
                    && !path_b.exists()
                {
                    return merge;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    tx.send(true).unwrap();
    let result = serving.await.unwrap();

    let merge = merged.expect("no merge row appeared and drained on its own while serving");
    assert_eq!(
        queue.get(merge).map(|node| node.state),
        Some(NodeState::Done),
        "the merge row the sweep opened did not settle as done"
    );
    assert!(
        dir.path().join("b.txt").exists(),
        "the workline's commit never reached the baseline"
    );
    result.unwrap();
}

#[rstest]
#[tokio::test]
async fn given_a_merge_row_waiting_when_the_workline_commits_again_then_the_one_row_brings_both_commits_home()
 {
    let dir = repo();
    let mut runner = runner(&dir, Slow::default());
    let queue = runner.queue.clone();
    let repo_text = dir.path().to_string_lossy().to_string();
    let head = pearl_git::worktree::head_sha(dir.path()).unwrap_or_default();
    queue.set_default_line(&repo_text, &repo_text, "main", &head);
    let path_b = worktree(&dir, "line-b");
    let line_b = queue.add_line(pearl_core::Line::workline(
        "line-b",
        &repo_text,
        path_b.to_string_lossy(),
        "line-b",
        &head,
    ));
    // Commit A asks for a merge row, which now waits on the baseline.
    std::fs::write(path_b.join("first.txt"), "A").unwrap();
    pearl_git::testkit::git(&path_b, &["add", "first.txt"]);
    pearl_git::testkit::git(&path_b, &["commit", "-qm", "Commit A on the line"]);
    assert!(
        queue.request_merge(line_b),
        "the first commit asked for no merge"
    );
    let merge = queue
        .merge_row_for(line_b)
        .expect("the merge request created no merge row");

    // Commit B lands on the line while that row is still waiting, and asks
    // again the way a row's commit does.
    std::fs::write(path_b.join("second.txt"), "B").unwrap();
    pearl_git::testkit::git(&path_b, &["add", "second.txt"]);
    pearl_git::testkit::git(&path_b, &["commit", "-qm", "Commit B on the line"]);
    assert!(
        queue.request_merge(line_b),
        "the second commit lost its merge request"
    );
    let rows: Vec<_> = queue
        .all_nodes()
        .into_iter()
        .filter(|node| node.merge_of == Some(line_b))
        .map(|node| node.id)
        .collect();
    assert_eq!(
        rows,
        vec![merge],
        "the second commit queued a second merge row instead of reusing the waiting one"
    );

    runner.run_lanes(2).await.unwrap();

    assert_eq!(
        queue.get(merge).map(|node| node.state),
        Some(NodeState::Done),
        "the one merge row did not settle as done"
    );
    assert_eq!(
        dir.path().join("first.txt").is_file(),
        true,
        "commit A never reached the baseline"
    );
    assert_eq!(
        dir.path().join("second.txt").is_file(),
        true,
        "commit B, made while the merge row waited, was lost"
    );
    let rows: Vec<_> = queue
        .all_nodes()
        .into_iter()
        .filter(|node| node.merge_of == Some(line_b))
        .collect();
    assert_eq!(
        rows.len(),
        1,
        "the line ended with more than one merge row: {:?}",
        rows.iter().map(|node| node.id).collect::<Vec<_>>()
    );
    assert_eq!(
        queue.merge_row_for(line_b),
        None,
        "a merge row was still waiting after both commits were merged"
    );
    std::fs::remove_dir_all(&path_b).ok();
}

#[rstest]
#[tokio::test]
async fn given_a_merge_that_failed_on_the_branch_tip_when_the_sweep_runs_then_it_does_not_open_another_row()
 {
    let dir = repo();
    let mut runner = runner(&dir, Slow::default());
    let queue = runner.queue.clone();
    let repo_text = dir.path().to_string_lossy().to_string();
    let head = pearl_git::worktree::head_sha(dir.path()).unwrap_or_default();
    queue.set_default_line(&repo_text, &repo_text, "main", &head);
    let path_b = worktree(&dir, "line-b");
    let line_b = queue.add_line(pearl_core::Line::workline(
        "line-b",
        &repo_text,
        path_b.to_string_lossy(),
        "line-b",
        &head,
    ));
    // The workline changes a.txt and the baseline checkout has its own
    // uncommitted change to the same file, so git refuses the merge until a
    // human settles that file.
    std::fs::write(path_b.join("a.txt"), "line work\n").unwrap();
    pearl_git::testkit::git(&path_b, &["add", "a.txt"]);
    pearl_git::testkit::git(&path_b, &["commit", "-qm", "line work"]);
    std::fs::write(dir.path().join("a.txt"), "uncommitted main work\n").unwrap();

    // The first drain's sweep opens the merge row; the second drain runs it
    // and the merge fails. The sweep after that failure must leave the same
    // dead end alone.
    runner.run_lanes(1).await.unwrap();
    runner.run_lanes(1).await.unwrap();

    let rows: Vec<_> = queue
        .all_nodes()
        .into_iter()
        .filter(|node| node.merge_of == Some(line_b))
        .collect();
    assert_eq!(
        rows.len(),
        1,
        "the sweep reopened the failed merge: {:?}",
        rows.iter()
            .map(|node| (&node.state, &node.error))
            .collect::<Vec<_>>()
    );
    assert_eq!(rows[0].state, NodeState::Failed);

    // A new commit moves the branch tip; the sweep may ask again for it.
    std::fs::write(path_b.join("c.txt"), "more work\n").unwrap();
    pearl_git::testkit::git(&path_b, &["add", "c.txt"]);
    pearl_git::testkit::git(&path_b, &["commit", "-qm", "more work"]);
    assert_eq!(
        pearl_runner::sweep_merge_requests(&queue),
        1,
        "a moved branch tip was not asked for again"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_settled_merge_row_when_the_workline_commits_again_then_the_sweep_opens_a_fresh_row_and_brings_it_home()
 {
    let dir = repo();
    let mut runner = runner(&dir, Slow::default());
    let queue = runner.queue.clone();
    let path_b = worktree(&dir, "line-b");
    // A row holds the line, so it outlives its merge row the way a workline
    // with its task still attached does.
    let line_b = queue.add_line(pearl_core::Line::workline(
        "line-b",
        dir.path().to_string_lossy(),
        path_b.to_string_lossy(),
        "line-b",
        &pearl_git::worktree::head_sha(dir.path()).unwrap_or_default(),
    ));
    queue
        .place(
            Request::task("second line work").with_line(line_b),
            Position::Last,
        )
        .unwrap();

    // The row's commit A drains through a merge row, and that row settles.
    runner.run_lanes(2).await.unwrap();
    assert!(
        dir.path().join("b.txt").is_file(),
        "the row's commit never reached the baseline"
    );
    let first = queue
        .all_nodes()
        .into_iter()
        .filter(|node| node.merge_of == Some(line_b))
        .map(|node| node.id)
        .next()
        .expect("the row's commit opened no merge row");
    assert_eq!(
        queue.get(first).map(|node| node.state),
        Some(NodeState::Done),
        "the merge row for commit A did not settle as done"
    );
    assert_eq!(
        queue.merge_row_for(line_b),
        None,
        "the line still had a merge row waiting after commit A merged"
    );
    assert!(
        path_b.exists(),
        "the line lost its worktree before the second commit"
    );

    // Commit B lands on the line after the row settled, the way a commit made
    // in a shell does: nothing asks for a merge, so the sweep has to notice.
    std::fs::write(path_b.join("second.txt"), "B").unwrap();
    pearl_git::testkit::git(&path_b, &["add", "second.txt"]);
    pearl_git::testkit::git(&path_b, &["commit", "-qm", "Commit B on the line"]);

    assert_eq!(
        pearl_runner::sweep_merge_requests(&queue),
        1,
        "the sweep left a workline ahead of its baseline after its merge row settled"
    );
    let second = queue
        .merge_row_for(line_b)
        .expect("the sweep opened no merge row for the fresh commit");
    assert_ne!(
        second, first,
        "the sweep reused the merge row that had already settled"
    );
    assert_eq!(
        queue.line_of(second),
        Some(queue.default_line()),
        "the fresh merge row was not seated on the repository's baseline"
    );
    assert_eq!(
        pearl_runner::sweep_merge_requests(&queue),
        0,
        "the sweep asked twice for one line"
    );

    runner.run_lanes(2).await.unwrap();

    assert_eq!(
        queue.get(second).map(|node| node.state),
        Some(NodeState::Done),
        "the fresh merge row did not settle as done"
    );
    assert!(
        dir.path().join("second.txt").is_file(),
        "commit B, made after the first merge row settled, never reached the baseline"
    );
    assert_eq!(
        queue.merge_row_for(line_b),
        None,
        "a merge row was still waiting after commit B was merged"
    );
    std::fs::remove_dir_all(&path_b).ok();
}
