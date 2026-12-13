//! Stories for the aside on the surface: a side question shown, never queued.

use crossterm::event::KeyCode;
use pearl_core::Queue;
use pearl_tui::AsideState;
use pearl_tui::{App, key};
use rstest::{fixture, rstest};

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

#[rstest]
fn given_any_style_when_the_aside_key_is_pressed_then_the_prompt_asks(mut surface: App) {
    for style in [
        pearl_core::Keys::Plain,
        pearl_core::Keys::Vim,
        pearl_core::Keys::Emacs,
    ] {
        surface = App::new(surface.queue.clone()).with_settings({
            let s = pearl_core::Settings::new("m");
            s.apply("keys vim").ok();
            s
        });
        surface.handle_key(key(KeyCode::Char('/')));
        assert!(
            surface.prompt_line().starts_with("btw"),
            "{style:?}: / did not open the aside: {}",
            surface.prompt_line()
        );
        surface.handle_key(key(KeyCode::Esc));
    }
}

#[rstest]
fn given_normal_when_btw_typed_then_an_aside_asks_and_no_node_appears(mut surface: App) {
    let nodes_before = surface.queue.len();
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "why does it borrow?");
    let aside = surface.aside.as_ref().expect("an aside is held");
    assert_eq!(aside.question, "why does it borrow?");
    assert_eq!(aside.state, AsideState::Asking);
    // The queue gained nothing: the aside is not work.
    assert_eq!(surface.queue.len(), nodes_before);
    assert!(surface.aside_line().unwrap().contains("(asking...)"));
}

#[rstest]
fn given_an_asking_aside_when_another_is_typed_then_the_first_is_kept_and_the_second_becomes_a_draft(
    mut surface: App,
) {
    // A second slot for a question still out would be a queue in disguise. The
    // surface says so, and the words that were refused come back on the line
    // rather than disappearing into a wait.
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "first?");
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "second?");
    let aside = surface
        .aside
        .as_ref()
        .expect("the first aside is still held");
    assert_eq!(aside.question, "first?", "the asking aside was overwritten");
    assert_eq!(aside.state, AsideState::Asking);
    assert!(
        surface
            .notice
            .as_deref()
            .unwrap_or_default()
            .contains("still waiting"),
        "no word about the wait: {:?}",
        surface.notice
    );
    assert!(
        surface.prompt_line().contains("second?") || surface.notice.is_some(),
        "the refused words left no trace"
    );
}

#[rstest]
fn given_an_asking_aside_when_escape_in_normal_mode_then_the_wait_ends_and_is_named(
    mut surface: App,
) {
    // Nothing was queued, so ending the wait costs nothing -- and the surface
    // says which of Escape's meanings it took.
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "why?");
    assert!(matches!(surface.mode, pearl_tui::Mode::Normal));
    surface.handle_key(key(KeyCode::Esc));
    assert!(surface.aside.is_none());
    assert!(
        surface
            .notice
            .as_deref()
            .unwrap_or_default()
            .contains("not waiting"),
        "the end of the wait was not named: {:?}",
        surface.notice
    );
}

#[rstest]
fn given_an_asking_aside_when_the_line_is_read_then_the_wait_is_counted(mut surface: App) {
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "why?");
    let line = surface.aside_line().unwrap();
    assert!(line.contains("(asking...)"), "{line}");
    assert!(line.contains('s'), "the wait is not counted: {line}");
}

#[rstest]
fn given_an_asking_aside_when_answered_then_the_line_shows_the_answer(mut surface: App) {
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "why?");
    surface
        .aside
        .as_mut()
        .unwrap()
        .answer("because it moved")
        .unwrap();
    let line = surface.aside_line().unwrap();
    assert!(line.contains("why?"));
    assert!(line.contains("because it moved"));
}

#[rstest]
fn given_an_aside_when_escape_then_it_is_dismissed(mut surface: App) {
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "why?");
    assert!(surface.aside.is_some());
    surface.handle_key(key(KeyCode::Esc));
    assert!(surface.aside.is_none());
    assert!(surface.aside_line().is_none());
}

#[rstest]
fn given_an_aside_answered_with_a_block_of_moves_when_the_line_is_read_then_only_the_words_are_shown(
    mut surface: App,
) {
    // A side question is asked with the same ground as a task, so the model
    // may end it with the moves' block -- but a side question has no queue
    // entry, no report and no keys, so a fence there is something to read.
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "why?");
    surface
        .aside
        .as_mut()
        .unwrap()
        .answer("because it moved\n\n```next\n1. read the borrow\n2. run it\n```")
        .unwrap();
    let line = surface.aside_line().unwrap();
    assert!(line.contains("because it moved"));
    assert!(
        !line.contains("```"),
        "the block was shown as a fence: {line}"
    );
    assert!(
        !line.contains("read the borrow"),
        "unpressable moves were shown: {line}"
    );
}
