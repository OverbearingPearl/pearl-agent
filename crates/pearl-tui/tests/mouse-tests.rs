//! Stories for the wheel. A wheel event carries a cell but no window, so the
//! only question here is which pane the cell was over and what that pane does.
//! The layout is measured by a real frame first, then the event is aimed at a
//! cell inside one of the two rectangles the frame left behind.

use crossterm::event::{KeyModifiers, MouseEvent, MouseEventKind};
use pearl_core::Queue;
use pearl_tui::{App, Panes, screen};
use rstest::rstest;

/// A pointer row inside a pane, and a row outside both (the header).
fn wheel(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

fn down(column: u16, row: u16) -> MouseEvent {
    wheel(MouseEventKind::ScrollDown, column, row)
}

fn up(column: u16, row: u16) -> MouseEvent {
    wheel(MouseEventKind::ScrollUp, column, row)
}

/// Enough queue rows for focus to move, and a long answer for the report to
/// have somewhere to scroll.
fn reading_app() -> App {
    let queue = Queue::new();
    for i in 0..8 {
        let (id, _) = queue.append(format!("task {i}"));
        if i == 0 {
            queue.start(id).unwrap();
            queue
                .complete(
                    id,
                    (0..200)
                        .map(|n| format!("answer line {n}\n"))
                        .collect::<String>(),
                )
                .unwrap();
        }
    }
    let settings = pearl_settings::Settings::new("m");
    settings.apply("keys plain").unwrap();
    App::new(queue).with_settings(settings)
}

fn focused(app: &App) -> String {
    app.queue
        .focus()
        .and_then(|id| app.queue.get(id))
        .map(|n| n.title.clone())
        .unwrap_or_default()
}

/// Measure the layout by drawing, then return the pointer cell at the centre
/// of each pane. The centre is far from the rule between them, so the story
/// cannot pass by routing one pane's wheel to the other.
fn centres(app: &App, width: u16, height: u16) -> ((u16, u16), (u16, u16)) {
    let _ = screen(app, width, height);
    let q = app.queue_rect.get();
    let r = app.report_rect.get();
    (
        (q.x + q.width / 2, q.y + q.height / 2),
        (r.x + r.width / 2, r.y + r.height / 2),
    )
}

