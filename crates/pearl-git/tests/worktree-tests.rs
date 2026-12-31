//! Stories for the git facts a fixed work line stands on: reading a
//! repository, seeing what changed, and committing a line's worktree through
//! messages the repository's commit-msg hook accepts.

use pearl_git::testkit::{commit_count, git, git_out, repo, repo_ignoring, worktree};
use pearl_git::worktree::{
    CommitOutcome, MergeOutcome, SyncOutcome, abort_merge, branch_at, branch_head_sha,
    change_summary, commit_paths, commit_subject, commit_worktree, conflict_paths, create_worktree,
    dirty_paths, discover, head_sha, in_merge, is_checkout, line_checkout_ready, merge_into_main,
    release_line_worktree, require, sync_from_main,
};
use rstest::rstest;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

#[rstest]
fn given_a_plain_directory_when_it_is_required_then_it_is_refused() {
    let dir = TempDir::new().unwrap();
    let err = require(dir.path()).expect_err("a plain directory was taken as a repository");
    assert!(err.to_string().contains("not a git repository"), "{err}");
    assert!(discover(dir.path()).is_none());
}

#[rstest]
fn given_a_subdirectory_of_a_repository_when_it_is_required_then_it_is_refused() {
    let dir = repo();
    let sub = dir.path().join("src");
    std::fs::create_dir(&sub).unwrap();
    let err = require(&sub).expect_err("a subdirectory was taken as the repository root");
    assert!(err.to_string().contains("not a repository root"), "{err}");
    assert!(discover(&sub).is_none());
}

#[rstest]
fn given_a_repository_when_discovered_then_its_root_and_branch_are_read() {
    let dir = repo();
    let found = discover(dir.path()).expect("no repository found");
    assert_eq!(
        std::fs::canonicalize(&found.root).unwrap(),
        std::fs::canonicalize(dir.path()).unwrap()
    );
    assert_eq!(found.current_branch().as_deref(), Some("main"));
    assert_eq!(
        found.current_head(),
        head_sha(dir.path()),
        "the branch's head and the commit disagree"
    );
    let sha = head_sha(dir.path()).unwrap();
    assert_eq!(sha.len(), 40, "head is not a full commit id: {sha}");
}

#[rstest]
fn given_packed_refs_when_head_is_read_then_the_same_commit_is_named() {
    let dir = repo();
    let before = git(dir.path(), &["rev-parse", "HEAD"]);
    git(dir.path(), &["pack-refs", "--all"]);
    assert_eq!(head_sha(dir.path()).as_deref(), Some(before.as_str()));
    assert_eq!(
        discover(dir.path()).unwrap().current_branch().as_deref(),
        Some("main")
    );
    assert!(is_checkout(dir.path()));
}

#[rstest]
fn given_an_unborn_repository_when_head_is_read_then_there_is_none() {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    assert_eq!(head_sha(dir.path()), None);
    assert!(is_checkout(dir.path()));
}

#[rstest]
fn given_a_plain_directory_when_asked_if_it_is_a_checkout_then_it_is_not() {
    let dir = TempDir::new().unwrap();
    assert!(!is_checkout(dir.path()));
}

#[rstest]
fn given_a_linked_worktree_when_its_head_is_read_then_it_matches_git() {
    let dir = repo();
    let wt = worktree(&dir, "line");
    let expect = git(&wt, &["rev-parse", "HEAD"]);
    assert_eq!(head_sha(&wt).as_deref(), Some(expect.as_str()));
    assert_eq!(
        discover(&wt).unwrap().current_branch().as_deref(),
        Some("line")
    );
    std::fs::write(wt.join("a.txt"), "line work").unwrap();
    git(&wt, &["commit", "-qam", "line work"]);
    let expect = git(&wt, &["rev-parse", "HEAD"]);
    assert_eq!(head_sha(&wt).as_deref(), Some(expect.as_str()));
    git(&wt, &["checkout", "-q", "--detach"]);
    assert_eq!(
        discover(&wt).unwrap().current_branch().as_deref(),
        Some(&expect[..7])
    );
    std::fs::remove_dir_all(&wt).ok();
}

#[rstest]
fn given_a_branch_and_a_detached_head_when_branch_at_reads_the_checkout_then_it_names_what_git_names()
 {
    let dir = repo();
    assert_eq!(branch_at(dir.path()).as_deref(), Some("main"));
    let wt = worktree(&dir, "line");
    assert_eq!(branch_at(&wt).as_deref(), Some("line"));
    let sha = head_sha(&wt).unwrap();
    git(&wt, &["checkout", "-q", "--detach"]);
    assert_eq!(branch_at(&wt).as_deref(), Some(&sha[..7]));
    std::fs::remove_dir_all(&wt).ok();
}

#[rstest]
fn given_a_line_branch_ahead_of_main_when_its_commit_is_read_then_the_branch_commit_is_named() {
    let dir = repo();
    let main = head_sha(dir.path()).unwrap();
    git(dir.path(), &["checkout", "-q", "-b", "pearl/rust-2"]);
    std::fs::write(dir.path().join("a.txt"), "line work").unwrap();
    git(dir.path(), &["commit", "-qam", "line work"]);
    let line = head_sha(dir.path()).unwrap();
    git(dir.path(), &["checkout", "-q", "main"]);
    assert_ne!(line, main, "the line branch never moved off main");
    assert_eq!(
        branch_head_sha(dir.path(), "pearl/rust-2").as_deref(),
        Some(line.as_str()),
        "the line's branch commit is what the branch names, not main's"
    );
    assert_eq!(
        branch_head_sha(dir.path(), "main").as_deref(),
        Some(main.as_str())
    );
    assert_eq!(
        branch_head_sha(dir.path(), "pearl/never-run"),
        None,
        "a branch that does not exist yet named a commit"
    );
    assert_eq!(branch_head_sha(dir.path(), ""), None);
}

#[rstest]
fn given_a_line_branch_when_its_subject_is_read_then_the_first_line_of_its_message_is_said() {
    let dir = repo();
    git(dir.path(), &["checkout", "-q", "-b", "pearl/rust-2"]);
    std::fs::write(dir.path().join("a.txt"), "line work").unwrap();
    git(
        dir.path(),
        &[
            "commit",
            "-qam",
            "Name the landing commit on merge rows\n\nwhy it matters",
        ],
    );
    let line = head_sha(dir.path()).unwrap();
    git(dir.path(), &["checkout", "-q", "main"]);
    assert_eq!(
        commit_subject(dir.path(), &line).as_deref(),
        Some("Name the landing commit on merge rows"),
        "the commit's own first line is what a merge row says landed"
    );
    assert_eq!(commit_subject(dir.path(), ""), None);
    assert_eq!(
        commit_subject(dir.path(), "0000000000000000000000000000000000000000"),
        None,
        "a commit that does not exist named a subject"
    );
}

#[rstest]
fn given_a_detached_head_when_the_branch_is_named_then_the_short_commit_is_said() {
    let dir = repo();
    let sha = head_sha(dir.path()).unwrap();
    git(dir.path(), &["checkout", "-q", "--detach"]);
    let found = discover(dir.path()).unwrap();
    assert_eq!(found.current_branch().as_deref(), Some(&sha[..7]));
}

#[rstest]
fn given_staged_unstaged_and_untracked_changes_when_read_then_all_real_paths_are_named() {
    let dir = repo();
    std::fs::write(dir.path().join("a.txt"), "changed").unwrap();
    std::fs::write(dir.path().join("new.txt"), "new").unwrap();
    std::fs::write(dir.path().join("staged.txt"), "staged").unwrap();
    git(dir.path(), &["add", "staged.txt"]);
    std::fs::create_dir_all(dir.path().join(".pearl-out/x")).unwrap();
    std::fs::write(dir.path().join(".pearl-out/x/scratch"), "scratch").unwrap();

    let mut paths = dirty_paths(dir.path());
    paths.sort();
    assert_eq!(paths, ["a.txt", "new.txt", "staged.txt"]);
}

