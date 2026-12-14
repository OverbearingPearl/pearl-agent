//! Stories for one clipboard shared between the OS and each editor's paste key.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_clipboard::Clipboard;
use pearl_core::{Keys, Queue, Settings};
use pearl_image::ImageMime;
use pearl_tui::{App, ClipboardPicture, Input, InputKind, Mode};
use std::sync::Mutex;

#[derive(Debug)]
struct FakeClipboard {
    picture: Option<ClipboardPicture>,
    words: Mutex<Option<String>>,
    written: Mutex<Vec<String>>,
}

impl FakeClipboard {
    fn words(text: &str) -> Self {
        Self {
            picture: None,
            words: Mutex::new(Some(text.to_string())),
            written: Mutex::new(Vec::new()),
        }
    }
    fn picture(picture: ClipboardPicture) -> Self {
        Self {
            picture: Some(picture),
            words: Mutex::new(None),
            written: Mutex::new(Vec::new()),
        }
    }
}

impl pearl_clipboard::Clipboard for FakeClipboard {
    fn read_picture(&self) -> Option<ClipboardPicture> {
        self.picture.clone()
    }
    fn read_text(&self) -> Option<String> {
        self.words.lock().unwrap().clone()
    }
    fn write_text(&self, words: &str) -> bool {
        // A real clipboard holds what was last written; mirror that so a
        // yank-out followed by a paste reads back the yanked words.
        *self.words.lock().unwrap() = Some(words.to_string());
        self.written.lock().unwrap().push(words.to_string());
        true
    }
}

fn app_vim(style: Keys) -> App {
    let settings = Settings::new("m");
    settings.apply(&format!("keys {}", style.as_str())).unwrap();
    App::new(Queue::new()).with_settings(settings)
}

fn draft(app: &mut App, id: pearl_core::NodeId) {
    app.queue.start(id).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "start "));
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn given_vim_normal_when_p_is_pressed_with_words_on_the_clipboard_then_the_words_land_in_the_draft()
{
    let mut app = app_vim(Keys::Vim);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    app.vim = pearl_vim::Vim::starting_in(pearl_vim::Mode::Normal);
    let board = std::sync::Arc::new(FakeClipboard::words("outside words"));
    let app = app.with_clipboard(board.clone());
    let mut app = app;
    app.paste(""); // no-op, keeps setup explicit

    app.handle_key(key(KeyCode::Char('p')));

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(input.draft.text(), "start outside words");
}

#[test]
fn given_emacs_when_c_y_is_pressed_with_words_on_the_clipboard_then_the_words_land_in_the_draft() {
    let mut app = app_vim(Keys::Emacs);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    let board = std::sync::Arc::new(FakeClipboard::words("outside words"));
    let mut app = app.with_clipboard(board);

    app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL));

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(input.draft.text(), "start outside words");
}

#[test]
fn given_emacs_marked_words_when_meta_w_arrives_then_they_reach_the_shared_clipboard() {
    let mut app = app_vim(Keys::Emacs);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("one two three");
        input.draft.set_caret(4);
    }
    let board = std::sync::Arc::new(FakeClipboard::words("stale outside"));
    let mut app = app.with_clipboard(board.clone());

    app.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL));
    for _ in 0..3 {
        app.handle_key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL));
    }
    app.handle_key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::ALT));

    assert_eq!(
        board.written.lock().unwrap().last().map(String::as_str),
        Some("two"),
        "M-w did not put the copied words on the shared clipboard"
    );
    assert_eq!(board.read_text().as_deref(), Some("two"));
    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(
        input.draft.text(),
        "one two three",
        "a copy must leave the draft alone"
    );
}

