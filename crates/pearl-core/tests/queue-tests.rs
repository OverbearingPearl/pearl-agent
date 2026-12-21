//! Stories for the task queue. Each is a Given-When-Then: a fixture sets the
//! given, one action is the when, and the assertions are the then. The story is
//! the specification; it has to fail without the feature it names.

use pearl_core::{Event, Form, NodeState, Position, Queue, QueueError, Request, Scheduler};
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
    // Arrival is not injection: nothing is reported yet.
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
fn given_running_task_when_preempt_then_frame_saved_and_urgent_takes_focus(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, id) = running;
    let (urgent, _) = q
        .preempt(id, "fix the build", "halfway through the parser")
        .unwrap();
    assert_eq!(q.get(id).unwrap().state, NodeState::Paused);
    assert_eq!(
        q.get(id).unwrap().frame.as_ref().unwrap().progress,
        "halfway through the parser"
    );
    assert_eq!(q.focus(), Some(urgent));
    assert_eq!(q.get(urgent).unwrap().state, NodeState::Queued);
}

#[rstest]
fn given_paused_task_when_resume_then_dispatchable_with_frame_restored(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, id) = running;
    q.preempt(id, "fix the build", "halfway").unwrap();
    let events = q.run(id).unwrap();
    // Queued rather than running: the queue is what says "runnable", and a
    // row marked running by anyone but the runner is one it never picks up.
    assert_eq!(q.get(id).unwrap().state, NodeState::Queued);
    // The urgent task took the front of the line, so the paused one is not
    // what comes next -- only that it is in line again, where the runner
    // looks. `crates/pearl-tests/rounds-tests.rs` drives the picking up.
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
fn given_parent_with_child_when_parent_completes_first_then_it_waits(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, parent) = running;
    let (child, _) = q.add_child(parent, "write the tests").unwrap();
    q.start(child).unwrap();
    let events = q.complete(parent, "parser done").unwrap();
    // The parent recorded its result but cannot finish while the child runs.
    assert!(events.is_empty());
    assert_eq!(q.get(parent).unwrap().state, NodeState::Running);
    assert_eq!(
        q.get(parent).unwrap().result.as_deref(),
        Some("parser done")
    );
}

