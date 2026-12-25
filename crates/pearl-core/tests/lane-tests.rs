//! Stories for fixed work lines: every row belongs to a line, a bare row shares
//! the default line, and two lines may run at once while two rows of one line
//! may not.

use pearl_core::{Line, Position, Queue, Request};
use pearl_gwt::gwt;

gwt! {
    given "a loose row and a row on its own fixed line"
    when "the next row is chosen"
    then "the loose row goes first" {
        let q = Queue::new();
        let (loose, _) = q.append("a loose row");
        let alpha = q.add_line(Line::new("alpha", "/r", "/r-alpha", "alpha", "", true));
        let (part, _) = q
            .place(Request::task("a part").with_line(alpha), Position::Last)
            .unwrap();
        assert_eq!(q.next_queued(), Some(loose));
        assert_eq!(q.line_of(part), Some(alpha));
        assert_eq!(q.line_of(loose), Some(q.default_line()));
    }
}

gwt! {
    given "the default line is busy"
    when "the next row is chosen"
    then "a row of another line goes" {
        let q = Queue::new();
        let (_loose, _) = q.append("a loose row");
        let alpha = q.add_line(Line::new("alpha", "/r", "/r-alpha", "alpha", "", true));
        let (part, _) = q
            .place(Request::task("a part").with_line(alpha), Position::Last)
            .unwrap();
        let default = q.default_line();
        assert_eq!(q.next_queued_except(&[Some(default)]), Some(part));
    }
}

gwt! {
    given "one fixed line is busy"
    when "the next row is chosen"
    then "a row of the other line goes" {
        let q = Queue::new();
        let a = q.add_line(Line::new("a", "/r", "/r-a", "a", "", true));
        let b = q.add_line(Line::new("b", "/r", "/r-b", "b", "", true));
        let (_part_a, _) = q
            .place(Request::task("a part").with_line(a), Position::Last)
            .unwrap();
        let (part_b, _) = q
            .place(Request::task("b part").with_line(b), Position::Last)
            .unwrap();
        assert_eq!(q.next_queued_except(&[Some(a)]), Some(part_b));
    }
}

gwt! {
    given "both lines are busy"
    when "the next row is chosen"
    then "nothing is handed out" {
        let q = Queue::new();
        let (_loose, _) = q.append("a loose row");
        let alpha = q.add_line(Line::new("alpha", "/r", "/r-alpha", "alpha", "", true));
        let (_part, _) = q
            .place(Request::task("a part").with_line(alpha), Position::Last)
            .unwrap();
        let default = q.default_line();
        assert_eq!(q.next_queued_except(&[Some(default), Some(alpha)]), None);
    }
}

gwt! {
    given "a row on a fixed line"
    when "it is assigned to another line"
    then "the row follows the line it was given" {
        let q = Queue::new();
        let a = q.add_line(Line::new("a", "/r", "/r-a", "a", "", true));
        let b = q.add_line(Line::new("b", "/r", "/r-b", "b", "", true));
        let (row, _) = q
            .place(Request::task("moves").with_line(a), Position::Last)
            .unwrap();
        q.assign_line(row, b).unwrap();
        assert_eq!(q.line_of(row), Some(b));
    }
}

gwt! {
    given "no line with that name"
    when "a row is assigned to it"
    then "the queue refuses and keeps the old line" {
        let q = Queue::new();
        let (row, _) = q.append("stays put");
        let before = q.line_of(row);
        let unknown = pearl_core::NodeId::new();
        assert!(q.assign_line(row, unknown).is_err());
        assert_eq!(q.line_of(row), before);
    }
}

gwt! {
    given "an answer on one line and a second line to carry it to"
    when "the answer is carried"
    then "a held row opens on the second line and the source stays put" {
        let q = Queue::new();
        let alpha = q.default_line();
        let (source, _) = q.place(Request::task("the source"), Position::Last).unwrap();
        let beta = q.add_line(Line::new("beta", "/r", "/r-beta", "beta", "", true));
        let (carried, _) = q.carry_to(source, beta, "carried over").unwrap();
        assert_eq!(q.line_of(carried), Some(beta));
        assert_eq!(q.line_of(source), Some(alpha));
        assert!(q.guarded(carried));
        let from = q.with_task(carried, |node| node.and_then(|n| n.carried_from));
        assert_eq!(from, Some(source));
    }
}

gwt! {
    given "a carried row and the rows that preceded its source"
    when "the carrier's context is chosen"
    then "it reads its own line and the source's line up to the source" {
        let q = Queue::new();
        let (early, _) = q.place(Request::task("early"), Position::Last).unwrap();
        let (source, _) = q.place(Request::task("the source"), Position::Last).unwrap();
        let beta = q.add_line(Line::new("beta", "/r", "/r-beta", "beta", "", true));
        let (there, _) = q
            .place(Request::task("own work").with_line(beta), Position::Last)
            .unwrap();
        let (carried, _) = q.carry_to(source, beta, "carried over").unwrap();
        let (later, _) = q
            .place(Request::task("after").with_line(beta), Position::Last)
            .unwrap();
        let seen = q.context_tasks(carried);
        for id in [early, source, there, carried] {
            assert!(seen.contains(&id.to_string()), "{id} should be read");
        }
        assert!(!seen.contains(&later.to_string()), "a later row is not context");
        let plain = q.context_tasks(later);
        assert!(!plain.contains(&source.to_string()), "a plain row reads its own line only");
    }
}

