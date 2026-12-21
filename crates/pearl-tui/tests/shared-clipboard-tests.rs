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

