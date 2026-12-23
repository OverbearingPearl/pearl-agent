//! Stories for merges and the resolve rows they open: a Given and a Then.
//! The placement of a resolve row is the thing being specified: a sync conflict
//! puts the resolve row right before the row that waited for it, on that row's
//! own line; a merge conflict puts it at the head of the default line's waiting
//! rows and never in front of another line's.

use pearl_core::{Line, NodeState, Queue};

/// Given a queue with a linked work line holding one queued row.
fn with_linked_line() -> (Queue, pearl_core::NodeId, pearl_core::NodeId) {
    let q = Queue::new();
    q.set_default_line("/repo", "/repo", "main", "abc");
    let (row, _) = q.append("refactor the loop");
    let line = q.add_line(Line::new(
        "topic",
        "/repo",
        "/wt",
        "pearl/topic",
        "abc",
        true,
    ));
    q.assign_line(row, line).unwrap();
    (q, line, row)
}

fn at(q: &Queue, id: pearl_core::NodeId) -> usize {
    q.view_ids().iter().position(|i| *i == id).unwrap()
}

#[test]
fn given_a_row_waiting_on_a_sync_when_a_conflict_then_the_resolve_row_sits_right_before_it() {
    let (q, line, row) = with_linked_line();
    let resolve = q
        .resolve_before(row, "Resolve merge conflicts: src/a.rs")
        .unwrap();
    assert_eq!(
        at(&q, resolve) + 1,
        at(&q, row),
        "the resolve row runs right ahead of the row"
    );
    assert_eq!(
        q.line_of(resolve),
        Some(line),
        "and stays on that row's own line"
    );
    assert_eq!(q.get(resolve).unwrap().state, NodeState::Queued);
    assert!(
        q.get(resolve).unwrap().resolve,
        "a resolve row is not marked as one"
    );
}

#[test]
fn given_the_default_line_is_busy_when_a_merge_conflicts_then_the_resolve_row_runs_next_there() {
    let (_q, _line, _row) = with_linked_line();
    let (second, _) = _q.append("the second row on the default line");
    let resolve = _q
        .resolve_on_default_line("Resolve merge conflicts: src/a.rs")
        .unwrap();
    let default = _q.default_line();
    let first_default = _q
        .view_ids()
        .into_iter()
        .find(|id| {
            _q.line_of(*id) == Some(default)
                && _q.get(*id).is_some_and(|n| n.state == NodeState::Queued)
        })
        .unwrap();
    assert_eq!(
        first_default, resolve,
        "the resolve row heads the default line's waiting rows"
    );
    assert_eq!(_q.line_of(resolve), Some(default));
    assert_eq!(
        at(&_q, second),
        1,
        "the row already on the default line keeps its place behind it"
    );
}

#[test]
fn given_a_queued_row_on_another_line_when_the_default_line_takes_a_resolve_then_that_row_is_not_displaced()
 {
    let (q, line, row) = with_linked_line();
    let resolve = q
        .resolve_on_default_line("Resolve merge conflicts: src/a.rs")
        .unwrap();
    let default = q.default_line();
    assert_eq!(
        q.line_of(resolve),
        Some(default),
        "the resolve row belongs to the default line"
    );
    assert!(
        q.get(resolve).unwrap().resolve,
        "a resolve row is not marked as one"
    );
    assert_eq!(
        q.line_of(row),
        Some(line),
        "the other line's row stays on its own line"
    );
    // The default line's own waiting rows start with the resolve row.
    let first_default = q
        .view_ids()
        .into_iter()
        .find(|id| {
            q.line_of(*id) == Some(default)
                && q.get(*id).is_some_and(|n| n.state == NodeState::Queued)
        })
        .unwrap();
    assert_eq!(first_default, resolve);
    assert_ne!(resolve, row, "and it is not the other line's row");
}

#[test]
fn given_a_line_that_committed_when_it_asks_to_merge_then_the_request_waits_until_the_line_is_idle()
{
    let (q, line, row) = with_linked_line();
    assert!(q.request_merge(line));
    assert_eq!(
        q.next_merge(),
        None,
        "a line with a waiting row is not merged yet"
    );
    assert!(!q.merge_ready());
    q.start(row).unwrap();
    assert_eq!(q.next_merge(), None, "a running row holds the merge back");
    q.complete(row, "done").unwrap();
    let request = q
        .next_merge()
        .expect("the line is idle now, so the merge may run");
    assert_eq!(request.line, line);
    assert_eq!(request.attempts, 0);
    assert!(
        q.request_merge(line),
        "asking twice for the same line is one request"
    );

    q.drop_merge(line);
    assert_eq!(q.next_merge(), None);
}

#[test]
fn given_a_merge_request_when_a_resolve_row_needs_one_more_try_then_the_attempt_count_is_kept() {
    let (q, line, row) = with_linked_line();
    q.request_merge(line);
    q.start(row).unwrap();
    q.complete(row, "done").unwrap();
    q.retry_merge(line, 2);
    assert_eq!(q.next_merge().unwrap().attempts, 2);
}

#[test]
fn given_a_merge_in_another_checkout_when_a_resolve_opens_then_the_row_names_that_workspace() {
    let (q, line, _row) = with_linked_line();
    let resolve = q
        .resolve_on_line_in(line, "Resolve merge conflicts: src/a.rs", "/sub")
        .unwrap();
    assert_eq!(
        q.line_of(resolve),
        Some(line),
        "the resolve row stays on the merging line"
    );
    let node = q.get(resolve).unwrap();
    assert!(node.resolve, "a resolve row is marked as one");
    assert_eq!(
        node.workspace.as_deref(),
        Some("/sub"),
        "the row works in the checkout the merge is in"
    );
    let saved = serde_json::to_string(&node).unwrap();
    let restored: pearl_core::Node = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        restored.workspace.as_deref(),
        Some("/sub"),
        "a resumed resolve row still knows its checkout"
    );
    let plain = q
        .resolve_on_default_line("Resolve merge conflicts: src/b.rs")
        .unwrap();
    assert_eq!(
        q.get(plain).unwrap().workspace,
        None,
        "an ordinary resolve row inherits its line's worktree"
    );
}
