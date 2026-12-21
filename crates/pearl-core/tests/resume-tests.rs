//! Stories for resuming the work that had stopped, in every topic at once.
//!
//! A resume puts every unfinished row back held, so the list is a record of
//! the work and not a run that begins by itself. `! resume` brings back the
//! rows that had already begun -- paused, or waiting on a question -- while the
//! held `⋄` rows that never began stay for their own key.

use pearl_core::{NodeState, Queue};
use pearl_gwt::gwt;

/// Two topics, each with one paused task, read back the way a launch reads it.
fn resumed_two_topics() -> (Queue, Vec<pearl_core::NodeId>, Vec<pearl_core::NodeId>) {
    let source = Queue::new();
    let (alpha, _) = source.topic("alpha").unwrap();
    let (a1, _) = source.add_child(alpha, "alpha work").unwrap();
    let (beta, _) = source.topic("beta").unwrap();
    let (b1, _) = source.add_child(beta, "beta work").unwrap();
    for part in [a1, b1] {
        source.start(part).unwrap();
        source.hold(part, "stopped mid-row").unwrap();
    }
    let q = Queue::new();
    q.restore(&source.snapshot()).unwrap();
    (q, vec![alpha, a1], vec![beta, b1])
}

gwt! {
    given "a resumed list with two topics that each have paused work"
    when "the human resumes stopped work"
    then "both paused lines go on, and each still runs one round at a time" {
        let (q, alpha, beta) = resumed_two_topics();

        let resumed = q.resume_stopped();

        assert_eq!(resumed.rows, 2, "not every paused task ran: {resumed:?}");
        assert!(!q.get(alpha[0]).unwrap().held, "the first topic stayed shut");
        assert!(!q.get(alpha[1]).unwrap().held, "the first topic's work stayed held");
        assert!(!q.get(beta[0]).unwrap().held, "the second topic stayed shut");
        assert!(!q.get(beta[1]).unwrap().held, "the second topic's work stayed held");
        assert_eq!(q.next_queued(), Some(alpha[1]), "the first line did not go first");
        assert_eq!(
            q.next_queued_except(&[q.line_of(alpha[1])]),
            Some(beta[1]),
            "the runner cannot give the second line its own round"
        );
    }
}

gwt! {
    given "a resumed list whose rows were only held before they ever began"
    when "the human resumes stopped work"
    then "none of the diamonds starts, and the key is not offered" {
        let source = Queue::new();
        let (a, _) = source.append("earlier work");
        let (b, _) = source.append("chosen work");
        let (c, _) = source.append("later work");
        let q = Queue::new();
        q.restore(&source.snapshot()).unwrap();

        assert!(
            !q.can_resume_stopped(),
            "the key was offered over rows that have not begun"
        );
        let resumed = q.resume_stopped();

        assert_eq!(resumed.rows, 0, "a held row was started: {resumed:?}");
        for id in [a, b, c] {
            assert!(q.get(id).unwrap().held, "a held row left the human's hand");
        }
        assert_eq!(q.next_queued(), None, "a held row became work again");
    }
}

gwt! {
    given "a restored list where a waiting row is both held and paused, inside a held topic"
    when "the human resumes stopped work"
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

        let resumed = q.resume_stopped();

        assert_eq!(resumed.rows, 1, "the count is not of rows: {resumed:?}");
        assert!(!q.get(topic).unwrap().held, "the place still holds its paused part");
        assert_eq!(q.get(second).unwrap().state, NodeState::Queued);
        assert!(!q.get(second).unwrap().held);
        assert!(
            q.get(first).unwrap().held,
            "a held row that never began was started"
        );
        let resumes = resumed
            .events
            .iter()
            .filter(|e| matches!(e, pearl_core::Event::Resumed { id } if *id == second))
            .count();
        assert_eq!(resumes, 1, "one row was resumed twice: {resumed:?}");
    }
}

gwt! {
    given "a restored row left waiting on a question"
    when "the human resumes stopped work"
    then "the surface is told that a question went with the row" {
        let source = Queue::new();
        let (id, _) = source.append("which file?");
        source.start(id).unwrap();
        source.steer(id, "the tools one, as you said").unwrap();
        source.ask(id, "which file do you mean?").unwrap();
        let q = Queue::new();
        q.restore(&source.snapshot()).unwrap();

        let resumed = q.resume_stopped();

        assert_eq!(resumed.dropped_questions, 1, "a question went silently: {resumed:?}");
        assert_eq!(resumed.rows, 1);
        assert_eq!(q.get(id).unwrap().state, NodeState::Queued);
        assert_eq!(q.get(id).unwrap().question, None);
        assert_eq!(q.get(id).unwrap().steering.len(), 1, "the answer was lost");
    }
}

gwt! {
    given "a resume that left a paused row"
    when "the human resumes stopped work"
    then "the paused row is back in the line" {
        let source = Queue::new();
        let (id, _) = source.append("write the parser");
        source.start(id).unwrap();
        source.hold(id, "stopped at the lexer").unwrap();
        let q = Queue::new();
        q.restore(&source.snapshot()).unwrap();

        assert_eq!(q.get(id).unwrap().state, NodeState::Paused);
        q.resume_stopped();

        assert_eq!(q.get(id).unwrap().state, NodeState::Queued);
        assert!(!q.get(id).unwrap().held);
        assert_eq!(q.next_queued(), Some(id));
    }
}

gwt! {
    given "a row that has already finished"
    when "the human resumes stopped work"
    then "it is not work again and the count leaves it out" {
        let source = Queue::new();
        let (id, _) = source.append("already answered");
        source.start(id).unwrap();
        source.complete(id, "done").unwrap();
        let q = Queue::new();
        q.restore(&source.snapshot()).unwrap();

        let resumed = q.resume_stopped();

        assert_eq!(resumed.rows, 0, "a finished row was counted as work: {resumed:?}");
        assert!(resumed.events.is_empty(), "a settled row raised events: {resumed:?}");
        assert_eq!(q.get(id).unwrap().state, NodeState::Done);
        assert!(q.next_queued().is_none(), "an answer became work again");
    }
}

gwt! {
    given "a resumed list whose paused rows were all let go"
    when "the human resumes again"
    then "nothing is left to start, and the key is no longer offered" {
        let source = Queue::new();
        let (first, _) = source.append("first");
        let (second, _) = source.append("second");
        for id in [first, second] {
            source.start(id).unwrap();
            source.hold(id, "stopped mid-row").unwrap();
        }
        let q = Queue::new();
        q.restore(&source.snapshot()).unwrap();

        assert!(q.can_resume_stopped(), "the key was not offered over paused rows");
        let resumed = q.resume_stopped();
        assert_eq!(resumed.rows, 2);

        assert!(
            !q.can_resume_stopped(),
            "the key is still offered with nothing left to resume"
        );
        let again = q.resume_stopped();
        assert_eq!(again.rows, 0, "an empty press claimed rows would run: {again:?}");
        assert!(again.events.is_empty(), "an empty press raised events: {again:?}");
    }
}