#[rstest]
fn given_a_clean_worktree_when_committed_then_there_is_nothing_to_commit() {
    let dir = repo();
    assert_eq!(
        commit_worktree(dir.path(), "line: row").unwrap(),
        CommitOutcome::Empty
    );
    assert_eq!(commit_count(dir.path()), 1);
}

#[rstest]
fn given_changes_when_a_line_commits_then_the_commit_holds_every_path() {
    let dir = repo();
    std::fs::write(dir.path().join("a.txt"), "changed").unwrap();
    std::fs::write(dir.path().join("b.txt"), "new").unwrap();

    let outcome = commit_worktree(dir.path(), "main: change the files").unwrap();

    let (head, mut paths) = match outcome {
        CommitOutcome::Committed { head, paths } => (head, paths),
        other => panic!("expected a commit, got {other:?}"),
    };
    paths.sort();
    assert_eq!(paths, ["a.txt", "b.txt"]);
    assert_eq!(Some(head), head_sha(dir.path()));
    assert_eq!(commit_count(dir.path()), 2);
    let log = pearl_git::command()
        .arg("-C")
        .arg(dir.path())
        .args(["log", "-1", "--format=%s"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&log.stdout).trim(),
        "main: change the files"
    );
}

#[rstest]
fn given_unrelated_staged_and_unstaged_work_when_paths_are_committed_then_only_those_paths_land() {
    let dir = repo();
    std::fs::write(dir.path().join("staged.txt"), "human staged").unwrap();
    git(dir.path(), &["add", "staged.txt"]);
    std::fs::write(dir.path().join("a.txt"), "row work").unwrap();
    std::fs::write(dir.path().join("loose.txt"), "human loose").unwrap();

    let outcome = commit_paths(
        dir.path(),
        "main: row work",
        &[String::from("a.txt"), String::from("a.txt")],
    )
    .unwrap();
    let CommitOutcome::Committed { paths, .. } = outcome else {
        panic!("expected commit, got {outcome:?}");
    };
    assert_eq!(paths, ["a.txt"]);
    assert_eq!(commit_count(dir.path()), 2);
    assert_eq!(
        git_tip(dir.path(), &["diff", "--cached", "--name-only"]),
        "staged.txt"
    );
    let status = git_tip(dir.path(), &["status", "--porcelain"]);
    assert!(
        status.contains("loose.txt"),
        "an unrelated unstaged file was committed: {status}"
    );
}

#[rstest]
fn given_an_ignored_path_beside_row_work_when_committed_then_the_rest_still_lands() {
    let dir = repo_ignoring();
    std::fs::write(dir.path().join("a.txt"), "row work").unwrap();
    std::fs::create_dir_all(dir.path().join(".pearl-line-x/docs")).unwrap();
    std::fs::write(dir.path().join(".pearl-line-x/docs/note.md"), "scratch").unwrap();

    let outcome = commit_paths(
        dir.path(),
        "row: work",
        &[
            String::from("a.txt"),
            String::from(".pearl-line-x/docs/note.md"),
        ],
    )
    .unwrap();
    let CommitOutcome::Committed { paths, .. } = outcome else {
        panic!("expected a commit, got {outcome:?}");
    };
    assert_eq!(paths, ["a.txt"]);
    assert_eq!(commit_count(dir.path()), 2);
}

#[rstest]
fn given_an_empty_local_identity_when_a_row_commits_then_pearl_authors_the_commit() {
    let dir = repo();
    git(dir.path(), &["config", "user.name", ""]);
    git(dir.path(), &["config", "user.email", ""]);
    git(dir.path(), &["config", "user.useConfigOnly", "true"]);
    std::fs::write(dir.path().join("a.txt"), "row work").unwrap();

    let outcome = commit_paths(dir.path(), "row: work", &[String::from("a.txt")])
        .expect("a repo with an empty local identity should use Pearl's stable identity");
    assert!(
        matches!(outcome, CommitOutcome::Committed { .. }),
        "{outcome:?}"
    );
    assert_eq!(
        git_tip(dir.path(), &["log", "-1", "--format=%an <%ae>"]),
        "pearl <pearl@localhost>"
    );
}

#[rstest]
fn given_a_packed_line_branch_when_a_worktree_is_created_then_that_branch_is_checked_out() {
    let dir = repo();
    git(dir.path(), &["branch", "line-packed"]);
    git(dir.path(), &["pack-refs", "--all"]);

    let path = create_worktree(dir.path(), "packed", "line-packed", "HEAD")
        .expect("a branch stored in packed-refs was mistaken for a missing branch");
    assert_eq!(
        git(&path, &["branch", "--show-current"]),
        "line-packed",
        "the worktree did not check out the existing branch"
    );
    remove_worktree_for_test(&dir, &path, "line-packed");
}

#[rstest]
fn given_no_line_branch_when_a_worktree_is_created_then_a_new_branch_is_made() {
    let dir = repo();
    let path = create_worktree(dir.path(), "fresh", "line-fresh", "HEAD")
        .expect("a missing branch should be created for the line");
    assert_eq!(git(&path, &["branch", "--show-current"]), "line-fresh");
    remove_worktree_for_test(&dir, &path, "line-fresh");
}

#[rstest]
fn given_a_stale_core_worktree_when_a_worktree_is_created_then_the_error_names_it() {
    let dir = repo();
    // A submodule whose absorbed git directory still carries a `core.worktree`
    // from an older layout: every git command in it dies on `cannot chdir`
    // before it can read anything else.
    let config = dir.path().join(".git").join("config");
    let out = git_out(
        dir.path(),
        &[
            "config",
            "--file",
            config.to_str().unwrap(),
            "core.worktree",
            "../../../../definitely-not-here",
        ],
    );
    assert!(out.status.success(), "could not seed core.worktree");

    let err = create_worktree(dir.path(), "stale", "line-stale", "HEAD")
        .expect_err("a stale core.worktree broke worktree creation silently");
    let said = err.to_string();
    assert!(said.contains("core.worktree"), "{said}");
    assert!(said.contains("definitely-not-here"), "{said}");
    assert!(said.contains("--unset core.worktree"), "{said}");
}

/// The sibling path `create_worktree` derives from a canonical repository.
fn line_worktree_path(dir: &TempDir, slug: &str) -> PathBuf {
    let repo = std::fs::canonicalize(dir.path()).unwrap();
    repo.parent().unwrap().join(format!(
        ".pearl-line-{}-{slug}",
        repo.file_name().unwrap().to_string_lossy()
    ))
}

#[rstest]
fn given_a_plain_directory_at_the_line_path_when_a_worktree_is_created_then_it_is_refused() {
    let dir = repo();
    let path = line_worktree_path(&dir, "taken");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("human.txt"), "keep me").unwrap();

    let err = create_worktree(dir.path(), "taken", "line-taken", "HEAD")
        .expect_err("a plain directory was reused as a worktree");
    assert!(err.to_string().contains("not a git checkout"), "{err}");
    assert_eq!(
        std::fs::read_to_string(path.join("human.txt")).unwrap(),
        "keep me",
        "the refused path was touched"
    );
    std::fs::remove_dir_all(&path).unwrap();
}

