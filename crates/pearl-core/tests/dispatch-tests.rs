//! Stories for line-to-line dispatch and the default baseline's automatic
//! continuation (ping-pong). A fan-out or a one-submodule move records the
//! dispatch batch it belongs to; when every member of a batch has settled, the
//! origin line opens exactly one continuation, even when a member line still
//! carries unrelated work. A submodule-originated batch never starts a round
//! unless it dispatched from that line, and a batch whose members disagree on
//! their origin never continues.

use pearl_core::{Line, NodeId, NodeState, Queue, QueueError};

fn superproject() -> (Queue, NodeId, NodeId, NodeId) {
    let q = Queue::new();
    q.set_default_line("/repo", "/repo", "main", "abc");
    let (tokenizer, _) = q.ensure_baseline_line("tokenizer", "/repo/vendored/tks", "main", true);
    let (parser, _) = q.ensure_baseline_line("parser", "/repo/deps/parser", "main", true);
    let default = q.default_line();
    (q, default, tokenizer, parser)
}

fn settle(q: &Queue, id: NodeId) {
    q.start(id).unwrap();
    q.complete(id, "settled").unwrap();
}

/// A default-baseline row that fanned out onto both submodule baselines.
fn fanned_out() -> (Queue, NodeId, NodeId, NodeId, NodeId, NodeId, NodeId) {
    let (q, default, tokenizer, parser) = superproject();
    let (parent, _) = q.append("sync tokenizer with parser");
    q.start(parent).unwrap();
    q.complete(parent, "split into 2 submodule lines").unwrap();
    let group = NodeId::new();
    let (a, _) = q
        .place_split(group, parent, tokenizer, "sync tokenizer with parser")
        .unwrap();
    let (b, _) = q
        .place_split(group, parent, parser, "sync tokenizer with parser")
        .unwrap();
    (q, default, tokenizer, parser, parent, a, b)
}

#[test]
fn given_a_fan_out_when_one_member_is_still_queued_then_the_default_baseline_waits() {
    let (q, _default, _tokenizer, _parser, _parent, a, b) = fanned_out();
    assert!(
        q.coordinate_dispatches().is_empty(),
        "a continuation opened before the fan-out members ran"
    );

    settle(&q, a);
    assert!(
        q.coordinate_dispatches().is_empty(),
        "a continuation opened while another member was still queued"
    );

    settle(&q, b);
    let opened = q.coordinate_dispatches();
    assert_eq!(opened.len(), 1, "the settled batch owed one continuation");
}

#[test]
fn given_unrelated_work_on_a_member_line_when_the_batch_settled_then_the_continuation_still_opens()
{
    let (q, default, tokenizer, parser, _parent, a, b) = fanned_out();
    settle(&q, a);
    settle(&q, b);
    // A member line can carry work of its own. None of it belongs to this
    // batch, so it must not hold the settled batch's continuation hostage.
    let (queued, _) = q
        .place(
            pearl_core::Request::task("tokenizer work of its own").with_line(tokenizer),
            pearl_core::Position::Last,
        )
        .unwrap();
    let (running, _) = q
        .place(
            pearl_core::Request::task("parser work in flight").with_line(parser),
            pearl_core::Position::Last,
        )
        .unwrap();
    q.start(running).unwrap();

    let opened = q.coordinate_dispatches();
    assert_eq!(
        opened.len(),
        1,
        "unrelated work on a member line held the continuation back"
    );
    let row = q.get(opened[0]).unwrap();
    assert_eq!(row.line, Some(default));
    assert_eq!(q.get(queued).unwrap().state, NodeState::Queued);
    assert_eq!(q.get(running).unwrap().state, NodeState::Running);
}