#[rstest]
fn given_waiting_parent_when_last_child_settles_then_parent_finishes(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, parent) = running;
    let (child, _) = q.add_child(parent, "write the tests").unwrap();
    q.start(child).unwrap();
    q.complete(parent, "parser done").unwrap();
    let events = q.complete(child, "tests done").unwrap();
    assert_eq!(q.get(child).unwrap().state, NodeState::Done);
    assert_eq!(q.get(parent).unwrap().state, NodeState::Done);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, pearl_core::Event::ChildSettled { .. }))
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
fn given_parent_with_child_when_cancel_parent_then_child_cancelled_too(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, parent) = running;
    let (child, _) = q.add_child(parent, "subtask").unwrap();
    q.start(child).unwrap();
    q.cancel(parent).unwrap();
    assert_eq!(q.get(parent).unwrap().state, NodeState::Cancelled);
    assert_eq!(q.get(child).unwrap().state, NodeState::Cancelled);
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
fn given_queued_task_when_steer_then_pending_steering_accepted(
    running: (Queue, pearl_core::NodeId),
) {
    let (q, _) = running;
    let (queued, _) = q.append("not started");
    // The human may shape a task before it starts; the steering waits to drain.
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
fn given_nested_tree_when_narrow_then_view_is_flat_children(running: (Queue, pearl_core::NodeId)) {
    let (q, parent) = running;
    let (child, _) = q.add_child(parent, "subtask").unwrap();
    assert_eq!(q.view().len(), 2); // the parent, then the part under it
    q.narrow(parent).unwrap();
    let view = q.view();
    assert_eq!(view.len(), 1);
    assert_eq!(view[0].id, child);
    q.unnarrow();
    assert_eq!(q.view()[0].id, parent);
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

// --- the two editing verbs: take / place -----------------------------------

#[rstest]
fn given_a_topic_with_parts_when_it_is_taken_then_the_parts_come_with_it() {
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    let (part, _) = q.add_child(topic, "lexer").unwrap();

    let (lifted, _) = q.take(topic).unwrap();

    assert_eq!(lifted, topic);
    let node = q.get(topic).unwrap();
    assert_eq!(node.children, vec![part], "the parts fell off the topic");
    assert!(q.view().is_empty(), "the topic is still on the list");
}

#[rstest]
fn given_a_taken_topic_when_it_is_placed_at_the_end_then_the_whole_line_moves() {
    let q = Queue::new();
    q.append("other");
    let (topic, _) = q.topic("parser").unwrap();
    let (part, _) = q.add_child(topic, "lexer").unwrap();

    q.take(topic).unwrap();
    q.place_node(topic, Position::Last).unwrap();

    assert_eq!(
        q.view()
            .iter()
            .map(|n| n.title.as_str())
            .collect::<Vec<_>>(),
        ["other", "parser", "lexer"],
        "the topic and its part are drawn together, in order"
    );
    assert_eq!(q.get(part).unwrap().parent, Some(topic));
    assert_eq!(
        q.get(part).unwrap().state,
        NodeState::Queued,
        "the part lost its place in the queue"
    );
}

#[rstest]
fn given_a_topic_with_a_part_running_when_it_is_taken_then_the_part_keeps_working() {
    // A lift changes where a row stands and nothing else. A topic at work is
    // a row the human can pick up; the part inside it is already being
    // written for, under its own id, and the hand does not cut it short.
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    let (part, _) = q.add_child(topic, "lexer").unwrap();
    q.start(part).unwrap();

    q.take(topic).unwrap();

    assert_eq!(
        q.get(part).unwrap().state,
        NodeState::Running,
        "the lift stopped a part the human did not name"
    );
    assert_eq!(
        q.get(topic).unwrap().parent,
        None,
        "the topic is in the hand, not on a level"
    );
}

#[rstest]
fn given_two_queued_when_the_second_is_taken_placed_now_then_no_key_is_owed(empty: Queue) {
    let (a, _) = empty.append("A");
    let (b, _) = empty.append("B");
    empty.hold(a, "").unwrap();
    // Pull B out and re-place it at the front. Neither the lift nor the
    // landing says anything about whether it runs: B was free when it was
    // picked up, so it is free where it lands, and the front of the list is
    // where the runner looks first.
    empty.take(b).unwrap();
    empty.place_node(b, Position::Now).unwrap();
    assert!(!empty.get(b).unwrap().held, "the move stopped a free row");
    assert_eq!(empty.get(b).unwrap().state, NodeState::Queued);
    assert_eq!(empty.next_queued(), Some(b), "the moved row is first");
    assert!(empty.get(a).unwrap().held);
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
fn given_a_task_at_work_when_the_row_is_taken_then_it_keeps_working_in_the_hand(
    running: (Queue, pearl_core::NodeId),
) {
    // A lift is a place change. The row's entries name the task, not the level
    // it stood on, so the round under way goes on writing while the human
    // carries the row somewhere else.
    let (q, id) = running;
    q.note(id, "reading the file").unwrap();

    q.take(id).unwrap();

    let node = q.get(id).unwrap();
    assert_eq!(node.state, NodeState::Running, "the lift stopped the row");
    assert_eq!(node.parent, None, "a lifted row is not on a level");
    assert!(
        !q.view().iter().any(|n| n.id == id),
        "a row in the hand was still drawn in the list"
    );
}

#[rstest]
fn given_a_paused_task_when_it_is_lifted_and_put_down_then_it_stays_stopped(
    running: (Queue, pearl_core::NodeId),
) {
    // A lift is a pause wherever it lands: the human clears the list first and
    // says where the work goes, and starting it again is a second, deliberate
    // key. A landing that resumed the row would run work the human had not yet
    // placed.
    let (q, id) = running;
    q.note(id, "reading the file").unwrap();
    q.hold(id, "").unwrap();
    q.take(id).unwrap();

    let events = q.place_node(id, Position::Last).unwrap();

    assert_eq!(
        q.get(id).unwrap().state,
        NodeState::Paused,
        "the landing started a row the human had stopped"
    );
    assert!(
        q.get(id).unwrap().frame.is_some(),
        "the row is paused where it was, so the frame has to survive"
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::Resumed { id: i } if *i == id)),
        "the landing said the row goes on: {events:?}"
    );
    q.run(id).unwrap();
    assert_eq!(q.get(id).unwrap().state, NodeState::Queued);
}

#[rstest]
fn given_a_paused_task_when_the_lift_is_given_back_then_it_stays_stopped(
    running: (Queue, pearl_core::NodeId),
) {
    // `t` then `␛` is one move half made and then unmade: the row is where it
    // was, and it is still the row the human stopped. Giving the run back would
    // make an escape key start work nobody asked to start.
    let (q, id) = running;
    q.hold(id, "").unwrap();
    q.take(id).unwrap();

    let events = q.put_back(id).unwrap();

    assert_eq!(
        q.get(id).unwrap().state,
        NodeState::Paused,
        "the escape started a row the human had stopped"
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::Resumed { id: i } if *i == id)),
        "the hand said the row goes on: {events:?}"
    );
}

#[rstest]
fn given_a_paused_task_when_it_is_moved_then_it_stays_stopped(
    running: (Queue, pearl_core::NodeId),
) {
    // The rule is "a move does not change whether the row runs", and that holds
    // in both directions: a row the human stopped on purpose is not started by
    // being put somewhere else.
    let (q, id) = running;
    q.hold(id, "").unwrap();
    q.take(id).unwrap();

    q.place_node(id, Position::Last).unwrap();

    assert_eq!(
        q.get(id).unwrap().state,
        NodeState::Paused,
        "a move started a row the human had stopped"
    );
}

