//! Where the terminal puts the input method's unconfirmed spelling.
//!
//! A terminal draws composition at the cursor. While nothing is being typed
//! the surface hides the cursor and the terminal has nothing to anchor to; a
//! prompt that leaves the cursor hidden invited the spelling to land at the
//! last column of the last row, and a character written past the last column
//! wraps the row and scrolls the screen.

use crossterm::cursor::SetCursorStyle;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{Queue};
use pearl_settings::{Keys, Settings};
use pearl_gwt::gwt;
use pearl_tui::{App, caret, columns, cursor_style, screen};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn given_nothing_prompting_when_the_frame_is_drawn_then_no_caret_is_placed() {
    let app = App::new(Queue::new());
    let _ = screen(&app, 40, 12);
    assert_eq!(
        caret(&app, 40, 12),
        None,
        "a hidden cursor is anchored nowhere"
    );
}

#[test]
fn given_the_surface_is_not_typing_when_the_cursor_is_parked_then_it_is_hidden_at_the_left_of_the_bottom_row()
 {
    // A hidden cursor still has a position, and a terminal anchors the input
    // method there. Left at the corner it starts the composition in the last
    // column, the second character wraps, and the bottom row wrapping scrolls
    // the whole surface up. Parked at the left there is a line's room.
    //
    // The park is the backend wrapper's, not the loop's: a screen with no
    // caret is a screen the frame names no cursor for, and `Quiet` is what
    // turns that hide into the park. So the story draws through it.
    use pearl_tui::Quiet;
    let backend = Quiet::new(ratatui::backend::TestBackend::new(50, 12));
    let mut terminal = ratatui::Terminal::new(backend).expect("test backend");
    terminal
        .draw(|frame| pearl_tui::draw_for_test(&App::new(Queue::new()), frame))
        .expect("test draw");

    assert!(
        !terminal.backend().inner().cursor_visible(),
        "the parked cursor is visible"
    );
    let at = terminal.backend().inner().cursor_position();
    assert_eq!(
        (at.x, at.y),
        (0, 11),
        "the cursor is not parked at the left of the last row"
    );
}

#[test]
fn given_a_parked_cursor_when_a_busy_frame_redraws_then_it_is_never_seen_elsewhere() {
    // A frame's diff walks the cursor over every run of cells it writes. A
    // terminal anchors the input method's unconfirmed spelling at the cursor,
    // so a park written only after the frame is a spelling that moves across
    // the row and home again on every tick -- the flicker under the hands.
    // Through `Quiet` the park is the tail of the frame's own bytes, and a
    // frame that changed nothing writes no cursor command at all.
    use pearl_tui::Quiet;
    let backend = Quiet::new(ratatui::backend::TestBackend::new(50, 12));
    let mut terminal = ratatui::Terminal::new(backend).expect("test backend");
    let app = App::new(Queue::new());
    app.pulse.set(0);
    terminal
        .draw(|frame| pearl_tui::draw_for_test(&app, frame))
        .expect("test draw");
    for phase in 1..6u64 {
        app.pulse.set(phase);
        terminal
            .draw(|frame| pearl_tui::draw_for_test(&app, frame))
            .expect("test draw");
        let at = terminal.backend().inner().cursor_position();
        assert_eq!((at.x, at.y), (0, 11), "the park moved on frame {phase}");
        assert!(
            !terminal.backend().inner().cursor_visible(),
            "the park showed on frame {phase}"
        );
    }
}

/// A vim setting, so the caret shape comes from the vim editor.
fn keys_app(style: Keys) -> App {
    let settings = Settings::new("m");
    settings.apply(&format!("keys {}", style.as_str())).unwrap();
    App::new(Queue::new()).with_settings(settings)
}

#[test]
fn given_a_caret_shape_when_the_terminal_is_asked_then_it_names_the_matching_cursor() {
    assert_eq!(
        cursor_style(pearl_vim::CursorShape::Block),
        SetCursorStyle::SteadyBlock
    );
    assert_eq!(
        cursor_style(pearl_vim::CursorShape::Bar),
        SetCursorStyle::SteadyBar
    );
    assert_eq!(
        cursor_style(pearl_vim::CursorShape::Underline),
        SetCursorStyle::SteadyUnderScore
    );
}