#[test]
fn given_a_settled_fan_out_when_coordinated_then_one_continuation_lands_on_the_default_baseline() {
    let (q, default, _tokenizer, _parser, parent, a, b) = fanned_out();
    settle(&q, a);
    settle(&q, b);

    let opened = q.coordinate_dispatches();
    assert_eq!(opened.len(), 1);
    let id = opened[0];
    let row = q.get(id).unwrap();
    assert_eq!(
        row.line,
        Some(default),
        "the continuation left the default line"
    );
    assert!(row.dispatch_continuation);
    assert_eq!(row.dispatch_group, q.get(a).unwrap().dispatch_group);
    assert_eq!(row.dispatch_origin, Some(default));
    assert_eq!(row.opened_after, Some(parent));
    let key = format!("dispatch:{}", row.dispatch_group.unwrap());
    assert_eq!(row.key.as_deref(), Some(key.as_str()));
    assert!(
        row.title.contains("tokenizer") && row.title.contains("parser"),
        "the continuation did not say which submodule lines ran: {}",
        row.title
    );
    assert!(
        row.title.contains("next block"),
        "the continuation did not tell the model how another round is asked for: {}",
        row.title
    );
    assert!(q.get(a).unwrap().dispatch_continued);
    assert!(q.get(b).unwrap().dispatch_continued);
}

#[test]
fn given_a_continuation_already_open_when_coordinated_again_then_it_is_not_duplicated() {
    let (q, _default, _tokenizer, _parser, _parent, a, b) = fanned_out();
    settle(&q, a);
    settle(&q, b);
    assert_eq!(q.coordinate_dispatches().len(), 1);
    let before = q.len();
    assert!(
        q.coordinate_dispatches().is_empty(),
        "a second pass opened a duplicate continuation"
    );
    assert_eq!(q.len(), before, "the queue grew on an idempotent pass");
}

#[test]
fn given_a_deleted_continuation_when_coordinated_again_then_the_tombstone_keeps_it_closed() {
    let (q, _default, _tokenizer, _parser, _parent, a, b) = fanned_out();
    settle(&q, a);
    settle(&q, b);
    let continuation = q.coordinate_dispatches()[0];
    q.cancel(continuation).unwrap();
    q.withdraw(continuation).unwrap();

    assert!(
        q.coordinate_dispatches().is_empty(),
        "deleting the continuation made the default baseline open it again"
    );
    assert!(q.get(a).unwrap().dispatch_continued);
    assert!(q.get(b).unwrap().dispatch_continued);
}

#[test]
fn given_a_submodule_origin_batch_when_settled_then_the_submodule_line_continues() {
    let (q, _default, tokenizer, parser) = superproject();
    let (parent, _) = q.append("submodule-side fan-out");
    q.assign_line(parent, tokenizer).unwrap();
    q.start(parent).unwrap();
    q.complete(parent, "split from a submodule").unwrap();
    let group = NodeId::new();
    let (child, _) = q
        .place_split(group, parent, parser, "submodule-side fan-out")
        .unwrap();
    settle(&q, child);

    let opened = q.coordinate_dispatches();
    assert_eq!(
        opened.len(),
        1,
        "a submodule-originated batch was owed its continuation"
    );
    let row = q.get(opened[0]).unwrap();
    assert_eq!(
        row.line,
        Some(tokenizer),
        "the continuation did not land back on the line that dispatched"
    );
    assert_eq!(row.dispatch_origin, Some(tokenizer));
    assert_ne!(row.line, Some(q.default_line()));
}

#[test]
fn given_a_workline_origin_batch_when_settled_then_the_workline_continues() {
    let (q, _default, tokenizer, _parser) = superproject();
    let work = q.add_line(
        Line::workline(
            "default-2",
            "/repo",
            "/repo/.pearl-line-default-2",
            "pearl/default-2",
            "main",
        )
        .owned(),
    );
    let (parent, _) = q
        .place(
            pearl_core::Request::task("fix vendored/tks/src/lib.rs").with_line(work),
            pearl_core::Position::Last,
        )
        .unwrap();
    q.dispatch_to_line(parent, tokenizer, work).unwrap();
    settle(&q, parent);

    let opened = q.coordinate_dispatches();
    assert_eq!(opened.len(), 1, "the workline's batch owed a continuation");
    let row = q.get(opened[0]).unwrap();
    assert_eq!(
        row.line,
        Some(work),
        "the continuation did not land back on the workline that dispatched"
    );
    assert_eq!(row.dispatch_origin, Some(work));
}

