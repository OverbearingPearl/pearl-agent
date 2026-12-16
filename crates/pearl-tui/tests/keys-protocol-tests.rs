//! Stories for the keys a terminal can send: ask for the enhanced encoding.
//!
//! A legacy terminal sends `Ctrl+v` and `Ctrl+Shift+v` as the same byte, so a
//! key that needs Shift under Control cannot arrive at all. The kitty encoding
//! puts the modifiers in the sequence instead. Asking for it is a stack the
//! surface pushes and must pop, or the human's terminal is left holding flags
//! long after the last frame.

use pearl_tui::{pop_key_flags, push_key_flags, restore};

/// What the terminal is told when the flags are pushed: `CSI > 7 u`
/// (disambiguate escape codes, report event types, report alternate keys).
const PUSHED: &str = "\x1b[>7u";
/// What it is told when the flags are popped: `CSI < 1 u`.
const POPPED: &str = "\x1b[<1u";

fn written(run: impl FnOnce(&mut Vec<u8>)) -> String {
    let mut out = Vec::new();
    run(&mut out);
    String::from_utf8(out).expect("the terminal was sent bytes that are not text")
}

#[test]
fn given_a_terminal_that_speaks_the_encoding_when_the_surface_asks_then_the_flags_are_pushed_once()
{
    let sent = written(|out| push_key_flags(out).expect("the flags did not push"));

    // The Windows console has no such request: the surface asks nothing and
    // still leaves the terminal as it found it.
    let wanted = if cfg!(windows) { 0 } else { 1 };
    assert_eq!(
        sent.matches(PUSHED).count(),
        wanted,
        "the flags were sent {sent:?}"
    );
}

#[test]
fn given_the_flags_are_held_when_the_surface_stops_then_they_are_popped_once() {
    let sent = written(|out| pop_key_flags(out).expect("the flags did not pop"));

    let wanted = if cfg!(windows) { 0 } else { 1 };
    assert_eq!(
        sent.matches(POPPED).count(),
        wanted,
        "the flags were sent {sent:?}"
    );
}

#[test]
fn given_the_flags_were_pushed_when_the_screen_is_restored_then_the_flags_are_popped_and_the_screen_is_left()
 {
    let mut out = Vec::new();
    restore(&mut out, true);
    let sent = String::from_utf8(out).expect("the terminal was sent bytes that are not text");

    assert!(
        cfg!(windows) || sent.contains(POPPED),
        "the flags were left behind: {sent:?}"
    );
    assert!(
        sent.contains("\x1b[?1049l"),
        "the screen was left in the alternate buffer: {sent:?}"
    );
    assert!(
        sent.contains("\x1b[?2004l"),
        "paste stayed bracketed: {sent:?}"
    );
}

#[test]
fn given_the_flags_were_pushed_when_the_screen_is_restored_then_the_pop_comes_after_leaving_the_screen()
 {
    let sent = written(|out| restore(out, true));

    // The Windows console sends no pop, so there is no order to assert there.
    if cfg!(windows) {
        return;
    }

    let left = sent.find("\x1b[?1049l").expect("the screen was not left");
    let popped = sent.find(POPPED).expect("the flags were left behind");
    assert!(
        left < popped,
        "a pop inside the alternate buffer can be undone by the screen's restore: {sent:?}"
    );
}

#[test]
fn given_the_flags_were_never_pushed_when_the_screen_is_restored_then_nothing_is_popped() {
    let mut out = Vec::new();
    restore(&mut out, false);
    let sent = String::from_utf8(out).expect("the terminal was sent bytes that are not text");

    assert!(
        !sent.contains(POPPED),
        "a pop was sent for a push that never happened: {sent:?}"
    );
    assert!(
        sent.contains("\x1b[?1049l"),
        "the screen was not left: {sent:?}"
    );
}

/// A terminal that a story can read back after it has been written to: the
/// surface under test owns the writer until it is dropped, so the bytes have
/// to live somewhere else than inside it.
#[derive(Clone, Default)]
struct Tape(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);

impl std::io::Write for Tape {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Tape {
    fn sent(&self) -> String {
        String::from_utf8(self.0.borrow().clone())
            .expect("the terminal was sent bytes that are not text")
    }
}

#[test]
fn given_the_flags_were_pushed_when_the_screen_is_dropped_without_being_handed_back_then_they_are_popped()
 {
    let tape = Tape::default();
    {
        // No `hand_back`: this is the path an error or a panic takes out of the
        // event loop, and it is the one the human's terminal was left on.
        let _screen = pearl_tui::Screen::new(tape.clone(), true);
    }
    let sent = tape.sent();

    assert!(
        cfg!(windows) || sent.contains(POPPED),
        "the flags outlived the screen: {sent:?}"
    );
    assert!(
        sent.contains("\x1b[?1049l"),
        "the screen was left in the alternate buffer: {sent:?}"
    );
    assert!(
        sent.contains("\x1b[?2004l"),
        "paste stayed bracketed: {sent:?}"
    );
}

#[test]
fn given_the_screen_was_handed_back_when_it_is_dropped_then_the_flags_are_popped_once() {
    let tape = Tape::default();
    {
        let mut screen = pearl_tui::Screen::new(tape.clone(), true);
        screen.hand_back();
    }
    let sent = tape.sent();

    let popped = sent.matches(POPPED).count();
    assert!(
        cfg!(windows) || popped == 1,
        "the flags were popped {popped} times: {sent:?}"
    );
}

/// A writer that turns the mouse command away, as the Windows console does
/// when there is no capture to release. The screen is not allowed to stay
/// borrowed just because that one command failed.
#[derive(Default)]
struct RefusesMouse(String);

impl std::io::Write for RefusesMouse {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let text = String::from_utf8_lossy(buf);
        if text.contains("\x1b[?1006l") {
            return Err(std::io::Error::other("the console refused the mouse"));
        }
        self.0.push_str(&text);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn given_the_console_refuses_mouse_restore_when_the_screen_is_restored_then_the_screen_is_left() {
    let mut out = RefusesMouse::default();
    restore(&mut out, false);
    let sent = out.0;

    assert!(
        sent.contains("\x1b[?1049l"),
        "the screen stayed borrowed after the mouse command failed: {sent:?}"
    );
    assert!(
        sent.contains("\x1b[?2004l"),
        "paste stayed bracketed after the mouse command failed: {sent:?}"
    );
}
