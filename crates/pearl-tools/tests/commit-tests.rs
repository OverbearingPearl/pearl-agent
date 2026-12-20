//! Stories for committing one line's work through an index of its own, and for
//! putting a commit in a tree of its own so a test reads what was committed.
//!
//! Two topics share a trunk. A commit built from the working tree takes
//! whatever is dirty in it; a line that played safe by naming only its own
//! paths had no commit to make once a path was shared, so it made none and the
//! work stayed uncommitted with nobody able to say whose it was.

use pearl_tools::commit::{commit_paths, drop_tree, head_of, tree_at};
use rstest::rstest;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn committed_paths(root: &Path) -> Vec<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["show", "--name-only", "--pretty=format:", "HEAD"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

#[rstest]
fn given_another_line_has_staged_a_file_when_this_line_commits_then_only_its_own_paths_land() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.name", "tester"]);
    git(root, &["config", "user.email", "tester@example.com"]);
    std::fs::write(root.join("base.txt"), "base").unwrap();
    git(root, &["add", "base.txt"]);
    git(root, &["commit", "-q", "-m", "base"]);

    // This line's file, and another line's file already sitting in the shared
    // index -- the case a `git commit` would carry.
    std::fs::write(root.join("mine.txt"), "mine").unwrap();
    std::fs::write(root.join("theirs.txt"), "theirs").unwrap();
    git(root, &["add", "theirs.txt"]);

    let done = commit_paths(root, &[String::from("mine.txt")], "task-a: mine").unwrap();
    assert!(!done.empty, "the line's own path was not committed");
    assert_eq!(done.paths, vec![String::from("mine.txt")]);
    let landed = committed_paths(root);
    assert_eq!(landed, vec![String::from("mine.txt")], "{landed:?}");

    // The other line's staging is still its own, untouched.
    let staged = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["diff", "--cached", "--name-only"])
        .output()
        .unwrap();
    let staged = String::from_utf8_lossy(&staged.stdout);
    assert!(
        staged.contains("theirs.txt"),
        "the shared index was rewritten: {staged}"
    );
}

#[rstest]
fn given_a_line_wrote_nothing_new_when_it_commits_then_it_is_told_so_rather_than_failing() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.name", "tester"]);
    git(root, &["config", "user.email", "tester@example.com"]);
    std::fs::write(root.join("base.txt"), "base").unwrap();
    git(root, &["add", "base.txt"]);
    git(root, &["commit", "-q", "-m", "base"]);
    let before = head_of(root);

    let done = commit_paths(root, &[String::from("base.txt")], "task-b: nothing").unwrap();
    assert!(done.empty, "an unchanged path was reported as a commit");
    assert_eq!(head_of(root), before, "HEAD moved without a change");
}

#[rstest]
fn given_a_commit_when_it_is_put_in_a_tree_of_its_own_then_the_tree_holds_that_commit_and_not_the_dirty_trunk()
 {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.name", "tester"]);
    git(root, &["config", "user.email", "tester@example.com"]);
    std::fs::write(root.join("base.txt"), "committed").unwrap();
    git(root, &["add", "base.txt"]);
    git(root, &["commit", "-q", "-m", "base"]);
    let head = head_of(root).unwrap();

    // Another line's work in progress in the shared trunk.
    std::fs::write(root.join("base.txt"), "half-written").unwrap();
    std::fs::write(root.join("other.txt"), "other line's file").unwrap();

    let tree = tree_at(root, &head, "test").unwrap();
    assert_eq!(
        std::fs::read_to_string(tree.join("base.txt")).unwrap(),
        "committed",
        "the test tree read the trunk's work in progress"
    );
    assert!(
        !tree.join("other.txt").exists(),
        "another line's untracked file reached the test tree"
    );
    drop_tree(root, &tree);
    assert!(!tree.exists(), "the throwaway tree was left behind");
    // The trunk is still the human's, dirty and all.
    assert_eq!(
        std::fs::read_to_string(root.join("base.txt")).unwrap(),
        "half-written"
    );
}

#[rstest]
fn given_no_identity_is_configured_when_this_line_commits_then_the_commit_still_lands() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    std::fs::write(root.join("a.txt"), "a").unwrap();
    std::fs::write(root.join("b.txt"), "b").unwrap();

    // A launch inside a fresh repository has no identity of its own; a commit
    // refused for that reason leaves the work uncommitted for no reason about
    // the work.
    let done = commit_paths(root, &[String::from("a.txt")], "task-c: a").unwrap();
    assert!(!done.empty, "no commit was made: {:?}", done);
    assert!(head_of(root).is_some());
    assert_eq!(committed_paths(root), vec![String::from("a.txt")]);
    assert!(
        root.join("b.txt").exists(),
        "the other path was removed from the tree"
    );
}