#[test]
fn given_vim_normal_when_the_caret_shape_is_read_then_it_is_a_block() {
    let mut app = keys_app(Keys::Vim);
    app.vim = pearl_vim::Vim::starting_in(pearl_vim::Mode::Normal);
    assert_eq!(app.caret_shape(), pearl_vim::CursorShape::Block);
}

#[test]
fn given_vim_insert_when_the_caret_shape_is_read_then_it_is_a_bar() {
    let app = keys_app(Keys::Vim);
    assert_eq!(app.caret_shape(), pearl_vim::CursorShape::Bar);
}

#[test]
fn given_vim_replace_when_the_caret_shape_is_read_then_it_is_an_underline() {
    let mut app = keys_app(Keys::Vim);
    app.vim = pearl_vim::Vim::starting_in(pearl_vim::Mode::Replace);
    assert_eq!(app.caret_shape(), pearl_vim::CursorShape::Underline);
}

#[test]
fn given_a_text_field_when_the_caret_shape_is_read_then_it_is_a_bar() {
    // Plain and emacs write all the time; neither has a mode to take a
    // shape from. Both must keep the bar a text field draws.
    for style in [Keys::Plain, Keys::Emacs] {
        let app = keys_app(style);
        assert_eq!(app.caret_shape(), pearl_vim::CursorShape::Bar, "{style:?}");
    }
}

/// A backend that counts the cursor moves that reach it.
///
/// `Quiet` decides what the terminal is told; this is the terminal's own count
/// of what arrived. A story that asserts only where the cursor ended up cannot
/// tell a frame that wrote nothing from a frame that walked the cursor over
/// every cell it changed and then put it back -- the ending is the same either
/// way, and it is the walking that the input method draws its unconfirmed
/// spelling along.
struct Watched<B> {
    inner: B,
    moves: std::cell::Cell<usize>,
}

impl<B> Watched<B> {
    fn new(inner: B) -> Self {
        Self {
            inner,
            moves: std::cell::Cell::new(0),
        }
    }

    /// How many cursor commands have reached the terminal so far.
    fn moves(&self) -> usize {
        self.moves.get()
    }

    fn terminal(&self) -> &B {
        &self.inner
    }
}

impl<B: ratatui::backend::Backend> ratatui::backend::Backend for Watched<B> {
    type Error = B::Error;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
    {
        self.inner.draw(content)
    }

    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.hide_cursor()
    }

    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.show_cursor()
    }

    fn get_cursor_position(&mut self) -> Result<ratatui::layout::Position, Self::Error> {
        self.inner.get_cursor_position()
    }

    fn set_cursor_position<P: Into<ratatui::layout::Position>>(
        &mut self,
        position: P,
    ) -> Result<(), Self::Error> {
        self.moves.set(self.moves.get() + 1);
        self.inner.set_cursor_position(position)
    }

    fn clear(&mut self) -> Result<(), Self::Error> {
        self.inner.clear()
    }

    fn clear_region(&mut self, clear_type: ratatui::backend::ClearType) -> Result<(), Self::Error> {
        self.inner.clear_region(clear_type)
    }

    fn size(&self) -> Result<ratatui::layout::Size, Self::Error> {
        self.inner.size()
    }

    fn window_size(&mut self) -> Result<ratatui::backend::WindowSize, Self::Error> {
        self.inner.window_size()
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        self.inner.flush()
    }
}

/// The frame a running surface draws with the prompt open, through the wrapper
/// the event loop draws through, and the terminal's own count of the cursor
/// commands that reached it.
fn busy_prompt_frame(
    app: &App,
    terminal: &mut ratatui::Terminal<pearl_tui::Quiet<Watched<ratatui::backend::TestBackend>>>,
) {
    terminal
        .draw(|frame| pearl_tui::draw_for_test(app, frame))
        .expect("test draw");
}

