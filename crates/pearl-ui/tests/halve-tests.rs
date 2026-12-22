//! Stories for the direct-painted surface: one frame is a full repaint whose
//! cells depend only on the state it was given, never on the frame before it.

use pearl_core::{Position, Queue, Request};
use pearl_gwt::gwt;
use pearl_ui::{App, screen};

gwt! {
    given "a screen that showed one task and a notice"
    when "the task is retitled and the notice changes at the same frame size"
    then "the old words are gone and only the new frame reaches the glass" {
        let queue = Queue::new();
        let (id, _) = queue.append("the first long task title that will be replaced");
        let mut app = App::new(queue);
        app.notice = Some(String::from("first notice that must not linger"));
        let before = screen(&app, 140, 32);
        assert!(before.contains("the first long task title"));
        assert!(before.contains("first notice that must not linger"));

        app.queue.retitle(id, "second").unwrap();
        app.notice = Some(String::from("second"));
        let after = screen(&app, 140, 32);
        assert!(after.contains("second"), "the new state never reached the glass:\n{after}");
        assert!(!after.contains("first long task title"), "a stale title survived the repaint:\n{after}");
        assert!(!after.contains("first notice"), "a stale notice survived the repaint:\n{after}");
    }
}

gwt! {
    given "a queue with a queued row and a held row"
    when "the focus moves between them"
    then "the status row names the action the focused row actually accepts" {
        let queue = Queue::new();
        let (queued, _) = queue.append("queued");
        let (held, _) = queue.place_held(Request::task("held"), Position::Last).unwrap();
        let app = App::new(queue);
        app.queue.focus_on(queued).unwrap();
        let on_queued = screen(&app, 160, 32);
        assert!(on_queued.contains("pause"), "a queued row did not offer pause:\n{on_queued}");
        assert!(!on_queued.contains("␠ run"), "a queued row offered run:\n{on_queued}");

        app.queue.focus_on(held).unwrap();
        let on_held = screen(&app, 160, 32);
        assert!(on_held.contains("␠ run"), "a held row did not offer run:\n{on_held}");
        assert!(!on_held.contains("␠ pause"), "a held row still offered pause:\n{on_held}");
    }
}
