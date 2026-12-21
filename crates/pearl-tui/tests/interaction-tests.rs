//! Stories for the small conveniences that keep a keyboard out of the human's
//! way: a full-width mark from an input method is the command it looks like,
//! a focused draft keeps the mark as text, and a question never takes the line.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{NodeState, Queue};
use pearl_tui::{App, Mode};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn stopped() -> (App, pearl_core::NodeId) {
    let queue = Queue::new();
    let (id, _) = queue.append("write the parser");
    queue.start(id).unwrap();
    queue.hold(id, "").unwrap();
    (App::new(queue), id)
}

