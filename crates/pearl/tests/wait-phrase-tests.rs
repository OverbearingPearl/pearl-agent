//! The wait phrase at the product level: a row the dispatch scan will not take
//! yet says why on the surface a human is looking at, in the same words the
//! list draws and the runner reads, and it says nothing once the wait is over.

use pearl_core::{Position, Queue, Request};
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
