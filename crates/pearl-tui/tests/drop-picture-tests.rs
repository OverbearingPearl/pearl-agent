//! Stories for taking an accidentally attached picture back off a draft.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_price::{Card, Rate};
use pearl_tui::{App, ClipboardPicture, Input, InputKind, Mode};

const CTRL_ALT_I: KeyModifiers = KeyModifiers::CONTROL.union(KeyModifiers::ALT);
const CTRL_ALT_K: KeyModifiers = KeyModifiers::CONTROL.union(KeyModifiers::ALT);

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

fn picture(bytes: &[u8]) -> ClipboardPicture {
    ClipboardPicture::png(bytes.to_vec())
}

#[test]
fn given_a_staged_picture_when_the_drop_key_is_pressed_then_the_draft_is_unattached() {
    let (app, id) = vision_app();
    let mut app = app.with_picture_probe(|| Some(picture(b"clipboard pixels")));
    app.queue.start(id).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "describe this"));
    app.handle_key(KeyEvent::new(KeyCode::Char('i'), CTRL_ALT_I));

    app.handle_key(KeyEvent::new(KeyCode::Char('k'), CTRL_ALT_K));

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert!(input.pictures.is_empty());
    assert_eq!(app.queue.images(id).len(), 0);
}

#[test]
fn given_two_staged_pictures_when_the_drop_key_is_pressed_then_only_the_last_goes() {
    let (app, id) = vision_app();
    // Two different pictures: identical bytes are one picture now, not two
    // billable copies of the same evidence (ADR 113).
    let call = std::sync::atomic::AtomicUsize::new(0);
    let mut app = app.with_picture_probe(move || {
        let n = call.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let bytes = format!("clipboard pixels {n}").into_bytes();
        Some(picture(&bytes))
    });
    app.queue.start(id).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "describe this"));
    app.handle_key(KeyEvent::new(KeyCode::Char('i'), CTRL_ALT_I));
    app.handle_key(KeyEvent::new(KeyCode::Char('i'), CTRL_ALT_I));

    app.handle_key(KeyEvent::new(KeyCode::Char('k'), CTRL_ALT_K));

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(input.pictures.len(), 1);
    assert!(app.notice.as_deref().unwrap().contains("removed 1 picture"));
}

#[test]
fn given_a_picture_when_the_drop_key_is_pressed_then_the_words_are_left_alone() {
    let (app, id) = vision_app();
    let mut app = app.with_picture_probe(|| Some(picture(b"clipboard pixels")));
    app.queue.start(id).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "describe this carefully"));
    app.handle_key(KeyEvent::new(KeyCode::Char('i'), CTRL_ALT_I));

    app.handle_key(KeyEvent::new(KeyCode::Char('k'), CTRL_ALT_K));

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(input.draft.text(), "describe this carefully");
}

#[test]
fn given_a_dropped_picture_when_enter_is_pressed_then_no_picture_reaches_the_row() {
    let (app, id) = vision_app();
    let mut app = app.with_picture_probe(|| Some(picture(b"clipboard pixels")));
    app.queue.start(id).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "describe this"));
    app.handle_key(KeyEvent::new(KeyCode::Char('i'), CTRL_ALT_I));
    app.handle_key(KeyEvent::new(KeyCode::Char('k'), CTRL_ALT_K));

    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

    assert!(app.queue.images(id).is_empty());
}

#[test]
fn given_no_picture_staged_when_the_drop_key_is_pressed_then_the_surface_says_so() {
    let (app, id) = vision_app();
    let mut app = app;
    app.queue.start(id).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "just words"));

    app.handle_key(KeyEvent::new(KeyCode::Char('k'), CTRL_ALT_K));

    assert!(
        app.notice
            .as_deref()
            .unwrap()
            .contains("no picture on this draft")
    );
    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(input.draft.text(), "just words");
}

#[test]
fn given_no_draft_when_the_drop_key_is_pressed_then_the_surface_says_where_to_press() {
    let (app, _) = vision_app();
    let mut app = app;

    app.handle_key(KeyEvent::new(KeyCode::Char('k'), CTRL_ALT_K));

    assert_eq!(
        app.notice.as_deref(),
        Some("no draft open: press s on the row first")
    );
}

#[test]
fn given_a_staged_picture_when_the_draft_is_shown_then_the_drop_key_is_visible() {
    let (app, id) = vision_app();
    let mut app = app.with_picture_probe(|| Some(picture(b"clipboard pixels")));
    app.queue.start(id).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "describe this"));
    app.handle_key(KeyEvent::new(KeyCode::Char('i'), CTRL_ALT_I));

    let line = app.prompt_line();
    assert!(line.contains("1 attached"), "got {line}");
    assert!(
        line.contains("C-M-k"),
        "the drop key must be visible: {line}"
    );
}