#[rstest]
fn given_a_checkout_on_another_branch_at_the_line_path_when_created_then_it_is_refused() {
    let dir = repo();
    let path = line_worktree_path(&dir, "taken");
    git(
        dir.path(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "other-branch",
            path.to_str().unwrap(),
        ],
    );

    let err = create_worktree(dir.path(), "taken", "line-taken", "HEAD")
        .expect_err("a checkout on the wrong branch was reused");
    let said = err.to_string();
    assert!(
        said.contains("other-branch") && said.contains("line-taken"),
        "{said}"
    );
    assert!(
        !line_checkout_ready(dir.path(), &path, "line-taken"),
        "the wrong-branch checkout looked ready"
    );
    remove_worktree_for_test(&dir, &path, "other-branch");
}

#[rstest]
fn given_an_existing_line_checkout_when_a_worktree_is_created_then_it_is_reused() {
    let dir = repo();
    let path = create_worktree(dir.path(), "same", "line-same", "HEAD").unwrap();
    assert!(line_checkout_ready(dir.path(), &path, "line-same"));

    let again = create_worktree(dir.path(), "same", "line-same", "HEAD")
        .expect("an existing checkout on the expected branch should be reused");
    assert_eq!(again, path);
    remove_worktree_for_test(&dir, &path, "line-same");
}

#[rstest]
fn given_a_line_paused_mid_rebase_when_checked_then_it_is_still_ready() {
    let dir = repo();
    let path = create_worktree(dir.path(), "rebasing", "line-rebasing", "HEAD").unwrap();
    std::fs::write(path.join("a.txt"), "line side").unwrap();
    git(&path, &["commit", "-qam", "line work"]);
    std::fs::write(dir.path().join("a.txt"), "main side").unwrap();
    git(dir.path(), &["commit", "-qam", "main work"]);

    let outcome = sync_from_main(&path, dir.path()).unwrap();
    assert!(
        matches!(outcome, SyncOutcome::Conflicts(_)),
        "the fixture did not leave a conflicted rebase: {outcome:?}"
    );
    assert!(in_merge(&path), "the rebase left no merge state");
    assert!(
        line_checkout_ready(dir.path(), &path, "line-rebasing"),
        "a line paused in its own rebase was taken for a stale checkout"
    );
    let reused = create_worktree(dir.path(), "rebasing", "line-rebasing", "HEAD")
        .expect("repairing a line mid-rebase tried to check its branch out twice");
    assert_eq!(reused, path);

    abort_merge(&path).unwrap();
    remove_worktree_for_test(&dir, &path, "line-rebasing");
}

#[rstest]
fn given_a_vanished_registered_worktree_when_a_worktree_is_created_then_it_is_restored() {
    let dir = repo();
    let path = create_worktree(dir.path(), "gone", "line-gone", "HEAD").unwrap();
    std::fs::remove_dir_all(&path).unwrap();

    let restored = create_worktree(dir.path(), "gone", "line-gone", "HEAD")
        .expect("a vanished worktree left a registration that blocked its return");
    assert_eq!(restored, path);
    assert!(is_checkout(&restored), "the worktree was not restored");
    assert_eq!(git(&restored, &["branch", "--show-current"]), "line-gone");
    remove_worktree_for_test(&dir, &restored, "line-gone");
}

#[rstest]
fn given_only_an_ignored_path_when_committed_then_the_row_is_told_git_will_not_keep_it() {
    let dir = repo_ignoring();
    std::fs::create_dir_all(dir.path().join(".pearl-line-x")).unwrap();
    std::fs::write(dir.path().join(".pearl-line-x/note.md"), "scratch").unwrap();

    let err = commit_paths(
        dir.path(),
        "row: scratch only",
        &[String::from(".pearl-line-x/note.md")],
    )
    .expect_err("an ignored path was reported as committed");
    let said = err.to_string();
    assert!(said.contains("ignores"), "{said}");
    assert_eq!(commit_count(dir.path()), 1);
}

#[rstest]
fn given_a_recorded_path_that_was_deleted_when_committed_then_the_rest_of_the_row_lands() {
    let dir = repo();
    std::fs::write(dir.path().join("a.txt"), "row work").unwrap();
    // The row wrote a scratch file and removed it before committing, but its
    // touched-path list still names it. `git add` rejects a pathspec that
    // matches no file, so that stale name must not sink the commit.
    let outcome = commit_paths(
        dir.path(),
        "main: row work",
        &[String::from("a.txt"), String::from("gone.txt")],
    )
    .expect("a vanished path sank the row's commit");
    let CommitOutcome::Committed { paths, .. } = outcome else {
        panic!("expected a commit, got {outcome:?}");
    };
    assert_eq!(paths, ["a.txt"]);
    assert_eq!(commit_count(dir.path()), 2);
}

#[rstest]
fn given_only_a_recorded_path_that_was_deleted_when_committed_then_nothing_is_committed() {
    let dir = repo();
    let outcome = commit_paths(dir.path(), "main: nothing", &[String::from("gone.txt")])
        .expect("a vanished path was reported as an error");
    assert_eq!(outcome, CommitOutcome::Empty);
    assert_eq!(commit_count(dir.path()), 1);
}

#[rstest]
fn given_a_deleted_tracked_path_when_committed_then_the_deletion_lands() {
    let dir = repo();
    std::fs::remove_file(dir.path().join("a.txt")).unwrap();
    let outcome = commit_paths(dir.path(), "main: remove a", &[String::from("a.txt")])
        .expect("a deleted tracked path was skipped instead of committed");
    let CommitOutcome::Committed { paths, .. } = outcome else {
        panic!("expected a commit, got {outcome:?}");
    };
    assert_eq!(paths, ["a.txt"]);
    assert_eq!(commit_count(dir.path()), 2);
}

#[rstest]
fn given_a_deleted_tracked_path_beside_a_vanished_one_when_committed_then_the_deletion_lands() {
    let dir = repo();
    std::fs::remove_file(dir.path().join("a.txt")).unwrap();
    let outcome = commit_paths(
        dir.path(),
        "main: remove a",
        &[String::from("a.txt"), String::from("gone.txt")],
    )
    .expect("the vanished path sank a real deletion");
    let CommitOutcome::Committed { paths, .. } = outcome else {
        panic!("expected a commit, got {outcome:?}");
    };
    assert_eq!(paths, ["a.txt"]);
    assert_eq!(commit_count(dir.path()), 2);
}

#[rstest]
fn given_a_deleted_tracked_directory_with_a_trailing_slash_when_committed_then_the_deletions_land()
{
    let dir = repo();
    std::fs::create_dir(dir.path().join("nested")).unwrap();
    std::fs::write(dir.path().join("nested/b.txt"), "nested work").unwrap();
    git(dir.path(), &["add", "nested/b.txt"]);
    git(dir.path(), &["commit", "-qm", "nested work"]);
    std::fs::remove_dir_all(dir.path().join("nested")).unwrap();
    let outcome = commit_paths(
        dir.path(),
        "main: remove nested",
        &[String::from("nested/")],
    )
    .expect("a deleted tracked directory was dropped instead of committed");
    let CommitOutcome::Committed { paths, .. } = outcome else {
        panic!("expected a commit, got {outcome:?}");
    };
    assert_eq!(paths, ["nested/b.txt"]);
    assert_eq!(commit_count(dir.path()), 3);
}

