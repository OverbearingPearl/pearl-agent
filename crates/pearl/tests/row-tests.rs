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

gwt! {
    given "a request written across two lines"
    when "the queue row is drawn"
    then "the row says v will show the line it could not draw" {
        let mut app = App::new(Queue::new());
        app.handle_key(key(KeyCode::Char('a')));
        type_words(&mut app, "first");
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
        type_words(&mut app, "second");
        app.handle_key(key(KeyCode::Enter));

        let written = app.queue.view()[0].title.clone();
        assert_eq!(
            written, "first\nsecond",
            "the break did not reach the queue"
        );

        let frame = screen(&app, 70, 12);
        let row = frame
            .lines()
            .find(|line| line.contains('❯'))
            .unwrap_or_default();
        assert!(
            row.contains("first…"),
            "the row did not admit the hidden line: {row:?}"
        );
        assert!(
            row.contains("(v shows it all)"),
            "the row hides the way to the rest: {row:?}"
        );
    }
}
