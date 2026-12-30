//! Story for the cursor after a failed row is retried with `R` and fails
//! again: the retry target must stay under the cursor so a second `R` still
//! reaches the same row instead of the cursor jumping to the next row with
//! work.

use crossterm::event::KeyCode;
use pearl_core::{NodeState, Queue};
use pearl_gwt::gwt;
use pearl_ui::{App, key, screen};

gwt! {
    given "a running row above a queued row on the default line, with the cursor on the running row"
    when "the row fails, the human presses R to retry it and the retry fails again"
    then "the cursor stays on that failed row and a second R retries the same row" {
        let queue = Queue::new();
        queue.set_default_line("/repo", "/repo", "main", "abc");
        let (first, _) = queue.append("the work that breaks");
        let (second, _) = queue.append("the row waiting behind it");
        queue.start(first).unwrap();
        queue.focus_on(first).unwrap();
        let mut app = App::new(queue.clone());

        // A frame draws while the first row is running, so the surface sees
        // the state it is about to leave.
        let _ = screen(&app, 120, 30);
        app.follow();

        queue.fail(first, "boom").unwrap();
        let drawn = screen(&app, 120, 30);
        assert!(
            drawn.contains("the work that breaks"),
            "the failed row is not on the screen:\n{drawn}"
        );
        app.follow();
        assert_eq!(
            queue.focus(),
            Some(first),
            "the cursor left the failed row, taking R's target away"
        );

        app.handle_key(key(KeyCode::Char('R')));
        assert_eq!(
            queue.get(first).unwrap().state,
            NodeState::Queued,
            "R did not retry the failed row: {:?}",
            app.notice
        );
        assert_eq!(
            queue.get(second).unwrap().state,
            NodeState::Queued,
            "R landed on the next row instead"
        );

        queue.start(first).unwrap();
        let _ = screen(&app, 120, 30);
        app.follow();
        queue.fail(first, "boom again").unwrap();
        let _ = screen(&app, 120, 30);
        app.follow();
        assert_eq!(
            queue.focus(),
            Some(first),
            "the cursor jumped away when the retried row failed again"
        );

        app.handle_key(key(KeyCode::Char('R')));
        assert_eq!(
            queue.get(first).unwrap().state,
            NodeState::Queued,
            "a second R did not reach the same failed row: {:?}",
            app.notice
        );
        assert_eq!(
            queue.get(second).unwrap().state,
            NodeState::Queued,
            "a second R retried the next row instead"
        );
    }
}
