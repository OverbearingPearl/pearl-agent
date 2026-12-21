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

#[test]
fn given_a_split_surface_when_the_wheel_rolls_over_the_queue_then_focus_moves() {
    let mut app = reading_app();
    let (qc, _) = centres(&app, 100, 24);
    let before = focused(&app);
    app.handle_mouse(down(qc.0, qc.1));
    assert_ne!(focused(&app), before, "the queue wheel did not move focus");
}

#[test]
fn given_a_split_surface_when_the_wheel_rolls_up_over_the_queue_then_focus_goes_back() {
    let mut app = reading_app();
    let (qc, _) = centres(&app, 100, 24);
    app.handle_mouse(down(qc.0, qc.1));
    let after_down = focused(&app);
    app.handle_mouse(up(qc.0, qc.1));
    assert_eq!(focused(&app), "task 0", "up did not undo the down");
    assert_ne!(after_down, "task 0", "down never moved in the first place");
}

#[test]
fn given_a_split_surface_when_the_wheel_rolls_over_the_report_then_the_report_moves() {
    let mut app = reading_app();
    let (_, rc) = centres(&app, 100, 24);
    let focus_before = focused(&app);
    app.handle_mouse(up(rc.0, rc.1));
    assert!(app.report_back > 0, "the report wheel did not read back");
    assert_eq!(
        focused(&app),
        focus_before,
        "a report wheel must not move focus"
    );
}

#[test]
fn given_a_split_surface_when_the_wheel_rolls_down_over_the_report_then_it_returns_to_newest() {
    let mut app = reading_app();
    let (_, rc) = centres(&app, 100, 24);
    app.handle_mouse(up(rc.0, rc.1));
    let held = app.report_back;
    app.handle_mouse(down(rc.0, rc.1));
    assert!(
        app.report_back < held,
        "down did not move toward the newest"
    );
}

#[test]
fn given_a_queue_only_surface_when_the_wheel_rolls_low_then_focus_still_moves() {
    let mut app = reading_app();
    app.set_panes(Panes::Queue);
    let _ = screen(&app, 100, 24);
    let before = focused(&app);
    // A cell in the lower half: in Split this would be the report, but in a
    // queue-only surface the whole body is the queue.
    app.handle_mouse(down(50, 20));
    assert_ne!(focused(&app), before, "queue-only wheel did not move focus");
}

#[test]
fn given_a_report_only_surface_when_the_wheel_rolls_high_then_the_report_still_moves() {
    let mut app = reading_app();
    app.set_panes(Panes::Report);
    let _ = screen(&app, 100, 24);
    let before = app.report_back;
    // A cell near the top: in Split this would be the queue, but a report-only
    // surface gives the whole body to the report.
    app.handle_mouse(up(50, 4));
    assert!(
        app.report_back > before,
        "report-only wheel did not read back"
    );
}

#[test]
fn given_a_split_surface_when_a_non_wheel_button_is_pressed_then_nothing_moves() {
    let mut app = reading_app();
    let (qc, _) = centres(&app, 100, 24);
    let before = focused(&app);
    app.handle_mouse(wheel(
        MouseEventKind::Down(crossterm::event::MouseButton::Left),
        qc.0,
        qc.1,
    ));
    assert_eq!(focused(&app), before, "a button press was not ignored");
}

#[rstest]
#[case(Panes::Split)]
#[case(Panes::Queue)]
#[case(Panes::Report)]
fn given_a_surface_when_the_wheel_is_used_then_all_three_layouts_accept_it(#[case] panes: Panes) {
    let mut app = reading_app();
    app.set_panes(panes);
    let _ = screen(&app, 100, 24);
    assert!(
        app.handle_mouse(down(50, 12)),
        "layout {panes:?} ignored the wheel"
    );
}
