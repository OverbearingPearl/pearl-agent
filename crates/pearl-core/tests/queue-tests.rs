//! Stories for the task queue. Each is a Given-When-Then: a fixture sets the
//! given, one action is the when, and the assertions are the then. The story is
//! the specification; it has to fail without the feature it names.

mod testkit;

use pearl_core::{
    Event, Line, NodeState, Position, Queue, QueueError, Request, RowsShown, Scheduler,
};
use rstest::{fixture, rstest};

/// Given an empty queue.
#[fixture]
fn empty() -> Queue {
    Queue::new()
}

/// Given a queue with one running task.
#[fixture]
fn running() -> (Queue, pearl_core::NodeId) {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    (q, id)
}

#[rstest]
fn given_empty_queue_when_append_then_a_queued_node_appears(empty: Queue) {
    let (id, events) = empty.append("refactor the loop");
    assert_eq!(empty.len(), 1);
    assert_eq!(empty.get(id).unwrap().state, NodeState::Queued);
    assert_eq!(empty.get(id).unwrap().title, "refactor the loop");
    assert!(matches!(events[0], pearl_core::Event::Appended { .. }));
}

#[rstest]
fn given_nothing_typed_when_a_task_is_placed_then_it_is_refused(empty: Queue) {
    let refused = empty.place(Request::task("   "), Position::Last);
    assert!(
        matches!(refused, Err(QueueError::Empty)),
        "an empty task was accepted: {refused:?}"
    );
    assert!(
        empty.view().is_empty(),
        "a row appeared for a task nobody asked for"
    );
}

#[rstest]
fn given_nothing_said_when_a_remark_is_placed_then_it_is_refused(
    running: (Queue, pearl_core::NodeId),
) {
    let (queue, id) = running;
    let refused = queue.place(Request::steering("", id), Position::After);
    assert!(
        matches!(refused, Err(QueueError::Empty)),
        "an empty remark was accepted: {refused:?}"
    );
    assert!(
        queue.get(id).unwrap().steering.is_empty(),
        "an empty remark reached the task"
    );
}

#[rstest]
fn given_running_task_when_steer_then_it_waits_for_the_boundary(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, id) = running;
    let events = q.steer(id, "also handle errors").unwrap();
    assert!(events.is_empty());
    assert_eq!(q.get(id).unwrap().steering.len(), 1);
    assert_eq!(q.get(id).unwrap().state, NodeState::Running);
}

#[rstest]
fn given_pending_steering_when_boundary_then_it_is_injected(running: (Queue, pearl_core::NodeId)) {
    let (mut q, id) = running;
    q.steer(id, "also handle errors").unwrap();
    let scheduler = Scheduler::new();
    let events = scheduler.at_boundary(&mut q, id);
    assert_eq!(events.len(), 1);
    assert!(
        matches!(&events[0], pearl_core::Event::SteeringInjected { text, .. } if text == "also handle errors")
    );
    assert!(q.get(id).unwrap().steering.is_empty());
}

#[rstest]
fn given_paused_task_when_resume_then_dispatchable_with_frame_restored(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, id) = running;
    q.hold(id, "halfway").unwrap();
    let events = q.run(id).unwrap();
    assert_eq!(q.get(id).unwrap().state, NodeState::Queued);
    assert!(q.next_queued().is_some(), "going on left nothing runnable");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, pearl_core::Event::Resumed { .. }))
    );
    assert_eq!(
        q.get(id).unwrap().frame.as_ref().unwrap().progress,
        "halfway"
    );
}
#[rstest]
fn given_running_task_when_ask_then_awaiting_and_answer_resumes(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, id) = running;
    q.ask(id, "which file?").unwrap();
    assert_eq!(q.get(id).unwrap().state, NodeState::AwaitingInput);
    assert_eq!(q.get(id).unwrap().question.as_deref(), Some("which file?"));
    q.answer(id, "src/main.rs").unwrap();
    assert_eq!(q.get(id).unwrap().state, NodeState::Running);
    assert!(q.get(id).unwrap().question.is_none());
    assert_eq!(q.get(id).unwrap().steering.len(), 1);
}
#[rstest]
fn given_failed_task_when_retry_then_back_to_queued(running: (Queue, pearl_core::NodeId)) {
    let (q, id) = running;
    q.fail(id, "boom").unwrap();
    assert_eq!(q.get(id).unwrap().state, NodeState::Failed);
    q.retry(id).unwrap();
    assert_eq!(q.get(id).unwrap().state, NodeState::Queued);
    assert!(q.get(id).unwrap().error.is_none());
}

#[rstest]
fn given_a_failed_task_when_retried_then_the_attempt_advances_and_survives_a_snapshot(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, id) = running;
    q.fail(id, "boom").unwrap();
    assert_eq!(q.get(id).unwrap().attempt, 0);
    q.retry(id).unwrap();
    assert_eq!(q.get(id).unwrap().attempt, 1);
    q.start(id).unwrap();
    q.fail(id, "boom again").unwrap();
    q.retry(id).unwrap();
    assert_eq!(q.get(id).unwrap().attempt, 2);

    let restored = Queue::new();
    restored.restore(&q.snapshot()).unwrap();
    assert_eq!(
        restored.get(id).unwrap().attempt,
        2,
        "a restart forgot which retry attempt the row was on"
    );
}

#[rstest]
fn given_queued_task_when_steer_then_pending_steering_accepted(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, _) = running;
    let (queued, _) = q.append("not started");
    q.steer(queued, "also consider X").unwrap();
    assert_eq!(q.get(queued).unwrap().steering.len(), 1);
}

#[rstest]
fn given_done_task_when_steer_then_rejected(running: (Queue, pearl_core::NodeId)) {
    let (q, id) = running;
    q.complete(id, "finished").unwrap();
    let err = q.steer(id, "too late").unwrap_err();
    assert!(matches!(err, QueueError::WrongState { .. }));
}

#[rstest]
fn given_queue_when_serialized_and_read_back_then_nodes_survive(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, id) = running;
    q.steer(id, "remember this").unwrap();
    let json = serde_json::to_string(&q).unwrap();
    let back: Queue = serde_json::from_str(&json).unwrap();
    assert_eq!(back.len(), q.len());
    assert_eq!(back.get(id).unwrap().steering.len(), 1);
    assert_eq!(back.get(id).unwrap().state, NodeState::Running);
}
#[rstest]
fn given_two_queued_when_dispatch_next_then_first_in_order_runs(mut empty: Queue) {
    let (first, _) = empty.append("first");
    let (second, _) = empty.append("second");
    let scheduler = Scheduler::new();
    let (id, _) = scheduler.dispatch_next(&mut empty).unwrap();
    assert_eq!(id, first);
    assert_eq!(empty.get(first).unwrap().state, NodeState::Running);
    assert_eq!(empty.get(second).unwrap().state, NodeState::Queued);
}
#[rstest]
fn given_queued_task_when_held_then_scheduler_skips_it(empty: Queue) {
    let (a, _) = empty.append("held work");
    let (b, _) = empty.append("ready work");
    empty.hold(a, "").unwrap();
    assert_eq!(empty.next_queued(), Some(b));
    assert_eq!(empty.get(a).unwrap().state, NodeState::Queued);
    assert!(empty.get(a).unwrap().held);
}

#[rstest]
fn given_running_task_when_redirected_then_title_changes_and_work_kept(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, id) = running;
    q.hold(id, "half done").unwrap();
    let events = q.redirect(id, "new objective").unwrap();
    let n = q.get(id).unwrap();
    assert_eq!(n.title, "new objective");
    assert_eq!(n.frame.as_ref().unwrap().progress, "half done");
    assert!(n.steering.iter().any(|s| s.text.contains("new objective")));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Redirected { id: i, .. } if *i == id))
    );
}

#[rstest]
fn given_queued_task_when_redirected_then_it_keeps_its_place_and_is_not_steered(empty: Queue) {
    let (first, _) = empty.append("first");
    let (second, _) = empty.append("second");
    empty.redirect(second, "new words").unwrap();
    let view = empty.view();
    assert_eq!(
        view.iter().map(|n| n.id).collect::<Vec<_>>(),
        vec![first, second]
    );
    let n = empty.get(second).unwrap();
    assert_eq!(n.title, "new words");
    assert!(
        n.steering.is_empty(),
        "a task that has not started has no loop to steer"
    );
}

#[rstest]
fn given_done_task_when_redirected_then_it_is_refused_and_keeps_its_words(empty: Queue) {
    let (id, _) = empty.append("the words");
    empty.start(id).unwrap();
    empty.complete(id, "done").unwrap();
    let err = empty.redirect(id, "other words").unwrap_err();
    assert!(matches!(
        err,
        QueueError::WrongState {
            found: NodeState::Done,
            ..
        }
    ));
    assert_eq!(
        empty.get(id).unwrap().title,
        "the words",
        "a refusal changed the task anyway"
    );
}

