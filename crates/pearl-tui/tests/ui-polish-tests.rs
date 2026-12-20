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

    let weights = |phase: u64| -> Vec<ratatui::style::Modifier> {
        app.pulse.set(phase);
        (1..7).map(|x| cell_style(&app, 90, 22, (x, 0)).1).collect()
    };
    assert_ne!(
        weights(2),
        weights(8),
        "the wordmark's light did not move with the pulse"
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
