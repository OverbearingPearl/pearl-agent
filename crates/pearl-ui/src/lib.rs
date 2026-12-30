//! The PEARL product surface: the queue list, the report beside it, the keys
//! that edit them, telemetry, and the live host loop PEARL runs in.
//!
//! This crate owns what the screen says about a queue; the generic toolkit
//! (geometry, fitting, marks, style, the terminal loop) lives in `pearl-tui`
//! and the draft/completion layer in `pearl-input`. The rendering is a pure
//! function of the app state, so a test backend can assert on it without a
//! terminal.

mod app;
pub mod external;
mod paint;
mod paths;
pub mod picture;
pub mod snapshot;
mod surface;
pub mod tables;
pub mod terminal_copy;
mod view;

pub use pearl_terminal::screen::{pop_key_flags, push_key_flags, restore};
pub use pearl_terminal::{
    Encoding, Enter, Platform, Screen, Support, Terminal, acknowledge, ground, notice, platform,
    probe, suggest,
};
pub use pearl_tui::frame;
pub use pearl_tui::frame::{Insets, Offset, Region, Surface};
pub use pearl_tui::testkit::{buffer_text, test_terminal};
pub use pearl_tui::{Quiet, Theme, describe_event, fit, marks, style};
pub use surface::cell_style;
use surface::draw;

/// The completion and draft layers moved to `pearl-input`; the module paths
/// stay so product code reads the same.
pub mod completion {
    pub use pearl_input::completion::*;
}
pub mod draft {
    pub use pearl_input::draft::*;
}

/// The version the surface prints on its key screen. Read from this crate's
/// manifest, which the workspace keeps at one version with the binary, so the
/// key screen and `pearl --version` cannot name different releases.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub use app::{
    App, BalanceSlot, BalanceState, Binding, HelpRow, Input, InputKind, Lang, Mode, OneshotField,
    Panes, Pick, bindings, key, needs_encoded_chords, offered_keys, steering, wordmark,
};
pub use draft::Placed;
/// How many columns a piece of text takes on the glass.
pub use pearl_tui::columns;
pub use picture::{ClipboardPicture, MAX_CLIPBOARD_BYTES};
pub use snapshot::{Snapshot, SurfaceFeed, snapshot, snapshot_text};
pub use view::{
    CHANGED, COMMITTED, HELD, LANDED, badge, badge_of, list_lines, pane_rows, render, report_lines,
    report_offset, worktree_mark,
};

use std::cell::RefCell;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossterm::cursor::SetCursorStyle;
use crossterm::event::{KeyEvent, MouseEvent};
use pearl_tui::{Host, RunConfig};
use ratatui::Terminal as TuiTerminal;
use ratatui::backend::TestBackend;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};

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

thread_local! {
    /// A drawing terminal kept per thread and reused while the size stays the
    /// same. Building a `TestBackend` allocates a buffer of cells and a second
    /// terminal buffer; a story or a benchmark that draws many frames at one
    /// size should pay for that once, not on every frame. The draw callback
    /// paints the whole frame, so a reused backend holds exactly the same
    /// cells a fresh one would.
    static DRAW_TERMINAL: RefCell<Option<(u16, u16, TuiTerminal<TestBackend>)>> = const { RefCell::new(None) };
}

/// Draw one full frame at `width` x `height` on the thread-local terminal and
/// hand the rendered buffer to `read`.
///
/// A snapshot needs the cells of the frame, not a terminal diff. Painting the
/// frame directly through `Frame::render_widget` and reading the same buffer
/// skips the diff and backend flush the live loop pays for, while producing
/// exactly the cells the live loop would show. The buffer is reset before each
/// paint, so no cell survives from the previous frame.
fn draw_frame<R>(
    width: u16,
    height: u16,
    paint: impl FnOnce(&mut ratatui::Frame),
    read: impl FnOnce(&ratatui::buffer::Buffer) -> R,
) -> R {
    DRAW_TERMINAL.with(|slot| {
        let mut slot = slot.borrow_mut();
        let reusable = matches!(slot.as_ref(), Some((w, h, _)) if *w == width && *h == height);
        if !reusable {
            *slot = Some((width, height, test_terminal(width, height)));
        }
        let terminal = &mut slot.as_mut().expect("test terminal").2;
        terminal.current_buffer_mut().reset();
        {
            let mut frame = terminal.get_frame();
            paint(&mut frame);
        }
        read(terminal.current_buffer_mut())
    })
}

