//! Stories for the flow surface: a flat view, badges you can scan, one cursor.
//!
//! Drawn at a size a person's terminal has: a six-row window cannot hold a
//! queue and a report, so a fixture that small tests the layout, not the view.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{NodeState, Position, Queue, Request};
use pearl_tui::{App, CHANGED, COMMITTED, HELD, badge, badge_of, render_to_string, screen};
use rstest::rstest;

/// A done row that read a file and one that rewrote the repository used to
/// wear the same `✓`. The settled row's badge now says which it was: the tree
/// moved, or history moved too.
#[rstest]
fn given_a_settled_row_when_it_changed_the_tree_then_its_badge_says_so() {
    let queue = Queue::new();
    let (id, _) = queue.append("write the parser");
    queue.start(id).unwrap();
    queue
        .changed_to(id, vec!["src/parser.rs".to_string()])
        .unwrap();
    queue.complete(id, "done").unwrap();
    let node = queue.get(id).unwrap();
    assert_eq!(node.state, NodeState::Done);
    assert_eq!(badge_of(&node, queue.guarded(id)), CHANGED);
    assert_ne!(CHANGED, badge(NodeState::Done));

    let quiet = Queue::new();
    let (id, _) = quiet.append("read the parser");
    quiet.start(id).unwrap();
    quiet.complete(id, "done").unwrap();
    let node = quiet.get(id).unwrap();
    assert_eq!(badge_of(&node, quiet.guarded(id)), badge(NodeState::Done));
}

/// A commit outranks a changed path: a row that committed necessarily moved
/// the tree, and the heavier fact is the one worth the one glyph.
#[rstest]
fn given_a_settled_row_when_it_committed_then_the_commit_glyph_wins() {
    let queue = Queue::new();
    let (id, _) = queue.append("land the parser");
    queue.start(id).unwrap();
    queue
        .changed_to(id, vec!["src/parser.rs".to_string()])
        .unwrap();
    queue.commits_to(id, Some(2)).unwrap();
    queue.complete(id, "done").unwrap();
    let node = queue.get(id).unwrap();
    assert_eq!(badge_of(&node, queue.guarded(id)), COMMITTED);
    assert_ne!(COMMITTED, CHANGED);
}

#[rstest]
fn given_states_when_badged_then_each_has_a_distinct_glyph() {
    assert_ne!(badge(NodeState::Running), badge(NodeState::Done));
    assert_eq!(badge(NodeState::AwaitingInput), "?");
    assert_eq!(badge(NodeState::Paused), "¦");
}

#[rstest]
fn given_a_queue_when_rendered_then_titles_appear_in_the_view() {
    let queue = Queue::new();
    queue.append("write the parser");
    queue.append("ship the release");
    let screen = render_to_string(&queue, 80, 24);
    assert!(screen.contains("write the parser"));
    assert!(screen.contains("ship the release"));
}

#[rstest]
fn given_a_focused_node_when_rendered_then_the_cursor_marks_it() {
    let queue = Queue::new();
    let (id, _) = queue.append("the focused task");
    queue.focus_on(id).unwrap();
    let screen = render_to_string(&queue, 80, 24);
    // The focus cursor precedes the focused title's line, and it is a glyph of
    // its own rather than the one a running task's badge wears.
    assert!(screen.contains("❯"));
    assert!(screen.contains("the focused task"));
}

#[rstest]
fn given_children_when_rendered_then_a_count_badge_shows() {
    let queue = Queue::new();
    let (parent, _) = queue.append("parent task");
    queue.add_child(parent, "child one").unwrap();
    queue.add_child(parent, "child two").unwrap();
    let screen = render_to_string(&queue, 80, 24);
    assert!(screen.contains("[2]"));
}

#[rstest]
fn given_a_narrowed_scope_when_rendered_then_the_title_says_so() {
    let queue = Queue::new();
    let (parent, _) = queue.append("parent");
    queue.add_child(parent, "child").unwrap();
    queue.narrow(parent).unwrap();
    let screen = render_to_string(&queue, 80, 24);
    assert!(
        screen.contains("in \"parent\""),
        "the topic did not name the place: {screen}"
    );
    assert!(screen.contains("child"));
}

/// A queued row the human has held is still `Queued`: nothing in the data moves
/// but the human's intent, so the glyph is the only place the press can land.
#[rstest]
fn given_a_queued_row_when_held_then_its_badge_is_not_the_runnable_one() {
    let queue = Queue::new();
    let (id, _) = queue.append("write the parser");
    let plain = queue.get(id).expect("the task left the queue");
    assert_eq!(
        badge_of(&plain, queue.guarded(id)),
        badge(NodeState::Queued)
    );
    queue.hold(id, "").expect("a queued row can be held");
    let held = queue.get(id).expect("the task left the queue");
    assert_eq!(held.state, NodeState::Queued);
    assert_eq!(badge_of(&held, queue.guarded(id)), HELD);
    assert_ne!(HELD, badge(NodeState::Queued));
}

