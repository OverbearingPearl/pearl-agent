//! Stories for the list's window: fixed until the cursor walks past an edge,
//! so stepping through a list never scrolls it under the eye.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_ui::{App, screen};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn app_with(tasks: usize) -> App {
    let queue = Queue::new();
    for i in 0..tasks {
        queue.append(format!("task number {i:02}"));
    }
    App::new(queue)
}

/// The queue's header range, as `queue <first>-<last> of <total>`.
fn window(app: &App) -> (usize, usize, usize) {
    let frame = screen(app, 100, 24);
    let rule = frame
        .lines()
        .find(|line| line.contains("queue ") && line.contains(" of "))
        .unwrap_or_else(|| panic!("no queue header in:\n{frame}"));
    let after = rule.split("queue ").nth(1).unwrap();
    let range = after.split(" of ").next().unwrap().trim();
    let (first, last) = range.split_once('-').unwrap();
    let total = after
        .split(" of ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    (
        first.parse().unwrap(),
        last.parse().unwrap(),
        total.parse().unwrap(),
    )
}

#[test]
fn stepping_down_inside_the_window_leaves_the_window_where_it_was() {
    let mut app = app_with(40);
    let before = window(&app);
    assert_eq!(before.0, 1, "a fresh list starts at its first row");
    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Down));
    let after = window(&app);
    assert_eq!(
        after.0, before.0,
        "the window scrolled under a cursor still inside it"
    );
    assert_eq!(after.1, before.1);
}

#[test]
fn walking_past_the_bottom_edge_scrolls_one_row_at_a_time() {
    let mut app = app_with(40);
    let (_, last, _) = window(&app);
    // Walk down to the last row the window shows: the window must not move.
    for _ in 1..last {
        app.handle_key(key(KeyCode::Down));
    }
    assert_eq!(
        window(&app).0,
        1,
        "the window moved before the cursor reached its edge"
    );
    // One more step takes the cursor past the edge, and the window follows by
    // exactly one row instead of recentering on the cursor.
    app.handle_key(key(KeyCode::Down));
    assert_eq!(window(&app).0, 2);
    app.handle_key(key(KeyCode::Down));
    assert_eq!(window(&app).0, 3);
}

#[test]
fn walking_back_up_inside_the_window_leaves_it_where_it_was() {
    let mut app = app_with(40);
    for _ in 0..12 {
        app.handle_key(key(KeyCode::Down));
    }
    let moved = window(&app);
    assert!(moved.0 > 1, "the window did not follow the cursor down");
    app.handle_key(key(KeyCode::Up));
    app.handle_key(key(KeyCode::Up));
    assert_eq!(
        window(&app).0,
        moved.0,
        "stepping back up scrolled the window"
    );
}

#[test]
fn paging_down_moves_the_window_a_page_and_the_cursor_stays_visible() {
    let mut app = app_with(60);
    let (_, last, _) = window(&app);
    let page = last;
    app.handle_key(key(KeyCode::PageDown));
    let after = window(&app);
    assert!(after.0 > 1, "a page key did not move the list");
    assert!(
        after.0 <= page + 1,
        "a page key skipped past the page: {after:?}"
    );
    assert!(after.0 <= after.1, "the window lost its rows: {after:?}");
}
