//! Product stories for handing a picture to PEARL: a file on disk, a paste,
//! a key, and a line the human can read back.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_gwt::gwt;
use pearl_money::{Card, Rate};
use pearl_tui::{App, Input, InputKind, Mode, report_lines, screen};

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
        source: String::from("product story"),
        checked_at: None,
        vision: true,
    };
    (App::new(queue).with_rate(card), id)
}

fn visible(app: &App) -> String {
    let _ = screen(app, 100, 24);
    report_lines(app, 98)
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

gwt! {
    given "a running row and a screenshot on disk"
    when "the human pastes the picture path into a steer and presses Enter"
    then "the report names the picture the row now carries" {
        let (mut app, id) = vision_app();
        app.queue.start(id).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");
        std::fs::write(&path, b"image bytes").unwrap();
        app.mode = Mode::Input(Input::new(InputKind::Steer(id), "why 图1?"));
        app.paste(path.to_str().unwrap());

        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

        let said = visible(&app);
        assert!(said.contains("📎 1 shot.png"), "{said}");
        assert_eq!(app.queue.images(id).len(), 1);
    }
}

gwt! {
    given "a draft with a picture pasted into the wrong row"
    when "the human presses Escape"
    then "no picture is attached and the draft is gone" {
        let (mut app, id) = vision_app();
        app.queue.start(id).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");
        std::fs::write(&path, b"image bytes").unwrap();
        app.mode = Mode::Input(Input::new(InputKind::Steer(id), "why 图1?"));
        app.paste(path.to_str().unwrap());

        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

        assert!(app.queue.images(id).is_empty());
    }
}
