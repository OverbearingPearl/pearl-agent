//! Stories for reading a request the queue row had to cut.
//!
//! The queue row shortens a title where the glass ends and says so with a
//! mark, which is honest but not the whole request: the rest of the sentence
//! was unreachable. `v` opens the focused task's request on a screen of its
//! own, wrapped, so a request longer than the window can still be read.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_tui::{App, screen};
use rstest::rstest;

const LONG: &str = "read the whole of this request, including the last clause that a narrow queue row could not carry";

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn app_holding(title: &str) -> App {
    let queue = Queue::new();
    queue.append(title);
    App::new(queue)
}

