//! Stories for the three settings keys.
//!
//! One rule for all three: the lowercase letter steps to the next value, the
//! uppercase letter opens the values to choose between. No count decides which
//! one a press means -- a rule that changes with the length of a list is a rule
//! the human has to test before every press.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{Queue};
use pearl_settings::{Settings};
use pearl_tui::{App, Mode, endpoint_example_lines, screen};
use ratatui::style::Modifier;
use rstest::rstest;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// Empty the prompt: a row's fields arrive filled in, and a story that types
/// its own must say so.
fn clear(app: &mut App) {
    for _ in 0..80 {
        app.handle_key(key(KeyCode::Backspace));
    }
}

fn app_with(rows: usize) -> App {
    let s = Settings::new("deepseek-chat");
    for i in 1..rows {
        s.apply(&format!("add - model-{i}")).unwrap();
    }
    App::new(Queue::new()).with_settings(s)
}

#[rstest]
fn given_a_candidate_on_another_endpoint_when_it_is_chosen_then_the_header_names_its_house() {
    let s = Settings::new("deepseek-chat");
    s.apply("add https://api.openai.com/v1 gpt-4o").unwrap();
    s.apply("choose 2").unwrap();
    let app = App::new(Queue::new())
        .with_settings(s)
        .with_provider("deepseek");
    let line = app.settings_line();
    assert!(
        line.contains("openai/gpt-4o"),
        "the header still names the launch house: {line}"
    );
}

/// Type a whole string, one keystroke at a time: a story about an address the
/// human typed is a story about what reached the stage.
fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
}