gwt! {
    given "a row on the line the human points at"
    when "it is carried onto that same line"
    then "the carry is refused and nothing is placed" {
        let q = Queue::new();
        let alpha = q.default_line();
        let (source, _) = q.place(Request::task("the source"), Position::Last).unwrap();
        let before = q.len();
        assert!(q.carry_to(source, alpha, "same line").is_err());
        assert_eq!(q.len(), before);
    }
}

gwt! {
    given "an answer on one line that names another line's worktree"
    when "its offers are carried"
    then "a held carrier opens there once and a second reading opens nothing" {
        let q = Queue::new();
        let beta = q.add_line(Line::new("beta", "/r", "/r-beta", "beta", "", true));
        let (source, _) = q.place(Request::task("the source"), Position::Last).unwrap();
        q.start(source).unwrap();
        q.complete(source, "the fix is in /r-beta now").unwrap();
        let first = q.carry_offers(source).unwrap();
        assert!(first.iter().any(|e| matches!(e, pearl_core::Event::Appended { .. })));
        let carriers: Vec<_> = q
            .view()
            .into_iter()
            .filter(|n| n.carried_from == Some(source))
            .collect();
        assert_eq!(carriers.len(), 1);
        assert_eq!(q.line_of(carriers[0].id), Some(beta));
        assert!(carriers[0].held);
        assert!(q.carry_offers(source).unwrap().is_empty());
        assert_eq!(
            q.view()
                .into_iter()
                .filter(|n| n.carried_from == Some(source))
                .count(),
            1
        );
    }
}

gwt! {
    given "a carrier whose source settled again with different words"
    when "its offers are carried again"
    then "the old held carrier is withdrawn and one fresh carrier stands" {
        let q = Queue::new();
        let beta = q.add_line(Line::new("beta", "/r", "/r-beta", "beta", "", true));
        let (source, _) = q.place(Request::task("the source"), Position::Last).unwrap();
        q.start(source).unwrap();
        q.complete(source, "first reading of /r-beta").unwrap();
        q.carry_offers(source).unwrap();
        q.retry(source).unwrap();
        q.start(source).unwrap();
        q.complete(source, "second reading of /r-beta").unwrap();
        q.carry_offers(source).unwrap();
        let carriers: Vec<_> = q
            .view()
            .into_iter()
            .filter(|n| n.carried_from == Some(source))
            .collect();
        assert_eq!(carriers.len(), 1, "the old carrier should be gone");
        assert_eq!(q.line_of(carriers[0].id), Some(beta));
        assert!(carriers[0].held);
        assert_eq!(carriers[0].title.is_empty(), false);
    }
}

gwt! {
    given "a line forked from the last row of another line"
    when "a row on the new line asks for its context"
    then "it reads the source line up to the fork point and not past it" {
        let q = Queue::new();
        let (early, _) = q.place(Request::task("early"), Position::Last).unwrap();
        let (fork_at, _) = q.place(Request::task("the fork point"), Position::Last).unwrap();
        let beta = q.add_line(
            Line::new("beta", "/r", "/r-beta", "beta", "", true)
                .forked_from(fork_at),
        );
        let (first, _) = q
            .place(Request::task("first on fork").with_line(beta), Position::Last)
            .unwrap();
        let (later, _) = q.place(Request::task("after the fork"), Position::Last).unwrap();
        let seen = q.context_tasks(first);
        for id in [early, fork_at, first] {
            assert!(seen.contains(&id.to_string()), "{id} should be read");
        }
        assert!(
            !seen.contains(&later.to_string()),
            "a row written after the fork is not the fork's history"
        );
        let plain = q.context_tasks(later);
        assert!(!plain.contains(&first.to_string()), "the source never sees the fork");
    }
}

gwt! {
    given "a line that already holds another source's carrier"
    when "a second source names that line"
    then "no second carrier piles onto the line" {
        let q = Queue::new();
        let _beta = q.add_line(Line::new("beta", "/r", "/r-beta", "beta", "", true));
        let (a, _) = q.place(Request::task("a"), Position::Last).unwrap();
        q.start(a).unwrap();
        q.complete(a, "work stays in /r-beta").unwrap();
        q.carry_offers(a).unwrap();
        let (_b, _) = q.place(Request::task("b"), Position::Last).unwrap();
        let (c, _) = q.place(Request::task("c"), Position::Last).unwrap();
        q.start(c).unwrap();
        q.complete(c, "also /r-beta").unwrap();
        let before = q.view().len();
        q.carry_offers(c).unwrap();
        assert_eq!(q.view().len(), before, "the line already has a carrier");
    }
}
