//! draft --- where a draft is placed on the glass.
//!
//! The words, the caret and the editing keys live in `pearl-text`,
//! `pearl-emacs` and `pearl-vim`; what is left here is the part that is the
//! surface's own: how a buffer becomes rows, where the label goes, which row
//! is windowed into view, and where the caret lands among them.
//!
//! Positions are counted in characters, never bytes (see `pearl-text`); this
//! module converts the caret's character column into the cells a terminal
//! draws, which is why it needs `unicode-width`.

use crate::fit;
use pearl_text::Buffer;
use pearl_vim::SelectionShape;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// How many cells one character of a draft takes on the glass. A tab is not
/// a column of its own: a terminal that sees one moves to its next tab stop,
/// which is neither the column this surface counted it at nor a width any
/// other cell is measured against, so the draft draws it as one space and
/// counts it as one cell. Every other character is its own drawn width.
pub fn cell_width(c: char) -> usize {
    if c == '\t' {
        1
    } else {
        UnicodeWidthChar::width(c).unwrap_or(0)
    }
}

/// The column a character index lands on, counted in cells from the row's
/// own left edge, with the label and the hanging margin already in it.
pub fn cell_of(line: &str, chars: usize) -> usize {
    line.chars().take(chars).map(cell_width).sum()
}

/// The character index of the cell at `column`, or `None` when the column is
/// past the last character. A wide character's second cell belongs to the
/// character itself, so a caret in the middle of one is drawn at its start:
/// there is no cell to stand on inside a glyph.
pub fn char_at(line: &str, column: usize) -> Option<usize> {
    let mut at = 0usize;
    for (i, c) in line.chars().enumerate() {
        let cell = cell_width(c);
        if column >= at && column < at + cell {
            return Some(i);
        }
        at += cell;
    }
    None
}

/// A draft placed on the glass: the lines to draw, the label already on the
/// first of them, where the caret landed among them, and which characters a
/// mark has chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub lines: Vec<String>,
    pub caret: (usize, usize),
    /// The marked characters, one run per row: `(row, from, to)` counted in
    /// characters of that row's string, `to` past the last one. A mark that
    /// spans rows is one run on each row it touches, which is what the surface
    /// needs to draw it: a row is a line of spans, and a selection cut by the
    /// glass is a selection the human can still read.
    pub marked: Vec<(usize, usize, usize)>,
    /// Every match of a live search, in the same per-row coordinates as
    /// `marked`: `(row, from, to)` counted in characters of that row's string.
    pub found: Vec<(usize, usize, usize)>,
}

/// Where the caret's drawn row sits among the rows the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaretPlacement {
    /// The ordinary answer while writing: keep the caret in the window, at
    /// its bottom edge once the draft has outgrown the box.
    Follow,
    /// Emacs's `C-l` cycle: middle, top, bottom, middle again.
    Middle,
    Top,
    Bottom,
}

/// Lay a buffer out in `width` cells: wrapped at the glass, windowed so the
/// caret is always one of the rows, with the label kept on the first visible
/// row -- a prompt that hides which act is being typed has to be left to be
/// identified -- and the hint pushed to the right end of the last row when it
/// fits at all. A hint that does not fit is dropped entire: a half hint is a
/// word the human will read wrong.
pub fn place(
    buffer: &Buffer,
    label: &str,
    hint: Option<&str>,
    width: usize,
    max_rows: usize,
) -> Placed {
    place_with(buffer, label, hint, width, max_rows, CaretPlacement::Follow)
}

/// The same layout with the window put where the host's key asked for it.
/// All the rows are folded first, so a placement can show the ones after the
/// caret too; the window is then clipped to both ends of the draft.
pub fn place_with(
    buffer: &Buffer,
    label: &str,
    hint: Option<&str>,
    width: usize,
    max_rows: usize,
    placement: CaretPlacement,
) -> Placed {
    let shape = match buffer.selection() {
        Some((from, to)) => SelectionShape::Characters { from, to },
        None => SelectionShape::None,
    };
    place_editor(buffer, label, hint, width, max_rows, placement, shape, &[])
}