#[test]
fn given_a_batch_whose_members_name_two_origins_when_settled_then_it_does_not_continue() {
    let (q, _default, tokenizer, parser) = superproject();
    let work = q.add_line(
        Line::workline(
            "default-3",
            "/repo",
            "/repo/.pearl-line-default-3",
            "pearl/default-3",
            "main",
        )
        .owned(),
    );
    let (parent, _) = q
        .place(
            pearl_core::Request::task("fan out").with_line(work),
            pearl_core::Position::Last,
        )
        .unwrap();
    q.start(parent).unwrap();
    q.complete(parent, "split").unwrap();
    let group = NodeId::new();
    let (a, _) = q
        .place_split_from(group, parent, tokenizer, "fan out", Some(work))
        .unwrap();
    let (b, _) = q
        .place_split_from(group, parent, parser, "fan out", Some(work))
        .unwrap();
    // Forge the second member as if another line had originated it: the
    // coordinator must not pick one origin for the batch (ADR 190, amended).
    let mut snap: serde_json::Value = serde_json::from_str(&q.snapshot()).unwrap();
    let b_text = b.to_string();
    for node in snap["nodes"].as_object_mut().unwrap().values_mut() {
        if node["id"].as_str() == Some(b_text.as_str()) {
            node["dispatch_origin"] = serde_json::Value::String(parser.to_string());
        }
    }
    q.restore(&snap.to_string()).unwrap();
    settle(&q, a);
    settle(&q, b);

    assert!(
        q.coordinate_dispatches().is_empty(),
        "a batch naming two origins continued anyway"
    );
}

#[test]
fn given_a_mixed_origin_batch_when_settled_then_the_default_baseline_does_not_continue() {
    let (q, default, tokenizer, parser) = superproject();
    let (parent, _) = q.append("mixed batch");
    q.start(parent).unwrap();
    q.complete(parent, "split").unwrap();
    let group = NodeId::new();
    let (a, _) = q
        .place_split(group, parent, tokenizer, "mixed batch")
        .unwrap();
    let (b, _) = q.place_split(group, parent, parser, "mixed batch").unwrap();
    // Forge one member as if a submodule had originated it.
    // (Queue exposes no such path; the coordinator must still refuse it.)
    let mut snap: serde_json::Value = serde_json::from_str(&q.snapshot()).unwrap();
    let b_text = b.to_string();
    for node in snap["nodes"].as_object_mut().unwrap().values_mut() {
        if node["id"].as_str() == Some(b_text.as_str()) {
            node["dispatch_origin"] = serde_json::Value::String(tokenizer.to_string());
        }
    }
    q.restore(&snap.to_string()).unwrap();
    settle(&q, a);
    settle(&q, b);

    assert!(
        q.coordinate_dispatches().is_empty(),
        "a batch with a submodule origin continued anyway"
    );
    assert_eq!(q.default_line(), default);
}

#[test]
fn given_a_single_submodule_move_when_it_settles_then_the_default_baseline_continues() {
    let (q, default, tokenizer, _parser) = superproject();
    let (id, _) = q.append("fix vendored/tks/src/lib.rs");
    let group = q.dispatch_to_line(id, tokenizer, default).unwrap();
    assert_eq!(q.line_of(id), Some(tokenizer));
    assert_eq!(q.get(id).unwrap().dispatch_group, Some(group));
    assert_eq!(q.get(id).unwrap().dispatch_origin, Some(default));
    assert_eq!(
        q.get(id).unwrap().dispatch_expected,
        1,
        "a single move did not record its one-member batch"
    );

    settle(&q, id);
    let opened = q.coordinate_dispatches();
    assert_eq!(opened.len(), 1, "the single move owed one continuation");
    let row = q.get(opened[0]).unwrap();
    assert_eq!(row.line, Some(default));
    assert_eq!(row.opened_after, Some(id));
    assert!(row.title.contains("tokenizer"), "{}", row.title);
    assert!(
        row.notices.is_empty(),
        "a healthy single move raised a batch-health alert: {:?}",
        row.notices
    );
}

