//! Stories for a write that would overwrite another line's work. Two topics
//! share one trunk in a lightweight run, so the ledger is the only place that
//! knows whose file is whose. A write that would cross that line is refused
//! before it happens, and the human is told to give the topic its own tree.

use pearl_runner::{Policy, ToolRegistry};
use pearl_tools::Ops;
use rstest::rstest;
use serde_json::json;
use tempfile::TempDir;

#[rstest]
#[tokio::test]
async fn given_another_line_wrote_a_file_when_this_line_writes_the_same_path_then_the_write_is_refused_with_a_worktree_hint()
 {
    let dir = TempDir::new().unwrap();
    let ops = Ops::new();

    let mut other = ToolRegistry::new(dir.path(), Policy::Full).with_ops(ops.clone());
    other.for_task("other-line");
    let first = other
        .call(
            "write",
            json!({"path": "shared.txt", "content": "the other line's work"}),
        )
        .await;
    assert!(!first.is_error, "the first write failed: {}", first.content);

    let mut mine = ToolRegistry::new(dir.path(), Policy::Full).with_ops(ops);
    mine.for_task("this-line");
    // A sibling row of the same topic is this line's work, not a conflict.
    mine.for_tasks(vec!["this-line".into(), "sibling".into()]);
    let out = mine
        .call(
            "write",
            json!({"path": "shared.txt", "content": "overwritten"}),
        )
        .await;

    assert!(
        out.is_error,
        "the write overwrote another line's file: {}",
        out.content
    );
    assert!(
        std::fs::read_to_string(dir.path().join("shared.txt")).unwrap() == "the other line's work",
        "the refused write changed the file"
    );
    let notice = out.notice.unwrap_or_default();
    assert!(
        notice.contains("shared.txt") && notice.contains("worktree"),
        "the refusal did not point at another line's tree: {notice}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_sibling_row_wrote_a_file_when_this_row_writes_the_same_path_then_the_write_is_allowed()
 {
    let dir = TempDir::new().unwrap();
    let ops = Ops::new();

    let mut sibling = ToolRegistry::new(dir.path(), Policy::Full).with_ops(ops.clone());
    sibling.for_task("sibling");
    sibling
        .call(
            "write",
            json!({"path": "ours.txt", "content": "one half of this line"}),
        )
        .await;

    let mut mine = ToolRegistry::new(dir.path(), Policy::Full).with_ops(ops);
    mine.for_task("this-line");
    mine.for_tasks(vec!["this-line".into(), "sibling".into()]);
    let out = mine
        .call(
            "write",
            json!({"path": "ours.txt", "content": "both halves of this line"}),
        )
        .await;

    assert!(
        !out.is_error,
        "a sibling row of this topic was treated as another line: {}",
        out.content
    );
}
