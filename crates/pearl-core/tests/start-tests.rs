//! Stories for letting every stopped row go on at once.
//!
//! A resume puts every unfinished row back held, so the list is a record of
//! the work and not a run that begins by itself. The key that starts it again
//! is about the whole list: a resumed list often has more than one topic
//! waiting, and one press has to reach all of them.

use pearl_core::{NodeState, Queue};
use pearl_gwt::gwt;

/// Two topics, each with one waiting task, read back the way a launch reads it.
fn resumed_two_topics() -> (Queue, Vec<pearl_core::NodeId>, Vec<pearl_core::NodeId>) {
    let source = Queue::new();
    let (alpha, _) = source.topic("alpha").unwrap();
    let (a1, _) = source.add_child(alpha, "alpha work").unwrap();
    let (beta, _) = source.topic("beta").unwrap();
    let (b1, _) = source.add_child(beta, "beta work").unwrap();
    let q = Queue::new();
    q.restore(&source.snapshot()).unwrap();
    (q, vec![alpha, a1], vec![beta, b1])
}

gwt! {
    given "a resumed list with two topics that each have work waiting"
    when "the human runs all"
    then "both lines go on, and each still runs one round at a time" {
        let (q, alpha, beta) = resumed_two_topics();

        let started = q.start_all();

        assert_eq!(started.rows, 2, "not every waiting task ran: {started:?}");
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
    given "a resumed list with every unfinished row held"
    when "the human runs all"
    then "every row goes, not only the tail of one level" {
        let source = Queue::new();
        let (a, _) = source.append("earlier work");
        let (b, _) = source.append("chosen work");
        let (c, _) = source.append("later work");
        let q = Queue::new();
        q.restore(&source.snapshot()).unwrap();

        let started = q.start_all();

        assert_eq!(started.rows, 3, "a row was left behind: {started:?}");
        for id in [a, b, c] {
            assert!(!q.get(id).unwrap().held, "a row stayed held");
        }
        assert_eq!(q.next_queued(), Some(a), "the list did not start at its head");
    }
}

gwt! {
    given "a restored list where a waiting row is both held and paused, inside a held topic"
    when "the human runs all"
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

        let started = q.start_all();

        assert_eq!(started.rows, 2, "the count is not of rows: {started:?}");
        assert!(!q.get(topic).unwrap().held, "the place still holds its parts");
        assert_eq!(q.get(second).unwrap().state, NodeState::Queued);
        assert!(!q.get(second).unwrap().held);
        assert!(!q.get(first).unwrap().held);
        let resumes = started
            .events
            .iter()
            .filter(|e| matches!(e, pearl_core::Event::Resumed { id } if *id == second))
            .count();
        assert_eq!(resumes, 1, "one row was resumed twice: {started:?}");
    }
}

gwt! {
    given "a restored row left waiting on a question"
    when "the human runs all"
    then "the surface is told that a question went with the row" {
        let source = Queue::new();
        let (id, _) = source.append("which file?");
        source.start(id).unwrap();
        source.steer(id, "the tools one, as you said").unwrap();
        source.ask(id, "which file do you mean?").unwrap();
        let q = Queue::new();
        q.restore(&source.snapshot()).unwrap();

        let started = q.start_all();

        assert_eq!(started.dropped_questions, 1, "a question went silently: {started:?}");
        assert_eq!(started.rows, 1);
        assert_eq!(q.get(id).unwrap().state, NodeState::Queued);
        assert_eq!(q.get(id).unwrap().question, None);
        assert_eq!(q.get(id).unwrap().steering.len(), 1, "the answer was lost");
    }
}

gwt! {
    given "a resume that left a paused row"
    when "the human runs all"
    then "the paused row is back in the line" {
        let source = Queue::new();
        let (id, _) = source.append("write the parser");
        source.start(id).unwrap();
        source.hold(id, "stopped at the lexer").unwrap();
        let q = Queue::new();
        q.restore(&source.snapshot()).unwrap();

        assert_eq!(q.get(id).unwrap().state, NodeState::Paused);
        q.start_all();

        assert_eq!(q.get(id).unwrap().state, NodeState::Queued);
        assert!(!q.get(id).unwrap().held);
        assert_eq!(q.next_queued(), Some(id));
    }
}

gwt! {
    given "a row that has already finished"
    when "the human runs all"
    then "it is not work again and the count leaves it out" {
        let source = Queue::new();
        let (id, _) = source.append("already answered");
        source.start(id).unwrap();
        source.complete(id, "done").unwrap();
        let q = Queue::new();
        q.restore(&source.snapshot()).unwrap();

        let started = q.start_all();

        assert_eq!(started.rows, 0, "a finished row was counted as work: {started:?}");
        assert!(started.events.is_empty(), "a settled row raised events: {started:?}");
        assert_eq!(q.get(id).unwrap().state, NodeState::Done);
        assert!(q.next_queued().is_none(), "an answer became work again");
    }
}

gwt! {
    given "a resumed list whose rows were all let go"
    when "the human runs all again"
    then "nothing is left to start, and the key is no longer offered" {
        let source = Queue::new();
        source.append("first");
        source.append("second");
        let q = Queue::new();
        q.restore(&source.snapshot()).unwrap();

        assert!(q.can_start_all(), "the key was not offered over a held list");
        let started = q.start_all();
        assert_eq!(started.rows, 2);

        assert!(
            !q.can_start_all(),
            "the key is still offered with nothing left to free"
        );
        let again = q.start_all();
        assert_eq!(again.rows, 0, "an empty press claimed rows would run: {again:?}");
        assert!(again.events.is_empty(), "an empty press raised events: {again:?}");
    }
}