#[test]
fn given_a_failed_member_when_the_batch_is_settled_then_the_default_baseline_still_reviews_it() {
    let (q, _default, _tokenizer, _parser, _parent, a, b) = fanned_out();
    settle(&q, a);
    q.start(b).unwrap();
    q.fail(b, "boom").unwrap();
    assert_eq!(q.get(b).unwrap().state, NodeState::Failed);

    let opened = q.coordinate_dispatches();
    assert_eq!(
        opened.len(),
        1,
        "a failed submodule row stranded the default line"
    );
}

#[test]
fn given_a_continuation_when_its_context_is_read_then_it_includes_the_submodule_rows() {
    let (q, _default, _tokenizer, _parser, parent, a, b) = fanned_out();
    settle(&q, a);
    settle(&q, b);
    let continuation = q.coordinate_dispatches()[0];

    let allowed = q.context_tasks(continuation);
    assert!(
        allowed.contains(&a.to_string()),
        "the first member was not carried"
    );
    assert!(
        allowed.contains(&b.to_string()),
        "the second member was not carried"
    );
    assert!(
        allowed.contains(&parent.to_string()),
        "the parent was not carried"
    );
    assert!(allowed.contains(&continuation.to_string()));

    let ordinary = q.context_tasks(parent);
    assert!(
        !ordinary.contains(&a.to_string()) && !ordinary.contains(&b.to_string()),
        "an ordinary default-line row read the submodule lines"
    );
}

#[test]
fn given_a_snapshot_before_continuation_when_restored_then_the_round_opens_exactly_once() {
    let (q, _default, _tokenizer, _parser, _parent, a, b) = fanned_out();
    settle(&q, a);
    settle(&q, b);
    let snap = q.snapshot();

    let restored = Queue::new();
    restored.restore(&snap).unwrap();
    assert_eq!(restored.coordinate_dispatches().len(), 1);
    assert!(restored.coordinate_dispatches().is_empty());
}

#[test]
fn given_a_snapshot_after_continuation_when_restored_then_it_is_not_reopened() {
    let (q, _default, _tokenizer, _parser, _parent, a, b) = fanned_out();
    settle(&q, a);
    settle(&q, b);
    assert_eq!(q.coordinate_dispatches().len(), 1);
    let snap = q.snapshot();

    let restored = Queue::new();
    restored.restore(&snap).unwrap();
    let before = restored.len();
    assert!(restored.coordinate_dispatches().is_empty());
    assert_eq!(restored.len(), before);
}

#[test]
fn given_a_chain_that_keeps_asking_when_the_cap_is_reached_then_the_default_baseline_stops() {
    use pearl_core::queue::DISPATCH_ROUNDS;
    let (q, _default, tokenizer, parser, _parent, a, b) = fanned_out();
    settle(&q, a);
    settle(&q, b);

    let mut opened = q.coordinate_dispatches();
    let mut first = None;
    for round in 1..=DISPATCH_ROUNDS {
        assert_eq!(opened.len(), 1, "round {round} owed one continuation");
        let continuation = opened[0];
        assert_eq!(
            q.get(continuation).unwrap().dispatch_round,
            round,
            "the continuation is not counted at its depth"
        );
        first.get_or_insert(continuation);
        // The continuation answers with a next move naming both submodules.
        let (next, _) = q
            .continue_after(continuation, "sync tokenizer with parser")
            .unwrap();
        assert_eq!(
            q.get(next).unwrap().dispatch_round,
            round,
            "the next move left the chain"
        );
        q.start(next).unwrap();
        q.complete(next, "split").unwrap();
        let group = NodeId::new();
        let (x, _) = q
            .place_split(group, next, tokenizer, "sync tokenizer with parser")
            .unwrap();
        let (y, _) = q
            .place_split(group, next, parser, "sync tokenizer with parser")
            .unwrap();
        settle(&q, x);
        settle(&q, y);
        opened = q.coordinate_dispatches();
    }
    assert!(
        opened.is_empty(),
        "the chain kept opening continuations past {DISPATCH_ROUNDS} rounds"
    );
    assert!(first.is_some(), "no continuation opened");
    assert!(
        q.all_nodes().iter().any(|node| node
            .notices
            .iter()
            .any(|said| said.contains("ping-pong stopped"))),
        "the capped chain never said it stopped"
    );
    assert!(
        q.coordinate_dispatches().is_empty(),
        "a second pass reopened the capped chain"
    );
}

