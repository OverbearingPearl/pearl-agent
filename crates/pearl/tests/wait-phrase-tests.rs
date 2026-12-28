//! The wait phrase at the product level: a row the dispatch scan will not take
//! yet says why on the surface a human is looking at, in the same words the
//! list draws and the runner reads, and it says nothing once the wait is over.

use pearl_core::{Line, Position, Queue, Request};
use pearl_gwt::gwt;
use pearl_ui::{App, key, screen};

/// The one drawn line that carries `title`, so a phrase borrowed from a
/// neighbouring row cannot pass for this row's own.
fn drawn_row<'a>(drawn: &'a str, title: &str) -> &'a str {
    drawn
        .lines()
        .find(|line| line.contains(title))
        .unwrap_or_else(|| panic!("{title:?} is not on the screen:\n{drawn}"))
}

gwt! {
    given "a row running on the default line and a row queued behind it"
    when "the human presses a key and the frame is read back"
    then "the queued row says its line is busy on the screen and the running row says nothing" {
        let q = Queue::new();
        q.set_default_line("/repo", "/repo", "main", "abc");
        let default = q.default_line();
        let (running, _) = q
            .place(
                Request::task("work on the default line").with_line(default),
                Position::Last,
            )
            .unwrap();
        let (behind, _) = q
            .place(
                Request::task("work behind it").with_line(default),
                Position::Last,
            )
            .unwrap();
        q.start(running).unwrap();

        let mut app = App::new(q.clone());
        app.handle_key(key(crossterm::event::KeyCode::Down));
        let drawn = screen(&app, 140, 40);
        let waiting = drawn_row(&drawn, "work behind it");
        assert!(
            waiting.contains("line is busy"),
            "the queued row does not say on the screen why it has not run: {waiting:?}"
        );
        let live = drawn_row(&drawn, "work on the default line");
        assert!(
            !live.contains("line is busy") && !live.contains("waiting on"),
            "the running row wears a wait it does not have: {live:?}"
        );

        // The phrase belongs to the moment, not to the row: once the line
        // settles the key is pressed again and the words are gone, because the
        // screen and the dispatch scan read one reason.
        q.complete(running, "done").unwrap();
        let mut app = App::new(q.clone());
        app.handle_key(key(crossterm::event::KeyCode::Down));
        let after = screen(&app, 140, 40);
        let ready = drawn_row(&after, "work behind it");
        assert!(
            !ready.contains("line is busy"),
            "the row still says its line is busy after the line settled: {ready:?}"
        );
        let _ = behind;
    }
}

gwt! {
    given "a parent row still queued on the default line and its split child on another baseline"
    when "the human presses a key and the frame is read back"
    then "the child's row says on the screen it waits on its parent and the parent's says nothing" {
        let q = Queue::new();
        let (parent, _) = q.append("sync tokenizer");
        let alpha = q.add_line(Line::baseline("alpha", "/repo/alpha", "alpha"));
        let children = q.fan_out(parent, &[alpha], "sync tokenizer with scanner");
        assert_eq!(children.len(), 1, "the fan-out placed no child on the baseline");

        let mut app = App::new(q.clone());
        app.handle_key(key(crossterm::event::KeyCode::Down));
        let drawn = screen(&app, 140, 40);
        let waiting = drawn_row(&drawn, "sync tokenizer with scanner");
        assert!(
            waiting.contains("waiting on its parent"),
            "the child does not say on the screen what holds it back: {waiting:?}"
        );
        let drawn_parent = drawn_row(&drawn, "sync tokenizer");
        assert!(
            !drawn_parent.contains("waiting on"),
            "the parent row wears a wait it does not have: {drawn_parent:?}"
        );

        // The child's turn comes the moment the parent starts, and the phrase
        // goes with it: the screen and the dispatch scan read one reason.
        q.start(parent).unwrap();
        let mut app = App::new(q.clone());
        app.handle_key(key(crossterm::event::KeyCode::Down));
        let after = screen(&app, 140, 40);
        let ready = drawn_row(&after, "sync tokenizer with scanner");
        assert!(
            !ready.contains("waiting on"),
            "the child still wears a wait after its parent began: {ready:?}"
        );
    }
}

gwt! {
    given "a work line whose row is still queued and a merge of it asked for"
    when "the human presses a key and the frame is read back"
    then "the merge row says on the screen it waits on the source line and no other row says it" {
        let q = Queue::new();
        q.set_default_line("/repo", "/repo", "main", "abc");
        let (task, _) = q.append("refactor the loop");
        let line = q.add_line(Line::new(
            "topic",
            "/repo",
            "/wt",
            "pearl/topic",
            "abc",
            true,
        ));
        q.assign_line(task, line).unwrap();
        assert!(q.request_merge(line), "the merge of a live line is refused");

        let mut app = App::new(q.clone());
        app.handle_key(key(crossterm::event::KeyCode::Down));
        let drawn = screen(&app, 140, 40);
        let merge = drawn_row(&drawn, "Merge pearl/topic into main");
        assert!(
            merge.contains("waiting on the source line"),
            "a merge held back by its own source line does not say so on the screen: {merge:?}"
        );
        for other in drawn.lines() {
            if other.trim().is_empty() || other.contains("Merge pearl/topic into main") {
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
        let mut app = App::new(q.clone());
        app.handle_key(key(crossterm::event::KeyCode::Down));
        let after = screen(&app, 140, 40);
        let merge = drawn_row(&after, "Merge pearl/topic into main");
        assert!(
            !merge.contains("waiting on the source line"),
            "the merge still says it waits after its source line settled: {merge:?}"
        );
    }
}
