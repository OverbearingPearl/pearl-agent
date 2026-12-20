//! Stories for starting a resumed list from a chosen row.
//!
//! A resume puts every unfinished row back held, so the list is a record of
//! the work and not a run that begins by itself. Nothing in the queue before
//! this action says where the human wants to pick it up again.

use pearl_core::{NodeState, Queue, QueueError};
use pearl_gwt::gwt;

/// A list left by an earlier run, then read back the way a launch reads it.
fn resumed_three() -> (Queue, Vec<pearl_core::NodeId>) {
    let source = Queue::new();
    let (a, _) = source.append("earlier work");
    let (b, _) = source.append("chosen work");
    let (c, _) = source.append("later work");
    let snapshot = source.snapshot();
    let q = Queue::new();
    q.restore(&snapshot).expect("the list did not come back");
    (q, vec![a, b, c])
}

gwt! {
    given "a resumed list with every unfinished row held"
    when "the human starts from the middle row"
    then "that row and the ones after it run while the earlier ones stay held" {
        let (q, ids) = resumed_three();
        q.focus_on(ids[1]).unwrap();

        q.start_from(ids[1]).unwrap();

        assert_eq!(q.next_queued(), Some(ids[1]), "the chosen row did not go first");
        assert!(q.get(ids[0]).unwrap().held, "an earlier row began on its own");
        assert!(!q.get(ids[1]).unwrap().held, "the chosen row is still held");
        assert!(!q.get(ids[2]).unwrap().held, "a later row is still held");
    }
}

gwt! {
    given "a resumed row inside a held topic"
    when "the human starts from that row"
    then "the topic opens and the chosen row goes before its earlier part" {
        let source = Queue::new();
        let (topic, _) = source.append("console");
        let (first, _) = source.add_child(topic, "earlier part").unwrap();
        let (second, _) = source.add_child(topic, "chosen part").unwrap();
        let snapshot = source.snapshot();
        let q = Queue::new();
        q.restore(&snapshot).unwrap();
        q.focus_on(second).unwrap();

        q.start_from(second).unwrap();

        assert!(!q.get(topic).unwrap().held, "the place still holds its parts");
        assert!(q.get(first).unwrap().held, "the earlier part began on its own");
        assert!(!q.get(second).unwrap().held, "the chosen part is still held");
        assert_eq!(q.next_queued(), Some(second));
    }
}

gwt! {
    given "a restored row that was paused before the break"
    when "the human starts from it"
    then "it waits in line with the work it had already done" {
        let source = Queue::new();
        let (id, _) = source.append("write the parser");
        source.start(id).unwrap();
        source.hold(id, "stopped at the lexer").unwrap();
        let snapshot = source.snapshot();
        let q = Queue::new();
        q.restore(&snapshot).unwrap();

        assert_eq!(q.get(id).unwrap().state, NodeState::Paused);
        q.start_from(id).unwrap();

        assert_eq!(q.get(id).unwrap().state, NodeState::Queued);
        assert!(!q.get(id).unwrap().held);
        assert_eq!(q.next_queued(), Some(id));
    }
}

gwt! {
    given "a restored row left waiting on a question"
    when "the human starts from it"
    then "the answer they already gave goes back into the queue with the row" {
        let source = Queue::new();
        let (id, _) = source.append("which file?");
        source.start(id).unwrap();
        source.steer(id, "the tools one, as you said").unwrap();
        source.ask(id, "which file do you mean?").unwrap();
        let snapshot = source.snapshot();
        let q = Queue::new();
        q.restore(&snapshot).unwrap();

        q.start_from(id).unwrap();

        assert_eq!(q.get(id).unwrap().state, NodeState::Queued);
        assert_eq!(q.get(id).unwrap().question, None);
        assert_eq!(q.get(id).unwrap().steering.len(), 1, "the answer was lost");
        assert_eq!(q.next_queued(), Some(id));
    }
}

gwt! {
    given "a finished row"
    when "the human starts from it"
    then "the queue refuses and names a row that has not settled" {
        let source = Queue::new();
        let (id, _) = source.append("already answered");
        source.start(id).unwrap();
        source.complete(id, "done").unwrap();
        let q = Queue::new();
        q.restore(&source.snapshot()).unwrap();

        let refused = q.start_from(id);

        assert!(
            matches!(refused, Err(QueueError::WrongState { .. })),
            "a finished row was started: {refused:?}"
        );
        assert!(q.next_queued().is_none(), "an answer became work again");
    }
}

gwt! {
    given "a restored list where the chosen row is both held and paused, inside a held topic"
    when "the human starts from that row"
    then "the count is of rows that will run: no topic and no row counted twice" {
        let source = Queue::new();
        let (topic, _) = source.topic("console").unwrap();
        let (first, _) = source.add_child(topic, "earlier part").unwrap();
        let (second, _) = source.add_child(topic, "chosen part").unwrap();
        source.start(second).unwrap();
        // A row a launch held and a pause stopped: two facts about one row.
        source.hold(second, "stopped at the lexer").unwrap();
        let q = Queue::new();
        q.restore(&source.snapshot()).unwrap();
        q.focus_on(second).unwrap();

        let started = q.start_from(second).unwrap();

        assert_eq!(started.rows, 1, "the count is not of rows: {started:?}");
        assert_eq!(started.stayed, 1, "the earlier part was not counted as staying");
        assert!(!q.get(second).unwrap().held);
        assert_eq!(q.get(second).unwrap().state, NodeState::Queued);
        assert_eq!(q.get(second).unwrap().state, NodeState::Queued);
        assert!(q.get(first).unwrap().held, "an earlier part began on its own");
        let resumes = started
            .events
            .iter()
            .filter(|e| matches!(e, pearl_core::Event::Resumed { id } if *id == second))
            .count();
        assert_eq!(resumes, 1, "one row was resumed twice: {started:?}");
    }
}

gwt! {
    given "a restored list whose chosen row waits on a question"
    when "the human starts from it"
    then "the surface is told that a question went with the row" {
        let source = Queue::new();
        let (id, _) = source.append("which file?");
        source.start(id).unwrap();
        source.ask(id, "which file do you mean?").unwrap();
        let q = Queue::new();
        q.restore(&source.snapshot()).unwrap();

        let started = q.start_from(id).unwrap();

        assert_eq!(started.dropped_questions, 1, "a question went silently: {started:?}");
        assert_eq!(started.rows, 1);
    }
}

gwt! {
    given "a restored list whose chosen row is already free"
    when "the human starts from it again"
    then "nothing is left to start, and the key is no longer offered" {
        let q = Queue::new();
        let (a, _) = q.append("first");
        let (b, _) = q.append("second");
        let q = {
            let snapshot = q.snapshot();
            let fresh = Queue::new();
            fresh.restore(&snapshot).unwrap();
            fresh
        };
        let _ = a;

        assert!(q.can_start_from(b), "the key was not offered on a held row");
        let started = q.start_from(b).unwrap();
        assert_eq!(started.rows, 1);
        assert_eq!(started.stayed, 1, "the row before was not counted as staying");

        assert!(
            !q.can_start_from(b),
            "the key is still offered with nothing left to free"
        );
        let again = q.start_from(b).unwrap();
        assert_eq!(again.rows, 0, "an empty press claimed rows would run: {again:?}");
        assert!(again.events.is_empty(), "an empty press raised events: {again:?}");
    }
}