fn at(q: &Queue, id: NodeId) -> usize {
    q.view_ids().iter().position(|i| *i == id).unwrap()
}

#[test]
fn given_a_target_line_with_queued_work_when_a_row_is_dispatched_then_it_queues_behind_it() {
    let (q, default, tokenizer, _parser) = superproject();
    let (early, _) = q
        .place(
            pearl_core::Request::task("tokenizer work").with_line(tokenizer),
            pearl_core::Position::Last,
        )
        .unwrap();
    let (row, _) = q.append("sync tokenizer");
    let (later, _) = q.append("default work after it");
    q.dispatch_to_line(row, tokenizer, default).unwrap();
    assert_eq!(q.line_of(row), Some(tokenizer));
    assert!(
        at(&q, early) < at(&q, row),
        "the dispatched row cut in front of the target line's queued work"
    );
    assert_eq!(
        q.next_queued(),
        Some(early),
        "the target line's earlier row runs first"
    );
    assert!(at(&q, row) < at(&q, later) || q.line_of(later) == Some(default));
}

#[test]
fn given_a_target_line_waiting_to_merge_when_a_row_is_dispatched_then_it_queues_behind_the_merge_row()
 {
    let (q, default, _tokenizer, parser) = superproject();
    // A workline in the parser repository asks to merge; its merge row sits on
    // the parser baseline, the line the dispatch targets.
    let work = q.add_line(
        pearl_core::Line::new(
            "parser-2",
            "/repo/deps/parser",
            "/repo/.pearl-line-parser-2",
            "pearl/parser-2",
            "abc",
            true,
        )
        .owned()
        .submodule(),
    );
    assert!(q.request_merge(work));
    let merge = q.merge_row_for(work).expect("no merge row was queued");
    assert_eq!(q.line_of(merge), Some(parser));
    let (row, _) = q.append("sync parser");
    q.dispatch_to_line(row, parser, default).unwrap();
    assert_eq!(q.line_of(row), Some(parser));
    assert!(
        at(&q, merge) < at(&q, row),
        "the dispatched row cut in front of the pending merge row"
    );
}

#[test]
fn given_a_target_line_with_queued_work_when_a_row_is_assigned_then_it_queues_behind_it() {
    let (q, _default, tokenizer, _parser) = superproject();
    let (early, _) = q
        .place(
            pearl_core::Request::task("tokenizer work").with_line(tokenizer),
            pearl_core::Position::Last,
        )
        .unwrap();
    let (row, _) = q.append("moves later");
    q.assign_line(row, tokenizer).unwrap();
    assert_eq!(q.line_of(row), Some(tokenizer));
    assert!(at(&q, early) < at(&q, row));
    assert_eq!(q.next_queued(), Some(early));
}

#[test]
fn given_a_target_line_with_queued_work_when_a_split_child_lands_then_it_queues_behind_it() {
    let (q, _default, tokenizer, _parser) = superproject();
    let (parent, _) = q.append("sync tokenizer");
    let (early, _) = q
        .place(
            pearl_core::Request::task("tokenizer work").with_line(tokenizer),
            pearl_core::Position::Last,
        )
        .unwrap();
    let group = NodeId::new();
    let (child, _) = q
        .place_split(group, parent, tokenizer, "sync tokenizer")
        .unwrap();
    assert_eq!(q.line_of(child), Some(tokenizer));
    assert!(
        at(&q, early) < at(&q, child),
        "the split child cut in front of the target line's queued work"
    );
}

