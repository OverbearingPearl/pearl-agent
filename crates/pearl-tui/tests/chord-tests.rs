//! Stories for chords that decode as letters.
//!
//! A terminal that speaks the kitty keyboard encoding sends `C-M-v` as one
//! event carrying a `Char('v')`, and a byte-level decode can hand the surface
//! a letter with a modifier it never asked for. Every plain arm in the normal
//! key table is a bare key, so a chord that arrives wearing a letter must not
//! be read as one: it opened the request screen, opened an input prompt, or
//! changed the keyboard underneath the human.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{NodeState, Queue};
use pearl_tui::{App, Mode, screen};
use rstest::rstest;

fn app_with_task(title: &str) -> App {
    let queue = Queue::new();
    queue.append(title);
    App::new(queue)
}

fn chord(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[rstest]
#[case::emacs(KeyModifiers::CONTROL | KeyModifiers::ALT)]
#[case::alt(KeyModifiers::ALT)]
fn given_the_keyboard_chosen_when_a_chord_arrives_wearing_a_letter_then_the_letter_does_nothing(
    #[case] held: KeyModifiers,
) {
    for letter in [
        'i', 'a', 'v', 's', 'n', 't', 'e', 'h', 'q', 'z', 'S', 'm', 'w', 'T',
    ] {
        let mut app = app_with_task("a task");
        app.settings.apply("keys plain").unwrap();
        app.handle_key(chord(KeyCode::Char(letter), held));
        assert!(
            matches!(app.mode, Mode::Normal),
            "'{letter}' with {held:?} opened an input prompt"
        );
        assert!(
            !app.read,
            "'{letter}' with {held:?} opened the request screen"
        );
        assert!(!app.quit, "'{letter}' with {held:?} quit the surface");
        assert!(
            app.undo_requested.is_none(),
            "'{letter}' with {held:?} asked to undo"
        );
        assert!(
            !app.save_requested,
            "'{letter}' with {held:?} asked to save"
        );
        // Wide enough that the row is not cut: what is argued here is that a
        // chord moves nothing, and a row that ends in `…` before the keyboard's
        // name would make the argument depend on the terminal's width.
        let drawn = screen(&app, 100, 20);
        assert!(
            drawn.contains("plain("),
            "'{letter}' with {held:?} changed the keyboard:\n{drawn}"
        );
    }
}

#[rstest]
fn given_the_emacs_keyboard_when_control_meta_v_arrives_then_the_report_pages_and_nothing_else_moves()
 {
    let mut app = app_with_task("a task");
    app.settings.apply("keys emacs").unwrap();
    app.handle_key(chord(
        KeyCode::Char('v'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert!(!app.read, "C-M-v opened the request screen");
    let drawn = screen(&app, 90, 20);
    assert!(
        drawn.contains("emacs("),
        "C-M-v changed the keyboard:\n{drawn}"
    );
}

#[rstest]
fn given_a_vim_keyboard_when_control_meta_v_arrives_then_the_request_screen_does_not_open() {
    let mut app = app_with_task("a task");
    app.settings.apply("keys vim").unwrap();
    app.handle_key(chord(
        KeyCode::Char('v'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert!(
        !app.read,
        "C-M-v opened the request screen in the vim keyboard"
    );
}

#[rstest]
fn given_the_plain_keyboard_when_control_meta_v_arrives_then_the_request_screen_does_not_open() {
    let mut app = app_with_task("a task");
    app.settings.apply("keys plain").unwrap();
    app.handle_key(chord(
        KeyCode::Char('v'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    assert!(
        !app.read,
        "C-M-v opened the request screen in the plain keyboard"
    );
}

#[rstest]
fn given_any_keyboard_when_control_c_arrives_then_the_surface_still_quits() {
    let mut app = app_with_task("a task");
    app.handle_key(chord(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(app.quit, "Ctrl-C no longer quits");
}

#[rstest]
fn given_a_running_task_when_control_c_arrives_then_the_surface_stays_and_says_why() {
    // The chord and the letter are two doors into one exit, and an exit takes
    // the runner with it. So `C-c` is turned down by the same sentence `q` is,
    // rather than being the way around a refusal it can see on the screen.
    let queue = Queue::new();
    let (id, _) = queue.append("a task");
    queue.start(id).unwrap();
    let mut app = App::new(queue);
    app.handle_key(chord(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(!app.quit, "C-c walked out while the runner was working");
    assert!(app.stopping, "C-c did not begin a graceful stop");
    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.contains("still running") && said.contains("press q again"),
        "the graceful stop did not say what to do instead: {said}"
    );

    // Cancel the row by hand and the same chord leaves.
    app.handle_key(key(KeyCode::Char('c')));
    assert_eq!(app.queue.view()[0].state, NodeState::Cancelled);
    app.handle_key(chord(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(app.quit, "C-c still refused once nothing was left running");
}

#[rstest]
fn given_a_half_typed_prompt_when_control_c_arrives_then_plain_copies_and_escape_puts_it_down() {
    let mut app = App::new(Queue::new());
    app.handle_key(key(KeyCode::Char('a')));
    app.handle_key(key(KeyCode::Char('w')));
    app.handle_key(key(KeyCode::Char('i')));
    app.handle_key(key(KeyCode::Char('p')));
    app.handle_key(chord(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(!app.quit, "C-c quit the surface from inside a prompt");
    let input = match &app.mode {
        Mode::Input(input) => input,
        other => panic!("the draft was closed instead of staying: {other:?}"),
    };
    assert_eq!(input.draft.text(), "wip", "copying changed the words");
    assert!(input.focused, "C-c left a plain field it belongs to");

    // A plain field gives C-c to copy; Esc is the key that puts the draft
    // down, keeping the words for a later Tab.
    app.handle_key(key(KeyCode::Esc));
    assert!(!app.quit, "Esc quit the surface from inside a prompt");
    let input = match &app.mode {
        Mode::Input(input) => input,
        other => panic!("the draft was closed instead of put down: {other:?}"),
    };
    assert_eq!(input.draft.text(), "wip", "the words went with the key");
    assert!(
        !input.focused,
        "the caret is still in a draft the keys were told to leave"
    );
    let said = app.notice.clone().unwrap_or_default();
    assert!(
        said.contains("the draft is kept"),
        "nothing said the words survived: {said}"
    );
}

#[rstest]
fn given_an_open_list_when_control_c_arrives_then_the_list_closes_first() {
    let mut app = app_with_task("a task");
    app.handle_key(KeyEvent::new(KeyCode::Char('M'), KeyModifiers::NONE));
    assert!(app.picker.is_some());
    app.handle_key(chord(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(app.picker.is_none(), "the list stayed over the queue");
    assert!(!app.quit, "C-c left the surface from a list");
}

#[rstest]
fn given_an_open_prompt_when_a_control_chord_arrives_then_nothing_is_typed_into_it() {
    // A prompt takes text, not commands: `C-M-i` is a terminal's encoding of
    // one keystroke, and entering it as three letters leaves the human with a
    // line they did not write.
    let mut app = app_with_task("a task");
    app.settings.apply("keys emacs").unwrap();
    app.handle_key(chord(KeyCode::Char('i'), KeyModifiers::NONE));
    let _ = screen(&app, 80, 20);
    app.handle_key(chord(
        KeyCode::Char('i'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    ));
    app.handle_key(chord(KeyCode::Char('i'), KeyModifiers::CONTROL));
    let drawn = screen(&app, 80, 20);
    assert!(
        drawn.contains(" insert first at the root: "),
        "the prompt is not on the screen:\n{drawn}"
    );
    // The caret is the terminal's now, not an underscore the line carries, so
    // the words are what was typed and nothing else.
    assert_eq!(
        app.prompt_line(),
        "insert first at the root: ",
        "a chord was typed into the prompt"
    );
}