#[rstest]
fn given_a_merge_conflict_when_committed_then_the_paths_are_named_and_nothing_lands() {
    let dir = repo();
    git(dir.path(), &["checkout", "-q", "-b", "other"]);
    std::fs::write(dir.path().join("a.txt"), "other side").unwrap();
    git(dir.path(), &["commit", "-qam", "other"]);
    git(dir.path(), &["checkout", "-q", "main"]);
    std::fs::write(dir.path().join("a.txt"), "main side").unwrap();
    git(dir.path(), &["commit", "-qam", "main"]);
    let merge = git_out(dir.path(), &["merge", "other"]);
    assert!(!merge.status.success(), "the merge did not conflict");
    assert!(in_merge(dir.path()));
    assert_eq!(conflict_paths(dir.path()), ["a.txt"]);

    let outcome = commit_worktree(dir.path(), "main: merged").unwrap();
    assert_eq!(
        outcome,
        CommitOutcome::Conflicts(vec![String::from("a.txt")])
    );
    assert!(
        in_merge(dir.path()),
        "the conflicted merge was committed away"
    );

    std::fs::write(dir.path().join("a.txt"), "resolved").unwrap();
    git(dir.path(), &["add", "a.txt"]);
    assert!(conflict_paths(dir.path()).is_empty());
    let outcome = commit_worktree(dir.path(), "main: merged").unwrap();
    assert!(
        matches!(outcome, CommitOutcome::Committed { .. }),
        "the resolved merge did not commit: {outcome:?}"
    );
    assert!(!in_merge(dir.path()));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "resolved"
    );
}

#[rstest]
fn given_a_conflict_resolved_in_the_working_tree_when_committed_then_the_merge_finishes_without_staging_it_first()
 {
    let dir = repo();
    git(dir.path(), &["checkout", "-q", "-b", "other"]);
    std::fs::write(dir.path().join("a.txt"), "other side").unwrap();
    git(dir.path(), &["commit", "-qam", "other"]);
    git(dir.path(), &["checkout", "-q", "main"]);
    std::fs::write(dir.path().join("a.txt"), "main side").unwrap();
    git(dir.path(), &["commit", "-qam", "main"]);
    let merge = git_out(dir.path(), &["merge", "other"]);
    assert!(!merge.status.success(), "the merge did not conflict");
    assert_eq!(conflict_paths(dir.path()), ["a.txt"]);

    std::fs::write(dir.path().join("a.txt"), "resolved").unwrap();
    assert!(
        conflict_paths(dir.path()).is_empty(),
        "an edit that removed the markers is still reported as a conflict"
    );
    let outcome = commit_worktree(dir.path(), "main: merged").unwrap();
    assert!(
        matches!(outcome, CommitOutcome::Committed { .. }),
        "the resolved merge did not commit: {outcome:?}"
    );
    assert!(!in_merge(dir.path()), "the merge was left in progress");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "resolved"
    );
}

#[rstest]
fn given_a_line_conflicts_with_main_when_the_edit_resolves_it_then_the_next_sync_finishes_the_rebase()
 {
    let dir = repo();
    let base = head_sha(dir.path()).unwrap();
    git(dir.path(), &["checkout", "-q", "-b", "line"]);
    std::fs::write(dir.path().join("a.txt"), "line side").unwrap();
    git(dir.path(), &["commit", "-qam", "line work"]);
    git(dir.path(), &["checkout", "-q", "main"]);
    std::fs::write(dir.path().join("a.txt"), "main side").unwrap();
    git(dir.path(), &["commit", "-qam", "main work"]);
    let wt = dir.path().parent().unwrap().join(format!(
        "{}-line",
        dir.path().file_name().unwrap().to_string_lossy()
    ));
    git(
        dir.path(),
        &["worktree", "add", "-q", wt.to_str().unwrap(), "line"],
    );

    let outcome = sync_from_main(&wt, dir.path()).unwrap();
    assert_eq!(
        outcome,
        SyncOutcome::Conflicts(vec![String::from("a.txt")]),
        "{outcome:?}"
    );
    assert!(
        in_merge(&wt),
        "the rebase conflict was not left in progress"
    );

    std::fs::write(wt.join("a.txt"), "resolved").unwrap();
    assert!(
        conflict_paths(&wt).is_empty(),
        "the resolved edit still reads as a conflict"
    );
    let outcome = sync_from_main(&wt, dir.path()).unwrap();
    assert_eq!(
        outcome,
        SyncOutcome::NeedsCommit,
        "the resolved rebase should wait for the commit tool: {outcome:?}"
    );
    assert!(
        in_merge(&wt),
        "sync committed the resolved rebase without a commit tool message"
    );
    let done = commit_worktree(&wt, "Resolve the line rebase").unwrap();
    assert!(
        matches!(done, CommitOutcome::Committed { .. }),
        "the commit tool did not finish the rebase: {done:?}"
    );
    assert!(!in_merge(&wt), "the rebase was left in progress");
    assert_eq!(
        std::fs::read_to_string(wt.join("a.txt")).unwrap(),
        "resolved"
    );
    let log = git(&wt, &["log", "--format=%s", &format!("{base}..HEAD")]);
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        vec!["Resolve the line rebase", "main work"],
        "the line carried a merge commit: {log}"
    );
    std::fs::remove_dir_all(&wt).ok();
}

#[rstest]
fn given_submodules_when_paths_are_read_then_the_submodule_is_named() {
    let dir = repo();
    std::fs::create_dir_all(dir.path().join("sub")).unwrap();
    git(dir.path(), &["init", "-q", "-b", "main", "sub"]);
    git(
        dir.path().join("sub").as_path(),
        &["config", "user.name", "tester"],
    );
    git(
        dir.path().join("sub").as_path(),
        &["config", "user.email", "tester@example.com"],
    );
    std::fs::write(dir.path().join("sub/s.txt"), "sub").unwrap();
    git(dir.path().join("sub").as_path(), &["add", "s.txt"]);
    git(dir.path().join("sub").as_path(), &["commit", "-qm", "sub"]);
    git(dir.path(), &["submodule", "add", "-q", "./sub", "deps/sub"]);
    git(dir.path(), &["commit", "-qm", "add submodule"]);

    let label = pearl_git::worktree::remember_worktree_label_from_paths(
        dir.path(),
        dir.path(),
        &[String::from("deps/sub/s.txt")],
    );
    assert_eq!(label.as_deref(), Some("deps/sub"));
    let other = pearl_git::worktree::remember_worktree_label_from_paths(
        dir.path(),
        dir.path(),
        &[String::from("a.txt")],
    );
    assert_eq!(other, None, "a path outside every submodule named one");
}

#[rstest]
fn given_a_superproject_with_a_submodule_when_repositories_are_listed_then_the_submodule_is_its_own_target()
 {
    let sub = repo();
    let sup = repo();
    let sub_text = sub.path().to_string_lossy().to_string();
    git(
        sup.path(),
        &["submodule", "add", "-q", &sub_text, "libs/sub"],
    );
    git(sup.path(), &["commit", "-qm", "add sub"]);
    let repos = pearl_git::submodule::repositories(sup.path());
    assert_eq!(
        repos[0].0,
        sup.path().file_name().unwrap().to_string_lossy()
    );
    assert_eq!(repos[0].1, std::fs::canonicalize(sup.path()).unwrap());
    let found = repos
        .iter()
        .find(|(name, _)| name == "sub")
        .expect("submodule missing");
    assert_eq!(
        found.1,
        std::fs::canonicalize(sup.path().join("libs/sub")).unwrap()
    );
}

#[rstest]
fn given_a_repository_without_gitmodules_when_repositories_are_listed_then_only_the_root_is_named()
{
    let dir = repo();
    let repos = pearl_git::submodule::repositories(dir.path());
    assert_eq!(
        repos.len(),
        1,
        "a repository without submodules listed more: {repos:?}"
    );
    assert_eq!(repos[0].1, std::fs::canonicalize(dir.path()).unwrap());
}