#[rstest]
fn given_queue_when_placed_now_then_it_jumps_the_front(empty: Queue) {
    let (_first, _) = empty.append("first");
    let (urgent, _) = empty.place(Request::task("urgent"), Position::Now).unwrap();
    assert_eq!(empty.view().first().unwrap().id, urgent);
    assert_eq!(empty.next_queued(), Some(urgent));
}
#[rstest]
fn given_a_running_task_when_the_environment_says_what_it_did_then_the_line_names_its_round_and_survives_the_answer(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, id) = running;
    q.notice(id, 2, "sandbox: a write was refused").unwrap();
    q.complete(id, "the answer").unwrap();
    let n = q.get(id).unwrap();
    assert_eq!(
        n.notices,
        vec![String::from("round 2: sandbox: a write was refused")],
        "the report lost what happened to the task, or when it happened"
    );
    assert_eq!(
        n.result.as_deref(),
        Some("the answer"),
        "the answer was replaced by the news"
    );
}

#[rstest]
fn given_the_same_news_on_two_rounds_when_the_task_is_read_then_it_is_one_line(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, id) = running;
    q.notice_at(id, "19:03", 2, "sandbox: a write was refused")
        .unwrap();
    q.notice_at(id, "19:09", 7, "sandbox: a write was refused")
        .unwrap();
    assert_eq!(
        q.get(id).unwrap().notices,
        vec![String::from("19:03 round 2: sandbox: a write was refused")],
        "the same refusal was said twice, and the report is read for the one that mattered"
    );
}

#[rstest]
fn given_a_finished_task_when_withdrawn_then_it_leaves_the_list() {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    q.complete(id, "the answer").unwrap();
    q.withdraw(id).unwrap();
    assert_eq!(q.len(), 0, "the finished task is still on the list");
    assert!(q.get(id).is_none());
}

#[rstest]
fn given_a_running_task_when_withdrawn_then_it_is_refused() {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    let refused = q.withdraw(id);
    assert!(refused.is_err(), "a running task was thrown away");
    assert_eq!(q.get(id).unwrap().state, NodeState::Running);
}

#[rstest]
fn given_a_done_task_when_retried_then_it_is_queued_again_with_no_answer() {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    q.complete(id, "the answer").unwrap();
    q.retry(id).unwrap();
    let node = q.get(id).unwrap();
    assert_eq!(node.state, NodeState::Queued);
    assert!(node.result.is_none(), "the old answer is still on the task");
}

#[rstest]
fn given_a_queued_task_when_retried_then_it_is_refused() {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    assert!(q.retry(id).is_err(), "a queued task was retried");
    assert_eq!(q.get(id).unwrap().state, NodeState::Queued);
}
#[rstest]
fn given_a_list_with_work_in_it_when_it_is_snapshotted_and_restored_then_it_comes_back_held() {
    let q = Queue::new();
    let (a, _) = q.append("write the parser");
    let (b, _) = q.append("run the suite");
    q.start(a).unwrap();
    q.complete(a, "the parser is written").unwrap();
    let snapshot = q.snapshot();

    let fresh = Queue::new();
    let held = fresh
        .restore(&snapshot)
        .expect("the snapshot did not read back");

    assert_eq!(fresh.len(), 2, "the list came back short");
    assert_eq!(held, 1, "the count of held tasks is wrong");
    assert_eq!(fresh.get(b).unwrap().state, NodeState::Queued);
    assert!(
        fresh.get(b).unwrap().held,
        "a restored task is ready to run"
    );
    assert!(
        fresh.next_queued().is_none(),
        "a restored task was ready to run"
    );
    assert_eq!(fresh.get(a).unwrap().state, NodeState::Done);
}

#[rstest]
fn given_a_task_still_running_when_it_is_restored_then_it_reads_as_waiting_not_as_working() {
    let q = Queue::new();
    let (a, _) = q.append("write the parser");
    q.start(a).unwrap();
    let snapshot = q.snapshot();

    let fresh = Queue::new();
    fresh.restore(&snapshot).unwrap();

    assert_eq!(fresh.get(a).unwrap().state, NodeState::Paused);
    assert!(fresh.get(a).unwrap().held);
}
#[rstest]
fn given_rows_added_one_after_another_when_the_list_is_read_then_the_order_is_what_was_typed() {
    let queue = Queue::new();
    for title in ["first", "second", "third"] {
        queue.append(title);
    }

    let order: Vec<String> = queue.view().iter().map(|n| n.title.clone()).collect();

    assert_eq!(order, vec!["first", "second", "third"]);
}

/// A round's line reports the round: the model's wait and the tools it asked
/// for are one number, so the lines add up to the clock the human watched.
#[test]
fn given_a_charged_round_when_time_is_added_then_the_line_carries_both() {
    let q = Queue::new();
    let (id, _) = q.append("read the files");
    q.start(id).unwrap();
    q.charge(
        id,
        pearl_cost::Bill::doing(pearl_cost::Cost::round(10, 2, 1500), "bash"),
    );
    q.add_time(id, 2500);

    let bill = q.get(id).unwrap().bills.last().unwrap().clone();
    let said = bill.describe();
    assert!(
        said.contains("4.0s"),
        "the round's wait is not one number: {said}"
    );
    assert_eq!(
        bill.cost.tool_ms, 2500,
        "the time the tools ran was not told apart from the endpoint's wait"
    );
    assert_eq!(
        bill.cost.ms - bill.cost.tool_ms,
        1500,
        "the endpoint's wait cannot be read back off the round's clock"
    );
}

/// The row's last reading is how long the task has been at work. It counts
/// while the task runs, stops while it waits for a human, and stops for good
/// when the task ends.
#[test]
fn given_a_task_at_work_when_it_waits_and_ends_then_the_clock_stops_and_stays() {
    let q = Queue::new();
    let (id, _) = q.append("read the files");
    q.start(id).unwrap();
    assert!(
        q.get(id).unwrap().started.is_some(),
        "the clock did not start"
    );

    q.ask(id, "which file?").unwrap();
    assert!(
        q.get(id).unwrap().started.is_none(),
        "the clock ran while waiting"
    );
    let waited = q.get(id).unwrap().worked_ms();

    q.answer(id, "the first one").unwrap();
    assert!(
        q.get(id).unwrap().started.is_some(),
        "the clock did not resume"
    );

    q.complete(id, "done").unwrap();
    let node = q.get(id).unwrap();
    assert!(node.started.is_none(), "the clock outlived the task");
    assert!(
        node.worked_ms() >= waited,
        "the work before the wait was lost"
    );
}
#[rstest]
fn given_words_a_human_typed_when_the_runner_looks_then_the_row_waits_for_the_word_that_wrote_it() {
    let q = Queue::new();

    let (id, _) = q
        .place_held(Request::task("read the parser"), Position::Last)
        .unwrap();

    let row = q.get(id).unwrap();
    assert_eq!(row.state, NodeState::Queued);
    assert!(
        row.held,
        "a typed row was the runner's: it starts before it can be arranged"
    );
    assert_eq!(
        q.next_queued(),
        None,
        "the runner took a row the human had not let go"
    );

    q.run(id).unwrap();
    assert_eq!(q.next_queued(), Some(id), "␠ did not hand the row on");
}
#[rstest]
fn given_a_row_that_changed_many_paths_when_it_is_snapshotted_then_the_path_list_stays_bounded() {
    let q = Queue::new();
    let (id, _) = q.append("work");
    let paths: Vec<String> = (0..1000).map(|i| format!("src/f{i}.rs")).collect();
    q.changed_to(id, paths.clone()).unwrap();
    let node = q.get(id).unwrap();
    assert_eq!(node.changed, Some(1000), "the true count was lost");
    assert!(
        node.changed_paths.len() < 100,
        "a row kept {} changed paths",
        node.changed_paths.len()
    );
    let snap = q.snapshot();
    assert!(
        snap.len() < 100_000,
        "one queue snapshot was {} bytes",
        snap.len()
    );

    let mut value: serde_json::Value = serde_json::from_str(&snap).unwrap();
    value["nodes"][id.to_string()]["changed_paths"] = serde_json::json!(paths);
    let restored = Queue::new();
    restored.restore(&value.to_string()).unwrap();
    let back = restored.get(id).unwrap();
    assert_eq!(back.changed, Some(1000));
    assert_eq!(back.changed_paths.len(), node.changed_paths.len());
}

#[rstest]
fn given_a_row_that_is_not_there_when_a_row_continues_it_then_it_is_refused_and_the_list_is_untouched(
    empty: Queue,
) {
    let (kept, _) = empty.append("kept");
    let before = empty.view_ids();
    let missing = pearl_core::NodeId::new();
    let refused = empty.continue_after(missing, "continuation");
    assert!(
        matches!(refused, Err(QueueError::Unknown(id)) if id == missing),
        "continuing after an unknown row was accepted: {refused:?}"
    );
    assert_eq!(
        empty.view_ids(),
        before,
        "a refused continuation changed the list"
    );
    assert_eq!(empty.view_ids(), vec![kept]);
}

