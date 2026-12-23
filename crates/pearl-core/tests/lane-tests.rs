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