#[test]
fn given_a_split_child_when_its_parent_is_still_queued_then_the_child_is_not_dispatched() {
    let (q, default, tokenizer, _parser) = superproject();
    let (parent, _) = q
        .place(
            pearl_core::Request::task("sync tokenizer").with_line(default),
            pearl_core::Position::Last,
        )
        .unwrap();
    let group = NodeId::new();
    let (child, _) = q
        .place_split(group, parent, tokenizer, "sync tokenizer")
        .unwrap();
    assert_eq!(q.line_of(child), Some(tokenizer));
    assert_eq!(
        q.next_queued(),
        Some(parent),
        "a split child was handed out before its parent started"
    );
    assert_ne!(
        q.next_queued_except(&[Some(default)]),
        Some(child),
        "the split child reached a lane while its parent was still queued"
    );

    q.start(parent).unwrap();
    assert_eq!(
        q.next_queued(),
        Some(child),
        "the split child stayed blocked after its parent started"
    );
}

#[test]
fn given_a_dispatched_row_when_a_dispatch_names_its_own_line_or_the_origin_then_it_is_refused() {
    let (q, default, tokenizer, _parser) = superproject();
    let (row, _) = q.append("sync tokenizer");
    let refused = q.dispatch_to_line(row, tokenizer, default);
    assert!(refused.is_ok(), "a genuine move was refused");
    let again = q.dispatch_to_line(row, tokenizer, default);
    assert!(
        again.is_err(),
        "a row dispatched onto the line it already stands on"
    );
    let (other, _) = q.append("another row");
    assert!(
        q.dispatch_to_line(other, tokenizer, tokenizer).is_err(),
        "a dispatch named its own target the origin"
    );
}

#[test]
fn given_default_line_queued_work_when_a_single_move_settles_then_the_continuation_queues_behind_it()
 {
    let (q, default, tokenizer, _parser) = superproject();
    let (id, _) = q.append("fix vendored/tks/src/lib.rs");
    q.dispatch_to_line(id, tokenizer, default).unwrap();
    let (early, _) = q.append("default work already queued");
    let (later, _) = q.append("default work after it");
    settle(&q, id);

    let opened = q.coordinate_dispatches();
    assert_eq!(opened.len(), 1);
    let at = |target: NodeId| q.view_ids().iter().position(|i| *i == target).unwrap();
    assert_eq!(q.line_of(opened[0]), Some(default));
    assert!(
        at(early) < at(later) && at(later) < at(opened[0]),
        "the continuation cut in front of the default line's queued work"
    );
}

#[test]
fn given_a_child_placed_on_the_parents_own_line_when_it_settles_then_it_starts_no_ping_pong() {
    let (q, default, _tokenizer, parser) = superproject();
    let (parent, _) = q.append("parser work");
    q.assign_line(parent, parser).unwrap();
    let (early, _) = q
        .place(
            pearl_core::Request::task("parser work already queued").with_line(parser),
            pearl_core::Position::Last,
        )
        .unwrap();
    let group = NodeId::new();
    let (child, _) = q.place_split(group, parent, parser, "parser work").unwrap();
    assert_eq!(q.line_of(child), Some(parser));
    assert_eq!(q.get(child).unwrap().dispatch_group, None);
    let at = |target: NodeId| q.view_ids().iter().position(|i| *i == target).unwrap();
    assert!(
        at(early) < at(child),
        "the child cut in front of queued work"
    );
    settle(&q, child);
    assert!(
        q.coordinate_dispatches().is_empty(),
        "a child on its own line's queue started a ping-pong round"
    );
    let _ = default;
}

