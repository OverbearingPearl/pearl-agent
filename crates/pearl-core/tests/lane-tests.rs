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
