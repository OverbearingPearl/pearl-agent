//! Stories for the interactive surface. Each drives the pure key handler with
//! synthetic keys and asserts on the queue, the mode, or the hand. The story is
//! the specification: it has to fail without the feature it names.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{NodeState, Queue};
use pearl_ui::{App, Mode, key};
use rstest::{fixture, rstest};

/// Given a surface over an empty queue.
#[fixture]
fn surface() -> App {
    App::new(Queue::new())
}

/// Given a surface with one queued task focused.
#[fixture]
fn one_queued() -> App {
    let q = Queue::new();
    q.append("write the parser");
    App::new(q)
}

#[rstest]
fn given_empty_surface_when_append_typed_then_a_task_appears(mut surface: App) {
    surface.handle_key(key(KeyCode::Char('a')));
    assert!(matches!(surface.mode, Mode::Input(_)));
    for c in "new task".chars() {
        surface.handle_key(key(KeyCode::Char(c)));
    }
    surface.handle_key(key(KeyCode::Enter));
    assert_eq!(surface.mode, Mode::Normal);
    assert_eq!(surface.queue.len(), 1);
    assert_eq!(surface.queue.view()[0].title, "new task");
}

#[rstest]
fn given_input_when_escape_is_pressed_twice_then_the_draft_is_let_go_without_commit(
    mut surface: App,
) {
    // One Escape puts the draft down and keeps the words -- a paragraph is the
    // one thing on the screen nobody can rebuild. The second lets it go.
    surface.handle_key(key(KeyCode::Char('a')));
    surface.handle_key(key(KeyCode::Char('x')));
    surface.handle_key(key(KeyCode::Esc));
    assert!(
        surface.is_prompting(),
        "the first Escape threw the draft away"
    );
    assert!(
        surface.prompt_line().contains('x'),
        "the words went with it"
    );
    surface.handle_key(key(KeyCode::Esc));
    assert_eq!(surface.mode, Mode::Normal);
    assert_eq!(surface.queue.len(), 0);
}

#[rstest]
fn given_plain_input_when_a_find_question_is_typed_then_the_hint_line_shows_it(mut surface: App) {
    surface.handle_key(key(KeyCode::Char('a')));
    for c in "parser".chars() {
        surface.handle_key(key(KeyCode::Char(c)));
    }
    surface.handle_key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL));
    for c in "parser".chars() {
        surface.handle_key(key(KeyCode::Char(c)));
    }
    assert!(
        surface
            .draft_hint()
            .is_some_and(|hint| hint.contains("Find: parser")),
        "the plain question was not drawn: {:?}",
        surface.draft_hint()
    );
    // Enter belongs to the question while it is open, not to the queue.
    assert!(surface.is_prompting(), "the find submitted the draft");
    surface.handle_key(key(KeyCode::Esc));
    assert!(surface.is_prompting(), "cancel threw away the draft");
}

#[rstest]
fn given_plain_input_when_undo_and_redo_arrive_then_the_last_letter_comes_back(mut surface: App) {
    surface.handle_key(key(KeyCode::Char('a')));
    for c in "ab".chars() {
        surface.handle_key(key(KeyCode::Char(c)));
    }
    surface.handle_key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL));
    let Mode::Input(input) = &surface.mode else {
        panic!("draft")
    };
    assert_eq!(input.draft.text(), "a");
    surface.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL));
    let Mode::Input(input) = &surface.mode else {
        panic!("draft")
    };
    assert_eq!(input.draft.text(), "ab");
}
#[rstest]
fn given_two_tasks_when_the_first_is_let_go_then_it_dispatches_and_the_second_still_waits(
    mut surface: App,
) {
    surface.handle_key(key(KeyCode::Char('a')));
    for c in "A".chars() {
        surface.handle_key(key(KeyCode::Char(c)));
    }
    surface.handle_key(key(KeyCode::Enter));
    surface.handle_key(key(KeyCode::Char('a')));
    surface.handle_key(key(KeyCode::Char('B')));
    surface.handle_key(key(KeyCode::Enter));
    let a = surface.queue.view()[0].id;
    let b = surface.queue.view()[1].id;
    assert_eq!(
        surface.queue.next_queued(),
        None,
        "a row started while the list was still being written"
    );
    // Focus is on B (the last written); go back to A and let it go.
    surface.queue.focus_on(a).unwrap();
    surface.handle_key(key(KeyCode::Char(' ')));
    assert_eq!(surface.queue.next_queued(), Some(a));
    assert!(
        surface.queue.get(b).unwrap().held,
        "letting one row go let the next one go with it"
    );
}

