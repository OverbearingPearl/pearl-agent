//! snapshot --- reading the surface without a terminal.
//!
//! The surface owns the glass, and a task may need to see what the glass
//! shows: the frame on screen and the documents that run past the window.
//! Both are pure readings of the `App`, so they need no screen capture and
//! no operating system permission -- the frame is drawn into memory and
//! handed back as text. The same reading is what a new build replays against
//! a log, headlessly, to see its own change.

use std::sync::{Arc, Mutex, OnceLock};

use ratatui::buffer::Buffer;
use ratatui::text::Line;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Mode};

/// What the surface shows at one moment: the frame on the glass and the
/// whole report and list, beyond the rows the window happened to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub width: u16,
    pub height: u16,
    pub view: &'static str,
    pub frame: String,
    pub report: String,
    pub list: String,
}

/// The last frame the loop drew, with the documents behind it held by handle.
/// A frame that changed nothing shares the same report and list, so publishing
/// a frame copies only the frame itself and never the long answer behind it.
#[derive(Clone)]
struct Held {
    width: u16,
    height: u16,
    view: &'static str,
    frame: Arc<String>,
    report: Arc<String>,
    list: Arc<String>,
}

impl Held {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            width: self.width,
            height: self.height,
            view: self.view,
            frame: self.frame.as_str().to_owned(),
            report: self.report.as_str().to_owned(),
            list: self.list.as_str().to_owned(),
        }
    }

    fn text(&self, part: &str) -> Result<String, String> {
        parts_text(
            self.width,
            self.height,
            self.view,
            &self.frame,
            &self.report,
            &self.list,
            part,
        )
    }
}

/// The live surface a running loop publishes and a task reads: the last
/// drawn frame with the documents that extend past it. A handle, not the
/// state, so the loop that draws and the runner that reads share one reading
/// without sharing the `App`.
#[derive(Clone, Default)]
pub struct SurfaceFeed {
    held: Arc<Mutex<Option<Held>>>,
    /// The report text last flattened, and what it was built from: the rows it
    /// was flattened out of and the width they were laid out at. A live round
    /// publishes every frame at thirty frames a second whether or not a word of
    /// the answer moved, and flattening a forty-kilobyte answer into one string
    /// per frame is a tax the human typing on that screen pays.
    report: Arc<Mutex<Option<Flattened>>>,
}

impl SurfaceFeed {
    pub fn new() -> Self {
        Self::default()
    }

    /// Take the frame just drawn, with the whole report and list behind it.
    /// Called after the loop's own `draw`, from the buffer the glass has.
    pub fn publish(&self, app: &App, buffer: &Buffer) {
        let held = snapshot_of(app, buffer, &self.report);
        *self.held.lock().unwrap_or_else(|e| e.into_inner()) = Some(held);
    }

    /// Read the last drawn surface. `part` names one of `all`, `screen`,
    /// `report` or `list`; `all` is every one, headed by its name.
    pub fn read(&self, part: &str) -> Result<String, String> {
        // Take the handles and release the feed lock before formatting: a task
        // reading a long report must not stand between a key and a frame.
        let held = self.held.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match held {
            Some(held) => held.text(part),
            None => Err(String::from("no frame has been drawn yet")),
        }
    }

    /// The last published snapshot, for a story that reads its parts.
    pub fn snapshot(&self) -> Option<Snapshot> {
        let held = self.held.lock().unwrap_or_else(|e| e.into_inner()).clone();
        held.as_ref().map(Held::snapshot)
    }
}

/// Draw the surface at a size into memory and read it back: the frame, the
/// whole report of the focused row, and the whole list. No terminal opens
/// and nothing outside the `App` is touched.
pub fn snapshot(app: &App, width: u16, height: u16) -> Snapshot {
    let mut terminal = crate::test_terminal(width, height);
    terminal
        .draw(|frame| crate::surface::draw(app, frame))
        .expect("draw");
    snapshot_of(
        app,
        terminal.backend().buffer(),
        &Arc::new(Mutex::new(None)),
    )
    .snapshot()
}

/// One snapshot's text, by part: `screen` is the frame alone, `report` the
/// whole focused document, `list` every row, and `all` the three together.
pub fn snapshot_text(snapshot: &Snapshot, part: &str) -> Result<String, String> {
    parts_text(
        snapshot.width,
        snapshot.height,
        snapshot.view,
        &snapshot.frame,
        &snapshot.report,
        &snapshot.list,
        part,
    )
}

