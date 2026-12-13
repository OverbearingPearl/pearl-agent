//! Stories for the level the words land on.
//!
//! A row that holds work is a place the next words can go into, so the cursor
//! on a topic means inside it and the level beside it is something the human
//! says with `u`. The screen has to say which level is in force at the moment
//! the human decides, because a list that puts a row somewhere the words did
//! not name is a list nobody can aim.

use crossterm::event::KeyCode;
use pearl_core::{NodeId, Queue};
use pearl_tui::{App, key, screen};
use rstest::rstest;

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
    app.handle_key(key(KeyCode::Enter));
}

fn parts(app: &App, id: NodeId) -> Vec<String> {
    app.queue
        .get(id)
        .map(|n| n.children.clone())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|c| app.queue.get(c).map(|n| n.title.clone()))
        .collect()
}

fn id_of(app: &App, title: &str) -> NodeId {
    app.queue
        .view()
        .iter()
        .find(|n| n.title == title)
        .map(|n| n.id)
        .unwrap_or_else(|| panic!("{title} is not on the list"))
}

/// A surface whose cursor stands on a topic with one part in it.
fn topic_with_a_part() -> (App, NodeId) {
    let queue = Queue::new();
    let (topic, _) = queue.topic("parser").unwrap();
    queue.add_child(topic, "the lexer").unwrap();
    let app = App::new(queue);
    (app, topic)
}

#[rstest]
fn given_a_topic_under_the_cursor_when_the_human_appends_then_the_line_names_the_topic_and_the_row_joins_it()
 {
    let (mut app, topic) = topic_with_a_part();

    app.handle_key(key(KeyCode::Char('a')));

    assert_eq!(
        app.prompt_line(),
        "append in \"parser\": ",
        "the line did not say where the words would land"
    );
    typed(&mut app, "the ast");
    assert_eq!(parts(&app, topic), ["the lexer", "the ast"]);
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|said| said.contains("in \"parser\"")),
        "the screen said nothing about where the row went: {:?}",
        app.notice
    );
}

#[rstest]
fn given_a_root_that_holds_only_topics_when_the_human_steps_out_and_appends_then_the_row_lands_at_the_root()
 {
    let (mut app, topic) = topic_with_a_part();

    app.handle_key(key(KeyCode::Char('u')));

    assert!(
        app.notice
            .as_deref()
            .is_some_and(|said| said.contains("at the root")),
        "stepping out said nothing: {:?}",
        app.notice
    );
    app.handle_key(key(KeyCode::Char('a')));
    assert_eq!(
        app.prompt_line(),
        "append at the root: ",
        "the step out did not reach the root level"
    );
    typed(&mut app, "read the notes");

    let row = id_of(&app, "read the notes");
    assert_eq!(app.queue.get(row).unwrap().parent, None);
    assert_eq!(parts(&app, topic), ["the lexer"], "the row went inside");
}

#[rstest]
fn given_the_cursor_on_a_topic_when_the_list_is_drawn_then_its_rule_points_at_the_level_the_words_land_on()
 {
    // The list is the root and the words aim inside the topic: two different
    // places, and the rule says both. `in "parser"` alone would have claimed
    // the rows themselves were parser's, and `→ in "parser"` says the arrow's
    // part -- where `a` goes.
    let (app, _) = topic_with_a_part();

    let drawn = screen(&app, 80, 24);

    assert!(
        drawn.contains("→ in \"parser\""),
        "the list did not point at the level the words land on:\n{drawn}"
    );
}

#[rstest]
fn given_the_view_narrowed_into_a_topic_when_the_rule_is_drawn_then_it_names_the_level_once() {
    // Inside the topic the view and the aim are the same place, and saying it
    // twice -- `in "parser" → in "parser"` -- would read as two levels.
    let (app, topic) = topic_with_a_part();
    app.queue.narrow(topic).unwrap();

    let drawn = screen(&app, 80, 24);

    assert!(
        drawn.contains("in \"parser\"") && !drawn.contains("→"),
        "the rule said one level in two ways:\n{drawn}"
    );
}

#[rstest]
fn given_a_task_in_the_hand_over_a_topic_when_the_row_is_read_then_it_names_the_place_it_would_land()
 {
    // A lift is a move half made, and the missing half is the place. The list
    // rule can say it, but the row the human is looking at while choosing is
    // the one that has to answer, because that is where the keys are.
    let queue = Queue::new();
    let (topic, _) = queue.topic("parser").unwrap();
    queue.add_child(topic, "the lexer").unwrap();
    let (row, _) = queue.append("read the notes");
    let mut app = App::new(queue);
    app.queue.focus_on(row).unwrap();
    app.handle_key(key(KeyCode::Char('t')));
    app.queue.focus_on(topic).unwrap();

    let said = app.key_items().join("⋮ ");

    assert!(
        said.contains("→ in \"parser\""),
        "the hand's row did not say where a would put it: {said}"
    );
}

