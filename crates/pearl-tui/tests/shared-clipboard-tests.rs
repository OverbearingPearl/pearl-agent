//! Stories for one clipboard shared between the OS and each editor's paste key.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_clipboard::Clipboard;
use pearl_clipboard::ClipboardMime;
use pearl_core::{Queue};
use pearl_settings::{Keys, Settings};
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
    /// Someone outside PEARL replaced the selection after our last mirror.
    fn overwrite(&self, text: &str) {
        *self.words.lock().unwrap() = Some(text.to_string());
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

fn vision_card() -> pearl_price::Card {
    pearl_price::Card {
        house: "any".into(),
        key: "any".into(),
        currency: "USD".into(),
        rate: pearl_price::Rate {
            prompt: 1,
            completion: 1,
            cached: 1,
        },
        overrides: Vec::new(),
        source: "story".into(),
        checked_at: None,
        vision: true,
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

fn ctrl(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::CONTROL)
}

fn alt(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::ALT)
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
fn given_plain_when_c_v_is_pressed_with_words_on_the_clipboard_then_the_words_land_in_the_draft() {
    let mut app = app_vim(Keys::Plain);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    let board = std::sync::Arc::new(FakeClipboard::words("outside words"));
    let mut app = app.with_clipboard(board);

    app.handle_key(ctrl(KeyCode::Char('v')));

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(input.draft.text(), "start outside words");
}

#[test]
fn given_plain_when_all_is_selected_and_copied_then_the_words_reach_the_shared_clipboard() {
    let mut app = app_vim(Keys::Plain);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("one two three");
    }
    let board = std::sync::Arc::new(FakeClipboard::words("stale outside"));
    let mut app = app.with_clipboard(board.clone());

    app.handle_key(ctrl(KeyCode::Char('a')));
    app.handle_key(ctrl(KeyCode::Char('c')));

    assert_eq!(
        board.written.lock().unwrap().last().map(String::as_str),
        Some("one two three"),
        "C-c did not put the copy on the shared clipboard"
    );
    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(input.draft.text(), "one two three");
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
    app.handle_key(alt(KeyCode::Char('w')));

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
    let card = pearl_price::Card {
        house: "any".into(),
        key: "any".into(),
        currency: "USD".into(),
        rate: pearl_price::Rate {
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
        mime: ClipboardMime::Png,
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
    let card = pearl_price::Card {
        house: "any".into(),
        key: "any".into(),
        currency: "USD".into(),
        rate: pearl_price::Rate {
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

#[test]
fn given_emacs_caret_when_control_k_arrives_then_the_killed_words_reach_the_clipboard() {
    let mut app = app_vim(Keys::Emacs);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("one two");
        input.draft.set_caret(4);
    }
    let board = std::sync::Arc::new(FakeClipboard::words(""));
    let mut app = app.with_clipboard(board.clone());

    app.handle_key(ctrl(KeyCode::Char('k')));

    assert_eq!(
        board.written.lock().unwrap().last().map(String::as_str),
        Some("two"),
        "C-k is a kill and must reach the shared clipboard"
    );
}

#[test]
fn given_emacs_marked_words_when_control_w_arrives_then_they_reach_the_clipboard() {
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
    let board = std::sync::Arc::new(FakeClipboard::words(""));
    let mut app = app.with_clipboard(board.clone());

    app.handle_key(ctrl(KeyCode::Char(' ')));
    for _ in 0..3 {
        app.handle_key(ctrl(KeyCode::Char('f')));
    }
    app.handle_key(ctrl(KeyCode::Char('w')));

    assert_eq!(
        board.written.lock().unwrap().last().map(String::as_str),
        Some("two"),
        "C-w is a kill and must reach the shared clipboard"
    );
}

#[test]
fn given_an_emacs_marked_column_when_c_x_r_k_arrives_then_the_rectangle_reaches_the_clipboard() {
    let mut app = app_vim(Keys::Emacs);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("one\ntwo");
        input.draft.set_caret(1);
    }
    let board = std::sync::Arc::new(FakeClipboard::words(""));
    let mut app = app.with_clipboard(board.clone());

    app.handle_key(ctrl(KeyCode::Char(' ')));
    app.handle_key(ctrl(KeyCode::Char('n')));
    app.handle_key(ctrl(KeyCode::Char('x')));
    app.handle_key(key(KeyCode::Char('r')));
    app.handle_key(key(KeyCode::Char('k')));

    assert_eq!(
        board.written.lock().unwrap().last().map(String::as_str),
        Some("n\nw"),
        "a rectangle kill fills the kill ring and must be mirrored too"
    );
}

#[test]
fn given_vim_normal_when_x_arrives_then_the_deleted_character_reaches_the_clipboard() {
    let mut app = app_vim(Keys::Vim);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    app.vim = pearl_vim::Vim::starting_in(pearl_vim::Mode::Normal);
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("abc");
        input.draft.set_caret(0);
    }
    let board = std::sync::Arc::new(FakeClipboard::words(""));
    let mut app = app.with_clipboard(board.clone());

    app.handle_key(key(KeyCode::Char('x')));

    assert_eq!(
        board.written.lock().unwrap().last().map(String::as_str),
        Some("a"),
        "vim's x writes the unnamed register and must mirror it"
    );
}

#[test]
fn given_vim_normal_when_dd_arrives_then_the_killed_line_reaches_the_clipboard() {
    let mut app = app_vim(Keys::Vim);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    app.vim = pearl_vim::Vim::starting_in(pearl_vim::Mode::Normal);
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("one\ntwo");
        input.draft.set_caret(0);
    }
    let board = std::sync::Arc::new(FakeClipboard::words(""));
    let mut app = app.with_clipboard(board.clone());

    app.handle_key(key(KeyCode::Char('d')));
    app.handle_key(key(KeyCode::Char('d')));

    assert_eq!(
        board.written.lock().unwrap().last().map(String::as_str),
        Some("one\n"),
        "a linewise kill keeps its break in the shared clipboard"
    );
}

#[test]
fn given_vim_normal_when_capital_p_arrives_with_words_on_the_clipboard_then_they_land_before() {
    let mut app = app_vim(Keys::Vim);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    app.vim = pearl_vim::Vim::starting_in(pearl_vim::Mode::Normal);
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("one two");
        input.draft.set_caret(4);
    }
    let board = std::sync::Arc::new(FakeClipboard::words("X"));
    let mut app = app.with_clipboard(board);

    app.handle_key(key(KeyCode::Char('P')));

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(
        input.draft.text(),
        "one Xtwo",
        "P is vim's other paste key and must reach the same clipboard"
    );
}

#[test]
fn given_an_external_copy_after_a_yank_when_the_same_line_is_yanked_again_then_it_is_rewritten() {
    let mut app = app_vim(Keys::Vim);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    app.vim = pearl_vim::Vim::starting_in(pearl_vim::Mode::Normal);
    app.paste("again");
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft.set_caret(0);
    }
    let board = std::sync::Arc::new(FakeClipboard::words("stale"));
    let mut app = app.with_clipboard(board.clone());

    app.handle_key(key(KeyCode::Char('y')));
    app.handle_key(key(KeyCode::Char('y')));
    let first = board.written.lock().unwrap().last().unwrap().clone();
    board.overwrite("outside");
    app.handle_key(key(KeyCode::Char('y')));
    app.handle_key(key(KeyCode::Char('y')));

    let written = board.written.lock().unwrap();
    assert_eq!(written.len(), 2, "the second yank did not write again");
    assert_eq!(written.last().unwrap(), &first);
    assert_eq!(board.read_text().as_deref(), Some(first.as_str()));
}

