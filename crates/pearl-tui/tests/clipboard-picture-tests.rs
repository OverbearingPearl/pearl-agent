//! Stories for taking a picture off the system clipboard on a human key.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_price::{Card, Rate};
use pearl_tui::{App, ClipboardPicture, Input, InputKind, Mode};

const CTRL_ALT_I: KeyModifiers = KeyModifiers::CONTROL.union(KeyModifiers::ALT);

fn vision_app() -> (App, pearl_core::NodeId) {
    let queue = pearl_core::Queue::new();
    let (id, _) = queue.append("look at this screenshot");
    let card = Card {
        house: String::from("any"),
        key: String::from("any"),
        currency: String::from("USD"),
        rate: Rate {
            prompt: 1,
            completion: 1,
            cached: 1,
        },
        overrides: Vec::new(),
        source: String::from("story"),
        checked_at: None,
        vision: true,
    };
    (App::new(queue).with_rate(card), id)
}

fn text_only_app() -> (App, pearl_core::NodeId) {
    let queue = pearl_core::Queue::new();
    let (id, _) = queue.append("look at this screenshot");
    let card = Card {
        house: String::from("any"),
        key: String::from("any"),
        currency: String::from("USD"),
        rate: Rate {
            prompt: 1,
            completion: 1,
            cached: 1,
        },
        overrides: Vec::new(),
        source: String::from("story"),
        checked_at: None,
        vision: false,
    };
    (App::new(queue).with_rate(card), id)
}

fn picture() -> ClipboardPicture {
    ClipboardPicture::png(b"clipboard pixels".to_vec())
}

#[test]
fn given_no_draft_when_the_clipboard_key_is_pressed_then_the_surface_says_where_to_press() {
    let (app, _) = vision_app();
    let mut app = app.with_picture_probe(|| Some(picture()));
    app.handle_key(KeyEvent::new(KeyCode::Char('i'), CTRL_ALT_I));
    assert_eq!(
        app.notice.as_deref(),
        Some("no draft open: press s on the row first")
    );
}

#[test]
fn given_a_vision_model_when_the_clipboard_key_is_pressed_then_the_draft_shows_one_attachment() {
    let (app, id) = vision_app();
    let mut app = app.with_picture_probe(|| Some(picture()));
    app.queue.start(id).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "what is in 图1?"));

    app.handle_key(KeyEvent::new(KeyCode::Char('i'), CTRL_ALT_I));

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(input.pictures.len(), 1);
    assert_eq!(input.pictures[0].reference.label, "1");
    assert_eq!(input.pictures[0].reference.name, "clipboard.png");
    assert!(app.prompt_line().contains("1 attached"));
}

#[test]
fn given_a_clipboard_picture_when_enter_is_pressed_then_the_row_carries_it() {
    let (app, id) = vision_app();
    let mut app = app.with_picture_probe(|| Some(picture()));
    app.queue.start(id).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "what is in 图1?"));
    app.handle_key(KeyEvent::new(KeyCode::Char('i'), CTRL_ALT_I));

    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

    assert_eq!(app.queue.images(id).len(), 1);
    let image = &app.queue.images(id)[0];
    assert_eq!(image.name, "clipboard.png");
    assert_eq!(std::fs::read(&image.path).unwrap(), b"clipboard pixels");
}

#[test]
fn given_a_staged_clipboard_picture_when_escape_is_pressed_then_no_picture_is_attached() {
    let (app, id) = vision_app();
    let mut app = app.with_picture_probe(|| Some(picture()));
    app.queue.start(id).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "what is in 图1?"));
    app.handle_key(KeyEvent::new(KeyCode::Char('i'), CTRL_ALT_I));

    app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

    assert!(app.queue.images(id).is_empty());
}

#[test]
fn given_a_text_only_model_when_the_clipboard_key_is_pressed_then_the_picture_is_refused() {
    let (app, id) = text_only_app();
    let mut app = app.with_picture_probe(|| Some(picture()));
    app.queue.start(id).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "describe this"));

    app.handle_key(KeyEvent::new(KeyCode::Char('i'), CTRL_ALT_I));

    assert!(
        app.notice
            .as_deref()
            .unwrap()
            .contains("cannot read pictures")
    );
    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert!(input.pictures.is_empty());
}

#[test]
fn given_an_empty_clipboard_when_the_key_is_pressed_then_the_surface_says_so() {
    let (app, id) = vision_app();
    let mut app = app.with_picture_probe(|| None);
    app.queue.start(id).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "describe this"));

    app.handle_key(KeyEvent::new(KeyCode::Char('i'), CTRL_ALT_I));

    assert!(
        app.notice
            .as_deref()
            .unwrap()
            .contains("no picture on the clipboard")
    );
    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert!(input.pictures.is_empty());
}

#[test]
fn given_an_oversize_clipboard_picture_when_the_key_is_pressed_then_it_is_refused() {
    let (app, id) = vision_app();
    let mut app = app.with_picture_probe(|| {
        Some(ClipboardPicture::png(vec![
            0;
            pearl_tui::MAX_CLIPBOARD_BYTES
                + 1
        ]))
    });
    app.queue.start(id).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "describe this"));

    app.handle_key(KeyEvent::new(KeyCode::Char('i'), CTRL_ALT_I));

    assert!(app.notice.as_deref().unwrap().contains("ten megabytes"));
    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert!(input.pictures.is_empty());
}
