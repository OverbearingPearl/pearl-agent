//! Stories for two fixed lines touching the same path. Each line works in its
//! own git worktree, so a write in one line does not refuse or overwrite the
//! other line's file.

#![cfg(not(windows))]

use pearl_runner::{Policy, ToolRegistry};
use rstest::rstest;
use serde_json::json;
use std::path::Path;
use std::process::Command;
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

fn worktree(dir: &Path, name: &str) -> std::path::PathBuf {
    let path = dir.parent().unwrap().join(format!(
        "{}-{name}",
        dir.file_name().unwrap().to_string_lossy()
    ));
    git(
        dir,
        &["worktree", "add", "-q", "-b", name, path.to_str().unwrap()],
    );
    path
}

fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("shared.txt"), "base").unwrap();
    git(dir.path(), &["add", "shared.txt"]);
    git(dir.path(), &["commit", "-qm", "base"]);
    dir
}

#[rstest]
#[tokio::test]
async fn given_two_topic_worktrees_when_each_writes_the_same_path_then_both_writes_succeed() {
    let dir = repo();
    let wt_a = worktree(dir.path(), "line-a");
    let wt_b = worktree(dir.path(), "line-b");

    let mut a = ToolRegistry::new(&wt_a, Policy::Full);
    a.for_task("row-a");
    let first = a
        .call(
            "write",
            json!({"path": "shared.txt", "content": "topic a's work"}),
        )
        .await;
    assert!(!first.is_error, "topic a's write failed: {}", first.content);

    let mut b = ToolRegistry::new(&wt_b, Policy::Full);
    b.for_task("row-b");
    let second = b
        .call(
            "write",
            json!({"path": "shared.txt", "content": "topic b's work"}),
        )
        .await;
    assert!(
        !second.is_error,
        "topic b's write failed: {}",
        second.content
    );

    assert_eq!(
        std::fs::read_to_string(wt_a.join("shared.txt")).unwrap(),
        "topic a's work"
    );
    assert_eq!(
        std::fs::read_to_string(wt_b.join("shared.txt")).unwrap(),
        "topic b's work"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("shared.txt")).unwrap(),
        "base",
        "a line wrote the main checkout directly"
    );
}