#[rstest]
fn given_a_task_just_written_when_space_is_pressed_then_it_is_ready(mut surface: App) {
    surface.handle_key(key(KeyCode::Char('a')));
    for c in "held".chars() {
        surface.handle_key(key(KeyCode::Char(c)));
    }
    surface.handle_key(key(KeyCode::Enter));
    let id = surface.queue.view()[0].id;
    // The row the human wrote waits for them: it is theirs to start.
    assert!(surface.queue.get(id).unwrap().held);
    assert_eq!(
        surface.queue.next_queued(),
        None,
        "a written row was the runner's before the human said go"
    );
    surface.handle_key(key(KeyCode::Char(' ')));
    assert!(!surface.queue.get(id).unwrap().held);
    assert_eq!(surface.queue.next_queued(), Some(id));
}

#[rstest]
fn given_a_paused_task_when_space_is_pressed_then_it_runs_again(mut one_queued: App) {
    let id = one_queued.queue.view()[0].id;
    one_queued.queue.start(id).unwrap();
    one_queued.handle_key(key(KeyCode::Char(' ')));
    assert_eq!(one_queued.queue.get(id).unwrap().state, NodeState::Paused);
    one_queued.handle_key(key(KeyCode::Char(' ')));
    // The key puts the row back in line; the runner is what makes it run.
    assert_eq!(one_queued.queue.next_queued(), Some(id));
    assert_eq!(one_queued.queue.get(id).unwrap().state, NodeState::Queued);
}

#[rstest]
fn given_a_queued_task_when_rewritten_then_it_keeps_its_place_and_its_neighbours(mut surface: App) {
    let (first, _) = surface.queue.append("first");
    let (second, _) = surface.queue.append("second");
    surface.queue.focus_on(second).unwrap();
    surface.handle_key(key(KeyCode::Char('r')));
    assert!(
        matches!(surface.mode, Mode::Input(_)),
        "rewrite did not open an input line"
    );
    assert!(
        surface.prompt_line().contains("rewrite: second"),
        "rewrite did not start from the task's words: {}",
        surface.prompt_line()
    );
    for _ in 0.."second".len() {
        surface.handle_key(key(KeyCode::Backspace));
    }
    for c in "changed".chars() {
        surface.handle_key(key(KeyCode::Char(c)));
    }
    surface.handle_key(key(KeyCode::Enter));
    let view = surface.queue.view();
    assert_eq!(
        view.iter().map(|n| n.id).collect::<Vec<_>>(),
        vec![first, second]
    );
    assert_eq!(view[1].title, "changed");
}

#[rstest]
fn given_running_task_when_steered_then_annotation_waits(mut one_queued: App) {
    let id = one_queued.queue.view()[0].id;
    one_queued.queue.start(id).unwrap();
    one_queued.handle_key(key(KeyCode::Char('s')));
    for c in "also handle errors".chars() {
        one_queued.handle_key(key(KeyCode::Char(c)));
    }
    one_queued.handle_key(key(KeyCode::Enter));
    assert_eq!(one_queued.queue.get(id).unwrap().steering.len(), 1);
    assert_eq!(one_queued.queue.get(id).unwrap().state, NodeState::Running);
}

#[rstest]
fn given_surface_when_quit_then_quit_flag_set(mut surface: App) {
    surface.handle_key(key(KeyCode::Char('q')));
    assert!(surface.quit);
}

