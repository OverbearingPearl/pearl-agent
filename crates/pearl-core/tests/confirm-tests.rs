//! Stories for a row that stops before it runs to ask the human whether its
//! work should be dispatched to other lines. The row holds no conversation at
//! that point, so the answer decides where the row runs and is not steered
//! into a turn that never started.

use pearl_core::{NodeState, Queue};
use pearl_gwt::gwt;

gwt! {
    given "a queued row that stopped to ask whether to dispatch it"
    when "the human answers the question"
    then "the row is queued again with the reply on it and nothing steered into a turn" {
        let q = Queue::new();
        let (id, _) = q.append("sync tokenizer with parser");
        q.ask_dispatch(id, "dispatch this row to line:tokenizer, line:parser?")
            .unwrap();
        let asked = q.get(id).unwrap();
        assert_eq!(asked.state, NodeState::AwaitingInput);
        assert!(asked.dispatch_asked);
        assert!(
            asked
                .question
                .as_deref()
                .is_some_and(|q| q.contains("line:tokenizer") && q.contains("line:parser")),
            "the question did not name the lines it would dispatch to"
        );

        q.answer(id, "y").unwrap();
        let replied = q.get(id).unwrap();
        assert_eq!(replied.state, NodeState::Queued);
        assert!(!replied.dispatch_asked);
        assert!(replied.question.is_none());
        assert!(
            replied.steering.is_empty(),
            "a dispatch answer was steered into a conversation that never started"
        );
        assert_eq!(q.take_dispatch_reply(id).as_deref(), Some("y"));
        assert_eq!(
            q.take_dispatch_reply(id),
            None,
            "the reply was read twice"
        );
    }
}

gwt! {
    given "a row whose dispatch question the human said no to"
    when "its dispatch is looked at again"
    then "the refusal is remembered so a later round asks nothing" {
        let q = Queue::new();
        let (id, _) = q.append("sync tokenizer with parser");
        q.ask_dispatch(id, "dispatch this row to line:tokenizer, line:parser?")
            .unwrap();
        q.answer(id, "n").unwrap();
        q.decline_dispatch(id);
        assert!(q.get(id).unwrap().dispatch_declined);
        assert_eq!(q.take_dispatch_reply(id).as_deref(), Some("n"));
    }
}

gwt! {
    given "a row that is already running"
    when "a dispatch question is asked of it"
    then "the queue refuses because a dispatch question belongs to a row that has not run" {
        let q = Queue::new();
        let (id, _) = q.append("work");
        q.start(id).unwrap();
        assert!(
            q.ask_dispatch(id, "dispatch this row to line:tokenizer?").is_err(),
            "a running row accepted a dispatch question"
        );
    }
}

gwt! {
    given "a row that stopped on a question"
    when "it finishes where it stood"
    then "the question goes with the row instead of standing over a row nothing can answer" {
        let q = Queue::new();
        let (id, _) = q.append("sync tokenizer with parser");
        q.start(id).unwrap();
        q.ask(id, "which file?").unwrap();
        // The row is put back to `Running` the way an answer does, and then
        // finishes: a question left behind would outlive the row it belonged
        // to, with no answer able to reach it.
        q.answer(id, "done").unwrap();
        q.complete(id, "all done").unwrap();
        let done = q.get(id).unwrap();
        assert_eq!(done.state, NodeState::Done);
        assert!(
            done.question.is_none(),
            "a finished row still carried the question it stopped on: {:?}",
            done.question
        );
        assert!(
            q.awaiting_question(&[]).is_none(),
            "the surface was still offered a question from a row that is over"
        );
    }
}

gwt! {
    given "a row that stopped on a question"
    when "the human cancels it"
    then "the question goes with the row instead of waiting for an answer that cannot arrive" {
        let q = Queue::new();
        let (id, _) = q.append("sync tokenizer with parser");
        q.start(id).unwrap();
        q.ask(id, "which file?").unwrap();
        q.cancel(id).unwrap();
        let cancelled = q.get(id).unwrap();
        assert_eq!(cancelled.state, NodeState::Cancelled);
        assert!(
            cancelled.question.is_none(),
            "a cancelled row still carried the question it stopped on: {:?}",
            cancelled.question
        );
        assert!(
            q.awaiting_question(&[]).is_none(),
            "the surface was still offered a question from a cancelled row"
        );
    }
}
