//! Stories for the surface's finishing touches: the queue's rounded frame,
//! the help cards, the input rail and the moving light that says work is
//! alive without changing a single word on the screen.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_tui::{App, cell_style, screen};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn given_a_running_task_when_the_pulse_advances_then_the_words_stay_and_the_light_moves() {
    let queue = Queue::new();
    let (id, _) = queue.append("read the parser");
    queue.start(id).unwrap();
    let app = App::new(queue);
    assert!(app.busy(), "a running task is not marked alive");

    app.pulse.set(0);
    let still = screen(&app, 90, 22);

    app.pulse.set(8);
    let flowing = screen(&app, 90, 22);
    assert_eq!(still, flowing, "the shimmer changed the words on screen");

    // The queue's own title is the one light the surface moves, and the
    // wordmark at the top of the glass stays put: the sweep is where the
    // rows are, not a second pulse competing with them.
    let title_row = still
        .lines()
        .position(|line| line.contains("queue 1-1 of 1"))
        .expect("the queue's title is not on the screen") as u16;
    let title_col = 2u16;
    let weights = |phase: u64, row: u16, width: u16| -> Vec<ratatui::style::Modifier> {
        app.pulse.set(phase);
        (title_col..title_col + width)
            .map(|x| cell_style(&app, 90, 22, (x, row)).1)
            .collect()
    };
    assert_ne!(
        weights(2, title_row, 10),
        weights(8, title_row, 10),
        "the queue title's light did not move with the pulse"
    );
    assert_eq!(
        weights(2, 0, 6),
        weights(8, 0, 6),
        "the wordmark kept a light of its own"
    );
}

#[test]
fn given_an_empty_topic_when_the_pulse_advances_then_nothing_shimmers() {
    let queue = Queue::new();
    queue.topic("a line of work").unwrap();
    let app = App::new(queue);
    assert!(
        !app.busy(),
        "a fresh topic has nothing to run, so the light must rest"
    );

    let weights = |phase: u64| -> Vec<ratatui::style::Modifier> {
        app.pulse.set(phase);
        (0..90)
            .map(|x| cell_style(&app, 90, 22, (x, 0)).1)
            .collect()
    };
    assert_eq!(
        weights(2),
        weights(8),
        "an empty topic drew a light that moved"
    );
}

#[test]
fn given_only_a_queued_task_when_the_pulse_advances_then_the_title_does_not_flow() {
    // `app.busy()` counts a queued row, a row waiting for the human's answer
    // and a side question. None of them is a task running -- the surface draws
    // no `◉` for any of them -- so the light must rest over them: a title that
    // flows says work is going when nothing is.
    let queue = Queue::new();
    queue.append("waiting its turn");
    let app = App::new(queue);
    assert!(!app.queue.running(), "a queued row is not a running one");

    let drawn = screen(&app, 90, 22);
    let title_row = drawn
        .lines()
        .position(|line| line.contains("queue 1-1 of 1"))
        .expect("the queue's title is not on the screen") as u16;
    let weights = |phase: u64| -> Vec<ratatui::style::Modifier> {
        app.pulse.set(phase);
        (2u16..12)
            .map(|x| cell_style(&app, 90, 22, (x, title_row)).1)
            .collect()
    };
    assert_eq!(
        weights(2),
        weights(8),
        "a queued row drew a light that moved over it"
    );
}

#[test]
fn given_a_task_waiting_on_the_human_when_the_pulse_advances_then_the_title_does_not_flow() {
    let queue = Queue::new();
    let (id, _) = queue.append("asks a question");
    queue.start(id).unwrap();
    queue.ask(id, "which branch?").unwrap();
    assert!(
        !queue.running(),
        "a task that stopped for an answer is not a task running"
    );
    let app = App::new(queue);

    let drawn = screen(&app, 90, 22);
    let title_row = drawn
        .lines()
        .position(|line| line.contains("queue 1-1 of 1"))
        .expect("the queue's title is not on the screen") as u16;
    let weights = |phase: u64| -> Vec<ratatui::style::Modifier> {
        app.pulse.set(phase);
        (2u16..12)
            .map(|x| cell_style(&app, 90, 22, (x, title_row)).1)
            .collect()
    };
    assert_eq!(
        weights(2),
        weights(8),
        "a task waiting on the human drew a light that moved over it"
    );
}

#[test]
fn given_the_help_is_open_when_it_is_drawn_then_it_has_cards_and_a_fixed_footer() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('?')));
    let drawn = screen(&app, 100, 30);
    assert!(
        drawn.contains("◈ keys"),
        "help has no title strip:\n{drawn}"
    );
    assert!(
        drawn.contains("Tab Eng|中"),
        "help lost its language toggle"
    );
    assert!(
        drawn.contains("╭─ start"),
        "help groups are not cards:\n{drawn}"
    );
    assert!(
        drawn.contains("╰"),
        "help cards have no bottom edge:\n{drawn}"
    );
    assert!(drawn.contains("scroll"), "help has no motion footer");
}

#[test]
fn given_the_user_is_typing_when_the_prompt_is_drawn_then_it_has_an_accent_rail() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    app.paste("write a parser");
    let drawn = screen(&app, 70, 14);
    let last = drawn.lines().last().unwrap_or_default();
    assert!(
        last.starts_with('▌'),
        "the prompt has no accent rail: {last:?}\n{drawn}"
    );
    assert!(last.contains("append at the root: write a parser"));
}
