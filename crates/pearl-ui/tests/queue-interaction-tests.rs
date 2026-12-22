//! Queue-panel interaction contracts: chords, modifiers, line views, pickers
//! and drafts. These drive the pure key handler the way a person does.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_settings::Keys;
use pearl_ui::{App, Panes, key};
use rstest::rstest;

fn app_with_keys(keys: Keys, queue: Queue) -> App {
    let settings = pearl_settings::Settings::new("deepseek-chat");
    while settings.keys() != keys {
        settings.cycle_keys();
    }
    App::new(queue).with_settings(settings)
}

fn rows(names: &[&str]) -> (Queue, Vec<pearl_core::NodeId>) {
    let queue = Queue::new();
    let ids = names.iter().map(|name| queue.append(*name).0).collect();
    (queue, ids)
}

#[rstest]
fn a_vim_half_chord_is_cancelled_by_an_unrelated_key() {
    let (queue, ids) = rows(&["first", "second"]);
    queue.focus_on(ids[1]).unwrap();
    let mut app = app_with_keys(Keys::Vim, queue);

    app.handle_key(key(KeyCode::Char('g')));
    app.handle_key(key(KeyCode::Char('z')));
    app.handle_key(key(KeyCode::Char('g')));
    assert_eq!(app.queue.focus(), Some(ids[1]), "stale g chord jumped after an unrelated key");

    app.handle_key(key(KeyCode::Char('g')));
    assert_eq!(app.queue.focus(), Some(ids[0]), "completed gg did not jump to the top");
}

#[rstest]
fn a_vim_control_g_does_not_arm_the_g_chord() {
    let (queue, ids) = rows(&["first", "second"]);
    queue.focus_on(ids[1]).unwrap();
    let mut app = app_with_keys(Keys::Vim, queue);

    app.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL));
    app.handle_key(key(KeyCode::Char('g')));
    assert_eq!(app.queue.focus(), Some(ids[1]), "Ctrl-g armed gg");
}

#[rstest]
fn ctrl_modified_digits_and_arrows_do_not_leak_into_plain_motions() {
    let (queue, ids) = rows(&["first", "second"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = App::new(queue);
    app.set_panes(Panes::Split);

    app.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::CONTROL));
    assert_eq!(app.panes, Panes::Split, "Ctrl-1 changed the pane layout");
    app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::CONTROL));
    assert_eq!(app.queue.focus(), Some(ids[0]), "Ctrl-Down moved the queue cursor");
    app.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::CONTROL));
    assert_eq!(app.queue.focus(), Some(ids[0]), "Ctrl-Up moved the queue cursor");
}

#[rstest]
fn vim_g_does_not_fall_through_control_to_the_queue_end() {
    let (queue, ids) = rows(&["first", "second"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = app_with_keys(Keys::Vim, queue);

    app.handle_key(KeyEvent::new(KeyCode::Char('G'), KeyModifiers::CONTROL));
    assert_eq!(app.queue.focus(), Some(ids[0]), "Ctrl-G fell through to the queue end");
}

#[rstest]
fn emacs_alt_n_is_report_motion_not_queue_motion() {
    let (queue, ids) = rows(&["first", "second"]);
    queue.focus_on(ids[0]).unwrap();
    let mut app = app_with_keys(Keys::Emacs, queue);

    app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL | KeyModifiers::ALT));
    assert_eq!(app.queue.focus(), Some(ids[0]), "C-M-n moved the queue instead of the report");
}

#[rstest]
fn emacs_c_x_pane_chord_answers_and_plain_digits_still_work() {
    let mut app = app_with_keys(Keys::Emacs, Queue::new());
    app.set_panes(Panes::Split);

    app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    app.handle_key(key(KeyCode::Char('1')));
    assert_eq!(app.panes, Panes::Queue, "C-x 1 did not choose the queue pane");

    app.handle_key(key(KeyCode::Char('2')));
    assert_eq!(app.panes, Panes::Report, "plain 2 stopped choosing the report pane");

    app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    app.handle_key(key(KeyCode::Char('z')));
    app.handle_key(key(KeyCode::Char('2')));
    assert_eq!(app.panes, Panes::Report, "an unrelated key left C-x armed");
}