#[test]
fn given_a_workline_target_when_a_row_is_dispatched_or_fanned_out_then_the_target_is_refused() {
    let (q, default, tokenizer, _parser) = superproject();
    let (row, _) = q.append("sync tokenizer with parser");
    q.start(row).unwrap();
    q.complete(row, "split into 2 submodule lines").unwrap();
    let work = q.add_line(
        Line::workline(
            "tks-2",
            "/repo/vendored/tks",
            "/repo/tks-2",
            "pearl/tks-2",
            "main",
        )
        .owned(),
    );

    let moved = q.dispatch_to_line(row, work, default);
    assert_eq!(moved, Err(QueueError::NotBaseline(work)));
    assert_eq!(
        q.get(row).unwrap().line,
        Some(default),
        "a refused dispatch moved the row onto a workline"
    );

    let group = NodeId::new();
    let split = q.place_split(group, row, work, "sync tokenizer with parser");
    assert!(
        matches!(split, Err(QueueError::NotBaseline(target)) if target == work),
        "a fan-out placed a child on a workline: {split:?}"
    );
    let _ = tokenizer;
}

#[test]
fn given_a_continuation_when_its_context_is_read_then_a_member_line_s_earlier_rows_stay_out() {
    let (q, _default, tokenizer, parser) = superproject();
    // Work that stood on the submodule lines before the batch ran: it is the
    // submodule line's own conversation, not the continuation's.
    let (old_tks, _) = q
        .place(
            pearl_core::Request::task("earlier tokenizer work").with_line(tokenizer),
            pearl_core::Position::Last,
        )
        .unwrap();
    let (old_parser, _) = q
        .place(
            pearl_core::Request::task("earlier parser work").with_line(parser),
            pearl_core::Position::Last,
        )
        .unwrap();
    settle(&q, old_tks);
    settle(&q, old_parser);
    let (parent, _) = q.append("sync tokenizer with parser");
    q.start(parent).unwrap();
    q.complete(parent, "split into 2 submodule lines").unwrap();
    let group = NodeId::new();
    let (a, _) = q
        .place_split(group, parent, tokenizer, "sync tokenizer with parser")
        .unwrap();
    let (b, _) = q
        .place_split(group, parent, parser, "sync tokenizer with parser")
        .unwrap();
    settle(&q, a);
    settle(&q, b);

    let continuation = q.coordinate_dispatches()[0];
    let allowed = q.context_tasks(continuation);
    assert!(
        allowed.contains(&a.to_string()),
        "the first member was not carried"
    );
    assert!(
        allowed.contains(&b.to_string()),
        "the second member was not carried"
    );
    assert!(
        !allowed.contains(&old_tks.to_string()),
        "the tokenizer line's earlier row was carried into the continuation"
    );
    assert!(
        !allowed.contains(&old_parser.to_string()),
        "the parser line's earlier row was carried into the continuation"
    );
}

#[test]
fn given_a_chain_over_its_token_budget_when_coordinated_then_the_continuation_does_not_open() {
    use pearl_core::queue::DISPATCH_CHAIN_UP;
    let (q, _default, _tokenizer, _parser, _parent, a, b) = fanned_out();
    settle(&q, a);
    settle(&q, b);
    // A settled member's bill is what the chain already spent.
    q.charge(
        a,
        pearl_cost::Cost {
            up: DISPATCH_CHAIN_UP as u32,
            ..Default::default()
        },
    );

    assert!(
        q.coordinate_dispatches().is_empty(),
        "a chain over its uplink budget opened one more round"
    );
    assert!(
        q.all_nodes().iter().any(|node| node
            .notices
            .iter()
            .any(|said| said.contains("ping-pong stopped") && said.contains("up tokens"))),
        "the stopped chain never said it hit its budget"
    );
    assert!(q.get(a).unwrap().dispatch_continued);
    assert!(q.get(b).unwrap().dispatch_continued);
    assert!(
        q.coordinate_dispatches().is_empty(),
        "a second pass reopened the over-budget chain"
    );
}

#[test]
fn given_a_chain_within_its_token_budget_when_coordinated_then_the_continuation_still_opens() {
    use pearl_core::queue::DISPATCH_CHAIN_UP;
    let (q, _default, _tokenizer, _parser, _parent, a, b) = fanned_out();
    settle(&q, a);
    settle(&q, b);
    q.charge(
        a,
        pearl_cost::Cost {
            up: (DISPATCH_CHAIN_UP - 1) as u32,
            ..Default::default()
        },
    );

    assert_eq!(
        q.coordinate_dispatches().len(),
        1,
        "a chain under its budget stopped early"
    );
}