#[rstest]
fn given_a_commit_row_when_a_row_continues_it_then_it_is_refused_and_the_list_is_untouched() {
    let q = Queue::new();
    let (blocker, _) = q.append("work that left changes");
    let (row, _) = q.append("next row");
    let commit = q
        .resolve_before(row, "Commit the 1 path(s) row left uncommitted: a.txt")
        .unwrap();
    q.commit_of_to(commit, blocker).unwrap();
    let before = q.view_ids();
    let refused = q.continue_after(commit, "continuation");
    assert!(
        matches!(refused, Err(QueueError::CommitRow(id)) if id == commit),
        "continuing a commit row was accepted: {refused:?}"
    );
    assert_eq!(
        q.view_ids(),
        before,
        "a refused continuation changed the list"
    );
}

#[rstest]
fn given_focus_elsewhere_when_a_row_continues_another_then_it_lands_directly_after_that_row() {
    let q = Queue::new();
    let (first, _) = q.append("first");
    let (second, _) = q.append("second");
    let (third, _) = q.append("third");
    q.focus_on(third).unwrap();
    let (next, _) = q.continue_after(first, "continuation").unwrap();
    let ids = q.view_ids();
    let at = ids.iter().position(|id| *id == first).unwrap();
    assert_eq!(ids[at + 1], next, "continuation did not land after its row");
    assert_eq!(ids, vec![first, next, second, third]);
    assert_eq!(q.get(next).unwrap().opened_after, Some(first));
}

#[rstest]
fn given_blank_steering_when_steered_then_it_is_refused_without_touching_the_row(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, id) = running;
    let refused = q.steer(id, "   \n\t");
    assert!(
        matches!(refused, Err(QueueError::Empty)),
        "blank steering was accepted: {refused:?}"
    );
    assert!(
        q.get(id).unwrap().steering.is_empty(),
        "blank steering reached the row"
    );
}

#[rstest]
fn given_blank_redirect_when_a_queued_row_is_rewritten_then_it_keeps_its_words(empty: Queue) {
    let (id, _) = empty.append("the words");
    let refused = empty.redirect(id, "  ");
    assert!(
        matches!(refused, Err(QueueError::Empty)),
        "blank redirect was accepted: {refused:?}"
    );
    assert_eq!(
        empty.get(id).unwrap().title,
        "the words",
        "a refused redirect changed the title"
    );
}

#[rstest]
fn given_blank_answer_when_a_question_is_waiting_then_the_question_still_waits(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, id) = running;
    q.ask(id, "which file?").unwrap();
    let refused = q.answer(id, "\t ");
    assert!(
        matches!(refused, Err(QueueError::Empty)),
        "blank answer was accepted: {refused:?}"
    );
    let node = q.get(id).unwrap();
    assert_eq!(
        node.state,
        NodeState::AwaitingInput,
        "a refused answer resumed the task"
    );
    assert_eq!(
        node.question.as_deref(),
        Some("which file?"),
        "a refused answer dropped the question"
    );
    assert!(
        node.steering.is_empty(),
        "a refused answer reached steering"
    );
}

#[rstest]
fn given_a_cancelled_held_row_when_retried_then_it_is_dispatchable_again() {
    let q = Queue::new();
    let (id, _) = q
        .place_held(Request::task("the held work"), Position::Last)
        .unwrap();
    q.cancel(id).unwrap();
    q.retry(id).unwrap();
    let node = q.get(id).unwrap();
    assert_eq!(node.state, NodeState::Queued);
    assert!(
        !node.held,
        "a retried row stayed held and the scheduler skipped it"
    );
    assert_eq!(q.next_queued(), Some(id));
}

#[rstest]
fn given_a_cancelled_paused_row_when_retried_then_stale_run_state_is_cleared() {
    let q = Queue::new();
    let (id, _) = q.append("the work");
    q.start(id).unwrap();
    q.note(id, "old activity").unwrap();
    q.hold(id, "halfway").unwrap();
    q.leave(id, "old handover").unwrap();
    q.commits_to(id, Some(3)).unwrap();
    q.cancel(id).unwrap();
    q.retry(id).unwrap();
    let node = q.get(id).unwrap();
    assert!(node.frame.is_none(), "a retried row kept its old frame");
    assert!(
        node.activity.is_none(),
        "a retried row kept its old activity"
    );
    assert!(
        node.handover.is_none(),
        "a retried row kept its old handover"
    );
    assert!(
        node.commits.is_none(),
        "a retried row kept the commit count of the run before it"
    );
}

#[rstest]
fn given_a_cancelled_waiting_row_when_retried_then_the_old_question_is_gone() {
    let q = Queue::new();
    let (id, _) = q.append("the work");
    q.start(id).unwrap();
    q.ask(id, "which file?").unwrap();
    q.cancel(id).unwrap();
    q.retry(id).unwrap();
    assert!(
        q.get(id).unwrap().question.is_none(),
        "a retried row kept the old question"
    );
}

#[rstest]
fn given_a_cancelled_queued_row_with_steering_when_retried_then_old_steering_is_gone() {
    let q = Queue::new();
    let (id, _) = q.append("the work");
    q.steer(id, "old direction").unwrap();
    q.cancel(id).unwrap();
    q.retry(id).unwrap();
    assert!(
        q.get(id).unwrap().steering.is_empty(),
        "a retried row replayed steering that belonged to the cancelled run"
    );
}

#[rstest]
fn given_rows_grouped_by_line_when_the_focused_row_is_withdrawn_then_focus_takes_the_next_displayed_row()
 {
    let q = Queue::new();
    let default = q.default_line();
    let other = q.add_line(Line::new(
        "other",
        "/r",
        "/r-other",
        "pearl/other",
        "",
        true,
    ));
    let (first, _) = q
        .place(Request::task("first").with_line(default), Position::Last)
        .unwrap();
    let (third, _) = q
        .place(Request::task("other work").with_line(other), Position::Last)
        .unwrap();
    let (second, _) = q
        .place(Request::task("second").with_line(default), Position::Last)
        .unwrap();
    for row in [first, third, second] {
        q.start(row).unwrap();
        q.complete(row, "done").unwrap();
    }
    q.focus_on(first).unwrap();
    q.withdraw(first).unwrap();
    assert_eq!(
        q.focus(),
        Some(second),
        "the cursor jumped to a raw-order row outside the displayed group instead of the next shown row"
    );
    assert!(q.shows(third), "a row on another line disappeared");
}

#[rstest]
fn given_a_focused_settled_row_when_withdrawn_then_focus_stays_on_the_same_line() {
    let q = Queue::new();
    let default = q.default_line();
    let other = q.add_line(Line::new(
        "other",
        "/r",
        "/r-other",
        "pearl/other",
        "",
        true,
    ));
    let (a, _) = q
        .place(Request::task("a").with_line(default), Position::Last)
        .unwrap();
    let (b, _) = q
        .place(Request::task("b").with_line(default), Position::Last)
        .unwrap();
    let (c, _) = q
        .place(Request::task("c").with_line(other), Position::Last)
        .unwrap();
    let (d, _) = q
        .place(Request::task("d").with_line(other), Position::Last)
        .unwrap();
    for row in [a, b, c, d] {
        q.start(row).unwrap();
        q.complete(row, "done").unwrap();
    }

    q.focus_on(a).unwrap();
    q.withdraw(a).unwrap();
    assert_eq!(
        q.focus(),
        Some(b),
        "dropping a row took the cursor off the next row of its line"
    );

    // `b` is the last row on the default line, but `c` follows it in display
    // order. Dropping `b` must move to the line header, not onto `c`.
    q.focus_on(b).unwrap();
    q.withdraw(b).unwrap();
    assert_eq!(q.focus(), None, "the cursor jumped to another line");
    assert_eq!(
        q.focus_line(),
        Some(default),
        "emptying a line did not leave the cursor on its header"
    );

    q.focus_on(c).unwrap();
    q.withdraw(c).unwrap();
    assert_eq!(
        q.focus(),
        Some(d),
        "dropping a row did not prefer the next row on its own line"
    );

    q.focus_on(d).unwrap();
    q.withdraw(d).unwrap();
    assert_eq!(q.focus(), None);
    assert_eq!(
        q.focus_line(),
        Some(other),
        "the emptied line's header did not take the cursor"
    );
}

#[rstest]
fn given_an_established_default_line_when_it_is_read_then_the_revision_does_not_move() {
    let q = testkit::seeded("/r", "main");
    let before = q.revision();
    for _ in 0..3 {
        let _ = q.default_line();
    }
    assert_eq!(
        q.revision(),
        before,
        "reading the default line invalidated every cached view"
    );
}

#[rstest]
fn given_the_focused_row_when_it_is_focused_again_then_the_revision_does_not_move() {
    let q = Queue::new();
    let (id, _) = q.append("work");
    assert_eq!(q.focus(), Some(id));
    let before = q.revision();
    q.focus_on(id).unwrap();
    assert_eq!(
        q.revision(),
        before,
        "refocusing the same row invalidated every cached view"
    );
}

#[rstest]
fn given_a_single_row_when_focus_steps_past_the_end_then_the_revision_does_not_move() {
    let mut q = Queue::new();
    let (id, _) = q.append("work");
    let before = q.revision();
    assert_eq!(q.focus_step(1), Some(id));
    assert_eq!(
        q.revision(),
        before,
        "a clamped focus step invalidated every cached view"
    );
}

