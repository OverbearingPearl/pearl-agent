//! Stories for handing a picture to a row.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_price::{Card, Rate};
use pearl_tui::{App, Input, InputKind, Mode, report_lines};

fn vision_app() -> (App, pearl_core::NodeId) {
    let queue = pearl_core::Queue::new();
    let (id, _) = queue.append("look at this");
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

fn png() -> Vec<u8> {
    b"picture bytes".to_vec()
}

#[test]
fn given_no_draft_when_a_picture_path_is_pasted_then_the_surface_says_where_to_press() {
    let (mut app, _) = vision_app();
    app.paste("/no/such/shot.png");
    assert_eq!(
        app.notice.as_deref(),
        Some("no draft open: press s on the row first")
    );
}

#[test]
fn given_a_vision_model_when_a_picture_is_pasted_into_a_steer_then_the_draft_shows_one_attachment()
{
    let (mut app, id) = vision_app();
    app.queue.start(id).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    std::fs::write(&path, png()).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "why 图1?"));

    app.paste(path.to_str().unwrap());

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert_eq!(input.pictures.len(), 1);
    assert_eq!(input.pictures[0].reference.label, "1");
    assert!(app.prompt_line().contains("1 attached"));
}

#[test]
fn given_a_steered_picture_when_enter_is_pressed_then_the_row_carries_it() {
    let (mut app, id) = vision_app();
    app.queue.start(id).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    std::fs::write(&path, png()).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "why 图1?"));
    app.paste(path.to_str().unwrap());

    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

    let images = app.queue.images(id);
    assert_eq!(images.len(), 1);
    assert!(std::fs::read(&images[0].path).is_ok());
    let text = report_lines(&app, 80)
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("📎 1"), "{text}");
}

#[test]
fn given_a_staged_picture_when_escape_is_pressed_then_the_row_has_none() {
    let (mut app, id) = vision_app();
    app.queue.start(id).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    std::fs::write(&path, png()).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "why 图1?"));
    app.paste(path.to_str().unwrap());

    app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

    assert!(app.queue.images(id).is_empty());
}

#[test]
fn given_a_text_only_model_when_a_picture_is_pasted_then_the_draft_stays_clean() {
    let (mut app, id) = vision_app();
    app.rate.as_mut().unwrap().vision = false;
    app.queue.start(id).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    std::fs::write(&path, png()).unwrap();
    app.mode = Mode::Input(Input::new(InputKind::Steer(id), "why 图1?"));

    app.paste(path.to_str().unwrap());

    let Mode::Input(input) = &app.mode else {
        panic!("draft")
    };
    assert!(input.pictures.is_empty());
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|n| n.contains("cannot read pictures"))
    );
}