#[test]
fn given_a_continuation_when_its_title_is_read_then_it_names_the_line_s_boundary() {
    let (q, _default, _tokenizer, _parser, _parent, a, b) = fanned_out();
    settle(&q, a);
    settle(&q, b);
    let continuation = q.coordinate_dispatches()[0];
    let title = &q.get(continuation).unwrap().title;
    assert!(
        title.contains("do not write inside a submodule"),
        "the continuation did not say a submodule is read-only from its line: {title}"
    );
    assert!(
        title.contains("next block"),
        "the continuation did not say how another round is asked for: {title}"
    );
}

#[test]
fn given_a_healthy_fan_out_when_coordinated_then_no_health_alert_is_recorded() {
    let (q, _default, _tokenizer, _parser, _parent, a, b) = fanned_out();
    let group = q.get(a).unwrap().dispatch_group.unwrap();
    q.set_dispatch_expected(group, 2);
    settle(&q, a);
    settle(&q, b);

    let continuation = q.coordinate_dispatches()[0];
    let row = q.get(continuation).unwrap();
    assert!(!row.title.contains("Batch health"), "{}", row.title);
    assert!(row.notices.is_empty(), "{:?}", row.notices);
}

#[test]
fn given_a_failed_member_when_the_batch_settled_then_the_continuation_reports_it() {
    let (q, _default, _tokenizer, _parser, _parent, a, b) = fanned_out();
    let group = q.get(a).unwrap().dispatch_group.unwrap();
    q.set_dispatch_expected(group, 2);
    settle(&q, a);
    q.start(b).unwrap();
    q.fail(b, "boom").unwrap();

    let continuation = q.coordinate_dispatches()[0];
    let row = q.get(continuation).unwrap();
    assert!(
        row.notices
            .iter()
            .any(|said| said.contains("dispatch batch: 1 done, 1 failed of 2 member(s)")),
        "the failed member was not reported: {:?}",
        row.notices
    );
    assert!(
        row.title.contains("1 failed of 2 member(s)"),
        "the continuation never told the model a member failed: {}",
        row.title
    );
}

#[test]
fn given_a_batch_expecting_more_rows_than_it_placed_when_settled_then_the_gap_is_reported() {
    let (q, _default, _tokenizer, _parser, _parent, a, b) = fanned_out();
    let group = q.get(a).unwrap().dispatch_group.unwrap();
    // Three submodules were named, but only two rows reached the queue: the
    // third placement failed during fan-out.
    q.set_dispatch_expected(group, 3);
    settle(&q, a);
    settle(&q, b);

    let continuation = q.coordinate_dispatches()[0];
    let row = q.get(continuation).unwrap();
    assert!(
        row.notices
            .iter()
            .any(|said| said.contains("dispatch batch: 2 done, 1 missing of 3 member(s)")),
        "the unplaced member vanished silently: {:?}",
        row.notices
    );
    assert!(
        row.title.contains("1 missing of 3 member(s)"),
        "the continuation never told the model a member was missing: {}",
        row.title
    );
}

#[test]
fn given_a_member_deleted_before_coordination_when_the_batch_settled_then_the_gap_is_reported() {
    let (q, _default, _tokenizer, _parser, _parent, a, b) = fanned_out();
    let group = q.get(a).unwrap().dispatch_group.unwrap();
    q.set_dispatch_expected(group, 2);
    settle(&q, a);
    settle(&q, b);
    q.withdraw(b).unwrap();

    let opened = q.coordinate_dispatches();
    assert_eq!(
        opened.len(),
        1,
        "the surviving member did not complete the batch"
    );
    let row = q.get(opened[0]).unwrap();
    assert!(
        row.notices
            .iter()
            .any(|said| said.contains("dispatch batch: 1 done, 1 missing of 2 member(s)")),
        "the deleted member vanished silently: {:?}",
        row.notices
    );
}
