//! Stories for the small conveniences that keep a keyboard out of the human's
//! way: a full-width mark from an input method is the command it looks like,
//! a focused draft keeps the mark as text, and a question never takes the line.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{NodeState, Queue};
use pearl_tui::{App, Mode};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn stopped() -> (App, pearl_core::NodeId) {
    let queue = Queue::new();
    let (id, _) = queue.append("write the parser");
    queue.start(id).unwrap();
    queue.hold(id, "").unwrap();
    (App::new(queue), id)
}

#[test]
fn a_full_width_bang_in_normal_mode_resumes_like_the_ascii_key() {
    let (mut app, id) = stopped();
    assert!(app.queue.can_resume_stopped());
    app.handle_key(key(KeyCode::Char('！')));
    assert!(
        !app.queue.can_resume_stopped(),
        "the full-width bang did not reach the resume key"
    );
    assert_eq!(app.queue.get(id).unwrap().state, NodeState::Queued);
}

#[test]
fn a_full_width_question_mark_opens_the_key_screen() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('？')));
    assert!(app.help, "the full-width question mark did not open help");
}

#[test]
fn a_full_width_colon_opens_the_setting_prompt() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('：')));
    assert!(app.is_prompting());
    assert!(
        app.prompt_line().starts_with("set: ") || app.prompt_line().contains("set"),
        "the prompt opened for something else: {}",
        app.prompt_line()
    );
}

#[test]
fn a_full_width_mark_typed_into_a_focused_draft_stays_text() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    assert!(matches!(app.mode, Mode::Input(_)));
    app.handle_key(key(KeyCode::Char('你')));
    app.handle_key(key(KeyCode::Char('好')));
    app.handle_key(key(KeyCode::Char('！')));
    assert!(
        app.prompt_line().contains("你好！"),
        "the draft changed the full-width mark: {}",
        app.prompt_line()
    );
}

#[test]
fn the_ime_space_in_normal_mode_pauses_like_the_space_bar() {
    let queue = Queue::new();
    let (id, _) = queue.append("write the parser");
    let mut app = App::new(queue);
    app.queue.focus_on(id).unwrap();
    app.handle_key(key(KeyCode::Char('\u{3000}')));
    let node = app.queue.get(id).unwrap();
    assert_eq!(node.state, NodeState::Queued);
    assert!(
        node.held,
        "the ideographic space did not reach the pause key"
    );
}
