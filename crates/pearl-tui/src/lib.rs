//! The flow surface: a single-focus flat view over the task tree, made live.
//!
//! This crate owns presentation and input; the log owns none of it. The
//! queue is the subject. The surface renders one flat list at the current level
//! with a focus cursor and status badges, shows the request in the hand in the
//! footer, and maps keys to queue edits. The rendering is a pure function of
//! the queue, so a test backend can assert on it without a terminal.

mod app;
mod aside;
pub mod completion;
pub mod draft;
mod fit;
pub mod frame;
mod marks;
pub mod picture;
pub mod snapshot;
mod style;
pub mod terminal_copy;
mod view;

/// The terminal lease, shared with every pearl screen.
pub use pearl_terminal::screen::{Screen, pop_key_flags, push_key_flags, restore};
mod surface;
pub use surface::cell_style;
use surface::draw;

/// The version the surface prints on its key screen. Read from this crate's
/// manifest, which the workspace keeps at one version with the binary, so the
/// key screen and `pearl --version` cannot name different releases.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub use app::{
    App, BalanceSlot, BalanceState, HelpRow, Input, InputKind, Lang, Mode, Panes, Pick, key,
    offered_keys, steering, wordmark,
};
pub use aside::{Aside, AsideError, AsideState};
pub use draft::Placed;
/// How many columns a piece of text takes on the glass. A row that is fitted by
/// counting characters runs past the glass as soon as a title is written in
/// Chinese, so the count is in columns everywhere, and a story can ask for it.
pub use fit::width_of as columns;
pub use picture::{ClipboardPicture, MAX_CLIPBOARD_BYTES};
pub use snapshot::{Snapshot, SurfaceFeed, snapshot, snapshot_text};
pub use view::{
    CHANGED, COMMITTED, HELD, badge, badge_of, list_lines, list_offset, pane_rows,
    prime_worktree_labels, render, report_lines, report_offset, worktree_mark,
};

use crate::frame::Surface;
use std::io::{self, Stdout};
use std::time::Duration;

use crossterm::cursor::SetCursorStyle;
use crossterm::event::{Event, KeyModifiers};
use crossterm::execute;
use pearl_core::NodeId;
use pearl_terminal::{Enter, Event as TerminalEvent, Runtime};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Layout, Rect};

use ratatui::Terminal;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

