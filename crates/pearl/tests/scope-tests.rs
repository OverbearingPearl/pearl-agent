//! Stories for what the surface may find: git's ignored files stay out of
//! discovery until the human says otherwise.

use std::process::Command;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_tools::scope::Scope;
use pearl_tools::search;
use pearl_tui::{App, screen};
use tempfile::TempDir;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
}

