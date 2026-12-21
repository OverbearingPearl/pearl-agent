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

