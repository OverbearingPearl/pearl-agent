//! snapshot --- reading the surface without a terminal.
//!
//! The surface owns the glass, and a task may need to see what the glass
//! shows: the frame on screen and the documents that run past the window.
//! Both are pure readings of the `App`, so they need no screen capture and
//! no operating system permission -- the frame is drawn into memory and
//! handed back as text. The same reading is what a new build replays against
//! a log, headlessly, to see its own change.

use std::sync::{Arc, Mutex};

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

/// The live surface a running loop publishes and a task reads: the last
/// drawn frame with the documents that extend past it. A handle, not the
/// state, so the loop that draws and the runner that reads share one reading
/// without sharing the `App`.
#[derive(Clone, Default)]
pub struct SurfaceFeed {
    held: Arc<Mutex<Option<Snapshot>>>,
    /// The report text last built, and what it was built from: the rows it was
    /// flattened out of and the width they were laid out at. A live round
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
        let held = self.held.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(snapshot) = held else {
            return Err(String::from("no frame has been drawn yet"));
        };
        snapshot_text(&snapshot, part)
    }

    /// The last published snapshot, for a story that reads its parts.
    pub fn snapshot(&self) -> Option<Snapshot> {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).clone()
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
}

/// One snapshot's text, by part: `screen` is the frame alone, `report` the
/// whole focused document, `list` every row, and `all` the three together.
pub fn snapshot_text(snapshot: &Snapshot, part: &str) -> Result<String, String> {
    let head = format!(
        "surface {}x{} view={}",
        snapshot.width, snapshot.height, snapshot.view
    );
    match part {
        "all" => Ok(format!(
            "{head}\n--- screen ---\n{}\n--- report ({} lines) ---\n{}\n--- list ({} rows) ---\n{}",
            snapshot.frame,
            snapshot.report.lines().count(),
            snapshot.report,
            snapshot.list.lines().count(),
            snapshot.list
        )),
        "screen" => Ok(format!("{head}\n{}", snapshot.frame)),
        "report" => Ok(snapshot.report.clone()),
        "list" => Ok(snapshot.list.clone()),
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
    text: String,
}

fn snapshot_of(app: &App, buffer: &Buffer, kept: &Arc<Mutex<Option<Flattened>>>) -> Snapshot {
    let area = buffer.area;
    let report = match crate::view::cached_report_lines(app) {
        Some(rows) => {
            let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
            let unchanged = kept
                .as_ref()
                .is_some_and(|last| last.width == area.width && Arc::ptr_eq(&last.rows, &rows));
            if unchanged {
                kept.as_ref()
                    .map(|last| last.text.clone())
                    .unwrap_or_default()
            } else {
                let text = plain_lines(&rows);
                *kept = Some(Flattened {
                    rows,
                    width: area.width,
                    text: text.clone(),
                });
                text
            }
        }
        None => String::new(),
    };
    // The list text comes from the pane's own layout cache: the frame has
    // just been drawn, and laying the same rows out a second time to flatten
    // them to text was most of what a frame with work moving on it spent.
    let list = (*crate::view::cached_list_text(
        app,
        area.width.saturating_sub(6) as usize,
    ))
    .clone();
    Snapshot {
        width: area.width,
        height: area.height,
        view: view_name(app),
        frame: frame_text(buffer),
        report,
        list,
    }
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
    let mut rows = Vec::with_capacity(area.height as usize);
    for y in 0..area.height {
        let mut row = String::new();
        for x in 0..area.width {
            let cell = &buffer[(area.x + x, area.y + y)];
            if x > 0 && buffer[(area.x + x - 1, area.y + y)].symbol().width() == 2 {
                continue;
            }
            row.push_str(cell.symbol());
        }
        rows.push(row.trim_end().to_string());
    }
    rows.join("\n")
}

fn plain_lines(lines: &[Line<'static>]) -> String {
    lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