#[rstest]
fn given_two_tasks_when_down_is_pressed_then_focus_moves_down(mut surface: App) {
    surface.queue.append("first");
    surface.queue.append("second");
    surface.queue.focus_on(surface.queue.view()[0].id).unwrap();
    surface.handle_key(key(KeyCode::Down));
    assert_eq!(surface.queue.focus(), Some(surface.queue.view()[1].id));
}
#[rstest]
fn given_a_placed_row_no_runner_has_touched_when_quit_is_pressed_then_the_surface_leaves(
    mut one_queued: App,
) {
    one_queued.handle_key(key(KeyCode::Char('q')));
    assert!(
        one_queued.quit,
        "a row no runner has started kept the surface open: {}",
        one_queued.notice.clone().unwrap_or_default()
    );
}

#[rstest]
fn given_a_running_task_when_quit_is_pressed_twice_then_the_first_stops_and_the_second_leaves(
    mut one_queued: App,
) {
    let id = one_queued.queue.view()[0].id;
    one_queued.queue.start(id).unwrap();
    one_queued.handle_key(key(KeyCode::Char('q')));
    assert!(
        !one_queued.quit,
        "quit walked out while the runner was working"
    );
    assert!(one_queued.stopping, "the first q did not start a stop");
    assert_eq!(
        one_queued.queue.get(id).unwrap().state,
        NodeState::Running,
        "the key changed the task on its way out"
    );
    let notice = one_queued.notice.clone().unwrap_or_default();
    assert!(
        notice.contains("still running") && notice.contains("press q again"),
        "the graceful stop did not say what to do instead: {notice}"
    );

    one_queued.handle_key(key(KeyCode::Char('q')));
    assert!(one_queued.quit, "the second q did not force the exit");
}
#[rstest]
fn given_a_row_held_at_a_question_when_quit_is_pressed_then_the_surface_leaves(
    mut one_queued: App,
) {
    // A row that stopped is not a row in flight: nothing is being written
    // while the human is away, and the queue keeps the row and the question
    // for the next launch. Holding the terminal open for it kept the surface
    // hostage to a question the human had already chosen to answer later.
    let id = one_queued.queue.view()[0].id;
    one_queued.queue.start(id).unwrap();
    one_queued.queue.hold(id, "").unwrap();
    assert_eq!(
        one_queued.queue.get(id).unwrap().state,
        NodeState::Paused,
        "the row in the way is not paused"
    );
    one_queued.handle_key(key(KeyCode::Char('q')));
    assert!(
        one_queued.quit,
        "a paused row kept the surface open: {}",
        one_queued.notice.clone().unwrap_or_default()
    );
}

#[rstest]
fn given_the_rows_cancelled_by_hand_when_quit_is_pressed_then_the_surface_leaves(
    mut one_queued: App,
) {
    let id = one_queued.queue.view()[0].id;
    one_queued.queue.start(id).unwrap();
    one_queued.handle_key(key(KeyCode::Char('c')));
    assert_eq!(
        one_queued.queue.get(id).unwrap().state,
        NodeState::Cancelled,
        "the row was not cancelled, so nothing was cleared to quit"
    );
    one_queued.handle_key(key(KeyCode::Char('q')));
    assert!(
        one_queued.quit,
        "quit still refused once nothing was left running: {}",
        one_queued.notice.clone().unwrap_or_default()
    );
}

#[rstest]
fn given_only_finished_rows_when_quit_is_pressed_then_the_surface_leaves(mut one_queued: App) {
    let id = one_queued.queue.view()[0].id;
    one_queued.queue.start(id).unwrap();
    one_queued.queue.complete(id, "done").unwrap();
    one_queued.handle_key(key(KeyCode::Char('q')));
    assert!(one_queued.quit, "history kept the surface open");
}
#[rstest]
fn given_a_finished_task_when_cancel_is_pressed_then_the_row_leaves_the_list(one_queued: App) {
    let mut one_queued = one_queued;
    let id = one_queued.queue.view()[0].id;
    one_queued.queue.start(id).unwrap();
    one_queued.queue.complete(id, "the answer").unwrap();
    one_queued.handle_key(key(KeyCode::Char('c')));
    assert_eq!(
        one_queued.queue.len(),
        0,
        "the finished row stayed on the list"
    );
}

#[rstest]
fn given_a_failed_task_when_retry_is_pressed_then_it_is_queued_again(one_queued: App) {
    let mut one_queued = one_queued;
    let id = one_queued.queue.view()[0].id;
    one_queued.queue.start(id).unwrap();
    one_queued.queue.fail(id, "the provider refused").unwrap();
    one_queued.handle_key(key(KeyCode::Char('R')));
    assert_eq!(one_queued.queue.get(id).unwrap().state, NodeState::Queued);
}

