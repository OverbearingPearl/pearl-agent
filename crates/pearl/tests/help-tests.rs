//! Stories for the help screen. The sentence beside a key is the only place a
//! person learns what the key will cost, so it has to say what the queue does:
//! a task a human writes waits wherever it lands, including inside a line that
//! is already going.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_gwt::gwt;
use pearl_tui::{App, screen};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

