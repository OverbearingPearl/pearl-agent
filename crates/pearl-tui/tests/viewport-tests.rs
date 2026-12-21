//! Stories for the list's window: fixed until the cursor walks past an edge,
//! so stepping through a list never scrolls it under the eye.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_tui::{App, screen};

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
    (first.parse().unwrap(), last.parse().unwrap(), total.parse().unwrap())
}

