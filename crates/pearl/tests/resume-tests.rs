//! Stories for the whole product: a person comes back to a log and lets all the
//! stopped work go on. A queue state is not enough here; the row and the
//! sentence the surface answers have to agree.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_gwt::gwt;
use pearl_tui::{App, screen};
use rstest::rstest;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

gwt! {
    given "a PEARL that has just started with an empty queue"
    when "the first screen is drawn"
    then "the row offers only the keys that have something to act on" {
        let app = App::new(Queue::new());
        let frame = screen(&app, 180, 20);

        // The keys that make a row, and the ones that change the screen, are
        // still there: an empty list is a place to put the first line.
        for offered in [
            "a add",
            "i first",
            "1|2|3 panes",
            "? keys",
            "q quit",
        ] {
            assert!(
                frame.contains(offered),
                "the first screen lost `{offered}`, which has work to do:\n{frame}"
            );
        }

        // Every other word on the row would answer "nothing is focused", so
        // the row does not teach it: the row is a keyboard, not a preview of
        // one.
        for refused in [
            "! resume",
            "c cancel",
            "␠ pause",
            "r rewrite",
            "s steer",
            "f files",
            "y copy",
        ] {
            assert!(
                !frame.contains(refused),
                "the first screen offered `{refused}`, which has nothing to act on:\n{frame}"
            );
        }
    }
}