#[rstest]
fn given_a_refused_picture_attach_when_nothing_changes_then_the_revision_does_not_move() {
    let q = Queue::new();
    let (id, _) = q.append("work");
    let too_many: Vec<_> = (0..=pearl_image::MAX_PER_ROW)
        .map(|n| {
            pearl_image::ImageRef::new(format!("p{n}"), format!("/tmp/p{n}.png"), b"bytes").unwrap()
        })
        .collect();
    let before = q.revision();
    assert!(matches!(
        q.attach_images(id, too_many),
        Err(QueueError::TooManyImages)
    ));
    assert_eq!(
        q.revision(),
        before,
        "a refused attach invalidated every cached view"
    );
}

#[rstest]
fn given_no_matching_picture_when_it_is_detached_then_the_revision_does_not_move() {
    let q = Queue::new();
    let (id, _) = q.append("work");
    let image = pearl_image::ImageRef::new("p0", "/tmp/p0.png", b"bytes").unwrap();
    q.attach_images(id, vec![image]).unwrap();
    let before = q.revision();
    assert!(q.detach_image(id, "missing").is_err());
    assert_eq!(
        q.revision(),
        before,
        "a refused detach invalidated every cached view"
    );
}

#[rstest]
fn given_a_row_already_on_a_line_when_it_is_assigned_there_again_then_the_revision_does_not_move() {
    let q = Queue::new();
    let (id, _) = q.append("work");
    let line = q.default_line();
    let before = q.revision();
    q.assign_line(id, line).unwrap();
    assert_eq!(
        q.revision(),
        before,
        "moving a row to its own line invalidated every cached view"
    );
}

#[rstest]
fn given_the_same_default_line_values_when_they_are_set_again_then_the_revision_does_not_move() {
    let q = testkit::seeded("/work/rust", "main");
    let before = q.revision();
    q.set_default_line("/work/rust", "/work/rust", "main", "abc");
    assert_eq!(
        q.revision(),
        before,
        "setting the same default line invalidated every cached view"
    );
    assert_eq!(q.lines().len(), 1, "the default line was duplicated");
}

#[rstest]
fn given_a_bound_line_when_the_same_worktree_is_bound_again_then_the_revision_does_not_move() {
    let q = testkit::seeded("/work/rust", "main");
    let (id, _, created) = q.ensure_pending_line("tokenizer", "/work/rust/vendored/tks");
    assert!(created);
    q.bind_line(
        id,
        "/work/rust/vendored/tks",
        "/wt/tks",
        "pearl/tokenizer",
        "abc",
        true,
    )
    .unwrap();
    let before = q.revision();
    q.bind_line(
        id,
        "/work/rust/vendored/tks",
        "/wt/tks",
        "pearl/tokenizer",
        "abc",
        true,
    )
    .unwrap();
    assert_eq!(
        q.revision(),
        before,
        "binding the same worktree invalidated every cached view"
    );
}

#[rstest]
fn given_a_planned_line_when_it_is_bound_or_materialized_then_the_plan_flag_clears() {
    let q = testkit::seeded("/work/rust", "main");
    let planned = q.add_line(
        Line::workline(
            "rust-2",
            "/work/rust",
            "/work/rust-2",
            "pearl/rust-2",
            "main",
        )
        .owned()
        .planned(),
    );
    assert!(
        q.line(planned).expect("planned line").planned,
        "the builder did not set the plan flag"
    );
    assert!(
        q.empty_lines().iter().any(|line| line.id == planned),
        "a planned line must still be visible to cleanup"
    );
    q.bind_line(
        planned,
        "/work/rust",
        "/work/rust-2",
        "pearl/rust-2",
        "main",
        true,
    )
    .unwrap();
    assert!(
        !q.line(planned).expect("bound line").planned,
        "binding a planned line did not materialize it"
    );

    let planned_again = q.add_line(
        Line::workline(
            "rust-3",
            "/work/rust",
            "/work/rust-3",
            "pearl/rust-3",
            "main",
        )
        .owned()
        .planned(),
    );
    assert!(
        q.mark_line_materialized(planned_again),
        "marking a planned line materialized reported no change"
    );
    assert!(
        !q.line(planned_again).expect("materialized line").planned,
        "the materialized line kept its plan flag"
    );
    assert!(
        !q.mark_line_materialized(planned_again),
        "an already materialized line reported a change"
    );
}

#[rstest]
fn given_an_identical_line_when_it_is_added_again_then_the_revision_does_not_move() {
    let q = Queue::new();
    let line = Line::new("temp", "/work/temp", "", "pearl/temp", "abc", false);
    q.add_line(line.clone());
    let before = q.revision();
    q.add_line(line);
    assert_eq!(
        q.revision(),
        before,
        "re-adding the same line invalidated every cached view"
    );
}

#[rstest]
fn given_an_empty_picture_attach_when_nothing_is_added_then_the_revision_does_not_move() {
    let q = Queue::new();
    let (id, _) = q.append("work");
    let before = q.revision();
    q.attach_images(id, Vec::new()).unwrap();
    assert_eq!(
        q.revision(),
        before,
        "attaching zero pictures invalidated every cached view"
    );
    assert!(
        q.attach_images(pearl_core::NodeId::new(), Vec::new())
            .is_err(),
        "an unknown row was accepted when no picture was added"
    );
}

#[rstest]
fn given_the_same_changed_paths_when_they_are_recorded_again_then_the_revision_does_not_move() {
    let q = Queue::new();
    let (id, _) = q.append("work");
    q.changed_to(id, vec!["src/a.rs".into(), "src/b.rs".into()])
        .unwrap();
    let before = q.revision();
    q.changed_to(
        id,
        vec!["src/b.rs".into(), "src/a.rs".into(), "src/a.rs".into()],
    )
    .unwrap();
    assert_eq!(
        q.revision(),
        before,
        "recording the same changed paths invalidated every cached view"
    );
}

#[rstest]
fn given_the_same_commit_count_when_it_is_recorded_again_then_the_revision_does_not_move() {
    let q = Queue::new();
    let (id, _) = q.append("work");
    q.commits_to(id, Some(2)).unwrap();
    let before = q.revision();
    q.commits_to(id, Some(2)).unwrap();
    assert_eq!(
        q.revision(),
        before,
        "recording the same commit count invalidated every cached view"
    );
}

#[rstest]
fn given_a_row_without_a_bill_when_time_is_added_then_the_revision_does_not_move() {
    let q = Queue::new();
    let (id, _) = q.append("work");
    let before = q.revision();
    q.add_time(id, 500);
    q.add_time(pearl_core::NodeId::new(), 500);
    assert_eq!(
        q.revision(),
        before,
        "adding time that could not be recorded invalidated every cached view"
    );
}

#[rstest]
fn given_two_lines_asking_when_the_question_is_offered_then_it_follows_the_displayed_order() {
    let q = Queue::new();
    let default = q.default_line();
    let other = q.add_line(Line::new(
        "other",
        "/r",
        "/r-other",
        "pearl/other",
        "",
        true,
    ));
    let (other_row, _) = q
        .place(Request::task("other work").with_line(other), Position::Last)
        .unwrap();
    let (default_row, _) = q
        .place(
            Request::task("default work").with_line(default),
            Position::Last,
        )
        .unwrap();
    for (id, question) in [(other_row, "other?"), (default_row, "default?")] {
        q.start(id).unwrap();
        q.ask(id, question).unwrap();
    }
    assert_eq!(
        q.awaiting_question(&[]),
        Some((default_row, String::from("default?"))),
        "the default line is shown first, so its question is offered first"
    );
    assert_eq!(
        q.awaiting_question(&[default_row]),
        Some((other_row, String::from("other?"))),
        "declining the first question did not offer the next awaiting row"
    );
    assert_eq!(
        q.awaiting_question(&[default_row, other_row]),
        None,
        "a declined question was offered again"
    );
}

#[rstest]
fn given_a_pending_line_for_a_repo_spelled_with_a_trailing_slash_when_it_is_ensured_again_then_it_is_reused()
 {
    let tmp = tempfile::tempdir().unwrap();
    let repo = std::fs::canonicalize(tmp.path()).unwrap();
    let q = testkit::seeded("/work/rust", "main");
    let (id, _, created) = q.ensure_pending_line("tokenizer", &format!("{}/", repo.display()));
    assert!(created);
    let lines_before = q.lines().len();
    let revision_before = q.revision();
    let (again, _, created) = q.ensure_pending_line("tokenizer", &repo.to_string_lossy());
    assert!(!created, "a trailing slash made the same repo look new");
    assert_eq!(again, id);
    assert_eq!(q.lines().len(), lines_before, "a second line was created");
    assert_eq!(
        q.revision(),
        revision_before,
        "matching the same repo invalidated every cached view"
    );
}

#[rstest]
fn reading_a_line_or_a_task_does_not_invalidate_cached_views() {
    let q = Queue::new();
    let default = q.default_line();
    let (id, _) = q.append("work");
    let before = q.revision();

    assert!(q.has_line(default), "the default line was not found");
    assert!(
        !q.has_line(pearl_core::NodeId::new()),
        "an unplaced id read as a line"
    );
    assert_eq!(
        q.with_task(id, |node| node.map(|n| n.state)),
        Some(NodeState::Queued)
    );
    assert!(
        q.with_task(pearl_core::NodeId::new(), |node| node.is_none()),
        "a missing task read as present"
    );
    assert_eq!(
        q.revision(),
        before,
        "reading a line or a task invalidated every cached view"
    );
}

