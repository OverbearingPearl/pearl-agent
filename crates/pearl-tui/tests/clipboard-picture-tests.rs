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