#[test]
fn given_vim_normal_when_p_is_pressed_with_a_picture_on_the_clipboard_then_it_is_staged() {
    let mut app = app_vim(Keys::Vim);
    let (id, _) = app.queue.append("task");
    // A vision card so the picture is accepted.
    let card = pearl_money::Card {
        house: "any".into(),
        key: "any".into(),
        currency: "USD".into(),
        rate: pearl_money::Rate {
            prompt: 1,
            completion: 1,
            cached: 1,
        },
        overrides: Vec::new(),
        source: "story".into(),
        checked_at: None,
        vision: true,
    };
    app = app.with_rate(card);
    draft(&mut app, id);
    app.vim = pearl_vim::Vim::starting_in(pearl_vim::Mode::Normal);
    let board = std::sync::Arc::new(FakeClipboard::picture(ClipboardPicture {
        bytes: b"outside pixels".to_vec(),
        mime: ImageMime::Png,
    }));
    let mut app = app.with_clipboard(board);

    app.handle_key(key(KeyCode::Char('p')));

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(input.pictures.len(), 1);
    assert_eq!(input.pictures[0].reference.name, "clipboard.png");
}

#[test]
fn given_a_vim_yank_when_the_key_is_done_then_the_words_are_mirrored_to_the_clipboard() {
    let mut app = app_vim(Keys::Vim);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    app.vim = pearl_vim::Vim::starting_in(pearl_vim::Mode::Normal);
    let board = std::sync::Arc::new(FakeClipboard::words(""));
    let mut app = app.with_clipboard(board.clone());
    // Put known words in the draft and yank the whole line with `yy`.
    app.paste("yank me");
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft.set_caret(0);
    }

    app.handle_key(key(KeyCode::Char('y')));
    app.handle_key(key(KeyCode::Char('y')));

    let written = board.written.lock().unwrap();
    assert!(
        written.iter().any(|w| w.contains("yank me")),
        "the yank was not mirrored to the clipboard: {written:?}"
    );
}

#[test]
fn given_an_internal_yank_then_p_then_the_internal_words_win_not_a_stale_clipboard() {
    let mut app = app_vim(Keys::Vim);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    app.vim = pearl_vim::Vim::starting_in(pearl_vim::Mode::Normal);
    // The clipboard starts with stale outside words; the internal yank must
    // mirror over them so the next p pastes the yank, not the stale words.
    let board = std::sync::Arc::new(FakeClipboard::words("stale outside"));
    let mut app = app.with_clipboard(board.clone());
    app.paste("internal words");
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft.set_caret(0);
    }
    // yy mirrors "internal words" to the shared clipboard, overwriting stale.
    app.handle_key(key(KeyCode::Char('y')));
    app.handle_key(key(KeyCode::Char('y')));
    assert_eq!(
        board.written.lock().unwrap().last().map(String::as_str),
        Some("start internal words\n")
    );
    // Clear the draft before pasting so the result is unambiguous.
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("");
        input.draft.set_caret(0);
    }
    app.handle_key(key(KeyCode::Char('p')));
    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert!(
        input.draft.text().contains("start internal words"),
        "the internal yank was lost: {:?}",
        input.draft.text()
    );
    assert!(
        !input.draft.text().contains("stale outside"),
        "a stale clipboard overwrote the internal yank: {:?}",
        input.draft.text()
    );
}

#[test]
fn given_emacs_when_c_y_is_pressed_with_a_picture_then_it_is_staged() {
    let mut app = app_vim(Keys::Emacs);
    let (id, _) = app.queue.append("task");
    let card = pearl_money::Card {
        house: "any".into(),
        key: "any".into(),
        currency: "USD".into(),
        rate: pearl_money::Rate {
            prompt: 1,
            completion: 1,
            cached: 1,
        },
        overrides: Vec::new(),
        source: "story".into(),
        checked_at: None,
        vision: true,
    };
    app = app.with_rate(card);
    draft(&mut app, id);
    let board = std::sync::Arc::new(FakeClipboard::picture(ClipboardPicture::png(
        b"emacs pixels".to_vec(),
    )));
    let mut app = app.with_clipboard(board);

    app.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL));

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(input.pictures.len(), 1);
}