#[rstest]
fn given_a_paused_task_when_the_move_is_taken_back_then_it_stays_stopped(
    running: (Queue, pearl_core::NodeId),
) {
    // `Z` undoes a move, and the move stopped the row. Putting the row back on
    // the level it came from does not undo the stop: the human still has to
    // say `␠`, and a repair key that also starts work is two promises in one.
    let (q, id) = running;
    q.hold(id, "").unwrap();
    q.take(id).unwrap();
    q.place_node(id, Position::Last).unwrap();

    q.undo_move().unwrap();

    assert_eq!(
        q.get(id).unwrap().state,
        NodeState::Paused,
        "undoing the move started the row"
    );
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
fn given_a_done_task_when_a_child_is_nested_under_it_then_the_list_takes_it() {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    q.complete(id, "the answer").unwrap();
    // The row is done; the list is still the human's. A finished task can be
    // rearranged without becoming work again.
    let (part, _) = q
        .add_child(id, "a part")
        .expect("a done row refused a part");
    assert_eq!(q.get(part).unwrap().parent, Some(id));
    assert_eq!(q.len(), 2);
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

    // Nothing is running it any more, and a row that still says it is being
    // answered is the screen lying about who is working. It comes back
    // `Paused`: a row that had begun and stopped, wearing the one badge the
    // launch brings back for the work it interrupted and answering one key.
    assert_eq!(fresh.get(a).unwrap().state, NodeState::Paused);
    assert!(fresh.get(a).unwrap().held);
}

#[rstest]
fn given_a_narrowed_topic_when_a_task_is_placed_then_it_lands_inside_the_topic() {
    let q = Queue::new();
    let (topic, _) = q.append("parser");
    q.narrow(topic).unwrap();

    // `place` is the door a human's words come through; `append` is the
    // convenience for a caller with a title in hand, and it always means the
    // end of the root whatever the cursor is reading.
    let (id, _) = q
        .place(pearl_core::Request::task("write the lexer"), Position::Last)
        .unwrap();

    let inside: Vec<_> = q.view().iter().map(|n| n.title.clone()).collect();
    assert_eq!(
        inside,
        ["write the lexer"],
        "the words landed outside the screen"
    );
    q.unnarrow();
    let at_root: Vec<_> = q.view().iter().map(|n| n.title.clone()).collect();
    // Root level: the topic, then its part stepped in under it.
    assert_eq!(
        at_root,
        ["parser", "write the lexer"],
        "the task escaped the topic: {at_root:?}"
    );
    assert_eq!(q.get(id).unwrap().parent, Some(topic));
}

#[rstest]
fn given_a_narrowed_topic_when_a_task_is_inserted_now_then_it_is_first_inside_it() {
    let q = Queue::new();
    let (topic, _) = q.append("parser");
    q.add_child(topic, "second").unwrap();
    q.narrow(topic).unwrap();

    let (id, _) = q
        .place(pearl_core::Request::task("first"), Position::Now)
        .unwrap();

    let order: Vec<_> = q.view().iter().map(|n| n.title.clone()).collect();
    assert_eq!(order, ["first", "second"], "insert now went past the topic");
    assert_eq!(q.get(id).unwrap().parent, Some(topic));
}

#[rstest]
fn given_a_cursor_on_a_child_when_place_after_arrives_then_it_lands_after_that_child() {
    let q = Queue::new();
    let (topic, _) = q.append("parser");
    let (first, _) = q.add_child(topic, "first").unwrap();
    q.add_child(topic, "second").unwrap();
    q.narrow(topic).unwrap();
    q.focus_on(first).unwrap();

    q.place(
        pearl_core::Request::task("between"),
        pearl_core::Position::After,
    )
    .unwrap();

    let order: Vec<_> = q.view().iter().map(|n| n.title.clone()).collect();
    assert_eq!(
        order,
        ["first", "between", "second"],
        "place after ignored a cursor inside a topic"
    );
}

#[rstest]
fn given_a_topic_when_the_runner_asks_what_is_next_then_the_topic_itself_is_never_offered() {
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();

    assert_eq!(
        q.next_queued(),
        None,
        "a topic was handed to the runner as work"
    );
    assert_eq!(q.get(topic).unwrap().state, NodeState::Queued);
}

#[rstest]
fn given_a_topic_whose_parts_are_all_done_when_the_last_one_finishes_then_the_topic_is_done() {
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    let (a, _) = q.add_child(topic, "first").unwrap();
    let (b, _) = q.add_child(topic, "second").unwrap();

    q.start(a).unwrap();
    q.complete(a, "done").unwrap();
    assert_eq!(
        q.get(topic).unwrap().state,
        NodeState::Queued,
        "the topic closed early"
    );

    q.start(b).unwrap();
    q.complete(b, "done").unwrap();
    assert_eq!(q.get(topic).unwrap().state, NodeState::Done);
}

#[rstest]
fn given_a_topic_whose_only_part_waits_when_the_runner_asks_then_nothing_inside_it_runs() {
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    let (part, _) = q.add_child(topic, "write the lexer").unwrap();

    q.hold(part, "later").unwrap();

    assert_eq!(
        q.next_queued(),
        None,
        "a stopped line kept handing out its parts"
    );
}

#[rstest]
fn given_a_topic_with_two_unrun_parts_when_dissolve_arrives_then_they_stand_at_its_place() {
    let q = Queue::new();
    let (before, _) = q
        .place(pearl_core::Request::task("before"), Position::Last)
        .unwrap();
    let (topic, _) = q.topic("parser").unwrap();
    q.add_child(topic, "lexer").unwrap();
    q.add_child(topic, "parser").unwrap();
    q.place(pearl_core::Request::task("after"), Position::Last)
        .unwrap();

    q.dissolve(topic).unwrap();

    let order: Vec<_> = q.view().iter().map(|n| n.title.clone()).collect();
    assert_eq!(order, ["before", "lexer", "parser", "after"]);
    assert!(q.get(topic).is_none(), "the topic is still there");
    assert_eq!(q.view()[0].id, before);
}

#[rstest]
fn given_a_topic_whose_part_has_run_when_dissolve_arrives_then_it_is_refused_and_says_why() {
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    let (part, _) = q.add_child(topic, "lexer").unwrap();
    q.start(part).unwrap();

    let refused = q.dissolve(topic).unwrap_err();

    assert!(
        format!("{refused}").contains("a topic whose parts have not run"),
        "the refusal did not say why: {refused}"
    );
    assert_eq!(q.view()[0].title, "parser");
}

#[rstest]
fn given_a_topic_whose_part_has_started_when_the_row_asks_what_it_takes_then_it_is_not_offered_a_dissolve()
 {
    // The one place the two answers are compared: the table that writes the
    // row's keys and the arm that carries the verb out. A topic keeps `Queued`
    // while its parts move, so a table reading the node's own state offered to
    // take apart a line that had already spoken and the refusal said so.
    use pearl_core::Verb;
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    let (part, _) = q.add_child(topic, "lexer").unwrap();
    q.start(part).unwrap();

    assert!(
        !q.can(topic, Verb::Dissolve),
        "the row offers a dissolve the queue refuses"
    );
    assert!(
        q.can(topic, Verb::Cancel),
        "a line under way cannot be stopped from the row"
    );
    assert!(
        !q.can(topic, Verb::Drop),
        "a line under way is offered a drop it would refuse"
    );
    assert!(q.dissolve(topic).is_err(), "the dissolve was taken");
    assert!(q.cancel(topic).is_ok(), "the line could not be stopped");
}

#[rstest]
fn given_a_finished_topic_when_the_row_asks_what_it_takes_then_only_the_drop_is_offered() {
    use pearl_core::Verb;
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    let (part, _) = q.add_child(topic, "lexer").unwrap();
    q.start(part).unwrap();
    q.complete(part, "done").unwrap();

    assert!(
        q.can(topic, Verb::Drop),
        "a finished line cannot be dropped"
    );
    assert!(
        !q.can(topic, Verb::Cancel),
        "a finished line is offered a stop it would refuse"
    );
    assert!(
        !q.can(topic, Verb::Dissolve),
        "a finished line is offered a dissolve"
    );

    // A dropped line takes its parts with it: what a place held is the place's,
    // and a part left behind would be work nobody asked for.
    q.withdraw(topic).unwrap();
    assert!(q.get(topic).is_none(), "the topic stayed on the list");
    assert!(q.get(part).is_none(), "the part outlived its place");
}

#[rstest]
fn given_a_topic_nobody_has_touched_when_the_row_asks_what_it_takes_then_both_readings_are_open() {
    // Nothing has run, so the line can be taken apart or stopped; the surface
    // picks the one that keeps the work, and this records that both are true.
    use pearl_core::Verb;
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    q.add_child(topic, "lexer").unwrap();

    assert!(
        q.can(topic, Verb::Dissolve),
        "a fresh line cannot be taken apart"
    );
    assert!(q.can(topic, Verb::Cancel), "a fresh line cannot be stopped");
    assert!(!q.can(topic, Verb::Drop), "a fresh line is offered a drop");
}

#[rstest]
fn given_a_saved_topic_when_the_list_is_restored_then_its_parts_wait_too() {
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    q.add_child(topic, "write the lexer").unwrap();
    q.add_child(topic, "write the parser").unwrap();
    let saved = q.snapshot();

    let back = Queue::new();
    let count = back.restore(&saved).unwrap();

    assert_eq!(count, 3, "a topic and its parts are three rows");
    assert!(
        back.next_queued().is_none(),
        "a restored topic ran its parts without being asked"
    );
    assert_eq!(
        back.view().len(),
        3,
        "the topic and its two parts are drawn"
    );
}

#[rstest]
fn given_a_queued_task_when_it_is_made_a_topic_then_it_holds_its_parts_and_still_runs_none() {
    let q = Queue::new();
    let (task, _) = q.append("parser");
    let (part, _) = q.add_child(task, "write the lexer").unwrap();

    q.promote(task).unwrap();

    assert_eq!(q.get(task).unwrap().form, Form::Topic);
    assert_eq!(
        q.next_queued(),
        Some(part),
        "the part is the work, not the topic"
    );
    let topic = q.get(task).unwrap();
    assert_eq!(topic.state, NodeState::Queued, "the topic is not a job");
}

#[rstest]
fn given_a_task_that_has_run_on_the_shared_line_when_it_is_made_a_topic_then_it_becomes_one() {
    // Its messages were spoken on the line every topic reads, so nothing is
    // taken from another record: what it becomes is a place for work that has
    // not been said yet.
    let q = Queue::new();
    let (task, _) = q.append("parser");
    q.start(task).unwrap();
    q.complete(task, "done").unwrap();

    q.promote(task).unwrap();

    assert_eq!(q.get(task).unwrap().form, Form::Topic);
    assert_eq!(q.get(task).unwrap().state, NodeState::Done);
}

#[rstest]
fn given_a_task_in_flight_when_it_is_made_a_topic_then_it_is_refused() {
    let q = Queue::new();
    let (task, _) = q.append("parser");
    q.start(task).unwrap();

    let refused = q.promote(task).unwrap_err();

    assert!(
        format!("{refused}").contains("has not run, or one that ran"),
        "the refusal does not name what a topic needs: {refused}"
    );
    assert_eq!(q.get(task).unwrap().form, Form::Task);
}

#[rstest]
fn given_a_task_that_ran_on_the_shared_line_when_it_joins_a_topic_then_it_keeps_its_record() {
    let q = Queue::new();
    let (task, _) = q.append("done long ago");
    q.start(task).unwrap();
    q.complete(task, "done").unwrap();
    let (topic, _) = q.topic("parser").unwrap();

    q.place_node(task, Position::Into(topic)).unwrap();

    assert_eq!(
        q.get(task).unwrap().parent,
        Some(topic),
        "the finished task stayed outside"
    );
    assert_eq!(
        q.get(task).unwrap().result.as_deref(),
        Some("done"),
        "it lost what it said"
    );
}

#[rstest]
fn given_a_task_that_ran_under_a_topic_when_it_joins_another_then_it_moves_with_its_record() {
    // Its entries name the task, not the folder, so the line it spoke in is
    // found again where the row is: nothing is left behind.
    let q = Queue::new();
    let (first, _) = q.topic("parser").unwrap();
    let (task, _) = q.add_child(first, "write the lexer").unwrap();
    q.start(task).unwrap();
    q.complete(task, "done").unwrap();
    let (second, _) = q.topic("printer").unwrap();

    q.place_node(task, Position::Into(second)).unwrap();

    assert_eq!(
        q.get(task).unwrap().parent,
        Some(second),
        "the row did not move"
    );
    assert_eq!(
        q.get(task).unwrap().result.as_deref(),
        Some("done"),
        "it lost what it said"
    );
    assert_eq!(
        q.owners().get(&task.to_string()).map(String::as_str),
        Some(second.to_string().as_str()),
        "the view would still read it under the old topic"
    );
}

#[rstest]
fn given_a_task_made_a_topic_in_the_hand_when_it_is_put_back_then_it_is_a_task_again() {
    // A lift is a move, and `␛` is the move undone: the row comes back as it
    // was lifted, not wearing what it was given while it was out.
    let queue = Queue::new();
    let (id, _) = queue.append("hello");
    let (_, _) = queue.take(id).unwrap();
    queue.promote(id).unwrap();
    assert_eq!(queue.get(id).unwrap().form, Form::Topic);

    queue.put_back(id).unwrap();

    assert_eq!(queue.get(id).unwrap().form, Form::Task);
    assert_eq!(queue.get(id).unwrap().parent, None);
}

#[rstest]
fn given_a_lifted_row_when_it_is_placed_then_no_hole_is_left_behind() {
    let queue = Queue::new();
    let (first, _) = queue.append("first");
    queue.append("second");
    queue.append("third");
    queue.take(first).unwrap();
    assert!(queue.lifted().is_some());

    queue.place_node(first, Position::Last).unwrap();

    assert!(queue.lifted().is_none(), "the hole outlived the landing");
    let order: Vec<String> = queue.view().iter().map(|n| n.title.clone()).collect();
    assert_eq!(order, vec!["second", "third", "first"]);
}

#[rstest]
fn given_rows_added_one_after_another_when_the_list_is_read_then_the_order_is_what_was_typed() {
    // Adding is not reading: the cursor stays where it was, so an append that
    // followed the cursor put every new row after the first one.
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
        pearl_core::Bill::doing(pearl_core::Cost::round(10, 2, 1500), "bash"),
    );
    q.add_time(id, 2500);

    let said = q.get(id).unwrap().bills.last().unwrap().describe();
    assert!(
        said.contains("4.0s"),
        "the round's wait is not one number: {said}"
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
fn given_a_finished_topic_when_work_is_typed_inside_then_the_topic_runs_again() {
    let queue = Queue::new();
    queue.topic("parser").unwrap();
    let topic = queue.view()[0].id;
    queue.add_child(topic, "part").unwrap();
    let part = queue.get(topic).unwrap().children[0];
    queue.start(part).unwrap();
    queue.complete(part, "done").unwrap();
    assert_eq!(
        queue.get(topic).unwrap().state,
        NodeState::Done,
        "the fixture did not close the topic"
    );

    queue.narrow(topic).unwrap();
    let (id, _) = queue.place(Request::task("next"), Position::After).unwrap();

    assert_eq!(
        queue.get(id).unwrap().parent,
        Some(topic),
        "the task left the topic"
    );
    assert_eq!(
        queue.get(topic).unwrap().state,
        NodeState::Queued,
        "a finished topic took a part and stayed finished"
    );
}

#[rstest]
fn given_a_stopped_topic_when_a_free_task_is_moved_into_it_then_only_the_part_says_stopped() {
    // A move changes where a row stands, so it changes nothing about whether
    // the row runs: the part the human stopped is still stopped, and the row
    // that was free is still free, because the line's stop lives on the part.
    let q = Queue::new();
    let (topic, _) = q.place(Request::topic("parser"), Position::Last).unwrap();
    let (child, _) = q.add_child(topic, "the lexer").unwrap();
    let (loose, _) = q.place(Request::task("loose"), Position::Last).unwrap();
    q.hold(child, "stopped").unwrap();
    q.take(loose).unwrap();
    q.focus_on(child).unwrap();

    q.place_node(loose, Position::After).unwrap();

    assert_eq!(q.get(loose).unwrap().parent, Some(topic));
    assert!(
        !q.get(loose).unwrap().held,
        "the move stopped a row that was free"
    );
    assert!(
        q.get(child).unwrap().held,
        "the move started a row the human had stopped"
    );
    assert_eq!(q.next_queued(), Some(loose), "the free row is still free");
}

#[rstest]
fn given_the_only_part_of_a_topic_is_lifted_when_it_is_put_down_then_it_rejoins_its_topic() {
    let q = Queue::new();
    let (topic, _) = q.place(Request::topic("parser"), Position::Last).unwrap();
    let (part, _) = q.add_child(topic, "the lexer").unwrap();
    q.focus_on(part).unwrap();
    q.take(part).unwrap();
    assert_eq!(q.focus(), None, "the lift left a row to stand on");

    q.place_node(part, Position::After).unwrap();

    assert_eq!(
        q.get(part).unwrap().parent,
        Some(topic),
        "the lifted part fell out of the topic it was lifted from"
    );
}

/// Every id a level names, as the snapshot writes them -- the roots and each
/// node's children. The list itself cannot show a ghost, because the walk skips
/// an id no node answers to; the level's own list is where one hides.
fn levels_named(q: &Queue) -> Vec<String> {
    let snap: serde_json::Value = serde_json::from_str(&q.snapshot()).unwrap();
    let mut named: Vec<String> = snap["roots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    for node in snap["nodes"].as_object().unwrap().values() {
        named.extend(
            node["children"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|v| v.as_str().unwrap().to_string()),
        );
    }
    named
}

fn rows_that_answer(q: &Queue) -> Vec<String> {
    q.view().iter().map(|n| n.id.to_string()).collect()
}

#[rstest]
fn given_a_topic_dissolved_the_row_it_stood_on_leaves_no_id_behind() {
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    let (lexer, _) = q.add_child(topic, "write the lexer").unwrap();
    let (inner, _) = q
        .place(Request::topic("tokens"), Position::Into(topic))
        .unwrap();

    q.focus_on(inner).unwrap();

    q.dissolve(inner).unwrap();

    let named = levels_named(&q);
    assert!(
        !named.contains(&inner.to_string()),
        "the level kept an id nothing answers to: {named:?}"
    );
    assert_eq!(
        q.get(topic).unwrap().children,
        vec![lexer],
        "the topic counts a row no key can reach"
    );
    assert_eq!(
        q.focus(),
        Some(lexer),
        "the cursor stood on the row that went and did not move to the row that took its place"
    );
}

#[rstest]
fn given_a_root_topic_dissolved_the_roots_leave_no_id_behind() {
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    q.add_child(topic, "write the lexer").unwrap();
    let (after, _) = q.topic("docs").unwrap();

    q.dissolve(topic).unwrap();

    let named = levels_named(&q);
    assert!(
        !named.contains(&topic.to_string()),
        "the roots kept the dissolved topic's id: {named:?}"
    );
    assert!(named.contains(&after.to_string()));
    assert_eq!(rows_that_answer(&q).len(), 2, "lexer and docs are two rows");
}

#[rstest]
fn given_a_cursor_on_a_part_inside_a_topic_when_it_is_dropped_then_the_cursor_stays_on_that_level()
{
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    let (lexer, _) = q.add_child(topic, "write the lexer").unwrap();
    let (gone, _) = q.add_child(topic, "write the parser").unwrap();
    let (next, _) = q.add_child(topic, "write the errors").unwrap();
    q.cancel(gone).unwrap();
    q.narrow(topic).unwrap();
    q.focus_on(gone).unwrap();

    q.withdraw(gone).unwrap();

    assert_eq!(
        q.focus(),
        Some(next),
        "the cursor left the level it was reading: it stands on the topic, which is not even a row here"
    );
    assert_eq!(
        q.get(topic).unwrap().children,
        vec![lexer, next],
        "the topic still counts the row that went"
    );
}

#[rstest]
fn given_a_topic_dropped_while_the_human_is_inside_its_part_then_the_list_goes_back_a_level() {
    let q = Queue::new();
    let (other, _) = q.append("read the notes");
    let (topic, _) = q.topic("parser").unwrap();
    let (inner, _) = q.add_child(topic, "tokens").unwrap();
    q.add_child(inner, "write the lexer").unwrap();
    q.cancel(topic).unwrap();
    q.narrow(inner).unwrap();

    q.withdraw(topic).unwrap();

    assert_eq!(q.scope(), None, "the list is still inside a row that went");
    assert_eq!(
        rows_that_answer(&q),
        vec![other.to_string()],
        "the level on screen went with the topic"
    );
}

#[rstest]
fn given_a_topic_with_no_parts_entered_and_left_again_then_the_cursor_stands_on_the_topic() {
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    q.append("read the notes");
    q.narrow(topic).unwrap();
    assert_eq!(
        q.focus(),
        None,
        "a topic with nothing in it has no part to stand on"
    );

    q.unnarrow();

    assert_eq!(q.scope(), None);
    assert_eq!(
        q.focus(),
        Some(topic),
        "the level above draws the topic, and the cursor was left on no row at all"
    );
}

#[rstest]
fn given_a_part_being_read_when_the_human_steps_back_out_then_the_cursor_stays_on_the_part() {
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    let (lexer, _) = q.add_child(topic, "write the lexer").unwrap();
    q.add_child(topic, "write the errors").unwrap();
    q.narrow(topic).unwrap();
    q.focus_on(lexer).unwrap();

    q.unnarrow();

    assert_eq!(
        q.focus(),
        Some(lexer),
        "the part is drawn stepped in on the level above, so it is still a row"
    );
}

#[rstest]
fn given_a_part_in_the_hand_when_its_topic_is_dissolved_then_the_hand_still_has_a_place_to_go_back_to()
 {
    let q = Queue::new();
    let (before, _) = q.append("read the notes");
    let (topic, _) = q.topic("parser").unwrap();
    let (held, _) = q.add_child(topic, "write the lexer").unwrap();
    let (kept, _) = q.add_child(topic, "write the parser").unwrap();
    q.take(held).unwrap();

    q.dissolve(topic).unwrap();
    let back = q.put_back(held);

    assert!(back.is_ok(), "the hand had nowhere to go: {back:?}");
    let order: Vec<_> = q.view().iter().map(|n| n.id).collect();
    assert_eq!(
        order,
        vec![before, held, kept],
        "the row went back somewhere other than where it was"
    );
}

#[rstest]
fn given_a_snapshot_naming_a_row_nothing_answers_to_when_it_is_read_then_the_count_is_the_rows() {
    // A queue written by a build whose `dissolve` left the topic's own id in
    // the level: seven rows on the screen, and a topic counting eight.
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    let (part, _) = q.add_child(topic, "write the lexer").unwrap();
    let mut snap: serde_json::Value = serde_json::from_str(&q.snapshot()).unwrap();
    let ghost = "0f6f6e37-1e0e-4f4b-9f0f-2b1f9a1c0002";
    let inner = snap["nodes"][topic.to_string()]["children"]
        .as_array_mut()
        .unwrap();
    inner.push(serde_json::json!(ghost));
    snap["roots"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!(ghost));
    let snapshot = serde_json::to_string(&snap).unwrap();

    // Both doors a queue comes through: the one the log opens and the one the
    // loader opens.
    let through_restore = Queue::new();
    through_restore.restore(&snapshot).unwrap();
    let through_serde: Queue = serde_json::from_str(&snapshot).unwrap();
    for back in [through_restore, through_serde] {
        assert_eq!(
            back.get(topic).unwrap().children.len(),
            1,
            "the level kept counting a row nothing answers to"
        );
        assert!(!levels_named(&back).iter().any(|id| id == ghost));
        assert_eq!(
            back.view().len(),
            2,
            "the topic and its one part are two rows"
        );
        assert_eq!(
            back.get(topic).unwrap().children,
            vec![part],
            "the ghost held a place the part should have had to itself"
        );
    }
}

#[rstest]
fn given_words_a_human_typed_when_the_runner_looks_then_the_row_waits_for_the_word_that_wrote_it() {
    // A row that is dispatched the moment it is written is a row the human
    // cannot arrange: composing a list is the one moment they are not ready to
    // pay for it.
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
fn given_words_a_human_typed_inside_a_finished_topic_when_the_runner_looks_then_the_topic_is_open_and_nothing_runs()
 {
    // The topic has to open, or the part has no path to the runner at all; but
    // opening is not running, and the line costs nothing until the part is let
    // go.
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    let (part, _) = q.add_child(topic, "lexer").unwrap();
    q.start(part).unwrap();
    q.complete(part, "done").unwrap();
    assert_eq!(q.get(topic).unwrap().state, NodeState::Done);

    let (new, _) = q
        .place_held(Request::task("parse strings"), Position::Into(topic))
        .unwrap();

    assert!(
        !q.get(topic).unwrap().held,
        "the topic stayed shut: the new part has no path to the runner"
    );
    assert_eq!(
        q.get(topic).unwrap().state,
        NodeState::Queued,
        "a topic that took work still says it is finished"
    );
    assert_eq!(
        q.next_queued(),
        None,
        "writing a part started a line of work the human was still composing"
    );

    q.run(new).unwrap();
    assert_eq!(q.next_queued(), Some(new));
}

#[rstest]
fn given_a_topic_with_a_part_running_when_a_part_is_typed_then_the_new_part_waits() {
    // The same key costs the same thing wherever it is pressed: a row typed
    // into a line that is going does not join its motion, because the human
    // cannot read that motion off the screen before pressing Enter (ADR 81).
    let q = Queue::new();
    let (topic, _) = q.topic("parser").unwrap();
    let (part, _) = q.add_child(topic, "the lexer").unwrap();
    q.start(part).unwrap();

    let (new, _) = q
        .place_held(Request::task("parse strings"), Position::Into(topic))
        .unwrap();

    assert!(
        q.get(new).unwrap().held,
        "a part typed into a going line started itself"
    );
    q.complete(part, "done").unwrap();
    assert_eq!(
        q.next_queued(),
        None,
        "the line went on with a part the human had not released"
    );
}

#[rstest]
fn given_a_topic_written_by_a_human_when_it_lands_then_it_is_not_a_held_row() {
    // Held means "the human stopped this line". A place has no round, so a new
    // topic is not stopped: it has not begun, because there is nothing in it.
    let q = Queue::new();

    let (id, _) = q
        .place_held(Request::topic("parser"), Position::Root)
        .unwrap();

    assert!(
        !q.get(id).unwrap().held,
        "a place wore the mark of a stopped line"
    );
    assert_eq!(q.next_queued(), None, "a topic was handed to the runner");
}

#[rstest]
fn given_a_task_when_a_part_is_nested_then_the_part_is_the_queue_s_and_runs() {
    // A part inside a row that is already named is that row's work being
    // divided, not a new thing the human is composing, so it lands free. It
    // also has to: `ready` stops at a held child, so a part that waited would
    // idle the line it belongs to with the reason filed one level down.
    let q = Queue::new();
    let (parent, _) = q.append("write the parser");

    let (part, _) = q.add_child(parent, "the lexer").unwrap();

    assert!(
        !q.get(part).unwrap().held,
        "a part of work already named waited for a keypress"
    );
    assert_eq!(q.next_queued(), Some(part));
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

    // An old snapshot carrying ten thousand paths is trimmed on restore so the
    // next snapshot cannot write them forward forever.
    let mut value: serde_json::Value = serde_json::from_str(&snap).unwrap();
    value["nodes"][id.to_string()]["changed_paths"] = serde_json::json!(paths);
    let restored = Queue::new();
    restored.restore(&value.to_string()).unwrap();
    let back = restored.get(id).unwrap();
    assert_eq!(back.changed, Some(1000));
    assert_eq!(back.changed_paths.len(), node.changed_paths.len());
}

#[rstest]
fn given_a_topic_with_later_parts_when_a_resolve_row_is_opened_then_it_stands_beside_the_row_it_settles()
 {
    let queue = Queue::new();
    let (topic, _) = queue.topic("parser").unwrap();
    let (first, _) = queue.add_child(topic, "first").unwrap();
    let (second, _) = queue.add_child(topic, "second").unwrap();
    let (third, _) = queue.add_child(topic, "third").unwrap();

    let (after, _) = queue
        .add_resolve_after(second, "settle the refused commit")
        .unwrap();
    let (before, _) = queue
        .add_resolve_before(third, "settle the sync conflict")
        .unwrap();

    assert_eq!(
        queue.get(topic).unwrap().children,
        vec![first, second, after, before, third],
        "a resolve row did not stand beside the row it settles"
    );
    let followed = queue.get(after).unwrap();
    assert!(followed.resolve, "the follow-up is not a resolve row");
    assert_eq!(
        followed.opened_after,
        Some(second),
        "the follow-up does not name the row it followed"
    );
    let awaited = queue.get(before).unwrap();
    assert!(awaited.resolve, "the conflict row is not a resolve row");
    assert_eq!(
        awaited.opened_after,
        Some(third),
        "the conflict row does not name the row that met it"
    );
}