#[rstest]
fn given_a_running_row_when_the_lift_is_given_back_then_it_is_still_running() {
    // `t` is refused on work in flight, so `␛` has nothing to put back and the
    // run is untouched. A key that stopped the row to satisfy a mis-press
    // would cost the run it was supposed to leave alone.
    let queue = Queue::new();
    let (row, _) = queue.append("read the notes");
    queue.start(row).unwrap();
    let mut app = App::new(queue);
    app.queue.focus_on(row).unwrap();

    app.handle_key(key(KeyCode::Char('t')));
    app.handle_key(key(KeyCode::Esc));

    assert_eq!(
        app.queue.get(row).unwrap().state,
        pearl_core::NodeState::Running,
        "the row was stopped by a lift that never happened"
    );
    assert!(app.hand.is_none(), "a refused lift left a row in the hand");
}

#[rstest]
fn given_a_running_row_when_the_lift_is_placed_then_it_keeps_running_where_it_lands() {
    // The hand carries a place, not a pause: a row at work is put down still
    // working, and the list it lands in has not been asked to start anything.
    let queue = Queue::new();
    let (row, _) = queue.append("read the notes");
    let (other, _) = queue.append("other");
    queue.start(row).unwrap();
    let mut app = App::new(queue);
    app.queue.focus_on(row).unwrap();

    app.handle_key(key(KeyCode::Char('t')));
    app.handle_key(key(KeyCode::Char('a')));

    assert_eq!(
        app.queue.get(row).unwrap().state,
        pearl_core::NodeState::Running,
        "the move stopped the row"
    );
    assert!(
        app.hand.is_none(),
        "the row was placed and kept in the hand"
    );
    assert_eq!(app.queue.get(other).unwrap().title, "other");
    let titles: Vec<_> = app.queue.view().iter().map(|n| n.title.clone()).collect();
    assert_eq!(titles, ["other", "read the notes"], "the row did not land");
}

#[rstest]
fn given_a_task_in_the_hand_when_the_row_is_read_then_it_offers_the_keys_the_hand_can_press() {
    // A key the queue would refuse is not offered, and a key that means
    // something else while a row is in the hand is called what it does now:
    // `r` retypes the held row, it does not rewrite the row under the cursor.
    let queue = Queue::new();
    queue.topic("parser").unwrap();
    let (row, _) = queue.append("read the notes");
    let mut app = App::new(queue);
    app.queue.focus_on(row).unwrap();
    app.handle_key(key(KeyCode::Char('t')));

    let said = app
        .key_groups()
        .into_iter()
        .flat_map(|(_, items)| items)
        .collect::<Vec<_>>()
        .join("⋮ ");

    for expected in ["a place", "i first", "r rename", "A topic", "⏎ in"] {
        assert!(
            said.contains(expected),
            "the hand's row forgot {expected}: {said}"
        );
    }
    for refused in ["t take", "c cancel", "s steer", "␠ pause", "z undo"] {
        assert!(
            !said.contains(refused),
            "the row offered {refused} while a row was in the hand: {said}"
        );
    }
}

#[rstest]
fn given_a_topic_that_had_finished_when_a_part_is_put_into_it_then_the_row_waits_and_the_line_says_so()
 {
    // Writing a part into a finished topic opens the topic -- a shut place has
    // no path to the runner -- but opening costs nothing: the part waits, and
    // the line owes the key rather than a warning about a run.
    let queue = Queue::new();
    let (topic, _) = queue.topic("parser").unwrap();
    queue.start(topic).unwrap();
    queue.complete(topic, "the parser is done").unwrap();
    let mut app = App::new(queue);
    app.queue.focus_on(topic).unwrap();

    app.handle_key(key(KeyCode::Char('a')));
    typed(&mut app, "the ast");

    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.contains("␠ runs it"),
        "the row is the human's to start and the line did not say so: {said:?}"
    );
    assert!(
        !said.contains("runs again"),
        "nothing runs yet, so nothing runs again: {said:?}"
    );
    let topic_row = app.queue.get(topic).unwrap();
    assert_eq!(
        topic_row.state,
        pearl_core::NodeState::Queued,
        "the topic says it is finished while it holds a part that has not run"
    );
    let part = *topic_row.children.last().unwrap();
    assert!(
        app.queue.get(part).unwrap().held,
        "the part started itself: the topic opening was taken as a run"
    );
}