#[rstest]
fn reading_the_default_line_without_creating_one_does_not_move_the_revision() {
    let q = Queue::new();
    let before = q.revision();
    assert_eq!(
        q.default_line_if_any(),
        None,
        "an empty queue named a default line"
    );
    assert_eq!(q.line_count(), 0, "reading invented a line");
    assert_eq!(
        q.revision(),
        before,
        "reading the default line invalidated every cached view"
    );

    q.set_default_line("/work/rust", "/work/rust", "main", "abc");
    let default = q.lines()[0].id;
    let before = q.revision();
    assert_eq!(q.default_line_if_any(), Some(default));
    assert_eq!(
        q.revision(),
        before,
        "reading an established default line invalidated every cached view"
    );
}

fn owned_work_line(q: &Queue, name: &str) -> pearl_core::NodeId {
    q.set_default_line("/work/rust", "/work/rust", "main", "abc");
    q.add_line(
        Line::new(
            name,
            "/work/rust",
            format!("/work/rust-{name}"),
            format!("pearl/{name}"),
            "abc",
            true,
        )
        .owned(),
    )
}

#[rstest]
fn given_an_owned_line_with_a_settled_row_when_reclaimed_then_the_line_stays() {
    let q = Queue::new();
    let line = owned_work_line(&q, "temp");
    let (row, _) = q
        .place(Request::task("work").with_line(line), Position::Last)
        .unwrap();
    assert!(
        q.reclaimable_line(line).is_none(),
        "a queued row did not keep its line alive"
    );
    q.start(row).unwrap();
    assert!(
        q.reclaimable_line(line).is_none(),
        "a running row did not keep its line alive"
    );
    q.complete(row, "done").unwrap();

    let before = q.revision();
    assert!(
        q.reclaimable_line(line).is_none(),
        "a line holding a settled row was reclaimable, losing its context"
    );
    assert_eq!(
        q.revision(),
        before,
        "checking reclamation mutated the queue"
    );
    assert!(
        q.reclaim_line(line).is_none(),
        "reclaim_line dropped a line that still holds a row"
    );
    assert!(q.has_line(line), "the line holding a row was removed");
    assert_eq!(q.line_of(row), Some(line));
}

#[rstest]
fn given_an_owned_line_with_no_row_when_reclaimed_then_history_moves_to_default() {
    let q = Queue::new();
    let default = q.default_line();
    let line = owned_work_line(&q, "temp");
    assert!(
        q.reclaimable_line(line).is_some(),
        "an owned line with no row at all should be reclaimable"
    );
    let removed = q.reclaim_line(line).expect("reclaim should succeed");
    assert_eq!(removed.id, line);
    assert!(!q.has_line(line), "reclaim left the line in the queue");
    assert_eq!(
        q.lines().first().map(|held| held.id),
        Some(default),
        "the default line is no longer first"
    );
}

#[rstest]
fn given_an_empty_submodule_baseline_when_reclaimed_or_pruned_then_it_stays() {
    let q = testkit::seeded("/work/rust", "main");
    let baseline = q.ensure_pending_line("sub", "/work/rust/sub").0;
    assert!(
        q.prune_pending_line(baseline).is_none(),
        "an empty submodule baseline was pruned"
    );
    assert!(
        q.reclaimable_line(baseline).is_none(),
        "a submodule baseline was reclaimable"
    );
    // A submodule *workline* is transient: once its rows are gone and no
    // merge waits, it is reclaimable, and the baseline is what remains.
    let workline = q.add_line(
        Line::workline(
            "sub-linked",
            "/work/rust/sub",
            "/work/rust-sub-work",
            "pearl/sub-linked",
            "abc",
        )
        .owned()
        .submodule(),
    );
    assert!(
        q.reclaimable_line(workline).is_some(),
        "an emptied owned submodule workline should be reclaimable"
    );
    assert!(q.has_line(baseline));
}

#[rstest]
fn reclamation_refuses_manual_busy_unbound_and_merging_lines() {
    let q = testkit::seeded("/work/rust", "main");

    let manual = q.add_line(Line::new(
        "manual",
        "/work/rust",
        "/work/manual",
        "pearl/manual",
        "abc",
        true,
    ));
    let (row, _) = q
        .place(
            Request::task("manual work").with_line(manual),
            Position::Last,
        )
        .unwrap();
    q.start(row).unwrap();
    q.complete(row, "done").unwrap();
    assert!(
        q.reclaimable_line(manual).is_none(),
        "a manually created line became reclaimable after settling"
    );

    // A worktree path is what makes a line a workline; the legacy `linked`
    // flag is descriptive and must not veto reclamation.
    let unlinked_flag = q.add_line(
        Line::new(
            "unlinked-flag",
            "/work/rust",
            "/work/unlinked",
            "pearl/unlinked",
            "abc",
            false,
        )
        .owned(),
    );
    assert!(
        q.reclaimable_line(unlinked_flag).is_some(),
        "the legacy linked flag overrode worktree presence"
    );

    let baseline =
        q.add_line(Line::new("baseline", "/work/rust", "", "pearl/baseline", "abc", true).owned());
    assert!(
        q.reclaimable_line(baseline).is_none(),
        "a worktree-free baseline was treated as a reclaimable worktree"
    );

    let branchless = q.add_line(
        Line::new(
            "branchless",
            "/work/rust",
            "/work/branchless",
            "",
            "abc",
            true,
        )
        .owned(),
    );
    assert!(
        q.reclaimable_line(branchless).is_none(),
        "a line without a branch was reclaimable"
    );

    let held = owned_work_line(&q, "held");
    let _ = q
        .place_held(Request::task("held work").with_line(held), Position::Last)
        .unwrap();
    assert!(
        q.reclaimable_line(held).is_none(),
        "a held row did not keep its line alive"
    );

    let merging = owned_work_line(&q, "merging");
    assert!(q.request_merge(merging));
    assert!(
        q.reclaimable_line(merging).is_none(),
        "a pending merge did not keep its line alive"
    );
    assert!(
        q.reclaim_line(merging).is_none(),
        "reclaim_line crossed a pending merge"
    );
    assert!(q.has_line(merging));
    q.drop_merge(merging);
    assert!(
        q.reclaimable_line(merging).is_some(),
        "an empty owned line stayed blocked after its merge request was dropped"
    );
}

#[rstest]
fn line_ownership_survives_serialization_and_old_snapshots_stay_manual() {
    let q = Queue::new();
    let line = owned_work_line(&q, "temp");
    let json = serde_json::to_string(&q).unwrap();
    let back: Queue = serde_json::from_str(&json).unwrap();
    assert!(
        back.line(line).expect("line after roundtrip").owned,
        "owned flag was lost on serialization"
    );
    assert!(back.reclaimable_line(line).is_some());

    let mut legacy: serde_json::Value = serde_json::from_str(&json).unwrap();
    for row in legacy["lines"].as_array_mut().expect("lines array") {
        row.as_object_mut().expect("line object").remove("owned");
    }
    let old: Queue = serde_json::from_str(&legacy.to_string()).unwrap();
    assert!(
        !old.line(line).expect("line after legacy load").owned,
        "a snapshot without the owned field claimed ownership"
    );
    assert!(
        old.reclaimable_line(line).is_none(),
        "a legacy snapshot let Pearl reclaim a manual line"
    );
}

#[rstest]
fn pending_auto_lines_are_pruned_only_when_unused_and_unbound() {
    let q = testkit::seeded("/work/rust", "main");

    // An owned workline that was planned but never materialized on disk can
    // be forgotten safely.
    let stale = q.add_line(
        Line::workline(
            "stale",
            "/work/rust/gone",
            "/work/rust-gone-stale",
            "pearl/stale",
            "",
        )
        .owned(),
    );
    let manual = q.add_line(Line::new(
        "manual",
        "/work/rust/gone",
        "",
        "pearl/manual",
        "",
        false,
    ));
    let scratch = tempfile::TempDir::new().unwrap();
    let materialized = scratch.path().join("bound-worktree");
    std::fs::create_dir_all(&materialized).unwrap();
    let bound = q.add_line(
        Line::workline(
            "bound",
            "/work/rust/gone",
            materialized.to_string_lossy(),
            "pearl/bound",
            "abc",
        )
        .owned(),
    );
    let used = q.add_line(
        Line::workline(
            "used",
            "/work/rust/gone",
            "/work/rust-gone-used",
            "pearl/used",
            "",
        )
        .owned(),
    );
    let (row, _) = q
        .place(Request::task("keep me").with_line(used), Position::Last)
        .unwrap();
    q.start(row).unwrap();
    q.complete(row, "done").unwrap();
    let merging = q.add_line(
        Line::workline(
            "merging",
            "/work/rust/gone",
            "/work/rust-gone-merging",
            "pearl/merging",
            "",
        )
        .owned(),
    );
    assert!(q.request_merge(merging));

    assert!(
        q.prune_pending_line(stale).is_some(),
        "an unused stale pending workline was not pruned"
    );
    assert!(!q.has_line(stale));
    assert!(
        q.prune_pending_line(manual).is_none(),
        "a manual baseline was pruned"
    );
    assert!(
        q.prune_pending_line(bound).is_none(),
        "a materialized worktree line was pruned"
    );
    assert!(
        q.prune_pending_line(used).is_none(),
        "a line carrying a row was pruned"
    );
    assert!(
        q.prune_pending_line(merging).is_none(),
        "a line waiting to merge was pruned"
    );
}