#[rstest]
fn given_a_finished_task_when_the_files_key_is_pressed_then_the_loop_is_asked_what_it_touched(
    mut one_queued: App,
) {
    let id = one_queued.queue.view()[0].id;

    one_queued.handle_key(key(KeyCode::Char('f')));

    assert_eq!(one_queued.files_requested, Some(id));
    assert!(one_queued.notice.is_none(), "asking is not a refusal");
}

#[rstest]
fn given_a_task_waiting_on_a_question_when_s_is_pressed_then_the_line_says_answer_and_the_queue_hears_it(
    mut one_queued: App,
) {
    let id = one_queued.queue.view()[0].id;
    one_queued.queue.start(id).unwrap();
    one_queued.queue.ask(id, "which crate?").unwrap();

    one_queued.handle_key(key(KeyCode::Char('s')));
    assert!(
        one_queued.prompt_line().starts_with("answer: "),
        "{}",
        one_queued.prompt_line()
    );
    for c in "the tools one".chars() {
        one_queued.handle_key(key(KeyCode::Char(c)));
    }
    one_queued.handle_key(key(KeyCode::Enter));

    assert_eq!(one_queued.queue.get(id).unwrap().state, NodeState::Running);
    assert_eq!(one_queued.queue.get(id).unwrap().question, None);
    assert_eq!(one_queued.mode, Mode::Normal);
    assert!(one_queued.notice.is_none(), "{:?}", one_queued.notice);
}

#[rstest]
fn given_a_task_waiting_on_a_question_when_the_row_is_read_then_the_question_is_on_it(
    one_queued: App,
) {
    let id = one_queued.queue.view()[0].id;
    one_queued.queue.start(id).unwrap();
    one_queued.queue.ask(id, "which crate?").unwrap();

    let row = pearl_ui::screen(&one_queued, 120, 20);

    assert!(row.contains("? which crate?"), "{row}");
}

#[rstest]
fn given_a_task_that_stops_to_ask_when_the_surface_takes_its_turn_then_the_row_is_named_without_taking_the_line()
 {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    let _ = q.ask(id, "which file?");
    let mut app = App::new(q);

    app.offer_question();

    // News, not a modal: the question never takes the cursor or the line.
    assert!(!app.is_prompting(), "the line was taken from the human");
    assert!(matches!(app.mode, Mode::Normal));
    let said = app.notice.clone().unwrap_or_default();
    assert!(said.contains("write the parser"), "{said}");
    assert!(said.contains("which file?"), "{said}");
    assert!(said.contains("s answers"), "{said}");
}

#[rstest]
fn given_a_draft_being_typed_when_a_task_asks_then_the_draft_is_not_taken_away() {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    let mut app = App::new(q);
    app.handle_key(key(KeyCode::Char('a')));
    for c in "half a sentence".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }

    let _ = app.queue.ask(id, "which file?");
    app.offer_question();

    assert!(
        app.prompt_line().starts_with("append: "),
        "the question took the words away: {}",
        app.prompt_line()
    );
    assert!(app.prompt_line().contains("half a sentence"));
}

#[rstest]
fn given_a_question_noticed_when_escape_is_pressed_then_the_row_still_waits_and_s_answers_it() {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    let _ = q.ask(id, "which file?");
    let mut app = App::new(q);
    app.offer_question();
    app.handle_key(key(KeyCode::Esc));

    app.offer_question();

    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.contains("which file?"),
        "the question was forgotten: {said}"
    );
    app.handle_key(key(KeyCode::Char('s')));
    assert!(
        app.prompt_line().starts_with("answer: "),
        "the answer key stopped working: {}",
        app.prompt_line()
    );
}

