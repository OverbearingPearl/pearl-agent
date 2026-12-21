//! Stories for the queue row as the human reads it. A row is one line tall,
//! so a request written across lines has to say where the rest of it lives --
//! not only when the window was too narrow for the first line, but also when
//! that first line fitted whole and the rest were left below it.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_gwt::gwt;
use pearl_tui::{App, screen};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn type_words(app: &mut App, words: &str) {
    for c in words.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
}