/// The one formatter for a snapshot and the live feed, so a reader cannot get
/// a different answer from the two paths.
fn parts_text(
    width: u16,
    height: u16,
    view: &str,
    frame: &str,
    report: &str,
    list: &str,
    part: &str,
) -> Result<String, String> {
    let head = format!("surface {width}x{height} view={view}");
    match part {
        "all" => Ok(format!(
            "{head}\n--- screen ---\n{frame}\n--- report ({} lines) ---\n{report}\n--- list ({} rows) ---\n{list}",
            report.lines().count(),
            list.lines().count(),
        )),
        "screen" => Ok(format!("{head}\n{frame}")),
        "report" => Ok(report.to_string()),
        "list" => Ok(list.to_string()),
        other => Err(format!(
            "unknown part `{other}`: pass all, screen, report, or list"
        )),
    }
}

/// The report text last flattened, with the rows it came from. The rows are
/// held, not only pointed at: the drawing hands back the same `Arc` while
/// nothing moved, and holding a clone is what keeps a freed one's address from
/// being handed to a later answer by the allocator.
struct Flattened {
    rows: Arc<Vec<Line<'static>>>,
    width: u16,
    text: Arc<String>,
}

fn snapshot_of(app: &App, buffer: &Buffer, kept: &Arc<Mutex<Option<Flattened>>>) -> Held {
    let area = buffer.area;
    let report = report_text(app, area.width, kept);
    let list = crate::view::cached_list_text(app, area.width.saturating_sub(6) as usize);
    Held {
        width: area.width,
        height: area.height,
        view: view_name(app),
        frame: Arc::new(frame_text(buffer)),
        report,
        list,
    }
}

/// The report flat text, built only when the laid-out rows or the width moved.
/// The unchanged frame hands back the same `Arc`; the frame only points at it.
fn report_text(app: &App, width: u16, kept: &Arc<Mutex<Option<Flattened>>>) -> Arc<String> {
    let Some(rows) = crate::view::cached_report_lines(app) else {
        return empty_text();
    };
    let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(last) = kept.as_ref()
        && last.width == width
        && Arc::ptr_eq(&last.rows, &rows)
    {
        return Arc::clone(&last.text);
    }
    let text = Arc::new(plain_lines(&rows));
    *kept = Some(Flattened {
        rows,
        width,
        text: Arc::clone(&text),
    });
    text
}

/// The shared empty report, so a screen with no focused row does not ask the
/// allocator for a new empty string on every frame.
fn empty_text() -> Arc<String> {
    static EMPTY: OnceLock<Arc<String>> = OnceLock::new();
    Arc::clone(EMPTY.get_or_init(|| Arc::new(String::new())))
}

/// Which screen the surface is showing, in the precedence the draw uses.
fn view_name(app: &App) -> &'static str {
    if app.picker.is_some() {
        "picker"
    } else if app.help {
        "help"
    } else if app.telemetry {
        "telemetry"
    } else if app.read {
        "read"
    } else if matches!(app.mode, Mode::Input(_)) {
        "input"
    } else {
        "normal"
    }
}

/// The rows on the glass as the eyes read them, one line per terminal row.
/// The placeholder cell of a wide character is skipped: the terminal never
/// draws it, and counting it would push every row after it out by a column.
fn frame_text(buffer: &Buffer) -> String {
    let area = buffer.area;
    let width = area.width as usize;
    let mut out = String::with_capacity(
        width
            .saturating_mul(area.height as usize)
            .saturating_add(area.height as usize),
    );
    for y in 0..area.height as usize {
        if y > 0 {
            out.push('\n');
        }
        let start = out.len();
        // A wide glyph owns the cell after it, which the terminal paints as a
        // placeholder the eye never reads. Track that ownership while walking
        // the row instead of asking the previous cell's width on every column;
        // an ASCII cell is one column without a table lookup.
        let mut owned = 0usize;
        for cell in &buffer.content[y * width..(y + 1) * width] {
            if owned > 0 {
                owned -= 1;
                continue;
            }
            let symbol = cell.symbol();
            if !symbol.is_ascii() {
                owned = symbol.width().saturating_sub(1);
            }
            out.push_str(symbol);
        }
        // Trim the row's trailing blanks, not a byte from the next row: the
        // newline is pushed only after this row is complete.
        let end = start + out[start..].trim_end().len();
        out.truncate(end);
    }
    out
}

/// Every span's words, one document, in one allocation.
fn plain_lines(lines: &[Line<'static>]) -> String {
    let capacity: usize = lines
        .iter()
        .map(|line| {
            1 + line
                .spans
                .iter()
                .map(|span| span.content.len())
                .sum::<usize>()
        })
        .sum();
    let mut out = String::with_capacity(capacity);
    for (at, line) in lines.iter().enumerate() {
        if at > 0 {
            out.push('\n');
        }
        for span in &line.spans {
            out.push_str(&span.content);
        }
    }
    out
}