#[rstest]
fn given_a_running_row_when_report_only_fields_are_written_then_the_row_cache_stays_valid() {
    let q = Queue::new();
    let (id, _) = q.append("work");
    q.start(id).unwrap();
    let list_before = q.list_revision();
    let revision_before = q.revision();
    let node_before = q.get(id).unwrap();
    let image = pearl_image::ImageRef::new("p0", "/tmp/p0.png", b"bytes").unwrap();

    q.note(id, "reading").unwrap();
    q.thought(id, "thinking").unwrap();
    q.notice(id, 0, "noted").unwrap();
    q.round_began(id, std::time::Instant::now());
    q.leave(id, "handing over").unwrap();
    q.attach_images(id, vec![image]).unwrap();

    assert_eq!(
        q.list_revision(),
        list_before,
        "a report-only write invalidated the list's row cache"
    );
    assert_ne!(
        q.revision(),
        revision_before,
        "a report-only write failed to wake the event loop"
    );
    let node_after = q.get(id).unwrap();
    assert_ne!(
        node_after.report_version, node_before.report_version,
        "the report cache marker did not move"
    );
    assert_eq!(
        node_after.list_version, node_before.list_version,
        "the row cache marker moved for a report-only write"
    );
}

#[rstest]
fn given_a_running_row_when_transient_fields_are_written_then_the_state_revision_stays_put(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, id) = running;
    let state_before = q.state_revision();
    let revision_before = q.revision();

    q.note(id, "reading").unwrap();
    q.thought(id, "thinking").unwrap();
    q.round_began(id, std::time::Instant::now());
    q.round_first_token(id, std::time::Instant::now());
    q.set_round_worked(id, std::time::Duration::from_millis(500));
    q.set_round_first(id, std::time::Duration::from_millis(200));
    q.set_worked(id, std::time::Duration::from_millis(1_500));
    q.charge(id, pearl_cost::Cost::round(900, 40, 300));

    assert_eq!(
        q.state_revision(),
        state_before,
        "a transient write forced the journal watcher to serialize the list"
    );
    assert_ne!(
        q.revision(),
        revision_before,
        "a transient write failed to wake the event loop"
    );

    let state_before = q.state_revision();
    let revision_before = q.revision();
    q.mark_round(id, pearl_cost::RoundOutcome::Exit(1));
    q.add_time(id, 25);

    assert_eq!(
        q.state_revision(),
        state_before,
        "a bill's transient fields forced the journal watcher to serialize the list"
    );
    assert_ne!(
        q.revision(),
        revision_before,
        "a bill's transient fields failed to wake the event loop"
    );
}

#[rstest]
fn given_a_serialized_field_when_it_is_written_then_the_state_revision_moves(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, id) = running;
    macro_rules! moves_state {
        ($label:literal, $body:expr) => {{
            let before = q.state_revision();
            $body;
            assert_ne!(
                q.state_revision(),
                before,
                "{} did not move the serialized state revision",
                $label
            );
        }};
    }

    moves_state!("notice", q.notice(id, 1, "noted").unwrap());
    moves_state!("leave", q.leave(id, "handing over").unwrap());
    moves_state!(
        "changed paths",
        q.changed_to(id, vec![String::from("src/lib.rs")]).unwrap()
    );
    moves_state!("commits", q.commits_to(id, Some(1)).unwrap());
    moves_state!(
        "image attach",
        q.attach_images(
            id,
            vec![pearl_image::ImageRef::new("p0", "/tmp/p0.png", b"bytes").unwrap()]
        )
        .unwrap()
    );
    moves_state!("image detach", q.detach_image(id, "p0").unwrap());

    let (other, _) = q.append("another row");
    moves_state!("cursor move", q.focus_on(other).unwrap());
    q.start(other).unwrap();
    q.complete(other, "done").unwrap();
    moves_state!("row withdraw", q.withdraw(other).unwrap());
}

#[rstest]
fn given_a_running_row_when_a_visible_field_is_written_then_the_list_revision_moves() {
    let q = Queue::new();
    let (id, _) = q.append("work");
    q.start(id).unwrap();
    let mut before = q.list_revision();

    q.set_worked(id, std::time::Duration::from_millis(1_500));
    assert_ne!(
        q.list_revision(),
        before,
        "the running clock is drawn on the row"
    );
    before = q.list_revision();

    q.changed_to(id, vec![String::from("src/lib.rs")]).unwrap();
    assert_ne!(
        q.list_revision(),
        before,
        "changed files are drawn on the row"
    );
    before = q.list_revision();

    q.commits_to(id, Some(1)).unwrap();
    assert_ne!(
        q.list_revision(),
        before,
        "the commit count is drawn on the row"
    );
    before = q.list_revision();

    q.charge(id, pearl_cost::Cost::round(900, 40, 300));
    assert_ne!(
        q.list_revision(),
        before,
        "a billed round changes the cost reading"
    );
}

#[rstest]
fn given_a_running_line_and_a_quiet_line_when_focus_is_read_then_shown_tracks_the_scope() {
    let q = Queue::new();
    let (running, _) = q.append("work");
    q.start(running).unwrap();

    let reading = q.focus_reading(RowsShown::All);
    assert_eq!(reading.list_revision, q.list_revision());
    assert_eq!(reading.focus, Some(running));
    assert_eq!(reading.current, Some((running, NodeState::Running)));
    assert!(
        reading.shown,
        "the focused row was hidden in the all-rows scope"
    );

    let other_line = q.add_line(Line::new(
        "other",
        "/r",
        "/r-other",
        "pearl/other",
        "",
        true,
    ));
    let (quiet, _) = q
        .place(Request::task("quiet").with_line(other_line), Position::Last)
        .unwrap();
    q.focus_on(quiet).unwrap();
    let reading = q.focus_reading(RowsShown::Running);
    assert_eq!(reading.list_revision, q.list_revision());
    assert_eq!(reading.focus, Some(quiet));
    assert_eq!(reading.current, Some((quiet, NodeState::Queued)));
    assert!(
        reading.shown,
        "the cursor's line was hidden in the running scope"
    );
    assert!(
        q.shown_ids(RowsShown::Running).contains(&quiet),
        "the cursor's row was not pinned in the running scope"
    );

    // Once the cursor leaves the quiet line, the line with nothing running
    // falls out of the running view while the default line stays pinned.
    q.focus_on(running).unwrap();
    let shown = q.shown_ids(RowsShown::Running);
    assert!(shown.contains(&running), "the running row disappeared");
    assert!(
        !shown.contains(&quiet),
        "an idle, unpinned line stayed in the running scope"
    );
}

#[rstest]
fn given_a_line_waiting_on_a_question_when_the_running_scope_is_read_then_its_line_stays() {
    let q = Queue::new();
    let (on_default, _) = q.append("quiet work");
    let other_line = q.add_line(Line::new(
        "other",
        "/r",
        "/r-other",
        "pearl/other",
        "",
        true,
    ));
    let (asking, _) = q
        .place(Request::task("work").with_line(other_line), Position::Last)
        .unwrap();
    q.start(asking).unwrap();
    q.ask(asking, "which file?").unwrap();
    assert_eq!(
        q.get(asking).unwrap().state,
        NodeState::AwaitingInput,
        "the row did not stop on its question"
    );
    // The cursor rests on the default line, so the question's line is pinned
    // by nothing and has to qualify on its own.
    q.focus_on(on_default).unwrap();

    let shown = q.shown_ids(RowsShown::Running);
    assert!(
        shown.contains(&asking),
        "the row waiting for an answer fell out of the running scope"
    );
    assert!(
        q.shown_lines(RowsShown::Running).contains(&other_line),
        "the line of a row waiting for an answer left the running scope"
    );
}

#[rstest]
fn given_a_two_row_queue_when_focus_steps_clamp_then_the_list_revision_stays_put() {
    let mut q = Queue::new();
    let (first, _) = q.append("one");
    let (second, _) = q.append("two");
    let line = q.default_line();

    // Up from the first row lands on the single line's header, which is a
    // displayed item exactly as it is in a multi-line queue.
    assert_eq!(
        q.focus_step_in(RowsShown::All, -1),
        Some(line),
        "Up from the first row did not rest on its line header"
    );
    assert_eq!(q.focus(), None);
    assert_eq!(q.focus_line(), Some(line));

    let before = q.list_revision();
    assert_eq!(
        q.focus_step_in(RowsShown::All, -1),
        Some(line),
        "a clamped step left the line header"
    );
    assert_eq!(
        q.list_revision(),
        before,
        "a clamped focus step invalidated the list's row cache"
    );

    assert_eq!(q.focus_step_in(RowsShown::All, 1), Some(first));
    let before = q.list_revision();
    assert_eq!(q.focus_step_in(RowsShown::All, 1), Some(second));
    assert_ne!(
        q.list_revision(),
        before,
        "moving the cursor is a list change"
    );

    let before = q.list_revision();
    assert_eq!(q.focus_step_in(RowsShown::All, 1), Some(second));
    assert_eq!(
        q.list_revision(),
        before,
        "a clamped focus step invalidated the list's row cache"
    );
}

