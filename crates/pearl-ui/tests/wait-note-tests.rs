//! Stories for the wait phrase the list draws at the end of a row: a row the
//! dispatch scan will not take yet says what it is waiting for, in the words of
//! the same reason the runner reads, and a row that owes no wait says nothing.

use pearl_core::{Line, Position, Queue, Request};
use pearl_gwt::gwt;
use pearl_ui::list_lines;

/// The one drawn row for `title`, so a phrase borrowed from a neighbour cannot
/// pass for this row's own.
fn row<'a>(rows: &'a [String], title: &str) -> &'a String {
    rows.iter()
        .find(|row| row.contains(title))
        .unwrap_or_else(|| panic!("{title:?} is not in the list: {rows:#?}"))
}

gwt! {
    given "a parent row still queued on the default line"
    when "its split child sits on a baseline and the list is read back"
    then "the child's row says it waits on its parent and the parent's says nothing" {
        let q = Queue::new();
        let (parent, _) = q.append("sync tokenizer");
        let alpha = q.add_line(Line::baseline("alpha", "/repo/alpha", "alpha"));
        q.fan_out(parent, &[alpha], "sync tokenizer with scanner");
        let rows = list_lines(&q, 120);
        let child = row(&rows, "sync tokenizer with scanner");
        assert!(
            child.contains("waiting on its parent"),
            "the child of a queued parent does not say what it waits for: {child:?}"
        );
        let drawn_parent = row(&rows, "sync tokenizer");
        assert!(
            !drawn_parent.contains("waiting on"),
            "the parent row wears a wait it does not have: {drawn_parent:?}"
        );
        // The child's turn comes the moment the parent starts, and the phrase
        // goes with it: the row and the runner read one reason.
        q.start(parent).unwrap();
        let after = list_lines(&q, 120);
        let child = row(&after, "sync tokenizer with scanner");
        assert!(
            !child.contains("waiting on"),
            "the child still wears a wait after its parent began: {child:?}"
        );
    }
}

gwt! {
    given "a row running on the default line and a row queued behind it"
    when "the list is read back"
    then "the queued row says its line is busy and a row on a free line says nothing" {
        let q = Queue::new();
        let default = q.default_line();
        let (running, _) = q
            .place(
                Request::task("work on the default line").with_line(default),
                Position::Last,
            )
            .unwrap();
        let (queued, _) = q
            .place(
                Request::task("work behind it").with_line(default),
                Position::Last,
            )
            .unwrap();
        let alpha = q.add_line(Line::baseline("alpha", "/repo/alpha", "alpha"));
        let (free, _) = q
            .place(Request::task("work on a free line").with_line(alpha), Position::Last)
            .unwrap();
        q.start(running).unwrap();
        let rows = list_lines(&q, 120);
        let busy = row(&rows, "work behind it");
        assert!(
            busy.contains("line is busy"),
            "a row behind a busy line does not say so: {busy:?}"
        );
        let resting = row(&rows, "work on a free line");
        assert!(
            !resting.contains("waiting") && !resting.contains("line is busy"),
            "a row on a free line wears a wait: {resting:?}"
        );
        // Once the line frees up the phrase goes, so the row and the scan are
        // never of two minds about the same moment.
        q.complete(running, "done").unwrap();
        let after = list_lines(&q, 120);
        let ready = row(&after, "work behind it");
        assert!(
            !ready.contains("line is busy"),
            "the row still says its line is busy after the line settled: {ready:?}"
        );
        let _ = (queued, free);
    }
}

gwt! {
    given "a work line whose row is still queued and a merge of it asked for"
    when "the list is read back"
    then "the merge row says it waits on the source line and the baseline's rows say nothing" {
        let q = Queue::new();
        q.set_default_line("/repo", "/repo", "main", "abc");
        let (task, _) = q.append("refactor the loop");
        let line = q.add_line(Line::new("topic", "/repo", "/wt", "pearl/topic", "abc", true));
        q.assign_line(task, line).unwrap();
        assert!(q.request_merge(line), "the merge of a live line is refused");
        let merge = q.merge_row_for(line).expect("no merge row was queued");
        let rows = list_lines(&q, 120);
        let drawn_merge = row(&rows, "Merge pearl/topic into main");
        assert!(
            drawn_merge.contains("waiting on the source line"),
            "a merge held back by its own source line does not say so: {drawn_merge:?}"
        );
        for other in &rows {
            if other.is_empty() || other.contains("Merge pearl/topic into main") {
                continue;
            }
            assert!(
                !other.contains("waiting on the source line"),
                "a row that owes the source line no wait wears the phrase: {other:?}"
            );
        }
        // The phrase goes when the source line settles, because the merge is
        // then the scan's own next row rather than a row put off by it.
        q.start(task).unwrap();
        q.complete(task, "done").unwrap();
        let after = list_lines(&q, 120);
        let drawn_merge = row(&after, "Merge pearl/topic into main");
        assert!(
            !drawn_merge.contains("waiting on the source line"),
            "the merge still says it waits after its source line settled: {drawn_merge:?}"
        );
        let _ = merge;
    }
}