#[rstest]
fn given_a_question_on_another_row_when_offered_then_the_cursor_stays_where_the_human_left_it() {
    let q = Queue::new();
    let (first, _) = q.append("write the parser");
    let (second, _) = q.append("write the printer");
    q.start(first).unwrap();
    let _ = q.ask(first, "which file?");
    q.focus_on(second).unwrap();
    let mut app = App::new(q);
    let before = app.queue.focus();

    app.offer_question();

    assert_eq!(
        app.queue.focus(),
        before,
        "a question on another row pulled the cursor to it"
    );
    assert!(matches!(app.mode, Mode::Normal));
    let said = app.notice.clone().unwrap_or_default();
    assert!(said.contains("which file?"), "{said}");
}

#[rstest]
fn given_a_question_dropped_when_the_frame_is_drawn_again_then_it_does_not_come_back() {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    let _ = q.ask(id, "which file?");
    let mut app = App::new(q);
    app.offer_question();
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Esc));
    assert_eq!(app.mode, Mode::Normal, "two Escapes did not drop the line");

    app.offer_question();

    assert_eq!(
        app.mode,
        Mode::Normal,
        "a question refused once came back by itself"
    );
    app.handle_key(key(KeyCode::Char('s')));
    assert!(
        app.prompt_line().starts_with("answer: "),
        "the answer key stopped working: {}",
        app.prompt_line()
    );
}

#[rstest]
fn given_two_tasks_waiting_when_the_first_is_answered_then_the_second_is_named() {
    let q = Queue::new();
    let (first, _) = q.append("write the parser");
    let (second, _) = q.append("write the printer");
    for id in [first, second] {
        q.start(id).unwrap();
        let _ = q.ask(id, format!("{id}?"));
    }
    q.focus_on(first).unwrap();
    let mut app = App::new(q);

    app.handle_key(key(KeyCode::Char('s')));
    for c in "one".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Enter));
    app.offer_question();

    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.contains(&format!("{second}?")),
        "the second question was never named: {said}"
    );
    assert!(matches!(app.mode, Mode::Normal));
}

#[rstest]
fn given_a_task_answered_once_when_it_asks_again_then_the_question_is_named_again() {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    let _ = q.ask(id, "which file?");
    let mut app = App::new(q);
    app.handle_key(key(KeyCode::Char('s')));
    for c in "src/lib.rs".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Enter));

    let _ = app.queue.ask(id, "and the module?");
    app.offer_question();

    assert!(matches!(app.mode, Mode::Normal));
    let said = app.notice.clone().unwrap_or_default();
    assert!(said.contains("and the module?"), "{said}");
    app.handle_key(key(KeyCode::Char('s')));
    assert!(
        app.prompt_line().starts_with("answer: "),
        "a second question could not be answered: {}",
        app.prompt_line()
    );
}

#[rstest]
fn given_a_finished_task_when_steer_is_pressed_then_it_says_why_without_asking_for_words() {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    q.complete(id, "done").unwrap();
    let mut app = App::new(q);

    app.handle_key(key(KeyCode::Char('s')));

    assert_eq!(
        app.mode,
        Mode::Normal,
        "the line asked for words the queue would refuse"
    );
    let notice = app.notice.clone().unwrap_or_default();
    assert!(
        notice.starts_with("steer:"),
        "the refusal does not name the key: {notice}"
    );
    assert!(
        notice.contains("done"),
        "the refusal does not say what the task is: {notice}"
    );
}

#[rstest]
fn given_a_finished_task_when_rewrite_is_pressed_then_it_says_why_without_asking_for_words() {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    q.complete(id, "done").unwrap();
    let mut app = App::new(q);

    app.handle_key(key(KeyCode::Char('r')));

    assert_eq!(
        app.mode,
        Mode::Normal,
        "the line opened over a settled task"
    );
    assert!(
        app.notice
            .clone()
            .unwrap_or_default()
            .starts_with("rewrite:")
    );
}