/// The layout for an editor's own selection shape and search matches. A block
/// selection is rows and columns, not one character span; a live search adds
/// every match under the current one.
pub fn place_editor(
    buffer: &Buffer,
    label: &str,
    hint: Option<&str>,
    width: usize,
    max_rows: usize,
    placement: CaretPlacement,
    shape: SelectionShape,
    found: &[(usize, usize)],
) -> Placed {
    let label_width = UnicodeWidthStr::width(label);
    let width = width.max(1);
    // The first row of the text carries the label, so it has that much less
    // room; every row after it keeps the one column of margin the surface
    // gives its furniture, and no more -- a hanging indent as wide as the
    // label would spend the glass on white.
    let first_room = width.saturating_sub(label_width).max(1);
    let row_room = width.saturating_sub(1).max(1);
    // Keep byte slices for painting and character offsets for intersecting
    // the selection. The caret's row is remembered before a wrap moves the
    // character that stands on it to the next row.
    let text = buffer.text();
    let cap = max_rows.max(1);
    let mut rows: Vec<(&str, usize)> = Vec::new();
    let (mut byte, mut offset, mut used) = (0, 0, 0);
    let mut room = first_room;
    let mut position = None;
    for (i, (at, c)) in text.char_indices().enumerate() {
        if i == buffer.caret() {
            position = Some((rows.len(), used));
        }
        let cell = cell_width(c);
        if c == '\n' || used + cell > room {
            rows.push((&text[byte..at], offset));
            let skip = usize::from(c == '\n');
            byte = at + skip;
            offset = i + skip;
            room = row_room;
            used = 0;
        }
        if c != '\n' {
            used += cell;
        }
    }
    let (full_row, column) = position.unwrap_or((rows.len(), used));
    rows.push((&text[byte..], offset));
    let last_start = rows.len().saturating_sub(cap);
    let start = match placement {
        CaretPlacement::Follow => full_row.saturating_add(1).saturating_sub(cap),
        CaretPlacement::Middle => full_row.saturating_sub(cap / 2),
        CaretPlacement::Top => full_row,
        CaretPlacement::Bottom => full_row.saturating_add(1).saturating_sub(cap),
    }
    .min(last_start);
    let end = start.saturating_add(cap).min(rows.len());
    let shown = &rows[start..end];
    let row = full_row.saturating_sub(start).min(shown.len() - 1);
    let shift = if row == 0 { label_width } else { 1 };
    let caret = (row, (column + shift).min(width - 1));
    let mut lines = Vec::with_capacity(shown.len());
    let mut marked = Vec::new();
    let mut found_rows = Vec::new();
    for (i, (body, start)) in shown.iter().copied().enumerate() {
        let prefix = if i == 0 { label } else { " " };
        let mut line = prefix.to_owned();
        if i == 0 {
            line.push_str(&fit::head(body, width.saturating_sub(label_width)));
        } else {
            line.push_str(body);
        }
        let pad = prefix.chars().count();
        let line_chars = line.chars().count();
        let body_chars = body.chars().count();
        let logical_line = text.chars().take(start).filter(|c| *c == '\n').count();
        match shape {
            SelectionShape::Characters { from, to } | SelectionShape::Lines { from, to } => {
                let from = pad + from.saturating_sub(start);
                let to = (pad + to.saturating_sub(start)).min(line_chars);
                if from < to {
                    marked.push((i, from, to));
                }
            }
            SelectionShape::Block {
                first_line,
                last_line,
                first_column,
                last_column,
            } if (first_line..=last_line).contains(&logical_line) => {
                let from = pad + first_column;
                let to = (pad + last_column + 1).min(pad + body_chars);
                if from < to {
                    marked.push((i, from, to));
                }
            }
            _ => {}
        }
        for &(from, to) in found {
            let row_from = from.max(start);
            let row_to = to.min(start + body_chars);
            if row_from < row_to {
                let from = pad + row_from - start;
                let to = pad + row_to - start;
                if from < to {
                    found_rows.push((i, from, to));
                }
            }
        }
        // A tab is drawn as the one space it was counted as, so the cells the
        // caret is placed in and the cells the terminal draws are the same.
        lines.push(line.replace('\t', " "));
    }

    if let Some(hint) = hint {
        let hint_width = UnicodeWidthStr::width(hint);
        let last = lines.len() - 1;
        let taken = UnicodeWidthStr::width(lines[last].as_str());
        if taken + 1 + hint_width <= width {
            let pad = width - taken - hint_width;
            lines[last].push_str(&" ".repeat(pad));
            lines[last].push_str(hint);
        }
    }
    Placed {
        lines,
        caret,
        marked,
        found: found_rows,
    }
}