#[test]
fn given_vim_visual_mode_when_p_arrives_with_words_on_the_clipboard_then_they_land_in_the_draft() {
    let mut app = app_vim(Keys::Vim);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    app.vim = pearl_vim::Vim::starting_in(pearl_vim::Mode::Visual);
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("one two");
        input.draft.set_caret(4);
    }
    let board = std::sync::Arc::new(FakeClipboard::words("X"));
    let mut app = app.with_clipboard(board);

    app.handle_key(key(KeyCode::Char('p')));

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert!(
        input.draft.text().contains('X'),
        "a visual-mode p must reach the shared clipboard too"
    );
}

#[test]
fn given_a_named_vim_register_when_p_arrives_with_a_picture_then_the_register_wins() {
    let mut app = app_vim(Keys::Vim).with_rate(vision_card());
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    app.vim = pearl_vim::Vim::starting_in(pearl_vim::Mode::Normal);
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("one two");
        input.draft.set_caret(0);
    }
    // Put the line in register a without involving the clipboard.
    for c in ['"', 'a', 'y', 'y'] {
        app.handle_key(key(KeyCode::Char(c)));
    }
    let board = std::sync::Arc::new(FakeClipboard::picture(ClipboardPicture::png(
        b"outside pixels".to_vec(),
    )));
    let mut app = app.with_clipboard(board);

    app.handle_key(key(KeyCode::Char('"')));
    app.handle_key(key(KeyCode::Char('a')));
    app.handle_key(key(KeyCode::Char('p')));

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert!(
        input.pictures.is_empty(),
        "a named register put must not be stolen by a clipboard picture"
    );
    assert_eq!(input.draft.text().matches("one two").count(), 2);
}

