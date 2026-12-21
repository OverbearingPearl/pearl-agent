//! Stories for the whole product: a person comes back to a log and lets all the
//! stopped work go on. A queue state is not enough here; the row and the
//! sentence the surface answers have to agree.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_gwt::gwt;
use pearl_ui::{App, screen};
use rstest::rstest;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[rstest]
fn given_a_resumed_list_of_held_rows_when_resume_is_pressed_then_the_diamonds_stay_held() {
    let source = Queue::new();
    let (a, _) = source.append("earlier work");
    let (b, _) = source.append("chosen work");
    let (c, _) = source.append("later work");
    let snapshot = source.snapshot();
    let q = Queue::new();
    q.restore(&snapshot).unwrap();
    q.focus_on(b).unwrap();
    let mut app = App::new(q.clone());

    let before = screen(&app, 180, 20);
    assert!(
        !before.contains("! resume"),
        "the key was offered over rows that have not begun: {before}"
    );

    app.handle_key(key(KeyCode::Char('!')));

    for id in [a, b, c] {
        assert!(q.get(id).unwrap().held, "a held row was started");
    }
    assert_eq!(q.next_queued(), None, "a held row became work");
}

#[rstest]
fn given_a_resumed_list_with_paused_rows_when_resume_is_pressed_then_they_go_again() {
    let source = Queue::new();
    let (a, _) = source.append("earlier work");
    let (b, _) = source.append("chosen work");
    let (c, _) = source.append("later work");
    for id in [a, b, c] {
        source.start(id).unwrap();
        source.hold(id, "stopped mid-row").unwrap();
    }
    let q = Queue::new();
    q.restore(&source.snapshot()).unwrap();
    q.focus_on(b).unwrap();
    let mut app = App::new(q.clone());

    let before = screen(&app, 180, 20);
    assert!(
        before.contains("! resume"),
        "the key was not on the row for paused work: {before}"
    );

    app.handle_key(key(KeyCode::Char('!')));

    let after = screen(&app, 180, 20);
    assert!(
        after.contains("resume: 3 rows resume"),
        "the surface did not say what resumed: {after}"
    );
    assert_eq!(
        q.next_queued(),
        Some(a),
        "the list did not start at its head"
    );
    for id in [a, b, c] {
        assert!(!q.get(id).unwrap().held, "a paused row stayed held");
    }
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
            "put back",
            "⏎ in",
            "u out",
            "! resume",
            "c cancel",
            "␠ pause",
            "t take",
            "r rewrite",
            "s steer",
            "f files",
            "z undo",
            "y copy",
        ] {
            assert!(
                !frame.contains(refused),
                "the first screen offered `{refused}`, which has nothing to act on:\n{frame}"
            );
        }
    }
}
