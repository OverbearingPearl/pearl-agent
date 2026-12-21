//! Stories for resuming the work that had stopped, on every fixed line at once.
//!
//! A resume puts every unfinished row back held, so the list is a record of
//! the work and not a run that begins by itself. `! resume` brings back the
//! rows that had already begun -- paused, or waiting on a question -- while the
//! held `⋄` rows that never began stay for their own key.

use pearl_core::{Line, NodeState, Position, Queue, Request};
use pearl_gwt::gwt;

/// Two fixed work lines, each with one paused task, read back the way a
/// launch reads it.
fn resumed_two_lines() -> (Queue, pearl_core::NodeId, pearl_core::NodeId) {
    let source = Queue::new();
    let alpha = source.add_line(Line::new("alpha", "/r", "/r-alpha", "alpha", "", true));
    let beta = source.add_line(Line::new("beta", "/r", "/r-beta", "beta", "", true));
    let (a1, _) = source
        .place(Request::task("alpha work").with_line(alpha), Position::Last)
        .unwrap();
    let (b1, _) = source
        .place(Request::task("beta work").with_line(beta), Position::Last)
        .unwrap();
    for part in [a1, b1] {
        source.start(part).unwrap();
        source.hold(part, "stopped mid-row").unwrap();
    }
    let q = Queue::new();
    q.restore(&source.snapshot()).unwrap();
    (q, a1, b1)
}

gwt! {
    given "a resumed list with two fixed lines that each have paused work"
    when "the human resumes stopped work"
    then "both paused lines go on, and each still runs one round at a time" {
        let (q, a1, b1) = resumed_two_lines();

        let resumed = q.resume_stopped();

        assert_eq!(resumed.rows, 2, "not every paused task ran: {resumed:?}");
        assert!(!q.get(a1).unwrap().held, "the first line's work stayed held");
        assert!(!q.get(b1).unwrap().held, "the second line's work stayed held");
        assert_eq!(q.next_queued(), Some(a1), "the first line did not go first");
        assert_eq!(
            q.next_queued_except(&[q.line_of(a1)]),
            Some(b1),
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

        assert_eq!(resumed.rows, 0, "a row held by the human was started: {resumed:?}");
        for id in [a, b, c] {
            assert!(q.get(id).unwrap().held, "a held row was released by the human");
        }
        assert_eq!(q.next_queued(), None, "a held row became work again");
    }
}

gwt! {
    given "a restored list where a waiting row is both held and paused"
    when "the human resumes stopped work"
    then "the count is of rows that will run: no row counted twice" {
        let source = Queue::new();
        let (first, _) = source.append("earlier part");
        let (second, _) = source.append("chosen part");
        source.start(second).unwrap();
        // A row a launch held and a pause stopped: two facts about one row.
        source.hold(second, "stopped at the lexer").unwrap();
        let q = Queue::new();
        q.restore(&source.snapshot()).unwrap();

        let resumed = q.resume_stopped();

        assert_eq!(resumed.rows, 1, "the count is not of rows: {resumed:?}");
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