/// The two waiting rows must not collide with a state's own badge: `‖` is a row
/// that had already begun, and a glyph shared with it would read as paused.
#[rstest]
fn given_the_held_glyph_when_compared_then_no_state_wears_it() {
    for state in [
        NodeState::Queued,
        NodeState::Running,
        NodeState::AwaitingInput,
        NodeState::Paused,
        NodeState::Done,
        NodeState::Failed,
        NodeState::Cancelled,
    ] {
        assert_ne!(HELD, badge(state), "{state:?} already wears {HELD}");
        assert_ne!(CHANGED, badge(state), "{state:?} already wears {CHANGED}");
        assert_ne!(
            COMMITTED,
            badge(state),
            "{state:?} already wears {COMMITTED}"
        );
    }
}

/// The press has to reach the eye, not only the queue: before the held glyph a
/// stopped row was drawn character for character like a row about to be lifted.
#[rstest]
fn given_a_queued_task_when_space_is_pressed_then_the_row_is_drawn_differently() {
    let queue = Queue::new();
    queue.append("write the parser");
    let (task, _) = queue.append("ship the release");
    let mut app = App::new(queue);
    app.queue.focus_on(task).expect("no such task");
    let row = |app: &App| {
        screen(app, 80, 24)
            .lines()
            .find(|line| line.contains("ship the release"))
            .map(str::to_string)
            .expect("the task left the view")
    };
    let before = row(&app);
    app.handle_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
    let after = row(&app);
    assert!(
        app.queue.get(task).expect("the task left the queue").held,
        "space did not hold the focused task"
    );
    assert_ne!(before, after, "the press left the row looking untouched");
    assert!(
        !before.contains(HELD),
        "a row no one held already looked held: {before:?}"
    );
    assert!(
        after.contains(HELD),
        "the row the human stopped does not say so: {after:?}"
    );
}

/// The level a row stands on is the level its words land on, so the header
/// names that level -- a part drawn at the root is inside its topic, and a
/// header that said only "queue" would name a place nothing lands in.
#[rstest]
fn given_a_cursor_on_a_part_drawn_at_the_root_when_rendered_then_the_header_names_the_level_it_stands_on()
 {
    let queue = Queue::new();
    let (parent, _) = queue.topic("parent").unwrap();
    let (child, _) = queue.add_child(parent, "child").unwrap();
    queue.focus_on(child).unwrap();
    let screen = render_to_string(&queue, 80, 24);
    assert!(
        screen.contains("in \"parent\""),
        "the header named no level: {screen}"
    );
}

#[rstest]
fn given_a_cursor_on_a_root_task_when_rendered_then_the_header_names_no_level() {
    let queue = Queue::new();
    let (first, _) = queue.append("first");
    queue.append("second");
    queue.focus_on(first).unwrap();
    let screen = render_to_string(&queue, 80, 24);
    assert!(
        !screen.contains("in \""),
        "the header named a level the cursor does not stand on: {screen}"
    );
}

/// A topic entered before it has any parts has no row for the cursor to stand
/// on, and the header still names it: the words typed there land inside it.
#[rstest]
fn given_an_empty_topic_entered_when_rendered_then_the_header_still_names_it() {
    let queue = Queue::new();
    let (parent, _) = queue.topic("parent").unwrap();
    queue.narrow(parent).unwrap();
    let screen = render_to_string(&queue, 80, 24);
    assert!(
        screen.contains("in \"parent\""),
        "the header named no level: {screen}"
    );
}

/// A focused row under a shut topic stopped the surface before the first
/// glyph reached the glass: the report held the queue while it asked the
/// queue again whether a place above the row was held. The row's hold is
/// read in the same look as the row, so the draw returns.
#[rstest]
fn given_a_focused_row_under_a_held_topic_when_drawn_then_the_surface_comes_back() {
    let queue = Queue::new();
    let (topic, _) = queue.topic("shut topic").unwrap();
    let (row, _) = queue.add_child(topic, "the waiting row").unwrap();
    // A launch brings every row it left unfinished back held, topic and
    // row alike.
    let snapshot = queue.snapshot();
    let restored = Queue::new();
    restored.restore(&snapshot).unwrap();
    restored.focus_on(row).unwrap();

    let app = App::new(restored);
    let drawn = screen(&app, 80, 24);
    assert!(
        drawn.contains("the waiting row"),
        "the held row never reached the screen: {drawn}"
    );
    assert!(
        drawn.contains(HELD),
        "the row under the held topic did not wear the held glyph: {drawn}"
    );
}
