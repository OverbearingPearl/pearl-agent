//! Stories for writing into the surface: a draft of many lines, the two
//! editors, and the way back to the queue without losing the words.
//!
//! The draft is the one thing on the screen nobody can rebuild: the queue is
//! written before it is lost and the report is already on disk, but a paragraph
//! half thought out exists only in the row it sits in. So the draft takes its
//! rows before the panes do, keeps them while the keys go elsewhere, and is
//! given up only when the human says so.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_tui::{App, caret, cell_style, screen};
use rstest::rstest;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn with(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

fn emacs_app() -> App {
    let settings = pearl_settings::Settings::new("m");
    settings.apply("keys emacs").unwrap();
    App::new(Queue::new()).with_settings(settings)
}

fn text(app: &App) -> String {
    match &app.mode {
        pearl_tui::Mode::Input(input) => input.draft.text().to_string(),
        other => panic!("no draft is open: {other:?}"),
    }
}

fn typing(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
}

fn rows(app: &App, width: u16, height: u16) -> Option<usize> {
    app.draft_placed(width as usize - 2, app.draft_cap(height as usize))
        .map(|placed| placed.lines.len())
}

fn finished(reply: &str) -> Queue {
    let queue = Queue::new();
    let (id, _) = queue.append("write the parser");
    queue.start(id).unwrap();
    queue.complete(id, reply).unwrap();
    queue
}

#[test]
fn given_the_text_copied_when_it_is_wrapped_then_it_asks_the_terminal_in_base64() {
    assert_eq!(
        pearl_tui::terminal_copy::osc52("hi"),
        "\u{1b}]52;c;aGk=\u{7}"
    );
}

/// The rows a mark is drawn on, as the surface's frame has them: the row the
/// caret is on and the rows above it, each one a line of the draft.
fn drawn_marked_rows(app: &App, width: u16, height: u16, rows: &[u16]) -> Vec<bool> {
    rows.iter()
        .map(|row| {
            (0..width).any(|x| {
                cell_style(app, width, height, (x, *row))
                    .1
                    .contains(ratatui::style::Modifier::REVERSED)
            })
        })
        .collect()
}

/// How many rows of the draft say `one`.
fn one_lines(app: &App) -> usize {
    screen(app, 60, 14)
        .lines()
        .filter(|line| line.contains("one"))
        .count()
}

/// A directory with one path in it, under the machine's own scratch space.
fn room_with(names: &[&str]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "pearl-completion-{}-{}",
        std::process::id(),
        names.len()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    for name in names {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }
    dir
}

/// Completion is the surface's: the draft is a buffer of words, and the tree a
/// word can name is the host's knowledge. The person sees which path was put
/// there and which word it replaced.

/// A list read from a word belongs to that word. The next key that is not a
/// further press types over the candidate, and the list that was read from
/// what is no longer there must not answer for it.

#[test]
fn given_the_help_screen_when_it_is_read_then_it_carries_the_live_editor_keys() {
    let mut app = App::new(Queue::new());
    app.settings.apply("keys vim").unwrap();
    let groups = app.help_groups();
    let editor = groups
        .iter()
        .find(|(en, _, _)| *en == "editor")
        .expect("the help has no editor card");
    assert!(editor.2.iter().any(|row| row.keys == "i|a|I|A"));
}