#[test]
fn given_an_external_copy_after_a_vim_yank_when_a_motion_arrives_then_paste_gets_the_external_words()
 {
    let mut app = app_vim(Keys::Vim);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    app.vim = pearl_vim::Vim::starting_in(pearl_vim::Mode::Normal);
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("one two");
        input.draft.set_caret(0);
    }
    let board = std::sync::Arc::new(FakeClipboard::words("stale"));
    let mut app = app.with_clipboard(board.clone());

    app.handle_key(key(KeyCode::Char('y')));
    app.handle_key(key(KeyCode::Char('y')));
    assert_eq!(board.read_text().as_deref(), Some("one two\n"));

    // Someone copies outside PEARL, then the human only moves the caret.
    board.overwrite("outside words");
    app.handle_key(key(KeyCode::Char('j')));

    assert_eq!(
        board.read_text().as_deref(),
        Some("outside words"),
        "an ordinary motion must not restore the old internal yank over an external copy"
    );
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
    assert_eq!(
        input.draft.text(),
        "outside words",
        "paste must use the newest external copy"
    );
}

#[test]
fn given_an_external_copy_after_a_vim_yank_when_typing_then_the_external_words_survive() {
    let mut app = app_vim(Keys::Vim);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    app.vim = pearl_vim::Vim::starting_in(pearl_vim::Mode::Normal);
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("one two");
        input.draft.set_caret(0);
    }
    let board = std::sync::Arc::new(FakeClipboard::words("stale"));
    let mut app = app.with_clipboard(board.clone());

    app.handle_key(key(KeyCode::Char('y')));
    app.handle_key(key(KeyCode::Char('y')));
    board.overwrite("outside words");

    app.handle_key(key(KeyCode::Char('i')));
    app.handle_key(key(KeyCode::Char('x')));

    assert_eq!(
        board.read_text().as_deref(),
        Some("outside words"),
        "typing in the draft must not overwrite an external copy with the old register"
    );
}

#[test]
fn given_an_external_copy_after_an_emacs_kill_when_typing_then_the_external_words_survive() {
    let mut app = app_vim(Keys::Emacs);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("one two");
        input.draft.set_caret(4);
    }
    let board = std::sync::Arc::new(FakeClipboard::words("stale"));
    let mut app = app.with_clipboard(board.clone());

    app.handle_key(ctrl(KeyCode::Char('k')));
    assert_eq!(board.read_text().as_deref(), Some("two"));
    board.overwrite("outside words");

    app.handle_key(key(KeyCode::Char('a')));

    assert_eq!(
        board.read_text().as_deref(),
        Some("outside words"),
        "an emacs self-insert must not restore the old kill over an external copy"
    );
}

#[test]
fn given_an_external_copy_after_a_plain_copy_when_typing_then_the_external_words_survive() {
    let mut app = app_vim(Keys::Plain);
    let (id, _) = app.queue.append("task");
    draft(&mut app, id);
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("one two");
        input.draft.set_caret(0);
    }
    let board = std::sync::Arc::new(FakeClipboard::words("stale"));
    let mut app = app.with_clipboard(board.clone());

    app.handle_key(ctrl(KeyCode::Char('a')));
    app.handle_key(ctrl(KeyCode::Char('c')));
    assert_eq!(board.read_text().as_deref(), Some("one two"));
    {
        let Mode::Input(input) = &mut app.mode else {
            panic!("draft")
        };
        input.draft = pearl_text::Buffer::new("");
        input.draft.set_caret(0);
    }
    board.overwrite("outside words");

    app.handle_key(key(KeyCode::Char('x')));

    assert_eq!(
        board.read_text().as_deref(),
        Some("outside words"),
        "typing in the plain field must not restore the old copy over an external copy"
    );
}
