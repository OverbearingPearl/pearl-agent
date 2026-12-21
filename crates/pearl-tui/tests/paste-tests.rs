//! A paste is text, not a burst of keystrokes.
//!
//! Real terminals hand a paste over as one event once bracketed paste is on.
//! Without it every newline in the text is a Return, and one paste of a
//! paragraph places a task, commits whatever the next letter was, and leaves
//! the surface several tasks deep in a prompt nobody asked for.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_tui::{App, screen};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn app() -> App {
    App::new(Queue::new())
}

#[test]
fn given_nothing_prompting_when_a_paste_arrives_then_no_task_is_placed_and_no_prompt_opens() {
    let mut app = app();
    app.paste("a task\na second task\n");
    assert!(app.queue.view().is_empty(), "a paste placed a task");
    assert!(!app.is_prompting(), "a paste opened a prompt");
}

