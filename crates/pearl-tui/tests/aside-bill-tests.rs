//! Stories for the aside that outlives the wait: what it was billed, and what
//! dismissing it does to the ask.
//!
//! An aside is charged and enters no record, so the bill has exactly one
//! place to be read -- the line that shows the answer. And because nothing is
//! queued, a dismissed aside is an ask nobody wants the answer to: dropping
//! the reply is what recalls it.

use crossterm::event::KeyCode;
use pearl_core::{Cost, Queue};
use pearl_tui::AsideState;
use pearl_tui::{Answered, App, Mode, Reply, key};
use rstest::{fixture, rstest};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

/// Given a surface with one queued task focused.
#[fixture]
fn surface() -> App {
    let q = Queue::new();
    q.append("the real work");
    App::new(q)
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Enter));
}

fn bill() -> Cost {
    Cost::round(1200, 40, 900)
}

#[rstest]
fn given_an_aside_answered_with_a_bill_when_the_line_is_read_then_the_money_is_there(
    mut surface: App,
) {
    // The total on the gauge holds this charge; without the line saying what it
    // bought, the total holds a number with no story behind it.
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "why?");
    surface
        .aside
        .as_mut()
        .unwrap()
        .answer("because it moved")
        .unwrap();
    surface.aside.as_mut().unwrap().cost = Some(bill());

    let line = surface.aside_line().unwrap();
    assert!(line.contains("because it moved"), "{line}");
    assert!(
        line.contains(&bill().describe()),
        "the aside was billed and the line does not say so: {line}"
    );
}

#[rstest]
fn given_an_aside_answered_without_a_bill_when_the_line_is_read_then_no_figure_is_invented(
    mut surface: App,
) {
    // A bill is carried, never guessed: a cost the answerer did not send is a
    // cost this line must not make up.
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "why?");
    surface
        .aside
        .as_mut()
        .unwrap()
        .answer("because it moved")
        .unwrap();

    let line = surface.aside_line().unwrap();
    assert!(!line.contains('↑'), "a figure was invented: {line}");
    assert!(!line.contains('↓'), "a figure was invented: {line}");
}

#[rstest]
fn given_a_reply_when_it_is_dropped_then_the_ask_is_recalled() {
    // Escape drops the reply, and dropping it has to reach the request: an
    // aside that only stops being watched is still a round trip being paid for.
    let stopped = Arc::new(AtomicBool::new(false));
    let flag = stopped.clone();
    let (_tx, rx) = mpsc::channel::<Result<Answered, String>>();
    let reply = Reply::new(rx, move || flag.store(true, Ordering::SeqCst));
    assert!(!stopped.load(Ordering::SeqCst));
    drop(reply);
    assert!(
        stopped.load(Ordering::SeqCst),
        "the reply was dropped and the ask went on"
    );
}

#[rstest]
fn given_a_landed_answer_when_the_reply_is_dropped_then_nothing_is_undone() {
    // Aborting a task that already answered does nothing: the words stay.
    let stopped = Arc::new(AtomicBool::new(false));
    let flag = stopped.clone();
    let (tx, rx) = mpsc::channel::<Result<Answered, String>>();
    tx.send(Ok(Answered {
        text: "an answer".into(),
        cost: Some(bill()),
    }))
    .unwrap();
    let reply = Reply::new(rx, move || flag.store(true, Ordering::SeqCst));
    let landed = reply.try_recv().expect("the answer is on the wire");
    assert_eq!(landed.unwrap().text, "an answer");
    drop(reply);
    assert!(stopped.load(Ordering::SeqCst));
}

#[rstest]
fn given_an_asking_aside_when_escape_in_normal_mode_then_the_dismissal_is_not_a_cancel(
    mut surface: App,
) {
    // Escape ends the wait; it is named as ending the wait rather than as a
    // cancel, because the surface cannot promise the request never went out.
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "why?");
    assert!(matches!(surface.mode, Mode::Normal));
    surface.handle_key(key(KeyCode::Esc));
    assert!(surface.aside.is_none());
    let notice = surface.notice.as_deref().unwrap_or_default();
    assert!(notice.contains("not waiting"), "{notice}");
    assert!(
        !notice.contains("cancelled"),
        "a promise the surface cannot keep: {notice}"
    );
}

#[rstest]
fn given_an_aside_still_asking_when_the_cost_is_set_then_the_state_is_untouched() {
    // The bill rides beside the state, not through it: a charge arriving early
    // or late cannot make an unanswered question look answered.
    let mut aside = pearl_tui::Aside::new("why?");
    assert_eq!(aside.state, AsideState::Asking);
    aside.cost = Some(bill());
    assert_eq!(aside.state, AsideState::Asking);
}
