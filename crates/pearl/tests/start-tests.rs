//! Stories for the whole product: a person comes back to a log, puts the
//! cursor on a row and says where the work starts again. A queue state is not
//! enough here; the row and the sentence the surface answers have to agree.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_gwt::gwt;
use pearl_tui::{App, screen};
use rstest::rstest;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[rstest]
fn given_a_resumed_list_when_start_is_pressed_on_the_middle_row_then_the_screen_says_where_work_resumes()
 {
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
        before.contains("! start here"),
        "the key was not on the row: {before}"
    );

    app.handle_key(key(KeyCode::Char('!')));

    let after = screen(&app, 180, 20);
    assert!(
        after.contains("start here: 2 rows run"),
        "the surface did not say what started: {after}"
    );
    assert!(
        after.contains("1 earlier row stays held"),
        "the surface did not say what it left behind: {after}"
    );
    assert_eq!(q.next_queued(), Some(b), "the chosen row was not first");
    assert!(q.get(a).unwrap().held, "an earlier row began on its own");
    assert!(!q.get(c).unwrap().held, "a later row stayed held");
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
            "A topic",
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
            "! start here",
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

gwt! {
    given "a topic with nothing in it"
    when "the human steps into it"
    then "the row says the way out and still offers a new root" {
        let queue = Queue::new();
        let (topic, _) = queue.topic("parser").unwrap();
        let mut app = App::new(queue);
        app.queue.focus_on(topic).unwrap();

        app.handle_key(key(KeyCode::Enter));

        let frame = screen(&app, 180, 20);
        assert!(
            frame.contains("u out"),
            "the way out of the level was not on the row:\n{frame}"
        );
        assert!(
            frame.contains("a add"),
            "the empty level could not take its first part:\n{frame}"
        );
        // `A` makes a root and lands at the root's end, so a human reading
        // inside a topic can still start a line of work of their own.
        assert!(
            frame.contains("A topic"),
            "the row hid the key that starts a new root:\n{frame}"
        );
    }
}

gwt! {
    given "a row that has just been moved"
    when "the row is read"
    then "its way back says it undoes the move, not that it puts a row back" {
        let queue = Queue::new();
        let (first, _) = queue.append("first");
        queue.append("second");
        let mut app = App::new(queue);
        app.queue.focus_on(first).unwrap();

        app.handle_key(key(KeyCode::Char('t')));
        app.handle_key(key(KeyCode::Char('a')));

        let frame = screen(&app, 180, 20);
        assert!(
            frame.contains("Z undo move"),
            "the way back did not say what it undoes:\n{frame}"
        );
        assert!(
            !frame.contains("Z put back"),
            "two different undoings still share one pair of words:\n{frame}"
        );
    }
}