#[rstest]
fn given_a_single_line_when_focus_steps_then_its_header_is_shown_and_stepped() {
    let mut q = Queue::new();
    let (first, _) = q.append("one");
    let (second, _) = q.append("two");
    let line = q.default_line();

    assert_eq!(
        q.position_in(RowsShown::All, first),
        Some(1),
        "the first row's displayed position must count its line header"
    );
    assert_eq!(
        q.position_in(RowsShown::All, second),
        Some(2),
        "the second row's displayed position must count its line header"
    );

    q.focus_on(first).unwrap();
    assert_eq!(q.focus_step_in(RowsShown::All, -1), Some(line));
    assert_eq!(q.focus(), None);
    assert_eq!(q.focus_line(), Some(line));
    assert_eq!(
        q.focus_step_in(RowsShown::All, 1),
        Some(first),
        "Down from the single line header did not reach its first row"
    );
    assert_eq!(q.focus(), Some(first));
    assert_eq!(q.focus_line(), None);
}

#[rstest]
fn given_running_and_queued_rows_when_the_running_clock_is_read_then_only_running_rows_count() {
    let q = Queue::new();
    let (first, _) = q.append("first");
    q.set_worked(first, std::time::Duration::from_secs(100));
    assert_eq!(
        q.running_clock(),
        0,
        "a queued row was counted on the running clock"
    );

    q.start(first).unwrap();
    let (list_revision, clock) = q.list_state();
    assert_eq!(list_revision, q.list_revision());
    assert!(
        clock >= 100,
        "a running row's whole seconds were not counted: {clock}"
    );

    let (second, _) = q.append("second");
    q.set_worked(second, std::time::Duration::from_secs(1_000));
    assert!(
        q.running_clock() < 1_000,
        "a queued row was counted on the running clock"
    );

    q.start(second).unwrap();
    assert!(
        q.running_clock() >= 1_100,
        "running rows were not summed on the running clock"
    );
}

#[rstest]
fn given_interleaved_lines_when_focus_steps_then_it_moves_one_displayed_row() {
    let mut q = Queue::new();
    let default = q.default_line();
    let other = q.add_line(Line::new(
        "other",
        "/r",
        "/r-other",
        "pearl/other",
        "",
        true,
    ));
    let (other_first, _) = q
        .place(
            Request::task("other first").with_line(other),
            Position::Last,
        )
        .unwrap();
    let (default_first, _) = q
        .place(
            Request::task("default first").with_line(default),
            Position::Last,
        )
        .unwrap();
    let (default_second, _) = q
        .place(
            Request::task("default second").with_line(default),
            Position::Last,
        )
        .unwrap();
    assert_eq!(
        q.shown_ids(RowsShown::All),
        vec![default_first, default_second, other_first],
        "display order groups rows by line"
    );
    assert_eq!(
        q.position_in(RowsShown::All, default_first),
        Some(1),
        "a row's displayed position must count its line's header"
    );
    assert_eq!(
        q.position_in(RowsShown::All, default_second),
        Some(2),
        "a row's position must count the rows ahead of it on its line"
    );
    assert_eq!(
        q.position_in(RowsShown::All, other_first),
        Some(4),
        "a row on a later line must count every earlier header and row"
    );

    q.focus_on(default_first).unwrap();
    assert_eq!(
        q.focus_step_in(RowsShown::All, 1),
        Some(default_second),
        "one Down skipped a displayed row"
    );
    assert_eq!(
        q.focus_step_in(RowsShown::All, 1),
        Some(other),
        "the next Down did not reach the next line's header"
    );
    assert_eq!(q.focus(), None);
    assert_eq!(q.focus_line(), Some(other));
    assert_eq!(
        q.focus_step_in(RowsShown::All, 1),
        Some(other_first),
        "Down from a line header did not reach its first row"
    );
    assert_eq!(q.focus(), Some(other_first));
    assert_eq!(q.focus_line(), None);
    assert_eq!(
        q.focus_step_in(RowsShown::All, -1),
        Some(other),
        "Up from the first row did not return to its line header"
    );
    assert_eq!(
        q.focus_step_in(RowsShown::All, -1),
        Some(default_second),
        "one Up skipped a displayed row"
    );
    assert_eq!(
        q.focus_step_in(RowsShown::All, -1),
        Some(default_first),
        "the next Up did not return to the first displayed row"
    );
}

#[rstest]
fn given_many_lines_when_a_filtered_view_is_stepped_then_positions_follow_the_displayed_order() {
    let mut q = Queue::new();
    let default = q.default_line();
    let alpha = owned_work_line(&q, "alpha");
    let beta = owned_work_line(&q, "beta");
    let empty = q.add_line(
        Line::new(
            "empty",
            "/work/rust",
            "/work/rust-empty",
            "pearl/empty",
            "abc",
            true,
        )
        .owned(),
    );
    let epsilon = owned_work_line(&q, "epsilon");
    let (default_row, _) = q
        .place(Request::task("default").with_line(default), Position::Last)
        .unwrap();
    let (alpha_first, _) = q
        .place(Request::task("alpha one").with_line(alpha), Position::Last)
        .unwrap();
    let (alpha_second, _) = q
        .place(Request::task("alpha two").with_line(alpha), Position::Last)
        .unwrap();
    let (beta_row, _) = q
        .place(Request::task("beta").with_line(beta), Position::Last)
        .unwrap();
    let (epsilon_row, _) = q
        .place(Request::task("epsilon").with_line(epsilon), Position::Last)
        .unwrap();
    q.start(alpha_first).unwrap();
    q.focus_on(beta_row).unwrap();

    assert_eq!(
        q.shown_lines(RowsShown::NonEmpty),
        vec![default, alpha, beta, epsilon],
        "an empty unpinned line appeared in the non-empty view"
    );
    assert_eq!(
        q.shown_ids(RowsShown::NonEmpty),
        vec![
            default_row,
            alpha_first,
            alpha_second,
            beta_row,
            epsilon_row
        ],
        "the filtered view lost the line grouping order"
    );
    assert_eq!(
        q.position_in(RowsShown::NonEmpty, alpha_second),
        Some(4),
        "a row on a later line missed its header or the earlier rows"
    );

    assert_eq!(
        q.focus_step_in(RowsShown::NonEmpty, -1),
        Some(beta),
        "Up from a row did not land on its line header"
    );
    assert_eq!(
        q.focus_step_in(RowsShown::NonEmpty, -1),
        Some(alpha_second),
        "Up from a header did not reach the previous line's last row"
    );
    q.focus_on(beta_row).unwrap();

    assert_eq!(
        q.shown_lines(RowsShown::Running),
        vec![default, alpha, beta],
        "the running view did not keep the running, default, and cursor lines"
    );
    assert_eq!(
        q.shown_ids(RowsShown::Running),
        vec![default_row, alpha_first, alpha_second, beta_row],
        "the running view grouped rows under hidden lines"
    );
    assert_eq!(
        q.position_in(RowsShown::Running, beta_row),
        Some(6),
        "a pinned cursor row missed the headers ahead of it"
    );
    assert_eq!(
        q.position_in(RowsShown::Running, epsilon_row),
        None,
        "a row on a hidden line still had a displayed position"
    );

    q.focus_line_on(empty).unwrap();
    assert_eq!(
        q.shown_lines(RowsShown::Running),
        vec![default, alpha, empty],
        "the cursor's empty line was not pinned in the running view"
    );
    assert!(
        !q.shown_ids(RowsShown::Running).contains(&beta_row),
        "a row on an unpinned quiet line stayed in the running view"
    );
}

#[rstest]
fn focus_line_names_the_target_and_focus_on_takes_the_cursor_back_to_a_row() {
    let q = Queue::new();
    let default = q.default_line();
    let other = q.add_line(Line::new(
        "other",
        "/r",
        "/r-other",
        "pearl/other",
        "",
        true,
    ));
    let (row, _) = q
        .place(Request::task("work").with_line(other), Position::Last)
        .unwrap();

    q.focus_line_on(other).unwrap();
    assert_eq!(q.focus(), None);
    assert_eq!(q.focus_line(), Some(other));
    assert_eq!(
        q.with_view_rows(|view| view.cursor_line_in(RowsShown::All)),
        Some(other)
    );
    assert_eq!(
        q.with_view_rows(|view| view.focus_line_in(RowsShown::All)),
        Some(other)
    );

    q.focus_on(row).unwrap();
    assert_eq!(q.focus(), Some(row));
    assert_eq!(q.focus_line(), None);
    assert_eq!(
        q.with_view_rows(|view| view.cursor_line_in(RowsShown::All)),
        Some(other)
    );

    // Moving the header cursor back onto the first line clears the old row
    // focus, so the two cursor fields never both speak.
    q.focus_line_on(default).unwrap();
    assert_eq!(q.focus(), None);
    assert_eq!(q.focus_line(), Some(default));
}

