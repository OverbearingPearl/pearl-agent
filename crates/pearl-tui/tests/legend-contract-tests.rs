//! The row is a keyboard: a key is printed on it only where pressing it would
//! be taken. These stories are the contract for the keys whose permission is
//! decided by more than the focused row's state -- the keys the flat queue
//! no longer has, and the way out. A row that offers a key the surface would
//! refuse is a row that lies, and one that hides a key the surface would take
//! is a row that makes the hand guess.

use crossterm::event::KeyCode;
use pearl_core::Queue;
use pearl_tui::{App, key};
use rstest::rstest;

fn legend(app: &App) -> String {
    app.key_items().join("  ")
}

// --- No hierarchy keys ------------------------------------------------------

#[rstest]
fn given_a_task_under_the_cursor_when_the_row_is_read_then_no_removed_key_is_offered() {
    let queue = Queue::new();
    queue.append("a task");
    let app = App::new(queue);
    let row = legend(&app);

    for gone in ["A topic", "t take", "put back", "⏎ in", "u out", "z undo"] {
        assert!(
            !row.contains(gone),
            "the row still offers the removed key `{gone}`: {row}"
        );
    }
}

// --- q: quit -------------------------------------------------------------

