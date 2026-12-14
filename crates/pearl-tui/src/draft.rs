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
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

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
    let label_width = UnicodeWidthStr::width(label);
    let width = width.max(1);
    // The first row of the text carries the label, so it has that much less
    // room; every row after it keeps the one column of margin the surface
    // gives its furniture, and no more -- a hanging indent as wide as the
    // label would spend the glass on white.
    let first_room = width.saturating_sub(label_width).max(1);
    let row_room = width.saturating_sub(1).max(1);
    // Until we reach the caret only the last screenful can survive.
    // After it, stop as soon as the screen is full. Keep byte slices for
    // painting and character offsets for intersecting the selection.
    let text = buffer.text();
    let cap = max_rows.max(1);
    let mut rows = std::collections::VecDeque::new();
    let (mut byte, mut offset, mut used) = (0, 0, 0);
    let mut room = first_room;
    let mut position = None;
    for (i, (at, c)) in text.char_indices().enumerate() {
        if i == buffer.caret() {
            position = Some((rows.len(), used));
        }
        let cell = UnicodeWidthChar::width(c).unwrap_or(0);
        if c == '\n' || used + cell > room {
            rows.push_back((&text[byte..at], offset));
            if rows.len() == cap {
                if position.is_some() {
                    break;
                }
                rows.pop_front();
            }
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
    let (row, column) = position.unwrap_or((rows.len(), used));
    if rows.len() < cap {
        rows.push_back((&text[byte..], offset));
    }
    let shift = if row == 0 { label_width } else { 1 };
    let caret = (row, (column + shift).min(width - 1));
    let mut lines = Vec::with_capacity(rows.len());
    let mut marked = Vec::new();
    for (i, (body, start)) in rows.into_iter().enumerate() {
        let prefix = if i == 0 { label } else { " " };
        let mut line = prefix.to_owned();
        if i == 0 {
            line.push_str(&fit::head(body, width.saturating_sub(label_width)));
        } else {
            line.push_str(body);
        }
        if let Some((from, to)) = buffer.selection() {
            let pad = prefix.chars().count();
            let from = pad + from.saturating_sub(start);
            let to = (pad + to.saturating_sub(start)).min(line.chars().count());
            if from < to {
                marked.push((i, from, to));
            }
        }
        lines.push(line);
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
    }
}
