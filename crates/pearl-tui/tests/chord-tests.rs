//! Stories for chords that decode as letters.
//!
//! A terminal that speaks the kitty keyboard encoding sends `C-M-v` as one
//! event carrying a `Char('v')`, and a byte-level decode can hand the surface
//! a letter with a modifier it never asked for. Every plain arm in the normal
//! key table is a bare key, so a chord that arrives wearing a letter must not
//! be read as one: it opened the request screen, opened an input prompt, or
//! changed the keyboard underneath the human.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{NodeState, Queue};
use pearl_tui::{App, Mode, screen};
use rstest::rstest;

fn app_with_task(title: &str) -> App {
    let queue = Queue::new();
    queue.append(title);
    App::new(queue)
}

fn chord(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

