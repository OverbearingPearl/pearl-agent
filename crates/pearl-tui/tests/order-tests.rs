//! Stories for the order the human sees: what you type last is at the bottom.
//!
//! `a` is append. A queue that inserts each new task next to the cursor instead
//! of at the end shows the human a different order from the one they typed, and
//! nothing on the screen explains why.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_tui::App;
use rstest::rstest;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn send(app: &mut App, text: &str) {
    app.handle_key(key(KeyCode::Char('a')));
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Enter));
}

#[rstest]
fn given_three_tasks_sent_in_order_when_the_queue_is_read_then_that_is_the_order() {
    let mut app = App::new(Queue::new());
    send(&mut app, "hello1");
    send(&mut app, "hello2");
    send(&mut app, "hello3");
    let titles: Vec<String> = app.queue.view().iter().map(|n| n.title.clone()).collect();
    assert_eq!(titles, ["hello1", "hello2", "hello3"]);
}

#[rstest]
fn given_three_tasks_sent_in_order_when_the_screen_is_drawn_then_that_is_the_order() {
    let mut app = App::new(Queue::new());
    send(&mut app, "hello1");
    send(&mut app, "hello2");
    send(&mut app, "hello3");
    let screen = pearl_tui::screen(&app, 80, 24);
    let one = screen.find("hello1").expect("hello1 missing");
    let two = screen.find("hello2").expect("hello2 missing");
    let three = screen.find("hello3").expect("hello3 missing");
    assert!(
        one < two && two < three,
        "the screen reordered the work:\n{screen}"
    );
}

fn focused(app: &App) -> Option<String> {
    let focus = app.queue.focus()?;
    app.queue
        .view()
        .iter()
        .find(|n| n.id == focus)
        .map(|n| n.title.clone())
}

fn id_of(app: &App, title: &str) -> pearl_core::NodeId {
    app.queue
        .view()
        .iter()
        .find(|n| n.title == title)
        .map(|n| n.id)
        .unwrap_or_else(|| panic!("{title} missing"))
}

#[rstest]
fn given_two_tasks_when_the_second_is_sent_then_the_cursor_is_on_it() {
    // The human named it, so it is the one they are waiting for: the report
    // beside the list is the focused task's, and staying on the first showed
    // the previous answer while the new run wrote its own.
    let mut app = App::new(Queue::new());
    send(&mut app, "first");
    send(&mut app, "second");
    assert_eq!(focused(&app).as_deref(), Some("second"));
}

#[rstest]
fn given_three_tasks_when_each_running_one_stops_without_an_answer_then_the_cursor_moves_on_and_stays_at_the_last()
 {
    // A run ends without a keystroke, so a row that stops without an answer --
    // a cancel, a failure with no words of its own -- leaves an empty page and
    // the cursor goes to the work that continues. Nothing below keeps it where
    // the answer is, and a row that wrote one keeps the cursor at all.
    let mut app = App::new(Queue::new());
    send(&mut app, "first");
    send(&mut app, "second");
    send(&mut app, "third");
    app.queue.focus_on(id_of(&app, "first")).unwrap();
    app.follow();
    for (running, next) in [("first", "second"), ("second", "third")] {
        let id = id_of(&app, running);
        app.queue.start(id).unwrap();
        app.follow();
        app.queue.cancel(id).unwrap();
        app.follow();
        assert_eq!(
            focused(&app).as_deref(),
            Some(next),
            "after {running} settled"
        );
    }
    let last = id_of(&app, "third");
    app.queue.start(last).unwrap();
    app.follow();
    app.queue.complete(last, "the answer").unwrap();
    app.follow();
    assert_eq!(focused(&app).as_deref(), Some("third"));
}

#[rstest]
fn given_a_last_task_that_wrote_an_answer_when_work_waits_above_then_the_cursor_stays_on_it() {
    // The other half of the same rule: a row that just wrote something is what
    // there is to read, and work waiting above does not take the cursor off
    // the answer that landed under it.
    let mut app = App::new(Queue::new());
    send(&mut app, "first");
    send(&mut app, "second");
    let second = id_of(&app, "second");
    app.queue.focus_on(second).unwrap();
    app.follow();
    app.queue.start(second).unwrap();
    app.follow();

    app.queue.complete(second, "an answer").unwrap();
    app.follow();

    assert_eq!(focused(&app).as_deref(), Some("second"));
}

