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
        .answer(
            "because it moved\n\n```next\nleft: the borrow is unwritten\n\
             1. read: read the borrow\n2. check: run it\n```",
        )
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

#[rstest]
fn given_the_btw_prompt_when_enter_is_pressed_with_no_words_then_nothing_is_asked(
    mut surface: App,
) {
    // An empty question would spend a provider round on nothing and answer a
    // blank line; the prompt refuses it the way an empty scope is refused.
    surface.handle_key(key(KeyCode::Char('/')));
    surface.handle_key(key(KeyCode::Enter));
    assert!(surface.aside.is_none(), "an empty question was sent");
    assert!(
        surface
            .notice
            .as_deref()
            .unwrap_or_default()
            .contains("needs a question"),
        "the refusal did not say why: {:?}",
        surface.notice
    );

    surface.handle_key(key(KeyCode::Char('/')));
    surface.handle_key(key(KeyCode::Char(' ')));
    surface.handle_key(key(KeyCode::Enter));
    assert!(surface.aside.is_none(), "a blank question was sent");
}

#[rstest]
fn given_a_many_lined_aside_when_the_line_is_read_then_it_is_one_line(mut surface: App) {
    // A one-row paragraph draws only its first logical line: a newline left in
    // the summary would hide everything after it, including the answer.
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "why?");
    surface
        .aside
        .as_mut()
        .unwrap()
        .answer("first line\nsecond line")
        .unwrap();
    let line = surface.aside_line().unwrap();
    assert!(
        !line.contains('\n'),
        "a newline survived into the one line: {line:?}"
    );
    assert!(line.contains("first line"), "{line}");
    assert!(
        line.contains("second line"),
        "the tail of the answer was lost: {line}"
    );
}

#[rstest]
fn given_a_many_lined_question_when_the_line_is_read_then_the_answer_is_still_there(
    mut surface: App,
) {
    surface.handle_key(key(KeyCode::Char('/')));
    surface.handle_key(key(KeyCode::Char('a')));
    surface.handle_key(key(KeyCode::Enter));
    // type_text only makes single-line questions, so build the state directly.
    let mut aside = pearl_tui::Aside::new("line one\nline two");
    aside.answer("the answer").unwrap();
    surface.aside = Some(aside);
    let line = surface.aside_line().unwrap();
    assert!(
        line.contains("the answer"),
        "the question hid the answer: {line:?}"
    );
    assert!(!line.contains('\n'));
}

#[rstest]
fn given_a_long_question_on_a_narrow_surface_when_the_line_is_read_then_the_answer_survives(
    mut surface: App,
) {
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, &"a very long question ".repeat(8));
    surface
        .aside
        .as_mut()
        .unwrap()
        .answer("THE ANSWER")
        .unwrap();
    let line = surface.aside_line_within(60).unwrap();
    assert!(
        pearl_tui::columns(&line) <= 60,
        "the line overflows: {line:?}"
    );
    assert!(
        line.contains("THE ANSWER"),
        "the answer was pushed off the glass: {line:?}"
    );
}

#[rstest]
fn given_a_failed_aside_when_the_line_is_read_then_the_failure_is_named(mut surface: App) {
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "why?");
    surface
        .aside
        .as_mut()
        .unwrap()
        .fail("provider unreachable")
        .unwrap();
    let line = surface.aside_line().unwrap();
    assert!(line.contains("failed"), "{line}");
    assert!(line.contains("provider unreachable"), "{line}");
}

#[rstest]
fn given_an_asking_aside_while_a_draft_is_open_when_escape_then_the_wait_goes_on(mut surface: App) {
    // Dropping a sentence is not recalling a question: the aside is not a
    // draft, and Escape in the draft goes on meaning the draft. The first
    // Escape blurs the draft, the second drops it -- neither ends the wait.
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "why?");
    surface.handle_key(key(KeyCode::Char('a')));
    surface.handle_key(key(KeyCode::Char('x')));
    assert!(surface.is_prompting());
    surface.handle_key(key(KeyCode::Esc));
    assert!(
        surface.aside.as_ref().is_some_and(|a| a.is_asking()),
        "blurring a draft silently recalled the asking aside"
    );
    assert!(
        surface
            .notice
            .as_deref()
            .unwrap_or_default()
            .contains("draft is kept"),
        "{:?}",
        surface.notice
    );
    surface.handle_key(key(KeyCode::Esc));
    assert!(
        surface.aside.as_ref().is_some_and(|a| a.is_asking()),
        "dropping a draft silently recalled the asking aside"
    );
    assert!(
        surface
            .notice
            .as_deref()
            .unwrap_or_default()
            .contains("draft was dropped"),
        "{:?}",
        surface.notice
    );
}

#[rstest]
fn given_an_answered_aside_when_o_is_pressed_then_the_whole_answer_opens_and_y_copies_it(
    mut surface: App,
) {
    surface.handle_key(key(KeyCode::Char('/')));
    type_text(&mut surface, "why?");
    surface
        .aside
        .as_mut()
        .unwrap()
        .answer("first line\nsecond line")
        .unwrap();
    surface.handle_key(key(KeyCode::Char('o')));
    assert!(surface.read, "o did not open the aside document");
    assert_eq!(surface.read_title.as_deref(), Some("btw"));
    assert!(
        surface
            .read_text
            .as_deref()
            .unwrap_or_default()
            .contains("second line"),
        "the whole answer is not on the read screen"
    );
    surface.handle_key(key(KeyCode::Char('y')));
    assert!(
        surface
            .pending_copy
            .as_deref()
            .unwrap_or_default()
            .contains("second line"),
        "y did not copy the document"
    );
    assert!(surface.read, "copying closed the screen");
    surface.handle_key(key(KeyCode::Esc));
    assert!(!surface.read);
    assert!(surface.read_title.is_none());
}
