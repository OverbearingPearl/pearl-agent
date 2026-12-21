//! Product stories for handing a picture to PEARL: a file on disk, a paste,
//! a key, and a line the human can read back.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_gwt::gwt;
use pearl_price::{Card, Rate};
use pearl_tui::{App, ClipboardPicture, Input, InputKind, Mode, report_lines, screen};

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