#[rstest]
fn given_a_topic_in_the_hand_over_another_topic_when_a_is_pressed_once_then_nothing_merges_and_the_line_says_what_a_second_press_does()
 {
    // A merge takes the held topic's name off the list and there is no undo for
    // a name, so one press is a question and the second is the answer.
    let queue = Queue::new();
    let (parser, _) = queue.topic("parser").unwrap();
    queue.add_child(parser, "the lexer").unwrap();
    let (printer, _) = queue.topic("printer").unwrap();
    queue.add_child(printer, "lay out pages").unwrap();
    let mut app = App::new(queue);
    app.queue.focus_on(printer).unwrap();
    app.handle_key(key(KeyCode::Char('t')));
    app.queue.focus_on(parser).unwrap();

    app.handle_key(key(KeyCode::Char('a')));

    assert!(
        app.queue.get(printer).is_some(),
        "one press took a name off the list"
    );
    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.contains("merge") && said.contains("printer") && said.contains("parser"),
        "the line did not name the merge: {said:?}"
    );
    assert_eq!(
        parts(&app, printer).len(),
        1,
        "the hand was put down anyway"
    );

    app.handle_key(key(KeyCode::Char('a')));

    assert!(
        app.queue.get(printer).is_none(),
        "the second press did not merge"
    );
    assert_eq!(parts(&app, parser), ["the lexer", "lay out pages"]);
}

#[rstest]
fn given_a_row_put_down_on_the_wrong_side_when_the_human_presses_shift_z_then_it_is_back_where_it_was()
 {
    let queue = Queue::new();
    let (first, _) = queue.append("first");
    queue.append("second");
    let mut app = App::new(queue);
    app.queue.focus_on(first).unwrap();
    app.handle_key(key(KeyCode::Char('t')));
    app.handle_key(key(KeyCode::Char('a')));
    let moved: Vec<_> = app.queue.view().iter().map(|n| n.title.clone()).collect();
    assert_eq!(moved, ["second", "first"], "the row did not move");

    app.handle_key(key(KeyCode::Char('Z')));

    let back: Vec<_> = app.queue.view().iter().map(|n| n.title.clone()).collect();
    assert_eq!(back, ["first", "second"], "the move was not put back");
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|said| said.contains("back where it was")),
        "the key worked in silence: {:?}",
        app.notice
    );
}

#[rstest]
fn given_a_row_just_moved_when_the_legend_is_read_then_it_offers_the_key_that_takes_the_move_back()
{
    // The row is a keyboard, so a key that would be refused is not on it --
    // and a key that takes a move back is not on it either until there is a
    // move to take back.
    let queue = Queue::new();
    let (first, _) = queue.append("first");
    queue.append("second");
    let mut app = App::new(queue);
    app.queue.focus_on(first).unwrap();
    let before = legend(&app);
    assert!(
        !before.contains("Z undo move"),
        "the row offered a key with no move to take back: {before}"
    );

    app.handle_key(key(KeyCode::Char('t')));
    app.handle_key(key(KeyCode::Char('a')));

    let after = legend(&app);
    assert!(
        after.contains("Z undo move"),
        "the row kept the key that undoes the move off itself: {after}"
    );
}

#[rstest]
fn given_words_put_at_the_root_when_the_key_returns_then_the_surface_says_so() {
    let mut app = App::new(Queue::new());

    app.handle_key(key(KeyCode::Char('a')));
    typed(&mut app, "read the notes");

    assert!(
        app.notice
            .as_deref()
            .is_some_and(|said| said.contains("at the root")),
        "a row landed without a word about where: {:?}",
        app.notice
    );
}

#[rstest]
fn given_nothing_moved_when_the_human_presses_shift_z_then_the_key_says_so_rather_than_nothing() {
    // The row hides the key until there is a move to undo, but a human who
    // learned it will press it anyway, and a key that answers with silence is
    // a key they will press twice.
    let queue = Queue::new();
    queue.append("first");
    let mut app = App::new(queue);

    app.handle_key(key(KeyCode::Char('Z')));

    assert!(
        app.notice
            .as_deref()
            .is_some_and(|said| said.contains("moved")),
        "the key said nothing: {:?}",
        app.notice
    );
}

#[rstest]
fn given_a_row_moved_when_it_lands_then_the_line_says_where_it_went_and_how_to_take_that_back() {
    // The rule drops the key on a narrow window, so the line that reports the
    // move is the one place a human is told there is an undo at all.
    let queue = Queue::new();
    let (first, _) = queue.append("first");
    queue.append("second");
    let mut app = App::new(queue);
    app.queue.focus_on(first).unwrap();

    app.handle_key(key(KeyCode::Char('t')));
    app.handle_key(key(KeyCode::Char('a')));

    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.contains("at the root") && said.contains("Z undoes the move"),
        "the line did not say where the row went or how to undo it: {said:?}"
    );
}