#[rstest]
fn given_zero_row_lines_when_empty_lines_are_listed_then_only_retireable_non_submodule_ones_appear()
{
    let q = Queue::new();
    let default = q.default_line();
    let empty = q.add_line(Line::new(
        "legacy-empty",
        "/work/rust",
        "/work/rust-empty",
        "pearl/legacy-empty",
        "abc",
        true,
    ));
    let sub = q.add_line(
        Line::new("sub", "/work/rust", "", "pearl/sub", "abc", false)
            .owned()
            .submodule(),
    );
    let used = owned_work_line(&q, "used");
    let (row, _) = q
        .place(Request::task("work").with_line(used), Position::Last)
        .unwrap();

    let ids: Vec<pearl_core::NodeId> = q.empty_lines().into_iter().map(|line| line.id).collect();
    assert_eq!(
        ids,
        vec![empty],
        "empty-line selection leaked the default, a submodule, or a line with a row"
    );
    assert!(
        q.empty_line(default).is_none(),
        "the default line was offered for retirement"
    );
    assert!(
        q.empty_line(sub).is_none(),
        "a submodule line was offered for retirement"
    );
    assert!(
        q.empty_line(used).is_none(),
        "a line with a row was offered for retirement"
    );

    let removed = q
        .retire_empty_line(empty)
        .expect("an empty line should retire");
    assert_eq!(removed.id, empty);
    assert!(!q.has_line(empty), "the retired line stayed in the queue");
    assert!(
        q.has_line(used),
        "retiring an empty line disturbed a used line"
    );
    assert_eq!(q.get(row).unwrap().line, Some(used));
}

#[rstest]
fn given_a_submodule_sibling_when_empty_lines_are_listed_then_only_the_main_line_stays() {
    let q = Queue::new();
    let main = q.add_line(
        Line::new("agent", "/work/rust/agent", "", "pearl/agent", "", false)
            .owned()
            .submodule(),
    );
    let sibling = q.add_line(
        Line::new(
            "agent-2",
            "/work/rust/agent",
            "/work/rust/agent-2",
            "pearl/agent-2",
            "",
            true,
        )
        .owned()
        .submodule(),
    );

    let ids: Vec<pearl_core::NodeId> = q.empty_lines().into_iter().map(|line| line.id).collect();
    assert_eq!(
        ids,
        vec![sibling],
        "a submodule sibling was hidden or the submodule's main line leaked"
    );
    assert!(
        q.empty_line(main).is_none(),
        "the submodule's main line was offered for retirement"
    );
    assert!(
        q.empty_line(sibling).is_some(),
        "an empty submodule sibling line was not offered for retirement"
    );
}

#[rstest]
fn given_a_workline_declared_after_another_line_when_lines_are_shown_then_it_sits_beside_its_baseline()
 {
    let q = testkit::seeded("/work/rust", "main");
    let base = q.default_line();
    let other = q.add_line(Line::baseline("other", "/work/other", "main"));
    let fork = q.add_line(Line::workline(
        "rust-2",
        "/work/rust",
        "/work/rust-2",
        "pearl/rust-2",
        "main",
    ));
    let sub_fork = q.add_line(Line::workline(
        "sub-2",
        "/work/rust/sub",
        "/work/rust-sub-2",
        "pearl/sub-2",
        "main",
    ));
    let sub = q.add_line(Line::baseline("sub", "/work/rust/sub", "main"));

    assert_eq!(
        q.lines().iter().map(|line| line.id).collect::<Vec<_>>(),
        vec![base, fork, other, sub_fork, sub],
        "a workline did not sit directly after the baseline it merges into"
    );
}

#[rstest]
fn given_a_workline_created_when_it_is_stored_then_it_already_sits_beside_its_baseline() {
    let q = testkit::seeded("/work/rust", "main");
    let base = q.default_line();
    let other = q.add_line(Line::baseline("other", "/work/other", "main"));
    let fork = q.add_line(Line::workline(
        "rust-2",
        "/work/rust",
        "/work/rust-2",
        "pearl/rust-2",
        "main",
    ));

    // The stored list is what a snapshot writes out, so the pair must be
    // adjacent there and not only on the way to the screen.
    let json = q.snapshot();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let stored: Vec<String> = value["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        stored,
        vec![base.to_string(), fork.to_string(), other.to_string()],
        "a workline was not seated beside its baseline when it was created"
    );

    let restored = Queue::new();
    restored.restore(&json).unwrap();
    assert_eq!(
        restored
            .lines()
            .iter()
            .map(|line| line.id)
            .collect::<Vec<_>>(),
        vec![base, fork, other],
        "the saved line order did not come back with the workline beside its baseline"
    );
}

#[rstest]
fn given_a_restored_queued_row_when_the_stopped_rows_are_resumed_then_it_is_dispatchable_again() {
    let q = Queue::new();
    let (approved, _) = q.append("write the parser");
    q.place_held(Request::task("the unstarted work"), Position::Last)
        .unwrap();
    let snapshot = q.snapshot();

    let fresh = Queue::new();
    fresh
        .restore(&snapshot)
        .expect("the snapshot did not read back");
    assert!(fresh.next_queued().is_none(), "a restore started a row");
    assert!(
        fresh.can_resume_stopped(),
        "! was not offered for work the restart stopped"
    );

    let resumed = fresh.resume_stopped();
    assert_eq!(resumed.rows, 1, "! did not let exactly the approved row go");
    let row = fresh.get(approved).unwrap();
    assert!(row.state == NodeState::Queued && !row.held);
    assert_eq!(
        fresh.next_queued(),
        Some(approved),
        "the restored row was not dispatchable after !"
    );
    let unstarted = fresh
        .view()
        .into_iter()
        .find(|n| n.title == "the unstarted work")
        .expect("the unstarted row did not come back");
    assert!(unstarted.held, "! let a row the human never started go");
}

#[rstest]
fn given_a_restored_queued_row_when_it_is_held_by_hand_then_it_waits_for_its_own_key() {
    let q = Queue::new();
    let (approved, _) = q.append("write the parser");
    let snapshot = q.snapshot();

    let fresh = Queue::new();
    fresh.restore(&snapshot).unwrap();
    fresh.hold(approved, "").unwrap();

    assert_eq!(fresh.resume_stopped().rows, 0, "! let a hand-held row go");
    assert!(fresh.get(approved).unwrap().held);
}

#[rstest]
fn given_a_restored_queued_row_when_it_is_run_then_it_stays_dispatchable_across_a_restart() {
    let q = Queue::new();
    let (approved, _) = q.append("write the parser");
    let snapshot = q.snapshot();

    let fresh = Queue::new();
    fresh.restore(&snapshot).unwrap();
    let twice = fresh.snapshot();
    let back = Queue::new();
    back.restore(&twice).unwrap();

    assert!(
        back.can_resume_stopped(),
        "a restart forgot that the human had approved the row"
    );
    assert_eq!(back.resume_stopped().rows, 1);
    assert_eq!(back.next_queued(), Some(approved));
}

#[rstest]
fn given_a_line_header_under_the_cursor_when_its_line_retires_then_focus_moves_to_the_next_line() {
    let q = Queue::new();
    let default = q.default_line();
    let alpha = q.add_line(Line::new(
        "alpha",
        "/r",
        "/r-alpha",
        "pearl/alpha",
        "abc",
        true,
    ));
    let beta = q.add_line(Line::new(
        "beta",
        "/r",
        "/r-beta",
        "pearl/beta",
        "abc",
        true,
    ));
    let (row, _) = q
        .place(Request::task("work").with_line(alpha), Position::Last)
        .unwrap();
    q.start(row).unwrap();
    q.complete(row, "done").unwrap();
    q.focus_on(row).unwrap();
    q.withdraw(row).unwrap();
    assert_eq!(
        q.focus_line(),
        Some(alpha),
        "dropping the last row did not leave the cursor on its line"
    );

    q.retire_empty_line(alpha)
        .expect("the empty line should retire");

    assert_eq!(
        q.focus_line(),
        Some(beta),
        "retiring the cursor line dropped the cursor to the default line instead of its neighbour"
    );
    assert_ne!(q.focus_line(), Some(default));
}

#[rstest]
fn given_the_last_line_header_under_the_cursor_when_its_line_retires_then_focus_moves_to_the_previous_line()
 {
    let q = Queue::new();
    let default = q.default_line();
    let alpha = q.add_line(Line::new(
        "alpha",
        "/r",
        "/r-alpha",
        "pearl/alpha",
        "abc",
        true,
    ));
    q.focus_line_on(alpha).unwrap();

    q.retire_empty_line(alpha)
        .expect("the empty line should retire");

    assert_eq!(
        q.focus_line(),
        Some(default),
        "retiring the last line left no cursor on the surviving line"
    );
}