/// The cells of a drawn frame as rows of text, without cloning the buffer.
fn buffer_text_of(buffer: &ratatui::buffer::Buffer, width: u16, height: u16) -> String {
    let width = usize::from(width);
    let height = usize::from(height);
    let mut out = String::with_capacity((width + 1) * height);
    if width == 0 {
        out.extend(std::iter::repeat_n('\n', height));
        return out;
    }
    for row in buffer.content.chunks_exact(width) {
        for cell in row {
            out.push_str(cell.symbol());
        }
        out.push('\n');
    }
    out
}

/// Render the queue into a string at a fixed size, for tests and snapshots.
pub fn render_to_string(queue: &pearl_core::Queue, width: u16, height: u16) -> String {
    let app = App::new(queue.clone());
    draw_frame(
        width,
        height,
        |frame| render(&app, frame, frame.area()),
        |buffer| buffer_text_of(buffer, width, height),
    )
}

/// The whole surface as the human sees it -- queue, report, notice, prompt --
/// so a story can assert what reached the eye and not only what the data holds.
pub fn screen(app: &App, width: u16, height: u16) -> String {
    draw_frame(
        width,
        height,
        |frame| draw(app, frame),
        |buffer| buffer_text_of(buffer, width, height),
    )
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
            let wide = x > 0 && crate::fit::width_of(buffer[(x - 1, y)].symbol()) == 2;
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

/// Run the live surface until the human quits. Owns the terminal lifecycle:
/// raw mode and the alternate screen on entry, restored on exit even on error.
pub fn run(app: App) -> io::Result<()> {
    run_with_save(app, || Err(String::from("no config path attached")))
}

/// Run the live surface with a save for the knobs.
pub fn run_with_save(
    mut app: App,
    mut save: impl FnMut() -> Result<String, String>,
) -> io::Result<()> {
    let nothing = |_: &App| {};
    run_with_usage(&mut app, &mut save, nothing)
}

/// The same, with one more thing to say when the surface closes: what the
/// run pressed. Written here because this is the one place that still
/// holds the app after the loop has finished.
pub fn run_with_usage(
    app: &mut App,
    save: impl FnMut() -> Result<String, String>,
    done: impl FnMut(&App),
) -> io::Result<()> {
    run_with_feed(app, save, done, SurfaceFeed::new())
}

/// The same, with a feed the caller can read while the surface runs: every
/// frame the loop draws lands there with the whole report and list, so a
/// task (or a story) can read the surface the human is looking at.
pub fn run_with_feed(
    app: &mut App,
    save: impl FnMut() -> Result<String, String>,
    done: impl FnMut(&App),
    feed: SurfaceFeed,
) -> io::Result<()> {
    run_with_stop(app, save, done, feed, || {}, || true)
}

/// The same, with the runner's halt door and completion reading: the first
/// `q` on a busy surface halts dispatch, and the surface exits once the
/// runner task has finished the row it was carrying. A second press leaves
/// at once; the caller's exit hook still persists the queue.
#[allow(clippy::too_many_arguments)]
pub fn run_with_stop(
    app: &mut App,
    mut save: impl FnMut() -> Result<String, String>,
    mut done: impl FnMut(&App),
    feed: SurfaceFeed,
    mut halt: impl FnMut(),
    mut runner_done: impl FnMut() -> bool,
) -> io::Result<()> {
    let slot: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let stop = Arc::new(AtomicBool::new(false));
    let place_thread = {
        let slot = slot.clone();
        let stop = stop.clone();
        // `pearl-tui` owns the loop's own `Runtime` and does not hand its waker
        // out, so a fresh `Runtime::new().waker()` here would send to a channel
        // that was dropped with the temporary and wake nobody. The place read
        // stays off the loop's thread; its answer lands in the slot and is
        // taken on the next frame (a key, a tick while work moves, or a tick on
        // a flash's blink edge). An idle surface parks and reads the place
        // when the person next presses a key, which is the first moment it can
        // be acted on.
        let workspace = app.workspace.clone();
        let policy = app.policy;
        let net = app.net;
        std::thread::Builder::new()
            .name(String::from("pearl-place"))
            .spawn(move || {
                let mut last = String::new();
                let mut tick = 0u32;
                // Windows filesystems make a git status costlier than it is on
                // Unix, so the changed-file count refreshes less often there.
                // The branch is still read from HEAD on every pass.
                let git_every = if cfg!(windows) { 15 } else { 5 };
                while !stop.load(Ordering::SeqCst) {
                    let place = pearl_git::place::Place::read(
                        &workspace,
                        policy,
                        net,
                        tick % git_every == 0,
                    );
                    let described = place.describe();
                    if described != last {
                        last = described.clone();
                        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(described);
                    }
                    tick = tick.wrapping_add(1);
                    for _ in 0..40 {
                        if stop.load(Ordering::SeqCst) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            })
            .ok()
    };
    let result = {
        let mut host = HostAdapter {
            app,
            save: &mut save,
            feed: &feed,
            halt: &mut halt,
            runner_done: &mut runner_done,
            halted: false,
            keys_pushed: false,
            slot,
            last_footprint: Instant::now() - Duration::from_secs(10),
        };
        pearl_tui::run(&mut host, RunConfig::default())
    };
    stop.store(true, Ordering::SeqCst);
    if let Some(handle) = place_thread {
        let _ = handle.join();
    }
    done(app);
    result
}

/// Whether the loop must keep waking on its own: a row is moving, the surface
/// is stopping, a change flash is still blinking, or a spend has not yet
/// settled into a balance ask. An idle screen asks for no tick at all and
/// parks in the terminal's reader.
pub fn surface_moving(app: &App) -> bool {
    app.stopping
        || app.queue.moving()
        || app.queue.dispatch_pending()
        || app.gauge.seed_pending()
        || app.flash.running().is_some()
        || app.balance_waiting()
        || app.balance_listening(app::now_millis())
}

/// How far apart the self-driven wakes are. Moving work wants the busy rate;
/// a lone flash wakes at each edge of its blink and an unsettled spend needs
/// one wake after its window.
pub fn surface_tick(app: &App) -> Duration {
    if app.stopping
        || app.queue.moving()
        || app.queue.dispatch_pending()
        || app.gauge.seed_pending()
    {
        pearl_tui::BUSY_TICK
    } else if let Some(wake) = app.flash.next_wake() {
        wake.min(Duration::from_secs(1))
    } else {
        Duration::from_secs(1)
    }
}

/// The product side of the generic host loop: draws the PEARL surface, takes
/// the runner's halt door and the screen feed, and settles copies, saves and
/// file reports between frames.
struct HostAdapter<'a, Save, Halt, RunnerDone> {
    app: &'a mut App,
    save: Save,
    feed: &'a SurfaceFeed,
    halt: Halt,
    runner_done: RunnerDone,
    halted: bool,
    /// Whether this screen pushed the keyboard enhancement flags, and so owes
    /// the same push back to the terminal after a child hands it over.
    keys_pushed: bool,
    slot: Arc<Mutex<Option<String>>>,
    last_footprint: Instant,
}

impl<Save, Halt, RunnerDone> Host for HostAdapter<'_, Save, Halt, RunnerDone>
where
    Save: FnMut() -> Result<String, String>,
    Halt: FnMut(),
    RunnerDone: FnMut() -> bool,
{
    fn draw(&mut self, frame: &mut ratatui::Frame) {
        draw(self.app, frame);
    }

    fn key(&mut self, key: KeyEvent) {
        self.app.handle_key(key);
    }

    fn paste(&mut self, text: String) {
        self.app.paste(&text);
    }

    fn mouse(&mut self, mouse: MouseEvent) {
        self.app.handle_mouse(mouse);
    }

    fn resized(&mut self, columns: u16, _rows: u16) {
        self.app
            .set_draft_width((columns as usize).saturating_sub(2));
    }

    fn before_frame(&mut self) {
        if (self.app.quit || self.app.stopping) && !self.halted {
            (self.halt)();
            self.halted = true;
        }
        if self.app.stopping && (self.runner_done)() {
            self.app.quit = true;
        }
        if self.app.quit {
            return;
        }
        let now = Instant::now();
        if now.duration_since(self.last_footprint) >= Duration::from_secs(1) {
            self.last_footprint = now;
            self.app.footprint = pearl_tools::footprint::describe();
        }
        if let Some(place) = self.slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
            self.app.place = Some(place);
        }
        self.app.follow();
        self.app.offer_question();
        self.app.balance_on_spend(app::now_millis());
        if self.app.busy() {
            self.app.pulse.set(self.app.pulse.get().wrapping_add(1));
        }
    }

    fn drawn(&mut self, buffer: &mut ratatui::buffer::Buffer) {
        self.feed.publish(self.app, buffer);
    }

    fn moving(&self) -> bool {
        surface_moving(self.app)
    }

    /// The surface paints every cell it owns on each frame, so no frame asks
    /// the loop to clear the terminal first.
    fn redraw(&mut self) -> bool {
        false
    }

    fn tick(&self) -> Duration {
        surface_tick(self.app)
    }

    fn caret(&self) -> Option<SetCursorStyle> {
        self.app
            .is_prompting()
            .then(|| cursor_style(self.app.caret_shape()))
    }

    fn settle(&mut self) -> bool {
        let mut touched = false;
        if let Some(text) = self.app.pending_copy.take() {
            let delivery = terminal_copy::deliver(&text);
            self.app.notice = Some(delivery.words(text.chars().count()));
            touched = true;
        }
        if std::mem::take(&mut self.app.pending_edit) {
            let text = match &self.app.mode {
                Mode::Input(input) => input.draft.text().to_owned(),
                Mode::Normal => String::new(),
            };
            let outcome = external::edit(&text, self.keys_pushed);
            self.app.settle_edit(outcome);
            touched = true;
        }
        if self.app.save_requested {
            let outcome = (self.save)();
            self.app.settle_save(outcome);
            touched = true;
        }
        touched
    }

    fn quitting(&self) -> bool {
        self.app.quit
    }

    fn terminal(&mut self, info: &Terminal) {
        self.app.set_terminal(info);
    }

    fn enhanced(&mut self, capable: bool) {
        self.keys_pushed = capable;
        self.app.set_enhanced(capable);
    }
}

/// Draw one frame, for the stories that need a real frame rather than text.
pub fn draw_for_test(app: &App, frame: &mut ratatui::Frame) {
    draw(app, frame);
}

#[cfg(test)]
mod tests {
    use super::*;
    use pearl_core::Queue;

    #[test]
    fn given_an_idle_screen_when_the_loop_asks_whether_to_tick_then_it_parks() {
        let mut app = App::new(Queue::new());
        assert!(!surface_moving(&app), "an idle screen must park");

        // Three beats of 100 ms lit and 50 ms dark: the flash lives 400 ms.
        app.flash =
            pearl_tui::Flash::with_beats(Duration::from_millis(100), Duration::from_millis(50), 3);
        app.flash.flash("model");
        assert!(surface_moving(&app), "a flash must get its clearing tick");
        let wake = surface_tick(&app);
        assert!(
            wake <= Duration::from_millis(100) && wake > Duration::from_millis(50),
            "a blinking flash must wake at the end of its lit beat: {wake:?}"
        );
        // Between two lit beats the item is dark, but the flash is still
        // running and still owns the wake that draws the next beat.
        std::thread::sleep(Duration::from_millis(115));
        assert!(!app.flash.is_active("model"), "the flash did not go dark");
        assert!(
            surface_moving(&app),
            "a dark beat of a live flash must keep ticking"
        );
        let next = surface_tick(&app);
        assert!(next <= Duration::from_millis(50), "{next:?}");
        std::thread::sleep(Duration::from_millis(400));
        assert!(
            !surface_moving(&app),
            "an expired flash must let the screen park again"
        );
        assert_eq!(surface_tick(&app), Duration::from_secs(1));
    }

    #[test]
    fn given_a_running_row_or_a_stop_when_the_loop_asks_whether_to_tick_then_it_draws_at_the_busy_rate()
     {
        let queue = Queue::new();
        let (id, _) = queue.append("work");
        queue.start(id).unwrap();
        let app = App::new(queue);
        assert!(surface_moving(&app), "a running row must tick");
        assert_eq!(surface_tick(&app), pearl_tui::BUSY_TICK);

        let mut stopping = App::new(Queue::new());
        stopping.stopping = true;
        assert!(surface_moving(&stopping), "a stopping surface must tick");
        assert_eq!(surface_tick(&stopping), pearl_tui::BUSY_TICK);
    }

    /// A submodule row that settles leaves the queue with nothing running, so
    /// an idle screen would park in the terminal reader before the origin
    /// line's continuation row lands. The settled batch keeps the loop awake
    /// until the continuation is in the queue.
    #[test]
    fn given_a_settled_dispatch_batch_when_the_loop_asks_then_it_wakes_until_the_continuation_lands()
     {
        let queue = Queue::new();
        queue.set_default_line("/repo", "/repo", "main", "abc");
        let (sub, _) = queue.ensure_baseline_line("tokenizer", "/repo/vendored/tks", "main", true);
        let default = queue.default_line();
        let (id, _) = queue.append("fix vendored/tks/src/lib.rs");
        queue.dispatch_to_line(id, sub, default).unwrap();
        queue.start(id).unwrap();
        queue.complete(id, "settled").unwrap();
        let app = App::new(queue.clone());
        assert!(
            !queue.moving(),
            "the settled member should leave nothing running"
        );
        assert!(
            surface_moving(&app),
            "a settled batch still owed its continuation must not park"
        );
        assert_eq!(surface_tick(&app), pearl_tui::BUSY_TICK);

        assert_eq!(queue.coordinate_dispatches().len(), 1);
        assert!(
            surface_moving(&app),
            "the continuation row itself is queued work and keeps the loop moving"
        );
    }

    /// The bills are read back off the log beside the surface. Until they
    /// land the spend row is not yet the whole ledger, so the loop must not
    /// park on a frame that says nothing was spent.
    #[test]
    fn given_bills_still_being_seeded_when_the_loop_asks_then_it_stays_awake_until_they_land() {
        let app = App::new(Queue::new());
        app.gauge.begin_seed();
        assert!(surface_moving(&app), "a pending seed must tick");
        assert_eq!(surface_tick(&app), pearl_tui::BUSY_TICK);

        app.gauge.seed_bills(&[], 2_000_000_000_000);
        assert!(
            !surface_moving(&app),
            "a landed seed must let the screen park again"
        );
    }

    #[test]
    fn given_a_bill_inside_its_settle_window_when_the_loop_asks_then_one_delayed_tick_stays_alive()
    {
        let app = App::new(Queue::new());
        let now = 1_000_000;
        app.balance_on_spend(now);
        app.gauge.charge_for_model(
            pearl_cost::Cost::round(1_000_000, 0, 0),
            now,
            "deepseek",
            "deepseek-chat",
        );
        app.balance_on_spend(now + 1);
        assert!(app.balance_waiting());
        assert!(surface_moving(&app));
        assert_eq!(surface_tick(&app), Duration::from_secs(1));

        app.balance_on_spend(now + 501);
        assert!(!app.balance_waiting());
        assert!(!surface_moving(&app));
    }

    #[test]
    fn given_an_unanswered_balance_ask_when_the_loop_asks_then_it_stays_awake_until_the_slot_moves()
    {
        let slot: BalanceSlot = Arc::new(Mutex::new(None));
        let app = App::new(Queue::new())
            .with_balance_slot(slot.clone())
            .with_balance_signal(pearl_balance::Signal::default());
        let now = app::now_millis();
        app.request_balance(now);
        assert!(app.balance_listening(now), "the ask must keep a wake alive");
        assert!(surface_moving(&app));
        assert_eq!(surface_tick(&app), Duration::from_secs(1));

        *slot.lock().unwrap() = Some((
            String::from("deepseek"),
            BalanceState::Ready(pearl_balance::Balance::new("deepseek", "10.00", "CNY")),
            now + 1,
        ));
        assert!(
            !surface_moving(&app),
            "a landed reading must end the wait without another key"
        );
    }

    #[test]
    fn given_an_ask_that_never_lands_when_the_deadline_passes_then_the_surface_parks() {
        let slot: BalanceSlot = Arc::new(Mutex::new(None));
        let app = App::new(Queue::new())
            .with_balance_slot(slot)
            .with_balance_signal(pearl_balance::Signal::default());
        app.request_balance(1_000);
        assert!(app.balance_listening(1_500));
        assert!(!app.balance_listening(4_001));
        assert!(!app.balance_listening(4_002));
    }
}