#[rstest]
fn given_a_task_running_when_it_finishes_before_the_note_is_entered_then_the_words_are_kept() {
    let q = Queue::new();
    let (id, _) = q.append("write the parser");
    q.start(id).unwrap();
    let mut app = App::new(q);
    app.handle_key(key(KeyCode::Char('s')));
    for c in "prefer the other file".chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }

    // The runner finishes the task while the human is still typing.
    app.queue.complete(id, "done").unwrap();
    app.handle_key(key(KeyCode::Enter));

    let notice = app.notice.clone().unwrap_or_default();
    assert!(
        notice.starts_with("steer:"),
        "no refusal was said: {notice}"
    );
    assert!(
        app.prompt_line().contains("prefer the other file"),
        "the sentence was eaten"
    );
    app.handle_key(key(KeyCode::Tab));
    assert!(app.is_prompting(), "the kept words cannot be reached");
}
#[rstest]
fn given_no_row_in_hand_when_a_is_pressed_then_it_asks_for_a_new_name(mut one_queued: App) {
    one_queued.handle_key(key(KeyCode::Char('a')));

    assert_eq!(
        one_queued.prompt_line(),
        "append: ",
        "`a` must be able to start a line of work"
    );
}
#[rstest]
fn given_a_launch_when_keys_are_pressed_then_each_is_counted_by_its_screen_name() {
    let mut app = App::new(Queue::new());
    app.handle_key(KeyCode::Char('a').into());
    assert_eq!(
        app.usage.get("a"),
        Some(&1),
        "the key that opens a draft is ours"
    );
    app.handle_key(KeyCode::Char('b').into());
    app.handle_key(KeyCode::Char('e').into());
    app.handle_key(KeyCode::Enter.into());
    assert_eq!(
        app.usage.get("b"),
        None,
        "a letter typed into a sentence is not a key"
    );
    assert_eq!(
        app.usage.get("e"),
        None,
        "a letter typed into a sentence is not a key"
    );
    assert_eq!(app.usage.get("⏎"), None, "the editor kept the Return");
    app.handle_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL));

    assert_eq!(app.usage.get("C-j"), Some(&1));
    assert_eq!(app.usage.values().sum::<u64>(), 2);
}

#[rstest]
fn given_a_launch_when_the_usage_line_is_written_then_a_reader_can_get_the_counts_back() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    app.handle_key(key(KeyCode::Enter));
    app.handle_key(key(KeyCode::Char('t')));

    let line = app.usage_json();

    let read: std::collections::BTreeMap<String, u64> =
        serde_json::from_str(&line).expect("the usage line is not JSON");
    assert_eq!(
        read.get("a"),
        Some(&1),
        "the count is not in the line: {line}"
    );
    assert_eq!(
        read.get("t"),
        Some(&1),
        "the count is not in the line: {line}"
    );
}

/// A row that finishes while the correction is being typed is the one refusal
/// with no useful second try: the aim is gone, and retyping is the human paying
/// for a race they did not run. The sentence was worth saying, so it becomes a
/// task -- one Enter away, and told so.
#[rstest]
fn given_a_settled_row_while_steering_when_enter_is_pressed_then_the_words_become_a_task(
    mut one_queued: App,
) {
    let (id, _) = one_queued.queue.view().first().map(|n| (n.id, ())).unwrap();
    one_queued.queue.start(id).unwrap();
    one_queued.handle_key(key(KeyCode::Char('s')));
    assert!(one_queued.prompt_line().starts_with("steer: "));
    for c in "use serde instead".chars() {
        one_queued.handle_key(key(KeyCode::Char(c)));
    }
    // It finished while the words were coming.
    one_queued.queue.complete(id, "done").unwrap();

    one_queued.handle_key(key(KeyCode::Enter));

    let notice = one_queued.notice.clone().unwrap_or_default();
    assert!(
        notice.contains("kept as a new task"),
        "the refusal did not say where the words went: {notice:?}"
    );
    assert!(
        one_queued.prompt_line().starts_with("append: "),
        "the words did not become a task: {}",
        one_queued.prompt_line()
    );
    assert!(one_queued.prompt_line().contains("use serde instead"));

    one_queued.handle_key(key(KeyCode::Tab));
    one_queued.handle_key(key(KeyCode::Enter));

    let titles: Vec<String> = one_queued
        .queue
        .view()
        .iter()
        .map(|n| n.title.clone())
        .collect();
    assert!(
        titles.iter().any(|t| t == "use serde instead"),
        "the sentence was lost: {titles:?}"
    );
    // Nothing was written onto the settled row: it cannot change, and a
    // record that grows after the fact is not a record.
    assert!(one_queued.queue.get(id).unwrap().steering.is_empty());
}
