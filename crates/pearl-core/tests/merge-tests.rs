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

/// Given a superproject queue with a submodule's own main line holding no row,
/// and a numbered work line inside that same submodule repository.
fn with_submodule_lines() -> (Queue, pearl_core::NodeId, pearl_core::NodeId) {
    let q = Queue::new();
    q.set_default_line("/repo", "/repo", "master", "abc");
    let shared = q.add_line(
        Line::new("pearl-agent", "/repo/pearl-agent", "", "main", "abc", false)
            .owned()
            .submodule(),
    );
    let work = q.add_line(
        Line::new(
            "pearl-agent-2",
            "/repo/pearl-agent",
            "/repo/.pearl-line-pearl-agent-2",
            "pearl/pearl-agent-2",
            "abc",
            true,
        )
        .owned()
        .submodule(),
    );
    (q, shared, work)
}

#[test]
fn given_a_line_in_a_submodule_when_a_merge_is_requested_then_the_merge_row_sits_on_that_submodule_s_main_line()
 {
    let (q, shared, work) = with_submodule_lines();
    assert!(q.request_merge(work));
    let merge = q
        .merge_row_for(work)
        .expect("the request created a merge row");
    assert_eq!(
        q.line_of(merge),
        Some(shared),
        "the merge row belongs to the line of the repository the merge lands in"
    );
    assert_ne!(
        q.line_of(merge),
        Some(q.default_line()),
        "and not to the default line of another repository"
    );
    assert_eq!(
        q.get(merge).unwrap().title,
        "Merge pearl/pearl-agent-2 into main",
        "the title names the branch the submodule's own checkout has"
    );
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
fn given_a_line_that_committed_when_it_asks_to_merge_then_a_merge_row_queues_on_the_default_line() {
    let (q, line, row) = with_linked_line();
    let default = q.default_line();
    assert!(q.request_merge(line));
    let merge = q
        .merge_row_for(line)
        .expect("asking to merge creates a merge row immediately");
    assert_eq!(
        q.line_of(merge),
        Some(default),
        "the merge row belongs to the default line"
    );
    assert_eq!(
        q.get(merge).unwrap().merge_of,
        Some(line),
        "the merge row names the line whose branch it merges"
    );
    assert_eq!(
        q.get(merge).unwrap().state,
        NodeState::Queued,
        "the merge row starts queued on the default line"
    );
    assert_eq!(
        q.get(merge).unwrap().merge_attempts,
        0,
        "a fresh merge row has not resolved anything yet"
    );

    // The source line still has a queued row, so the merge must wait even
    // though the default line itself is idle.
    assert_ne!(q.next_queued(), Some(merge));
    q.start(row).unwrap();
    assert_eq!(
        q.next_queued(),
        None,
        "a running row on the source line holds the merge back"
    );
    q.complete(row, "done").unwrap();
    assert_eq!(
        q.next_queued(),
        Some(merge),
        "once the source line is idle the merge row is runnable"
    );

    assert!(q.request_merge(line), "asking twice is one merge row");
    let merge_rows = q
        .view()
        .into_iter()
        .filter(|node| node.merge_of == Some(line))
        .count();
    assert_eq!(merge_rows, 1);

    q.drop_merge(line);
    assert_eq!(q.merge_row_for(line), None);
    assert_eq!(q.next_queued(), None);
}

#[test]
fn given_work_already_queued_on_the_default_line_when_a_merge_is_requested_then_it_queues_behind_it()
 {
    let (q, line, row) = with_linked_line();
    q.start(row).unwrap();
    q.complete(row, "done").unwrap();
    let (queued, _) = q.append("finish the current default-line work first");
    assert!(q.request_merge(line));
    let merge = q.merge_row_for(line).unwrap();

    assert_eq!(
        q.next_queued(),
        Some(queued),
        "the default line runs its existing work before the merge row"
    );
    assert!(
        at(&q, queued) < at(&q, merge),
        "the merge row sits behind the work already on the default line"
    );
    q.start(queued).unwrap();
    q.complete(queued, "done").unwrap();
    assert_eq!(
        q.next_queued(),
        Some(merge),
        "the merge row runs as soon as the default line is free"
    );
}

#[test]
fn given_a_merge_request_when_a_resolve_row_needs_one_more_try_then_the_attempt_count_is_kept() {
    let (q, line, row) = with_linked_line();
    q.start(row).unwrap();
    q.complete(row, "done").unwrap();
    q.request_merge(line);
    let merge = q.merge_row_for(line).unwrap();
    q.retry_merge_row(merge, 2);
    assert_eq!(
        q.get(merge).unwrap().merge_attempts,
        2,
        "the merge row remembers how many resolve rows it opened"
    );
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

#[test]
fn given_a_baseline_when_a_merge_is_requested_then_it_is_refused() {
    let q = Queue::new();
    q.set_default_line("/repo", "/repo", "main", "abc");
    let baseline = q.add_line(
        Line::baseline("tokenizer", "/repo/libs/tokenizer", "main")
            .owned()
            .submodule(),
    );
    assert!(
        !q.request_merge(baseline),
        "a baseline commits directly to its branch and has nothing to merge"
    );
    assert_eq!(q.merge_row_for(baseline), None);
    assert_eq!(q.merge_host_line(baseline), None);
}

#[test]
fn given_a_default_workline_when_it_requests_a_merge_then_the_default_baseline_hosts_it() {
    let q = Queue::new();
    q.set_default_line("/repo", "/repo", "main", "abc");
    let work =
        q.add_line(Line::workline("rust-2", "/repo", "/wt-rust-2", "pearl/rust-2", "abc").owned());
    assert!(q.request_merge(work));
    let merge = q.merge_row_for(work).expect("no merge row was queued");
    assert_eq!(
        q.line_of(merge),
        Some(q.default_line()),
        "a default workline must merge back into the default baseline"
    );
    assert_eq!(q.get(merge).unwrap().title, "Merge pearl/rust-2 into main");
}

#[test]
fn given_worklines_in_two_repositories_when_merges_are_requested_then_each_is_hosted_in_its_own_repository()
 {
    let q = Queue::new();
    q.set_default_line("/repo", "/repo", "main", "abc");
    let sub_baseline = q.add_line(
        Line::baseline("tokenizer", "/repo/libs/tokenizer", "main")
            .owned()
            .submodule(),
    );
    let default_work =
        q.add_line(Line::workline("rust-2", "/repo", "/wt-rust-2", "pearl/rust-2", "abc").owned());
    let sub_work = q.add_line(
        Line::workline(
            "tokenizer-2",
            "/repo/libs/tokenizer",
            "/wt-tokenizer-2",
            "pearl/tokenizer-2",
            "abc",
        )
        .owned()
        .submodule(),
    );

    assert!(q.request_merge(default_work));
    assert!(q.request_merge(sub_work));
    let default_merge = q.merge_row_for(default_work).unwrap();
    let sub_merge = q.merge_row_for(sub_work).unwrap();

    assert_eq!(q.line_of(default_merge), Some(q.default_line()));
    assert_eq!(
        q.line_of(sub_merge),
        Some(sub_baseline),
        "the submodule merge must not be queued on the superproject default line"
    );
    assert_ne!(q.line_of(sub_merge), Some(q.default_line()));
    assert_eq!(
        q.merge_host_line(sub_work),
        Some(sub_baseline),
        "the merge host must be the baseline of the source's own repository"
    );
}

#[test]
fn given_multiple_names_for_one_submodule_repository_when_a_baseline_is_ensured_then_one_baseline_is_reused()
 {
    let q = Queue::new();
    q.set_default_line("/repo", "/repo", "main", "abc");
    let (first, added) = q.ensure_baseline_line("tokenizer", "/repo/libs/tokenizer", "main", true);
    assert!(added);
    let (again, added_again) = q.ensure_baseline_line("tks", "/repo/libs/tokenizer/", "dev", true);
    assert!(
        !added_again,
        "a second baseline was created for the same repository"
    );
    assert_eq!(first, again);

    let line = q.line(first).unwrap();
    assert!(line.is_baseline());
    assert_eq!(
        line.branch, "main",
        "reusing a baseline must not rewrite its branch"
    );
    assert!(line.submodule);
    let baselines = q
        .lines()
        .into_iter()
        .filter(|line| line.is_baseline() && line.repo.contains("tokenizer"))
        .count();
    assert_eq!(baselines, 1);
}

#[test]
fn given_a_workline_whose_merge_settled_done_when_the_view_reads_it_then_the_line_is_merged() {
    let (q, line, row) = with_linked_line();
    q.start(row).unwrap();
    q.complete(row, "done").unwrap();
    assert!(
        !q.merged_line(line),
        "a workline without a merge row is not in the baseline"
    );
    assert!(q.request_merge(line));
    let merge = q.merge_row_for(line).unwrap();
    q.with_view_rows(|view| {
        assert!(
            !view.merged_line(line),
            "a waiting merge row has not landed yet"
        );
    });
    q.start(merge).unwrap();
    q.complete(merge, "merged").unwrap();
    assert!(
        q.merged_line(line),
        "a Done merge row puts the line's commit in the baseline"
    );
    q.with_view_rows(|view| {
        assert!(
            view.merged_line(line),
            "the borrowed view reports the same landing"
        );
    });
}

#[test]
fn given_a_merge_row_stranded_on_a_workline_when_its_baseline_is_ensured_then_the_row_moves_to_the_baseline()
 {
    let q = Queue::new();
    q.set_default_line("/repo", "/repo", "master", "abc");
    let work = q.add_line(
        Line::new(
            "pearl-agent-2",
            "/repo/pearl-agent",
            "/repo/.pearl-line-pearl-agent-2",
            "pearl/pearl-agent-2",
            "abc",
            true,
        )
        .owned()
        .submodule(),
    );
    assert!(q.request_merge(work));
    let merge = q.merge_row_for(work).expect("a merge row was created");
    assert_eq!(
        q.line_of(merge),
        Some(work),
        "without a baseline the workline itself hosts the merge row"
    );

    let (shared, added) = q.ensure_baseline_line("pearl-agent", "/repo/pearl-agent", "main", true);
    assert!(added);
    assert_eq!(
        q.line_of(merge),
        Some(shared),
        "once the baseline exists the merge row belongs to it"
    );
    assert_eq!(
        q.get(merge).unwrap().title,
        "Merge pearl/pearl-agent-2 into main",
        "the merge row is the same row, not a replacement"
    );
}

#[test]
fn given_a_merge_row_stranded_on_a_workline_when_its_baseline_is_added_then_the_row_moves_to_the_baseline()
 {
    let q = Queue::new();
    q.set_default_line("/repo", "/repo", "master", "abc");
    let work = q.add_line(
        Line::new(
            "pearl-agent-2",
            "/repo/pearl-agent",
            "/repo/.pearl-line-pearl-agent-2",
            "pearl/pearl-agent-2",
            "abc",
            true,
        )
        .owned()
        .submodule(),
    );
    assert!(q.request_merge(work));
    let merge = q.merge_row_for(work).expect("a merge row was created");

    let shared = q.add_line(
        Line::new("pearl-agent", "/repo/pearl-agent", "", "main", "abc", false)
            .owned()
            .submodule(),
    );
    assert_eq!(
        q.line_of(merge),
        Some(shared),
        "a baseline added later takes the stranded merge row"
    );
}
