//! Stories for reading why a queued row has not run yet. The answer is the
//! dispatch scan's own criterion, so a row the scan skips has a reason and a
//! row it hands out has none.

use pearl_core::{Line, NodeId, Position, Queue, Request, WaitReason};
use pearl_gwt::gwt;

gwt! {
    given "a row whose line a lane holds"
    when "its wait is read"
    then "the answer is the line, and the row of the other line has none" {
        let q = Queue::new();
        let (loose, _) = q.append("a loose row");
        let alpha = q.add_line(Line::new("alpha", "/r", "/r-alpha", "alpha", "", true));
        let (part, _) = q
            .place(Request::task("a part").with_line(alpha), Position::Last)
            .unwrap();
        let default = q.default_line();
        assert_eq!(
            q.wait_reason(loose, &[Some(default)]),
            Some(WaitReason::LineBusy),
            "a held line is what the loose row waits for"
        );
        assert_eq!(
            q.wait_reason(part, &[Some(default)]),
            None,
            "a held line elsewhere is not this row's wait"
        );
        assert_eq!(q.next_queued_except(&[Some(default)]), Some(part));
    }
}

gwt! {
    given "a row split off a parent that has not started"
    when "its wait is read"
    then "the answer names the parent until the parent starts" {
        let q = Queue::new();
        let (parent, _) = q.append("sync tokenizer");
        // A split lands on a baseline only; a workline target is refused.
        let alpha = q.add_line(Line::baseline("alpha", "/r", "alpha"));
        let group = NodeId::new();
        let (child, _) = q.place_split(group, parent, alpha, "sync tokenizer").unwrap();
        assert_eq!(
            q.wait_reason(child, &[]),
            Some(WaitReason::ParentQueued(parent)),
            "a child of a queued parent has no turn yet"
        );
        q.start(parent).unwrap();
        assert_eq!(
            q.wait_reason(child, &[]),
            None,
            "the child's turn comes once the parent has begun"
        );
        assert_eq!(q.next_queued(), Some(child));
    }
}

gwt! {
    given "a merge row whose source line still holds a queued row"
    when "its wait is read"
    then "the answer names the source line until that line settles" {
        let q = Queue::new();
        q.set_default_line("/repo", "/repo", "main", "abc");
        let (row, _) = q.append("refactor the loop");
        let line = q.add_line(Line::new("topic", "/repo", "/wt", "pearl/topic", "abc", true));
        q.assign_line(row, line).unwrap();
        assert!(q.request_merge(line));
        let merge = q.merge_row_for(line).expect("no merge row was queued");
        assert_eq!(
            q.wait_reason(merge, &[]),
            Some(WaitReason::SourceBusy(line)),
            "a merge waited on a source line that still has work"
        );
        q.start(row).unwrap();
        q.complete(row, "done").unwrap();
        assert_eq!(
            q.wait_reason(merge, &[]),
            None,
            "the merge row is runnable once the source line is idle"
        );
        assert_eq!(q.next_queued(), Some(merge));
    }
}

gwt! {
    given "a row the human holds"
    when "its wait is read"
    then "the answer is the hold, and a settled row has no turn owed it" {
        let q = Queue::new();
        let (row, _) = q.append("wait for me");
        q.hold(row, "").unwrap();
        assert_eq!(
            q.wait_reason(row, &[]),
            Some(WaitReason::Held),
            "a held row waits for a press, not for a lane"
        );
        let default = q.default_line();
        assert_eq!(
            q.wait_reason(row, &[Some(default)]),
            Some(WaitReason::Held),
            "the hold is read before the line"
        );
        q.run(row).unwrap();
        q.start(row).unwrap();
        q.complete(row, "settled").unwrap();
        assert_eq!(
            q.wait_reason(row, &[]),
            Some(WaitReason::NotQueued),
            "a settled row is owed no turn"
        );
    }
}
