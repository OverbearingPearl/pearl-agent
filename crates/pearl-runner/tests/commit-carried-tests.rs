//! Stories for a commit that carried another line's file into the trunk. Two
//! topics share one tree, so a `git add .` in one line can sweep up the other
//! line's uncommitted work. The commit lands -- git has taken it -- but the
//! human has to be told which path came from elsewhere, because the undo does
//! not reach a commit.

// Every story here arranges a real git tree. Windows is excluded at the file
// level so its build does not compile helpers and imports the stories never
// reach -- the cfg on each test alone leaves those as dead code.
#![cfg(not(windows))]

use pearl_runner::{Policy, ToolRegistry};
use pearl_tools::Ops;
use rstest::rstest;
use serde_json::json;
use std::fs;
use std::process::Command;
use tempfile::TempDir;

/// A commit made outside the tool, so the story can arrange a tree with two
/// lines' work in it before the line under test commits.
fn git(dir: &std::path::Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .args(["-C"])
            .arg(dir)
            .args(args)
            .status()
            .unwrap()
            .success(),
        "git {args:?} failed"
    );
}

#[rstest]
#[tokio::test]
async fn given_another_line_wrote_a_file_when_this_line_commits_the_tree_then_the_report_names_what_was_carried()
 {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::write(root.join("a.txt"), "alpha").unwrap();
    fs::write(root.join("b.txt"), "beta").unwrap();
    git(root, &["init", "-q", "-b", "main"]);

    // Start the history with only a.txt: b.txt is another line's uncommitted
    // work, recorded in the ledger under that line's task.
    git(root, &["add", "a.txt"]);
    git(
        root,
        &[
            "-c",
            "user.email=a@b",
            "-c",
            "user.name=a",
            "commit",
            "-qm",
            "first",
        ],
    );

    let ops = Ops::new();
    let mut other = ToolRegistry::new(root, Policy::Full).with_ops(ops.clone());
    other.for_task("other-line");
    other
        .call(
            "write",
            json!({"path": "b.txt", "content": "beta from the other line"}),
        )
        .await;

    let mut mine = ToolRegistry::new(root, Policy::Full).with_ops(ops);
    mine.for_task("this-line");
    let out = mine
        .call(
            "bash",
            json!({"command": "git add . && git -c user.email=a@b -c user.name=a commit -qm swept"}),
        )
        .await;

    assert!(!out.is_error, "the commit failed: {}", out.content);
    let notice = out.notice.unwrap_or_else(|| {
        panic!(
            "a commit carrying another line's file said nothing: {}",
            out.content
        )
    });
    assert!(
        notice.contains("b.txt"),
        "the carried path was not named: {notice}"
    );
    assert!(
        notice.contains("not written by this line"),
        "the notice did not say the path was not this line's work: {notice}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_sibling_row_wrote_a_file_when_this_row_commits_it_then_the_file_is_not_named_as_carried()
 {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::write(root.join("a.txt"), "alpha").unwrap();
    fs::write(root.join("b.txt"), "beta").unwrap();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["add", "a.txt"]);
    git(
        root,
        &[
            "-c",
            "user.email=a@b",
            "-c",
            "user.name=a",
            "commit",
            "-qm",
            "first",
        ],
    );

    let ops = Ops::new();
    let mut sibling = ToolRegistry::new(root, Policy::Full).with_ops(ops.clone());
    sibling.for_task("sibling");
    sibling
        .call(
            "write",
            json!({"path": "b.txt", "content": "this line's other half"}),
        )
        .await;

    let mut mine = ToolRegistry::new(root, Policy::Full).with_ops(ops);
    mine.for_task("this-row");
    mine.for_tasks(vec!["this-row".into(), "sibling".into()]);
    let out = mine
        .call(
            "bash",
            json!({"command": "git add . && git -c user.email=a@b -c user.name=a commit -qm swept"}),
        )
        .await;

    assert!(!out.is_error, "the commit failed: {}", out.content);
    assert!(
        out.notice.is_none(),
        "a sibling row's file was named as another line's work: {:?}",
        out.notice
    );
}