#[rstest]
fn given_a_finished_row_in_the_hand_and_a_finished_topic_when_it_is_put_there_then_the_line_names_both_facts()
 {
    // A settled answer carried into a finished topic adds no work, so the
    // topic does not come back to life: the line says where the row went and
    // that it had already finished, and nothing about whether it runs.
    let queue = Queue::new();
    let (topic, _) = queue.topic("parser").unwrap();
    queue.start(topic).unwrap();
    queue.complete(topic, "the parser is done").unwrap();
    let (row, _) = queue.append("the lexer");
    queue.start(row).unwrap();
    queue.complete(row, "the lexer is done").unwrap();
    let mut app = App::new(queue);
    app.queue.focus_on(row).unwrap();
    app.handle_key(key(KeyCode::Char('t')));
    app.queue.focus_on(topic).unwrap();

    app.handle_key(key(KeyCode::Char('a')));

    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.contains("already finished"),
        "the move happened without naming that the row was finished: {said:?}"
    );
    // A move settles nothing about the row, so the line says nothing about
    // whether it runs: it went somewhere, and it was already over.
    for invented in ["runs again", "stays stopped", "runs it"] {
        assert!(
            !said.contains(invented),
            "the line said {invented:?} about a place change: {said:?}"
        );
    }
    assert_eq!(app.queue.get(row).unwrap().parent, Some(topic));
    assert_eq!(
        app.queue.get(topic).unwrap().state,
        pearl_core::NodeState::Done,
        "a settled row reopened a line with nothing to run"
    );
}

#[rstest]
fn given_a_stopped_row_put_into_a_finished_topic_when_it_lands_then_the_line_promises_nothing() {
    // The topic is as finished as its parts, and the row is stopped, so the
    // line has nothing to promise: it says where the row went and that the
    // move can be undone, and neither key it named starts any work.
    let queue = Queue::new();
    let (topic, _) = queue.topic("parser").unwrap();
    queue.start(topic).unwrap();
    queue.complete(topic, "the parser is done").unwrap();
    let (row, _) = queue.append("the lexer");
    queue.hold(row, "").unwrap();
    let mut app = App::new(queue);
    app.queue.focus_on(row).unwrap();
    app.handle_key(key(KeyCode::Char('t')));
    app.queue.focus_on(topic).unwrap();

    app.handle_key(key(KeyCode::Char('a')));

    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.contains("in \"parser\""),
        "the line did not say where the row went: {said:?}"
    );
    for invented in ["runs again", "runs it", "stays stopped"] {
        assert!(
            !said.contains(invented),
            "the line said {invented:?} about a place change: {said:?}"
        );
    }
}

#[rstest]
fn given_an_empty_topic_in_the_hand_over_a_topic_when_the_row_is_read_then_it_asks_for_the_key_that_answers()
 {
    // Nothing to merge and no place inside: `a` is refused here. The row is
    // the keyboard that answers now, so it says `u` rather than offering a key
    // whose only answer is a sentence about the key it should have been.
    let queue = Queue::new();
    let (held, _) = queue.topic("printer").unwrap();
    let (host, _) = queue.topic("parser").unwrap();
    let mut app = App::new(queue);
    app.queue.focus_on(held).unwrap();
    app.handle_key(key(KeyCode::Char('t')));
    app.queue.focus_on(host).unwrap();

    let said = app.key_items().join("⋮ ");

    assert!(
        said.contains("u steps out"),
        "the row did not ask for the key that answers: {said}"
    );
    for refused in ["a merge", "a place", "i first"] {
        assert!(
            !said.contains(refused),
            "the row offered {refused} where a is refused: {said}"
        );
    }
}

#[rstest]
fn given_a_merge_asked_and_then_another_key_when_a_is_pressed_again_then_it_asks_again() {
    // The second press is the answer to the question the first one drew. A key
    // in between is a different answer, and the question is off the screen --
    // so a merge that still counted would be one nobody read.
    let queue = Queue::new();
    let (parser, _) = queue.topic("parser").unwrap();
    queue.add_child(parser, "the lexer").unwrap();
    let (printer, _) = queue.topic("printer").unwrap();
    queue.add_child(printer, "lay out pages").unwrap();
    let mut app = App::new(queue);
    app.queue.focus_on(printer).unwrap();
    app.handle_key(key(KeyCode::Char('t')));
    app.queue.focus_on(parser).unwrap();
    app.handle_key(key(KeyCode::Char('a')));

    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Char('a')));

    assert!(
        app.queue.get(printer).is_some(),
        "a question the screen had already dropped was answered by a later key"
    );
    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.contains("a again"),
        "the second press did not ask again: {said:?}"
    );
}

fn legend(app: &App) -> String {
    app.key_groups()
        .into_iter()
        .flat_map(|(_, items)| items)
        .collect::<Vec<_>>()
        .join("⋮ ")
}