#[rstest]
fn given_changed_paths_including_a_submodule_when_committed_then_the_gitlink_is_not_staged() {
    let sub = repo();
    let sup = repo();
    let sub_text = sub.path().to_string_lossy().to_string();
    git(sup.path(), &["submodule", "add", "-q", &sub_text, "sub"]);
    git(sup.path(), &["commit", "-qm", "add sub"]);
    let before = git_tip(sup.path(), &["rev-parse", "HEAD:sub"]);
    std::fs::write(sup.path().join("own.txt"), "row work").unwrap();
    std::fs::write(sup.path().join("sub/a.txt"), "inner work").unwrap();
    let outcome = pearl_git::worktree::commit_paths(
        sup.path(),
        "row: own only",
        &[String::from("sub"), String::from("own.txt")],
    )
    .unwrap();
    let CommitOutcome::Committed { paths, .. } = outcome else {
        panic!("expected commit, got {outcome:?}");
    };
    assert_eq!(paths, ["own.txt"]);
    assert_eq!(git_tip(sup.path(), &["rev-parse", "HEAD:sub"]), before);
    assert!(dirty_paths(sup.path()).iter().any(|p| p == "sub"));
}

fn git_tip(dir: &Path, args: &[&str]) -> String {
    let out = pearl_git::command()
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[cfg(unix)]
#[rstest]
fn given_a_project_commit_msg_hook_when_committing_then_the_project_style_decides() {
    use std::os::unix::fs::PermissionsExt;

    let dir = repo();
    let hooks = dir.path().join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("commit-msg");
    std::fs::write(&hook, "#!/bin/sh\nhead -n1 \"$1\" | grep -q '^Project: ' || { echo 'the project wants Project: '. >&2; exit 1; }\n")
        .unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(dir.path().join("a.txt"), "changed").unwrap();
    let refused = commit_paths(dir.path(), "wrong style", &[String::from("a.txt")]);
    assert!(
        refused.is_err(),
        "the project's commit-msg hook was bypassed: {refused:?}"
    );
    assert_eq!(
        commit_count(dir.path()),
        1,
        "a commit was made against the hook's refusal"
    );
    let outcome = commit_paths(dir.path(), "Project: update a", &[String::from("a.txt")]).unwrap();
    assert!(
        matches!(outcome, CommitOutcome::Committed { .. }),
        "{outcome:?}"
    );
    assert_eq!(commit_count(dir.path()), 2);
    let message = git_tip(dir.path(), &["log", "-1", "--format=%s"]);
    assert_eq!(message, "Project: update a");
}

#[rstest]
fn given_two_branches_that_conflict_when_merged_then_the_resolved_commit_carries_the_model_message()
{
    let dir = repo();
    let base = head_sha(dir.path()).unwrap();
    git(dir.path(), &["checkout", "-b", "side"]);
    std::fs::write(dir.path().join("a.txt"), "side").unwrap();
    commit_paths(dir.path(), "side work", &[String::from("a.txt")]).unwrap();
    git(dir.path(), &["checkout", "main"]);
    git(dir.path(), &["reset", "--hard", &base]);
    std::fs::write(dir.path().join("a.txt"), "main").unwrap();
    commit_paths(dir.path(), "main work", &[String::from("a.txt")]).unwrap();
    let outcome = merge_into_main(dir.path(), "side").unwrap();
    assert!(matches!(outcome, MergeOutcome::Conflicts(_)), "{outcome:?}");
    std::fs::write(dir.path().join("a.txt"), "resolved").unwrap();
    let done = commit_worktree(dir.path(), "Resolve the side branch merge").unwrap();
    assert!(matches!(done, CommitOutcome::Committed { .. }), "{done:?}");
    assert!(!in_merge(dir.path()), "the merge was left in progress");
    let said = git_tip(dir.path(), &["log", "-1", "--format=%s"]);
    assert_eq!(said, "Resolve the side branch merge");
    assert_eq!(said.lines().count(), 1);
    let parents = git_tip(dir.path(), &["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(
        parents.split_whitespace().count(),
        3,
        "the resolved merge was not a merge commit: {parents}"
    );
}

#[rstest]
fn given_a_non_fast_forward_merge_when_merged_then_it_waits_for_the_commit_tool() {
    let dir = repo();
    git(dir.path(), &["checkout", "-b", "side"]);
    std::fs::write(dir.path().join("side.txt"), "side").unwrap();
    commit_paths(dir.path(), "side work", &[String::from("side.txt")]).unwrap();
    git(dir.path(), &["checkout", "main"]);
    std::fs::write(dir.path().join("main.txt"), "main").unwrap();
    commit_paths(dir.path(), "main work", &[String::from("main.txt")]).unwrap();
    assert_eq!(commit_count(dir.path()), 2);

    let outcome = merge_into_main(dir.path(), "side").unwrap();
    assert_eq!(outcome, MergeOutcome::NeedsCommit, "{outcome:?}");
    assert!(in_merge(dir.path()), "the merge was not left staged");
    assert_eq!(
        commit_count(dir.path()),
        2,
        "merge_into_main committed without the commit tool"
    );

    let done = commit_paths(dir.path(), "Merge the side branch", &[]).unwrap();
    assert!(matches!(done, CommitOutcome::Committed { .. }), "{done:?}");
    assert!(!in_merge(dir.path()), "the commit tool left the merge open");
    assert_eq!(
        commit_count(dir.path()),
        4,
        "the merge commit should bring the side commit in with it"
    );
    assert_eq!(
        git_tip(dir.path(), &["log", "-1", "--format=%s"]),
        "Merge the side branch"
    );
    let parents = git_tip(dir.path(), &["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(
        parents.split_whitespace().count(),
        3,
        "the merged branch did not produce a merge commit: {parents}"
    );
}

#[cfg(unix)]
#[rstest]
fn given_a_commit_msg_hook_when_a_merge_needs_committing_then_the_hook_decides_the_message() {
    use std::os::unix::fs::PermissionsExt;

    let dir = repo();
    let hooks = dir.path().join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("commit-msg");
    std::fs::write(
        &hook,
        "#!/bin/sh\nhead -n1 \"$1\" | grep -q '^Project: ' || { echo 'the project wants Project: ' >&2; exit 1; }\n",
    )
    .unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();

    git(dir.path(), &["checkout", "-b", "side"]);
    std::fs::write(dir.path().join("side.txt"), "side").unwrap();
    commit_paths(
        dir.path(),
        "Project: side work",
        &[String::from("side.txt")],
    )
    .unwrap();
    git(dir.path(), &["checkout", "main"]);
    std::fs::write(dir.path().join("main.txt"), "main").unwrap();
    commit_paths(
        dir.path(),
        "Project: main work",
        &[String::from("main.txt")],
    )
    .unwrap();
    let before = commit_count(dir.path());

    let outcome = merge_into_main(dir.path(), "side").unwrap();
    assert_eq!(outcome, MergeOutcome::NeedsCommit, "{outcome:?}");
    let refused = commit_paths(dir.path(), "wrong style merge", &[]);
    assert!(
        refused.is_err(),
        "the repository's commit-msg hook was bypassed for a merge: {refused:?}"
    );
    assert_eq!(
        commit_count(dir.path()),
        before,
        "a merge commit landed against the hook's refusal"
    );
    assert!(
        in_merge(dir.path()),
        "a refused merge commit lost the merge in progress"
    );

    let done = commit_paths(dir.path(), "Project: merge side", &[]).unwrap();
    assert!(matches!(done, CommitOutcome::Committed { .. }), "{done:?}");
    assert!(!in_merge(dir.path()), "the accepted merge was left open");
    assert_eq!(
        commit_count(dir.path()),
        before + 2,
        "the accepted merge should record the merge commit and the side work"
    );
    assert_eq!(
        git_tip(dir.path(), &["log", "-1", "--format=%s"]),
        "Project: merge side"
    );
}

#[rstest]
fn given_another_merge_in_progress_when_a_line_merges_then_the_human_merge_is_left_alone() {
    let dir = repo();
    let base = head_sha(dir.path()).unwrap();
    git(dir.path(), &["checkout", "-q", "-b", "side"]);
    std::fs::write(dir.path().join("side.txt"), "side").unwrap();
    commit_paths(dir.path(), "side work", &[String::from("side.txt")]).unwrap();
    let side = head_sha(dir.path()).unwrap();

    git(dir.path(), &["checkout", "-q", "-b", "other", &base]);
    std::fs::write(dir.path().join("other.txt"), "other").unwrap();
    commit_paths(dir.path(), "other work", &[String::from("other.txt")]).unwrap();
    let other = head_sha(dir.path()).unwrap();

    git(dir.path(), &["checkout", "-q", "main"]);
    std::fs::write(dir.path().join("main.txt"), "main").unwrap();
    commit_paths(dir.path(), "main work", &[String::from("main.txt")]).unwrap();
    git(dir.path(), &["merge", "--no-commit", "other"]);
    assert!(in_merge(dir.path()), "the human merge did not start");
    let merge_head = git_tip(dir.path(), &["rev-parse", "--verify", "MERGE_HEAD"]);
    assert_eq!(merge_head, other);

    let refused = merge_into_main(dir.path(), "side");
    assert!(
        refused.is_err(),
        "pearl adopted a merge the human had already started: {refused:?}"
    );
    assert!(
        in_merge(dir.path()),
        "pearl aborted the human's merge in progress"
    );
    assert_eq!(
        git_tip(dir.path(), &["rev-parse", "--verify", "MERGE_HEAD"]),
        other,
        "the human's MERGE_HEAD moved"
    );
    assert_ne!(side, other);
    git(dir.path(), &["merge", "--abort"]);
}

#[cfg(unix)]
#[rstest]
fn given_a_rebase_sync_with_a_commit_msg_hook_then_only_a_hook_valid_message_finishes_it() {
    use std::os::unix::fs::PermissionsExt;

    let dir = repo();
    let hooks = dir.path().join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("commit-msg");
    std::fs::write(
        &hook,
        "#!/bin/sh\nhead -n1 \"$1\" | grep -q '^Project: ' || { echo 'the project wants Project: ' >&2; exit 1; }\n",
    )
    .unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();

    let base = head_sha(dir.path()).unwrap();
    git(dir.path(), &["checkout", "-q", "-b", "line"]);
    std::fs::write(dir.path().join("a.txt"), "line side").unwrap();
    commit_paths(dir.path(), "Project: line work", &[String::from("a.txt")]).unwrap();
    git(dir.path(), &["checkout", "-q", "main"]);
    std::fs::write(dir.path().join("a.txt"), "main side").unwrap();
    commit_paths(dir.path(), "Project: main work", &[String::from("a.txt")]).unwrap();
    let wt = dir.path().parent().unwrap().join(format!(
        "{}-line",
        dir.path().file_name().unwrap().to_string_lossy()
    ));
    git(
        dir.path(),
        &["worktree", "add", "-q", wt.to_str().unwrap(), "line"],
    );

    let outcome = sync_from_main(&wt, dir.path()).unwrap();
    assert!(matches!(outcome, SyncOutcome::Conflicts(_)), "{outcome:?}");
    std::fs::write(wt.join("a.txt"), "resolved").unwrap();
    assert_eq!(
        sync_from_main(&wt, dir.path()).unwrap(),
        SyncOutcome::NeedsCommit
    );
    let refused = commit_worktree(&wt, "wrong style rebase");
    assert!(
        refused.is_err(),
        "the commit-msg hook was bypassed for a rebase: {refused:?}"
    );
    assert!(in_merge(&wt), "a refused rebase commit lost the rebase");
    let done = commit_worktree(&wt, "Project: resolve the line rebase").unwrap();
    assert!(matches!(done, CommitOutcome::Committed { .. }), "{done:?}");
    assert!(!in_merge(&wt), "the accepted rebase was left in progress");
    let log = git(&wt, &["log", "--format=%s", &format!("{base}..HEAD")]);
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        vec!["Project: resolve the line rebase", "Project: main work"],
        "the rebased line log is wrong: {log}"
    );
    std::fs::remove_dir_all(&wt).ok();
}

#[rstest]
fn given_overlapping_submodule_names_when_a_task_names_one_then_only_that_one_is_found() {
    let root = std::path::PathBuf::from("/work/super");
    let repos = vec![
        ("super".to_string(), root.clone()),
        ("parser".to_string(), root.join("vendored/parser")),
        ("parser-core".to_string(), root.join("vendored/parser-core")),
        ("sub".to_string(), root.join("libs/sub")),
        ("sub2".to_string(), root.join("libs/sub2")),
    ];
    assert_eq!(
        pearl_git::submodule::named_submodules(&repos, "fix parser-core lexer"),
        vec![2],
        "a longer sibling name also matched the shorter submodule name"
    );
    assert_eq!(
        pearl_git::submodule::named_submodules(&repos, "touch vendored/parser-core/src/lib.rs"),
        vec![2],
        "a longer sibling path also matched the shorter submodule path"
    );
    assert_eq!(
        pearl_git::submodule::named_submodules(&repos, "touch libs/sub2/file.rs"),
        vec![4],
        "sub2 matched the prefix path of sub"
    );
    assert_eq!(
        pearl_git::submodule::named_submodules(&repos, "fix parser and parser-core"),
        vec![1, 2],
        "a task naming both submodules must still report both"
    );
}

#[rstest]
fn given_a_release_script_at_the_root_when_a_task_names_it_with_submodules_then_the_origin_work_is_named()
 {
    let dir = TempDir::new().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    std::fs::write(root.join("release_one.sh"), "#!/bin/sh\n").unwrap();
    std::fs::create_dir_all(root.join("crates")).unwrap();
    std::fs::write(root.join("crates_versions.py"), "print(1)\n").unwrap();
    std::fs::create_dir_all(root.join("libs/sub/src")).unwrap();
    std::fs::write(root.join("libs/sub/src/lib.rs"), "").unwrap();
    let repos = vec![
        ("super".to_string(), root.clone()),
        ("sub".to_string(), root.join("libs/sub")),
    ];
    assert_eq!(
        pearl_git::submodule::names_origin_work(
            &repos,
            "run `./release_one.sh sub 0.1.5` from the parent"
        ),
        Some("./release_one.sh".to_string()),
        "the release script at the origin root was not recognised"
    );
    assert_eq!(
        pearl_git::submodule::names_origin_work(&repos, "edit crates_versions.py, then sub"),
        Some("crates_versions.py".to_string()),
        "a file at the origin root was not recognised"
    );
    assert_eq!(
        pearl_git::submodule::names_origin_work(&repos, "recreate crates/ for sub"),
        Some("crates/".to_string()),
        "a directory written as a path at the origin root was not recognised"
    );
    assert_eq!(
        pearl_git::submodule::names_origin_work(&repos, "fix libs/sub/src/lib.rs"),
        None,
        "a path inside the submodule was taken as origin work"
    );
    assert_eq!(
        pearl_git::submodule::names_origin_work(&repos, "fix sub"),
        None,
        "a bare submodule name was taken as origin work"
    );
}

#[rstest]
fn given_a_sentence_with_no_spaces_when_a_submodule_is_named_then_it_is_found() {
    let root = std::path::PathBuf::from("/work/super");
    let repos = vec![
        ("super".to_string(), root.clone()),
        ("parser".to_string(), root.join("vendored/parser")),
        ("parser-core".to_string(), root.join("vendored/parser-core")),
    ];
    assert_eq!(
        pearl_git::submodule::named_submodules(&repos, "是不是parser-core/parser的bug"),
        vec![1, 2],
        "a submodule named between CJK characters was not found"
    );
    assert_eq!(
        pearl_git::submodule::named_submodules(&repos, "是不是parser-core的bug"),
        vec![2],
        "a shorter name must not match inside a longer one without spaces"
    );
}

fn branch_exists(dir: &Path, branch: &str) -> bool {
    let out = git_out(dir, &["branch", "--list", branch]);
    out.status.success() && !String::from_utf8_lossy(&out.stdout).trim().is_empty()
}

fn remove_worktree_for_test(dir: &TempDir, path: &Path, branch: &str) {
    let text = path.to_string_lossy().to_string();
    let _ = git_out(dir.path(), &["worktree", "remove", "--force", &text]);
    let _ = git_out(dir.path(), &["branch", "-D", branch]);
}

#[rstest]
fn given_a_merged_line_worktree_when_released_then_dir_and_branch_are_gone() {
    let dir = repo();
    let path = worktree(&dir, "line-b");
    std::fs::write(path.join("b.txt"), "line work").unwrap();
    commit_worktree(&path, "line work").unwrap();
    let merged = merge_into_main(dir.path(), "line-b").unwrap();
    assert!(
        matches!(merged, MergeOutcome::Merged | MergeOutcome::UpToDate),
        "the line did not merge: {merged:?}"
    );
    assert!(
        !release_line_worktree(dir.path(), &path, "another-branch").unwrap(),
        "a mismatched branch name released the worktree"
    );
    assert!(path.exists(), "the mismatched release removed the worktree");

    let released = release_line_worktree(dir.path(), &path, "line-b").unwrap();
    assert!(released, "a clean merged worktree was not released");
    assert!(
        !path.exists(),
        "the released worktree directory stayed on disk"
    );
    assert!(
        !branch_exists(dir.path(), "line-b"),
        "the merged branch survived release"
    );
    assert!(
        dir.path().join("b.txt").exists(),
        "the merged work did not land in the main checkout"
    );
}

#[rstest]
fn given_a_dirty_merged_worktree_when_released_then_it_stays() {
    let dir = repo();
    let path = worktree(&dir, "line-b");
    std::fs::write(path.join("b.txt"), "line work").unwrap();
    commit_worktree(&path, "line work").unwrap();
    merge_into_main(dir.path(), "line-b").unwrap();
    std::fs::write(path.join("dirty.txt"), "not committed").unwrap();

    let released = release_line_worktree(dir.path(), &path, "line-b").unwrap();
    assert!(!released, "a dirty worktree was released");
    assert!(path.exists(), "a dirty worktree directory was removed");
    assert!(
        branch_exists(dir.path(), "line-b"),
        "the dirty worktree's branch was deleted"
    );
    remove_worktree_for_test(&dir, &path, "line-b");
}

#[rstest]
fn given_an_unmerged_worktree_when_released_then_it_stays() {
    let dir = repo();
    let path = worktree(&dir, "line-b");
    std::fs::write(path.join("b.txt"), "unmerged work").unwrap();
    commit_worktree(&path, "line work").unwrap();

    let released = release_line_worktree(dir.path(), &path, "line-b").unwrap();
    assert!(!released, "an unmerged branch was released");
    assert!(path.exists(), "an unmerged worktree directory was removed");
    assert!(
        branch_exists(dir.path(), "line-b"),
        "an unmerged branch was deleted"
    );
    remove_worktree_for_test(&dir, &path, "line-b");
}

#[rstest]
fn release_refuses_the_main_checkout_and_unmerged_absent_branches() {
    let dir = repo();
    assert!(
        !release_line_worktree(dir.path(), dir.path(), "main").unwrap(),
        "the main checkout was released"
    );

    let absent = dir.path().parent().unwrap().join("pearl-no-such-line");
    assert!(
        release_line_worktree(dir.path(), &absent, "no-such-branch").unwrap(),
        "an absent worktree and branch should be a safe no-op"
    );

    git(dir.path(), &["branch", "stale-merged", "HEAD"]);
    assert!(
        release_line_worktree(dir.path(), &absent, "stale-merged").unwrap(),
        "an absent worktree's already-merged branch was not cleaned up"
    );
    assert!(!branch_exists(dir.path(), "stale-merged"));

    git(dir.path(), &["checkout", "-q", "-b", "unmerged-branch"]);
    std::fs::write(dir.path().join("u.txt"), "u").unwrap();
    git(dir.path(), &["add", "u.txt"]);
    git(dir.path(), &["commit", "-qm", "unmerged"]);
    git(dir.path(), &["checkout", "-q", "main"]);
    assert!(
        !release_line_worktree(dir.path(), &absent, "unmerged-branch").unwrap(),
        "an unmerged absent branch was deleted"
    );
    assert!(
        branch_exists(dir.path(), "unmerged-branch"),
        "the unmerged branch disappeared"
    );
    let _ = git_out(dir.path(), &["branch", "-D", "unmerged-branch"]);
}

#[rstest]
fn given_a_cherry_picked_line_when_released_then_its_worktree_and_branch_are_gone() {
    let dir = repo();
    let path = worktree(&dir, "line-b");
    std::fs::write(path.join("b.txt"), "line work").unwrap();
    commit_worktree(&path, "line work").unwrap();
    // The line's diff is in main under another commit id, as a cherry-pick
    // leaves it. It is not an ancestor, but none of its work is missing.
    std::fs::write(dir.path().join("b.txt"), "line work").unwrap();
    git(dir.path(), &["add", "b.txt"]);
    git(dir.path(), &["commit", "-qm", "picked line work"]);

    assert!(
        !git_out(
            dir.path(),
            &["merge-base", "--is-ancestor", "line-b", "HEAD"]
        )
        .status
        .success(),
        "the fixture made the line an ancestor instead of patch-equivalent"
    );
    let released = release_line_worktree(dir.path(), &path, "line-b").unwrap();
    assert!(released, "a cherry-picked line was not released");
    assert!(!path.exists(), "the released cherry-picked worktree stayed");
    assert!(
        !branch_exists(dir.path(), "line-b"),
        "the cherry-picked branch survived release"
    );
}

#[rstest]
fn given_a_line_that_forgot_its_path_when_released_then_its_linked_worktree_is_found_and_removed() {
    let dir = repo();
    let path = worktree(&dir, "line-b");
    std::fs::write(path.join("b.txt"), "line work").unwrap();
    commit_worktree(&path, "line work").unwrap();
    std::fs::write(dir.path().join("b.txt"), "line work").unwrap();
    git(dir.path(), &["add", "b.txt"]);
    git(dir.path(), &["commit", "-qm", "picked line work"]);

    let absent = dir.path().parent().unwrap().join("forgotten-path");
    let released = release_line_worktree(dir.path(), &absent, "line-b").unwrap();
    assert!(
        released,
        "a stale line without a remembered path was not cleaned up"
    );
    assert!(
        !path.exists(),
        "the linked worktree checked out on the branch stayed behind"
    );
    assert!(!branch_exists(dir.path(), "line-b"));
}

#[rstest]
fn given_pending_work_when_summarized_then_the_commit_brief_carries_style_and_content() {
    let dir = repo();
    std::fs::write(dir.path().join("a.txt"), "edited body").unwrap();
    std::fs::write(dir.path().join("new.txt"), "brand new file body").unwrap();

    let summary = change_summary(
        dir.path(),
        &[String::from("a.txt"), String::from("new.txt")],
    );
    assert!(summary.contains("Recent commit subjects:"), "{summary}");
    assert!(
        summary.contains("base"),
        "recent commit subject missing: {summary}"
    );
    assert!(summary.contains("Branch: main"), "{summary}");
    assert!(
        summary.contains("?? new.txt"),
        "untracked path missing: {summary}"
    );
    assert!(
        summary.contains("brand new file body"),
        "new file content missing: {summary}"
    );
    assert!(
        summary.contains("edited body"),
        "unstaged diff missing: {summary}"
    );
}

#[rstest]
fn given_nested_submodules_when_repositories_are_listed_then_every_level_is_found() {
    let inner = repo();
    let outer = repo();
    let inner_text = inner.path().to_string_lossy().to_string();
    git(
        outer.path(),
        &["submodule", "add", "-q", &inner_text, "components/inner"],
    );
    git(outer.path(), &["commit", "-qm", "add inner submodule"]);

    let sup = repo();
    let outer_text = outer.path().to_string_lossy().to_string();
    git(
        sup.path(),
        &["submodule", "add", "-q", &outer_text, "libs/outer"],
    );
    git(sup.path(), &["commit", "-qm", "add outer submodule"]);
    git(
        sup.path(),
        &["submodule", "update", "--init", "--recursive"],
    );

    let repos = pearl_git::submodule::repositories(sup.path());
    let names: Vec<&str> = repos.iter().map(|(name, _)| name.as_str()).collect();
    assert!(names.contains(&"outer"), "outer missing: {names:?}");
    assert!(names.contains(&"inner"), "nested inner missing: {names:?}");
    let found = repos
        .iter()
        .find(|(name, _)| name == "inner")
        .expect("nested submodule missing");
    assert_eq!(
        found.1,
        std::fs::canonicalize(sup.path().join("libs/outer/components/inner")).unwrap(),
        "nested submodule did not point at its own checkout"
    );
}

#[rstest]
fn given_an_out_of_tree_submodule_when_discovered_then_it_is_found_and_named() {
    let base = TempDir::new().unwrap();
    let sup = base.path().join("rust");
    std::fs::create_dir_all(&sup).unwrap();
    git(&sup, &["init", "-q", "-b", "main"]);
    std::fs::write(sup.join("base.txt"), "base").unwrap();
    git(&sup, &["add", "base.txt"]);
    git(&sup, &["commit", "-qm", "base"]);

    let outside = base.path().join("vendor/tks");
    std::fs::create_dir_all(&outside).unwrap();
    git(&outside, &["init", "-q", "-b", "main"]);
    std::fs::write(outside.join("lib.rs"), "tks").unwrap();
    git(&outside, &["add", "lib.rs"]);
    git(&outside, &["commit", "-qm", "tks"]);

    std::fs::write(
        sup.join(".gitmodules"),
        "[submodule \"tokenizer\"]\n\tpath = ../vendor/tks\n\turl = ../vendor/tks\n",
    )
    .unwrap();
    git(&sup, &["add", ".gitmodules"]);
    git(&sup, &["commit", "-qm", "reference outside submodule"]);

    let repos = pearl_git::submodule::repositories(&sup);
    assert_eq!(
        repos.len(),
        2,
        "the out-of-tree submodule was not discovered: {repos:?}"
    );
    let (name, path) = &repos[1];
    assert_eq!(name, "tokenizer");
    assert_eq!(path, &std::fs::canonicalize(&outside).unwrap());

    assert_eq!(
        pearl_git::submodule::named_submodules(&repos, "fix ../vendor/tks/lib.rs"),
        vec![1],
        "a relative outside path did not name the submodule"
    );
    assert_eq!(
        pearl_git::submodule::named_submodules(&repos, "touch vendor/tks"),
        vec![1],
        "an interior suffix of an outside path did not name the submodule"
    );
    let absolute = outside.to_string_lossy();
    assert_eq!(
        pearl_git::submodule::named_submodules(&repos, &format!("edit {absolute}/lib.rs")),
        vec![1],
        "an absolute outside path did not name the submodule"
    );
    assert!(
        pearl_git::submodule::named_submodules(&repos, "touch vendor/other").is_empty(),
        "an unrelated path named the submodule"
    );
}

#[rstest]
fn given_a_superproject_with_a_submodule_when_a_worktree_is_created_then_the_submodule_is_checked_out()
 {
    let sub = repo();
    let sup = repo();
    let sub_text = sub.path().to_string_lossy().to_string();
    git(
        sup.path(),
        &["submodule", "add", "-q", &sub_text, "libs/sub"],
    );
    git(sup.path(), &["commit", "-qm", "add submodule"]);

    let path = create_worktree(sup.path(), "family", "line-family", "HEAD")
        .expect("the line worktree is created");

    let checked_out = path.join("libs/sub");
    assert!(
        checked_out.join("a.txt").is_file(),
        "the superproject worktree left its submodule unexpanded"
    );
    assert_eq!(
        git(&checked_out, &["rev-parse", "HEAD"]),
        git(sup.path(), &["rev-parse", "HEAD:libs/sub"]),
        "the submodule worktree did not stand on the gitlink commit"
    );

    assert!(
        release_line_worktree(sup.path(), &path, "line-family").unwrap(),
        "a clean superproject worktree with a clean submodule could not be released"
    );
    assert!(!path.exists(), "the line worktree stayed behind");
    let listed = git(
        &sup.path().join("libs/sub"),
        &["worktree", "list", "--porcelain"],
    );
    assert_eq!(
        listed
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count(),
        1,
        "the submodule worktree registration stayed after the line retired:\n{listed}"
    );
}

#[rstest]
fn given_a_nested_submodule_when_a_superproject_worktree_is_created_then_every_level_is_checked_out()
 {
    let inner = repo();
    let outer = repo();
    let sup = repo();
    let inner_text = inner.path().to_string_lossy().to_string();
    git(
        outer.path(),
        &["submodule", "add", "-q", &inner_text, "components/inner"],
    );
    git(outer.path(), &["commit", "-qm", "add inner"]);
    let outer_text = outer.path().to_string_lossy().to_string();
    git(
        sup.path(),
        &["submodule", "add", "-q", &outer_text, "libs/outer"],
    );
    git(sup.path(), &["commit", "-qm", "add outer"]);
    git(
        sup.path(),
        &["submodule", "update", "--init", "--recursive"],
    );

    let path = create_worktree(sup.path(), "nested", "line-nested", "HEAD")
        .expect("the line worktree is created");

    assert!(
        path.join("libs/outer/components/inner/a.txt").is_file(),
        "the nested submodule was left unexpanded inside the line worktree"
    );
    assert!(
        release_line_worktree(sup.path(), &path, "line-nested").unwrap(),
        "the nested-submodule worktree could not be released"
    );
    assert!(!path.exists(), "the line worktree stayed behind");
}

#[rstest]
#[cfg(windows)]
fn given_a_submodule_path_with_spaces_when_repositories_are_listed_then_the_path_is_kept() {
    let sup = repo();
    let sub = repo();
    let sub_text = sub.path().to_str().unwrap().to_string();
    git(
        sup.path(),
        &["submodule", "add", "-q", &sub_text, "libs/my sub"],
    );
    git(sup.path(), &["commit", "-qm", "add submodule with a space"]);

    let repos = pearl_git::submodule::repositories(sup.path());

    assert!(
        repos.iter().any(|(name, path)| name == "my sub"
            && std::fs::canonicalize(path).unwrap()
                == std::fs::canonicalize(sup.path().join("libs/my sub")).unwrap()),
        "a submodule path with a space was truncated: {repos:?}"
    );
}

#[rstest]
#[cfg(windows)]
fn given_a_non_ascii_file_when_a_row_commits_it_then_its_real_name_is_reported() {
    let dir = repo();
    std::fs::write(dir.path().join("中文.txt"), "changed").unwrap();

    let outcome = commit_paths(dir.path(), "add a Chinese-named file", &["中文.txt".into()])
        .expect("commit the file");

    match outcome {
        CommitOutcome::Committed { paths, .. } => assert_eq!(
            paths,
            vec!["中文.txt".to_string()],
            "git quoted the non-ASCII path instead of naming the file"
        ),
        other => panic!("expected a commit, got {other:?}"),
    }
}
