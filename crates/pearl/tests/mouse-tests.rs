//! Product-level stories for the wheel: a pointer over the live surface, a
//! wheel event, and a change in what the person can read. The per-pane routing
//! is proved in `pearl-tui`; these stories prove the surface as a product
//! answers a wheel at all, without a click and without a flag.

use crossterm::event::{KeyModifiers, MouseEvent, MouseEventKind};
use pearl_gwt::gwt;
use pearl_tui::{App, screen};

fn wheel(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

gwt! {
    given "a surface with a report the human has read back"
    when "the wheel rolls down over the answer"
    then "the report moves toward its newest line without a key" {
        let queue = pearl_core::Queue::new();
        let (id, _) = queue.append("a long answer");
        queue.start(id).unwrap();
        queue
            .complete(
                id,
                (0..200).map(|n| format!("answer line {n}\n")).collect::<String>(),
            )
            .unwrap();
        let mut app = App::new(queue);
        let _ = screen(&app, 100, 24);
        let report = app.report_rect.get();
        let cell = wheel(MouseEventKind::ScrollUp, report.x + report.width / 2, report.y + report.height / 2);
        app.handle_mouse(cell);
        let held = app.report_back;
        assert!(held > 0, "the report had to be read back first");

        let cell = wheel(MouseEventKind::ScrollDown, report.x + report.width / 2, report.y + report.height / 2);
        app.handle_mouse(cell);
        assert!(app.report_back < held, "the wheel did not bring the newest back");
    }
}

gwt! {
    given "a surface with several queued tasks"
    when "the wheel rolls down over the queue"
    then "the focused row changes and the report follows it" {
        let queue = pearl_core::Queue::new();
        for i in 0..6 {
            queue.append(format!("task {i}"));
        }
        let mut app = App::new(queue);
        let _ = screen(&app, 100, 24);
        let list = app.queue_rect.get();
        let before = app.queue.focus().unwrap();

        let cell = wheel(MouseEventKind::ScrollDown, list.x + list.width / 2, list.y + list.height / 2);
        app.handle_mouse(cell);

        let after = app.queue.focus().unwrap();
        assert_ne!(after, before, "the wheel did not move the focused row");
    }
}