/// The address stage's two examples, whole: a remote house and this machine.
/// The scheme and the path are drawn as furniture and the base between them
/// carries weight, because the base is the whole of what the human has to
/// produce -- the rest is what PEARL writes around it.
pub fn endpoint_example_lines(
    examples: &[(&'static str, &'static str, &'static str); 2],
) -> Vec<Line<'static>> {
    examples
        .iter()
        .enumerate()
        .map(|(i, (scheme, base, path))| {
            let which = if i == 0 { "remote" } else { "local" };
            Line::from(vec![
                Span::styled(format!("{which:<7}"), style::dim()),
                Span::styled((*scheme).to_string(), style::dim()),
                Span::styled((*base).to_string(), style::typed()),
                Span::styled((*path).to_string(), style::dim()),
            ])
        })
        .collect()
}

/// Render the queue into a string at a fixed size, for tests and snapshots.
pub fn render_to_string(queue: &pearl_core::Queue, width: u16, height: u16) -> String {
    let app = App::new(queue.clone());
    let mut terminal = test_terminal(width, height);
    terminal
        .draw(|frame| render(&app, frame, frame.area()))
        .expect("draw");
    buffer_text(&terminal, width, height)
}

/// The whole surface as the human sees it -- queue, report, notice, prompt --
/// so a story can assert what reached the eye and not only what the data holds.
pub fn screen(app: &App, width: u16, height: u16) -> String {
    let mut terminal = test_terminal(width, height);
    terminal.draw(|frame| draw(app, frame)).expect("draw");
    buffer_text(&terminal, width, height)
}

/// The style of the first letter drawn in one row, so a story can say that
/// what the human is typing is not furniture. Weight and dimness are the
/// surface's only vocabulary (`style`), and a terminal's palette is not
/// something a story here can or should know.
pub fn row_style(
    app: &App,
    width: u16,
    height: u16,
    row: u16,
) -> (ratatui::style::Color, ratatui::style::Modifier) {
    let mut terminal = test_terminal(width, height);
    terminal.draw(|frame| draw(app, frame)).expect("draw");
    let buffer = terminal.backend().buffer().clone();
    for x in 0..width {
        let cell = &buffer[(x, row)];
        if cell.symbol() != " " {
            return (cell.fg, cell.modifier);
        }
    }
    (
        ratatui::style::Color::Reset,
        ratatui::style::Modifier::empty(),
    )
}

/// The words the surface drew in italic, in reading order, so a story can say
/// what it made of a paragraph's marks. A run of italic cells is a word and a
/// blank ends it, which is what an emphasis is between its two marks.
pub fn italic_words(app: &App, width: u16, height: u16) -> Vec<String> {
    let mut terminal = test_terminal(width, height);
    terminal.draw(|frame| draw(app, frame)).expect("draw");
    let buffer = terminal.backend().buffer().clone();
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    for y in 0..height {
        for x in 0..width {
            let cell = &buffer[(x, y)];
            // The second cell of a wide character is a space the terminal
            // never draws, so it neither ends a word nor adds one: the words
            // of a language written in wide characters would otherwise be one
            // letter each.
            let wide = x > 0 && buffer[(x - 1, y)].symbol().width() == 2;
            if wide {
                continue;
            }
            let italic = cell.modifier.contains(ratatui::style::Modifier::ITALIC);
            let symbol = cell.symbol();
            if italic && symbol != " " {
                word.push_str(symbol);
                continue;
            }
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// Every cell's two colours on a drawn frame, so a story can prove the
/// surface owns no palette: a terminal's colours are the human's, and a fg or
/// bg that is not `Reset` is a guess about a theme we have never seen.
pub fn cell_colours(
    app: &App,
    width: u16,
    height: u16,
) -> Vec<(ratatui::style::Color, ratatui::style::Color)> {
    let mut terminal = test_terminal(width, height);
    terminal.draw(|frame| draw(app, frame)).expect("draw");
    let buffer = terminal.backend().buffer().clone();
    let mut out = Vec::with_capacity(usize::from(width) * usize::from(height));
    for y in 0..height {
        for x in 0..width {
            let cell = &buffer[(x, y)];
            out.push((cell.fg, cell.bg));
        }
    }
    out
}

/// Where the terminal will draw the cursor, or `None` when the surface hides
/// it. The input method anchors its unconfirmed spelling here, which is why a
/// prompt places it and every other screen leaves it hidden.
pub fn caret(app: &App, width: u16, height: u16) -> Option<(u16, u16)> {
    let mut terminal = test_terminal(width, height);
    terminal.draw(|frame| draw(app, frame)).expect("test draw");
    if terminal.backend().cursor_visible() {
        let at = terminal.backend().cursor_position();
        Some((at.x, at.y))
    } else {
        None
    }
}

/// The terminal's own cursor shape for a caret. Vim names the shape in each
/// mode; this only says what to ask the terminal for. Kept as a pure value so
/// a story can name it without opening a terminal. A terminal that cannot
/// draw a shape gets its default back and loses nothing but the difference.
pub fn cursor_style(shape: pearl_vim::CursorShape) -> SetCursorStyle {
    match shape {
        pearl_vim::CursorShape::Block => SetCursorStyle::SteadyBlock,
        pearl_vim::CursorShape::Bar => SetCursorStyle::SteadyBar,
        pearl_vim::CursorShape::Underline => SetCursorStyle::SteadyUnderScore,
        _ => SetCursorStyle::DefaultUserShape,
    }
}

pub(crate) fn test_terminal(width: u16, height: u16) -> Terminal<ratatui::backend::TestBackend> {
    Terminal::new(ratatui::backend::TestBackend::new(width, height)).expect("test backend")
}

fn buffer_text(
    terminal: &Terminal<ratatui::backend::TestBackend>,
    width: u16,
    height: u16,
) -> String {
    let buffer = terminal.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..height {
        for x in 0..width {
            out.push_str(buffer[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

/// Run the live surface until the human quits. Owns the terminal lifecycle:
/// raw mode and the alternate screen on entry, restored on exit even on error.
pub fn run(app: App) -> io::Result<()> {
    run_with_hooks(
        app,
        |_| Err(String::from("no answerer attached")),
        |_| Err(String::from("no workspace attached")),
    )
}

/// What came back from a side question: the words, and the bill.
#[derive(Debug, Clone)]
pub struct Answered {
    /// The words the model answered with.
    pub text: String,
    /// What this one round was billed. Carried back because an aside is charged
    /// like any other round and enters no record: the frame its answer lands on
    /// is the only place that charge is ever visible.
    pub cost: Option<pearl_core::Cost>,
}

/// A question that went out: the channel its answer will come back on, and the
/// handle that takes the ask back.
///
/// The loop is handed this instead of a finished answer: a call that sits
/// waiting for the model freezes every key, every frame and the aside's own
/// countdown behind it, and an aside nobody can interrupt is indistinguishable
/// from a hang. The wire is a plain channel because the loop polls it once a
/// frame and never blocks on it.
pub struct Reply {
    /// Where the answer lands.
    wire: std::sync::mpsc::Receiver<Result<Answered, String>>,
    /// How to stop the ask. Boxed and never called by the surface, so that the
    /// one act of giving up on a question -- dropping the reply, which is what
    /// dismissing an aside already does -- is also the act that recalls it.
    stop: Option<Box<dyn FnOnce() + Send + 'static>>,
}

impl Reply {
    /// A reply that will land on `wire`, and that `stop` takes back.
    pub fn new(
        wire: std::sync::mpsc::Receiver<Result<Answered, String>>,
        stop: impl FnOnce() + Send + 'static,
    ) -> Self {
        Self {
            wire,
            stop: Some(Box::new(stop)),
        }
    }

    /// The answer, if it has landed. Never blocks: the loop asks once a frame.
    pub fn try_recv(&self) -> Result<Result<Answered, String>, std::sync::mpsc::TryRecvError> {
        self.wire.try_recv()
    }
}

impl Drop for Reply {
    /// Dropped is dismissed. Escape stops holding the reply, and this is what
    /// turns that into a request the task stops making. Aborting a task that
    /// has already answered does nothing, so the landing path is unchanged.
    fn drop(&mut self) {
        // Taken out of the `Option` first so the boxed callable is owned here
        // and can be consumed: a `dyn FnOnce` cannot be called through a
        // reference, because calling it by value is the whole of what it is.
        if let Some(stop) = self.stop.take() {
            stop();
        }
    }
}

/// Run the live surface with an answerer for side questions. When an aside is
/// asking, the loop hands its question to `answer` and settles the aside with
/// the result. The answerer is the caller's bridge to the model; the surface
/// itself stays pure.
pub fn run_with(app: App, answer: impl FnMut(&str) -> Result<Reply, String>) -> io::Result<()> {
    run_with_hooks(app, answer, |_| Err(String::from("no workspace attached")))
}

/// Run the live surface with both bridges: an answerer for side questions and
/// an undo for the row in hand. The surface asks; the caller, who owns the
/// model and the workspace, acts and reports back what happened.
pub fn run_with_hooks(
    app: App,
    answer: impl FnMut(&str) -> Result<Reply, String>,
    undo: impl FnMut(NodeId) -> Result<String, String>,
) -> io::Result<()> {
    run_with_save(app, answer, undo, || {
        Err(String::from("no config path attached"))
    })
}

/// Run the live surface with all three bridges: an answerer for side
/// questions, an undo for the last write, and a save for the knobs.
pub fn run_with_save(
    mut app: App,
    mut answer: impl FnMut(&str) -> Result<Reply, String>,
    mut undo: impl FnMut(NodeId) -> Result<String, String>,
    mut save: impl FnMut() -> Result<String, String>,
) -> io::Result<()> {
    run_with_files(&mut app, &mut answer, &mut undo, &mut save, |_| {
        Err(String::from("no ledger attached"))
    })
}

/// The whole surface, with every bridge it can ask through: an answerer for
/// side questions, an undo, a save, and the ledger of what a task touched.
pub fn run_with_files(
    app: &mut App,
    mut answer: impl FnMut(&str) -> Result<Reply, String>,
    mut undo: impl FnMut(NodeId) -> Result<String, String>,
    mut save: impl FnMut() -> Result<String, String>,
    mut files: impl FnMut(&[String]) -> Result<String, String>,
) -> io::Result<()> {
    let nothing = |_: &App| {};
    run_with_usage(app, &mut answer, &mut undo, &mut save, &mut files, nothing)
}

/// The same, with one more thing to say when the surface closes: what the
/// run pressed. Written here because this is the one place that still
/// holds the app after the loop has finished.
pub fn run_with_usage(
    app: &mut App,
    answer: impl FnMut(&str) -> Result<Reply, String>,
    undo: impl FnMut(NodeId) -> Result<String, String>,
    save: impl FnMut() -> Result<String, String>,
    files: impl FnMut(&[String]) -> Result<String, String>,
    done: impl FnMut(&App),
) -> io::Result<()> {
    run_with_feed(app, answer, undo, save, files, done, SurfaceFeed::new())
}

/// The same, with a feed the caller can read while the surface runs: every
/// frame the loop draws lands there with the whole report and list, so a
/// task (or a story) can read the surface the human is looking at.
pub fn run_with_feed(
    app: &mut App,
    answer: impl FnMut(&str) -> Result<Reply, String>,
    undo: impl FnMut(NodeId) -> Result<String, String>,
    save: impl FnMut() -> Result<String, String>,
    files: impl FnMut(&[String]) -> Result<String, String>,
    done: impl FnMut(&App),
    feed: SurfaceFeed,
) -> io::Result<()> {
    run_with_stop(app, answer, undo, save, files, done, feed, || {}, || true)
}

/// The same, with the runner's halt door and completion reading: the first
/// `q` on a busy surface halts dispatch, and the surface exits once the
/// runner task has finished the row it was carrying. A second press leaves
/// at once; the caller's exit hook still persists the queue.
#[allow(clippy::too_many_arguments)]
pub fn run_with_stop(
    app: &mut App,
    mut answer: impl FnMut(&str) -> Result<Reply, String>,
    mut undo: impl FnMut(NodeId) -> Result<String, String>,
    mut save: impl FnMut() -> Result<String, String>,
    mut files: impl FnMut(&[String]) -> Result<String, String>,
    mut done: impl FnMut(&App),
    feed: SurfaceFeed,
    mut halt: impl FnMut(),
    mut runner_done: impl FnMut() -> bool,
) -> io::Result<()> {
    // The lease: raw mode, the alternate buffer, paste and the mouse. The
    // guard hands every one of them back on every way out, a panic included.
    let mut screen = Screen::enter(io::stdout(), Enter { mouse: true })?;
    // Asked after raw mode so the replies are not echoed, and before the
    // runtime exists so crossterm's reader thread does not eat them. The
    // answer decides which keys the legend may name.
    let info = pearl_terminal::probe();
    let asked = screen.enhance(info.encoding());
    app.keys_capable = asked;
    let backend = Quiet::new(CrosstermBackend::new(io::stdout()));
    let mut terminal = Terminal::new(backend)?;
    let mut log = event_log();
    let result = event_loop(
        &mut terminal,
        app,
        &mut log,
        &mut answer,
        &mut undo,
        &mut save,
        &mut files,
        &feed,
        &mut halt,
        &mut runner_done,
    );
    // The screen is handed back here rather than after the frame's own backend
    // has been dropped: a `?` anywhere above this line, in the drawing or in
    // the wait, is a terminal left holding a flag stack that the next program
    // reads keys through. `Screen` says the same thing on the way out of one.
    screen.hand_back();
    // A shape set for a vim caret is a mode of the terminal, not of this
    // screen. Leave the terminal's own default behind for whatever runs next.
    execute!(terminal.backend_mut(), SetCursorStyle::DefaultUserShape)?;
    terminal.show_cursor()?;
    done(app);
    result
}

/// One line for one event, for the reports that cannot be answered from the
/// code: whether the terminal sends pinyin spellings, a Return per keystroke,
/// or nothing at all is not something the surface can infer. `PEARL_EVENT_LOG`
/// names a file and the loop writes this line for every event it reads.
pub fn describe_event(event: &Event) -> String {
    match event {
        Event::Key(key) => {
            let held: Vec<&str> = [
                (KeyModifiers::CONTROL, "CONTROL"),
                (KeyModifiers::ALT, "ALT"),
                (KeyModifiers::SHIFT, "SHIFT"),
            ]
            .iter()
            .filter(|(bit, _)| key.modifiers.contains(*bit))
            .map(|(_, name)| *name)
            .collect();
            let held = if held.is_empty() {
                String::from("NONE")
            } else {
                held.join("|")
            };
            format!("key {:?} {held}", key.code)
        }
        Event::Paste(text) => format!("paste {} chars", text.chars().count()),
        Event::Mouse(mouse) => format!("mouse {:?} {},{}", mouse.kind, mouse.column, mouse.row),
        Event::Resize(columns, rows) => format!("resize {columns}x{rows}"),
        Event::FocusGained => String::from("focus gained"),
        Event::FocusLost => String::from("focus lost"),
    }
}

/// Open the event log named by `PEARL_EVENT_LOG`, if it is named at all.
fn event_log() -> Option<std::fs::File> {
    let path = std::env::var("PEARL_EVENT_LOG").ok()?;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()
}

/// Draw one frame, for the stories that need a real frame rather than text.
pub fn draw_for_test(app: &App, frame: &mut ratatui::Frame) {
    draw(app, frame);
}

/// A backend that writes no cursor command the terminal is already in.
///
/// A screen with work moving on it redraws thirty times a second, and ratatui
/// writes the cursor for every frame: it moves it over each run of cells its
/// diff writes and back onto the caret, and hides it outright on a frame with
/// no caret. A terminal restarts its blink timer whenever the cursor is hidden
/// or shown again, so a hide/show pair per frame -- or a shape written again
/// per frame -- is a caret blinking at thirty hertz rather than at its own
/// rate, which is what the human sees under their hands.
///
/// So this wrapper says nothing the terminal is already doing: a visibility it
/// already has and a position it is already at are not written again. The
/// cursor stays visible on the caret while cells are written around it, so the
/// input method still anchors its unconfirmed spelling there and the vim shape
/// the frame asked for stays on.
pub struct Quiet<B> {
    inner: B,
    /// Whether the terminal was last told to show its cursor.
    visible: bool,
    /// Where the terminal's cursor was last put, while it is still there.
    at: Option<ratatui::layout::Position>,
    /// The spot the terminal was left hidden at, while it is still there. A
    /// park is held across a frame: the cells a diff writes walk the cursor
    /// over the rows they changed, so the park is written again at the end of
    /// the same flush, and the terminal never sees a frame with the
    /// composition anywhere but where it was parked.
    parked: Option<ratatui::layout::Position>,
}

impl<B> Quiet<B> {
    pub fn new(inner: B) -> Self {
        Self {
            inner,
            // Assumed shown, so a frame that wants it hidden says so once.
            visible: true,
            at: None,
            parked: None,
        }
    }

    /// The backend underneath, for a story that counts what actually reached
    /// the terminal rather than what was asked of the wrapper.
    pub fn inner(&self) -> &B {
        &self.inner
    }
}

impl<B: io::Write> io::Write for Quiet<B> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl<B: ratatui::backend::Backend> ratatui::backend::Backend for Quiet<B> {
    type Error = B::Error;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
    {
        // A frame with nothing to write leaves the terminal alone altogether.
        let mut content = content.peekable();
        if content.peek().is_none() {
            return Ok(());
        }
        // The cursor is not hidden and shown around a draw: a terminal restarts
        // its blink timer on every visibility change, and a hide/show pair per
        // frame at thirty frames a second is the flicker this wrapper is here
        // to stop. The cells are written with the cursor left as it was.
        self.inner.draw(content)?;
        // The draw moved the cursor over the cells it wrote, so where it now
        // stands is not known here: the frame's own placement below is the
        // one that puts it back on the caret, and it must not be skipped.
        self.at = None;
        // A hidden cursor still has a position, and the input method draws its
        // unconfirmed spelling there. Put it back on the parked cell as the
        // tail of the bytes this frame is about to flush: the terminal then
        // renders one frame with the spelling where it was, instead of walking
        // it across the row the diff changed and home again thirty times a
        // second, which is the spelling blinking under the human's hands. A
        // cursor nobody parked is left where the diff left it, for the frame's
        // own placement to deal with.
        if let Some(parked) = self.parked {
            self.inner.set_cursor_position(parked)?;
            self.at = Some(parked);
        }
        Ok(())
    }

    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        // A frame that names no caret is a surface with nothing to type into,
        // and the cursor it hides is where the input method draws its
        // unconfirmed spelling. Left on the last cell the diff wrote, that is
        // the corner of the bottom row: the composition starts in the last
        // column, its second character wraps, and the bottom row wrapping
        // scrolls the whole screen under the human's eyes. Parked at the left
        // of the bottom row there is a line's room for it -- and the park is
        // the frame's own decision, so the loop writes no cursor command of
        // its own after the draw.
        if self.visible {
            self.inner.hide_cursor()?;
            self.visible = false;
        }
        let size = self.inner.size()?;
        let (x, y) = surface::park(Rect::new(0, 0, size.width, size.height));
        let park = ratatui::layout::Position::new(x, y);
        // Held rather than asked for again: a frame that changed nothing is a
        // frame that writes no cursor command at all.
        if self.at != Some(park) {
            self.inner.set_cursor_position(park)?;
            self.at = Some(park);
        }
        self.parked = Some(park);
        Ok(())
    }

    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        if !self.visible {
            self.inner.show_cursor()?;
            self.visible = true;
        }
        // A shown cursor belongs to a caret the frame placed, not to a park.
        self.parked = None;
        Ok(())
    }

    fn get_cursor_position(&mut self) -> Result<ratatui::layout::Position, Self::Error> {
        self.inner.get_cursor_position()
    }

    fn set_cursor_position<P: Into<ratatui::layout::Position>>(
        &mut self,
        position: P,
    ) -> Result<(), Self::Error> {
        let position = position.into();
        if self.at == Some(position) {
            return Ok(());
        }
        self.inner.set_cursor_position(position)?;
        self.at = Some(position);
        // A cursor moved on purpose is not parked where it was; the next hide
        // is what parks it.
        self.parked = None;
        Ok(())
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

/// How often a screen with work moving on it wakes to redraw. A screen at
/// rest asks for no tick at all and parks in the terminal's reader, so an idle
/// surface costs no frames and no wake-ups.
const BUSY_TICK: Duration = Duration::from_millis(33);

/// Whether anything on the screen is moving on its own: work in the queue, a
/// side question waiting to land, or the aside's own countdown. Only then does
/// the loop ask the runtime for a tick.
fn moving(app: &App) -> bool {
    app.stopping || app.aside.as_ref().is_some_and(|aside| aside.is_asking()) || app.queue.moving()
}

/// Write one terminal event to the event log, in the same words it was always
/// written in.
fn log_terminal(log: &mut Option<std::fs::File>, event: &TerminalEvent) {
    let Some(log) = log.as_mut() else {
        return;
    };
    use std::io::Write;
    let described = match event {
        TerminalEvent::Key(key) => describe_event(&Event::Key(*key)),
        TerminalEvent::Paste(text) => describe_event(&Event::Paste(text.clone())),
        TerminalEvent::Resize(columns, rows) => describe_event(&Event::Resize(*columns, *rows)),
        TerminalEvent::Mouse(mouse) => describe_event(&Event::Mouse(*mouse)),
        _ => return,
    };
    writeln!(log, "{described}").ok();
}

fn event_loop(
    terminal: &mut Terminal<Quiet<CrosstermBackend<Stdout>>>,
    app: &mut App,
    log: &mut Option<std::fs::File>,
    answer: &mut impl FnMut(&str) -> Result<Reply, String>,
    undo: &mut impl FnMut(NodeId) -> Result<String, String>,
    save: &mut impl FnMut() -> Result<String, String>,
    files: &mut impl FnMut(&[String]) -> Result<String, String>,
    feed: &SurfaceFeed,
    halt: &mut impl FnMut(),
    runner_done: &mut impl FnMut() -> bool,
) -> io::Result<()> {
    let mut runtime = Runtime::new();
    let mut sent: Option<(String, Reply)> = None;
    let mut last_footprint = std::time::Instant::now() - Duration::from_secs(10);
    // The caret shape last handed to the terminal, so a frame that did not
    // change it writes nothing.
    let mut last_shape: Option<SetCursorStyle> = None;
    // The ground is read on its own thread: git is a subprocess and a frame
    // must never wait on it. The latest answer is left in this slot and wakes
    // the loop; the next frame takes it.
    let slot: std::sync::Arc<std::sync::Mutex<Option<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let place_thread = {
        let slot = slot.clone();
        let stop = stop.clone();
        let waker = runtime.waker();
        let workspace = app.workspace.clone();
        let policy = app.policy;
        let net = app.net;
        std::thread::Builder::new()
            .name(String::from("pearl-place"))
            .spawn(move || {
                // A `git status` is a subprocess, and running it every refresh
                // is a cost the screen pays while the human is only reading:
                // the branch is read from HEAD directly, and the dirty count is
                // asked for every fifth refresh. An unchanged line is not
                // written, so an idle surface is not woken to draw it again.
                let mut last = String::new();
                let mut tick = 0u32;
                while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                    let place =
                        pearl_tools::place::Place::read(&workspace, policy, net, tick % 5 == 0);
                    let described = place.describe();
                    if described != last {
                        last = described.clone();
                        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(described);
                        waker.wake();
                    }
                    tick = tick.wrapping_add(1);
                    // Sleep in short steps so the thread leaves when the loop
                    // exits instead of holding the process two seconds longer.
                    for _ in 0..40 {
                        if stop.load(std::sync::atomic::Ordering::SeqCst) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            })
            .ok()
    };
    let mut halted = false;
    let outcome = loop {
        if app.stopping && !halted {
            halt();
            halted = true;
        }
        if app.quit {
            if !halted {
                halt();
            }
            break Ok(());
        }
        if app.stopping && runner_done() {
            app.quit = true;
            break Ok(());
        }
        // One frame per event or settled side effect. Between events the
        // thread sleeps in the runtime's `next`, so an idle surface draws
        // nothing at all.
        {
            // The kernel's own figure, refreshed when it is old enough to be a
            // status line and not a census: an estimate on a row invites trust
            // in a number nobody measured, and a syscall every frame is a tax
            // on a screen that did not change.
            let now = std::time::Instant::now();
            if now.duration_since(last_footprint) >= Duration::from_secs(1) {
                last_footprint = now;
                app.footprint = pearl_tools::footprint::describe();
            }
            if let Some(place) = slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
                app.place = Some(place);
            }
            // A task the runner finished has to hand the cursor on before the
            // frame is drawn, or this frame describes work that is over.
            app.follow();
            // A question the model asked is the one event that stops the run
            // and waits for the human: the line opens itself rather than
            // waiting to be found by a key nobody has reason to press yet.
            app.offer_question();
            if app.busy() {
                app.pulse.set(app.pulse.get().wrapping_add(1));
            }
            terminal.draw(|frame| draw(app, frame))?;
            // The frame that just reached the glass is the one a task reads
            // back: the same rows and the documents that run past them, taken
            // from the buffer the draw has just filled.
            feed.publish(app, terminal.current_buffer_mut());
            // Where the cursor goes is the frame's own decision: a prompt
            // names the caret, and a surface with nothing to type into names
            // none, which is the backend hiding the cursor and leaving it
            // parked at the left of the bottom row where the input method's
            // unconfirmed spelling has a line's room (`Quiet::hide_cursor`).
            // The loop writes no cursor command of its own after a draw, so a
            // tick that changed nothing is a tick that sends no bytes.
            if app.is_prompting() {
                // The cursor was placed on the caret by the frame. Ask the
                // terminal for the shape the live editor named so a hand in
                // Normal sees a block and one writing sees a bar. A shape is a
                // mode of the terminal rather than of a frame, so only a
                // change is written: re-sending the same figure on each of
                // thirty frames a second is bytes the terminal already has.
                let shape = cursor_style(app.caret_shape());
                if last_shape != Some(shape) {
                    execute!(terminal.backend_mut(), shape)?;
                    last_shape = Some(shape);
                }
            }
        }
        // Hand a copied document to the terminal, which owns the clipboard,
        // and say what happened: a copy that did nothing and said nothing is
        // worse than no copy at all.
        let mut touched = false;
        if let Some(text) = app.pending_copy.take() {
            let delivery = terminal_copy::deliver(&text);
            app.notice = Some(delivery.words(text.chars().count()));
            touched = true;
        }
        // Keep the knobs through the caller, who owns the config file.
        if app.save_requested {
            let outcome = save();
            app.settle_save(outcome);
            touched = true;
        }
        // Take the row's writes back through the caller, who owns the files.
        if let Some(row) = app.undo_requested {
            let outcome = undo(row);
            app.settle_undo(outcome);
            touched = true;
        }
        // Ask the caller what this task touched, and show its words on the
        // read screen: the ledger lives with the files, not with the surface.
        if let Some(id) = app.files_requested.take() {
            // The whole line, not just the row that was pressed: a topic's
            // files are written by its parts, each under its own task id.
            let mut line = vec![id.to_string()];
            line.extend(app.queue.tasks_under(id));
            app.read_text = Some(match files(&line) {
                Ok(text) => text,
                Err(why) => why,
            });
            app.read_title = None;
            app.read = true;
            app.read_at = 0;
            touched = true;
        }
        // A reply nobody is waiting on is dropped: Esc lets the question go,
        // and an answer that arrives afterwards is for a question the surface
        // has stopped showing. Dropping it is also what recalls the ask -- the
        // reply's own Drop aborts the task -- so Escape ends the round trip
        // rather than only ending the wait for it. What has already been
        // billed by the endpoint stays billed; what it saves is the rest of
        // the wait and the answer nobody will read.
        if let Some((sent_question, _)) = &sent {
            let still = app
                .aside
                .as_ref()
                .is_some_and(|aside| aside.is_asking() && aside.question == *sent_question);
            if !still {
                sent = None;
                touched = true;
            }
        }
        // Hand the question out once, through the caller who owns the model.
        // The frame above has already drawn `asking`, so the wait is visible
        // from its first second instead of only from the answer's arrival.
        if sent.is_none()
            && let Some(question) = app
                .aside
                .as_ref()
                .filter(|aside| aside.is_asking())
                .map(|aside| aside.question.clone())
        {
            match answer(&question) {
                Ok(reply) => sent = Some((question, reply)),
                Err(why) => {
                    if let Some(aside) = &mut app.aside {
                        let _ = aside.fail(why);
                    }
                    touched = true;
                }
            }
        }
        // And settle it the frame it lands. A frame that finds nothing has
        // spent nothing but the check.
        if let Some((question, reply)) = sent.take() {
            let landed = match reply.try_recv() {
                Ok(outcome) => Some(outcome),
                // Still out: put it back and look again next frame.
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    sent = Some((question, reply));
                    None
                }
                // The task that held the sending end went away without a word.
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Some(Err(String::from("the answerer went away")))
                }
            };
            if let Some(outcome) = landed
                && let Some(aside) = &mut app.aside
                && aside.is_asking()
            {
                match outcome {
                    Ok(answered) => {
                        let _ = aside.answer(answered.text);
                        // The bill rides with the words: this frame is the one
                        // time a charge that entered no record is shown.
                        aside.cost = answered.cost;
                    }
                    Err(why) => {
                        let _ = aside.fail(why);
                    }
                }
                touched = true;
            }
        }
        if touched {
            // Something settled outside a key: draw it before parking.
            continue;
        }

        // Ask for ticks only while something on the screen is moving. At rest
        // the thread sleeps in the terminal's reader until a key, a paste, a
        // resize or the ground thread's wake arrives.
        runtime.set_tick((moving(app) || sent.is_some()).then_some(BUSY_TICK));
        match runtime.next()? {
            TerminalEvent::Key(key) => {
                log_terminal(log, &TerminalEvent::Key(key));
                app.handle_key(key);
            }
            // The glass changed size. Tell the editors at once instead of
            // waiting for the next draw: a key can arrive first, and then a
            // reflow would fold to the width that just went away.
            TerminalEvent::Resize(columns, _) => {
                log_terminal(log, &TerminalEvent::Resize(columns, 0));
                app.set_draft_width((columns as usize).saturating_sub(2));
            }
            // A paste is text. Handled as keys it is a Return per line, and
            // one paragraph becomes a task plus a prompt nobody asked for.
            TerminalEvent::Paste(text) => {
                log_terminal(log, &TerminalEvent::Paste(text.clone()));
                app.paste(&text);
            }
            // A wheel carries a cell, not a window. The surface routes it
            // against the rectangles the last frame drew.
            TerminalEvent::Mouse(mouse) => {
                log_terminal(log, &TerminalEvent::Mouse(mouse));
                app.handle_mouse(mouse);
            }
            // A tick or a wake asks for the next frame at once: the draw at
            // the top of the loop is what takes the answer in.
            TerminalEvent::Tick | TerminalEvent::Wake => {}
        }
    };
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Some(handle) = place_thread {
        let _ = handle.join();
    }
    outcome
}
