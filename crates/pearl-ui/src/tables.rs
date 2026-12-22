//! tables --- a table too wide for the glass, set to the width it has.
//!
//! `pearl-tui`'s marks reads a markdown table and draws it in columns, but
//! only when the whole grid fits the pane: a squeezed column puts a number
//! under a heading it does not belong to, so a table that cannot fit is handed
//! on as the text it is. That is right for a grid, and wrong for the reader:
//! the pipes and the dash row reach the screen as punctuation and a long
//! answer's table is read by counting pipes.
//!
//! So the width is taken here instead, before the marks see the text: a
//! column that does not fit loses its right end to `…`, the widest column
//! first, until the grid is as wide as the pane. The alignment the dash row
//! asked for is kept, every heading keeps its column, and the marks still does
//! the drawing.
//!
//! A cell is cut as text, so a mark that crossed the cut is left open -- a
//! lost `**` shows two asterisks. It is the price of losing the text the reader
//! never saw anyway, and the mark is the author's, not the pane's.

use std::borrow::Cow;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// The narrowest a column may be squeezed to, `…` included: below this the
/// heading stands for nothing.
const FLOOR: usize = 4;

/// The answer, with every table that overflows `width` narrowed to fit it.
///
/// Nothing is touched when the text has no wide table: the answer comes back
/// as it arrived, so a document the marks can draw pays nothing for this pass.
pub fn fit(text: &str, width: usize) -> Cow<'_, str> {
    let width = width.max(1);
    let rows: Vec<&str> = text.lines().collect();
    let mut out: Vec<String> = Vec::with_capacity(rows.len());
    let mut changed = false;
    let mut at = 0;
    let mut fence = false;
    while at < rows.len() {
        if rows[at].trim_start().starts_with("```") {
            // Code is the code that ran, pipes and all: a table inside a fence
            // is read by the marks as a fence, and is left for it to cut.
            fence = !fence;
            out.push(rows[at].to_string());
            at += 1;
            continue;
        }
        if fence {
            out.push(rows[at].to_string());
            at += 1;
            continue;
        }
        if let Some(narrow) = narrow_table(&rows, at, width) {
            changed = true;
            out.extend(narrow.rows);
            at = narrow.next;
            continue;
        }
        out.push(rows[at].to_string());
        at += 1;
    }
    if !changed {
        return Cow::Borrowed(text);
    }
    Cow::Owned(out.join("\n"))
}

/// One table read and narrowed, and where the table ended.
struct Narrowed {
    rows: Vec<String>,
    next: usize,
}

/// The cells of a table row, split the way the marks splits them.
fn cells(line: &str) -> Option<Vec<&str>> {
    if !line.contains('|') {
        return None;
    }
    let trimmed = line.trim();
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    let cells: Vec<&str> = inner.split('|').map(|cell| cell.trim()).collect();
    (!cells.is_empty()).then_some(cells)
}

/// Whether a row is the dash line under the headings.
fn is_dashes(line: &str) -> bool {
    let Some(cells) = cells(line) else {
        return false;
    };
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let lead = cell.starts_with(':');
            let tail = cell.ends_with(':') && cell.len() > 1;
            let middle = &cell[usize::from(lead)..cell.len() - usize::from(tail)];
            !middle.is_empty() && middle.chars().all(|c| c == '-')
        })
}

/// A table starting at `start` that is wider than `width`, narrowed to it.
fn narrow_table(rows: &[&str], start: usize, width: usize) -> Option<Narrowed> {
    let names = cells(rows.get(start)?)?;
    let marks = cells(rows.get(start + 1)?)?;
    if !is_dashes(rows.get(start + 1)?) || names.len() != marks.len() || names.len() < 2 {
        return None;
    }
    let columns = names.len();
    let mut body: Vec<Vec<&str>> = Vec::new();
    let mut at = start + 2;
    while let Some(line) = rows.get(at) {
        match cells(line) {
            Some(row) => {
                body.push(row);
                at += 1;
            }
            None => break,
        }
    }
    let mut wide = vec![0usize; columns];
    for row in std::iter::once(&names).chain(body.iter()) {
        for (i, cell) in row.iter().enumerate().take(columns) {
            wide[i] = wide[i].max(UnicodeWidthStr::width(*cell));
        }
    }
    let gaps = 2 * (columns - 1);
    let natural: usize = wide.iter().sum::<usize>() + gaps;
    if natural <= width {
        return None;
    }
    let room = width.saturating_sub(gaps);
    if room < FLOOR * columns {
        // Not a table at any width the pane can hold: hand it on as text.
        return None;
    }
    // Squeeze the widest column first: it loses the least by the cut.
    while wide.iter().sum::<usize>() > room {
        let widest = (0..columns)
            .filter(|i| wide[*i] > FLOOR)
            .max_by_key(|i| wide[*i])?;
        wide[widest] -= 1;
    }
    let mut out = Vec::with_capacity(body.len() + 2);
    out.push(row_line(&names, &wide));
    out.push(dash_line(&marks, &wide));
    for row in &body {
        out.push(row_line(row, &wide));
    }
    Some(Narrowed {
        rows: out,
        next: at,
    })
}

/// A table row with every cell cut to its column.
fn row_line(row: &[&str], wide: &[usize]) -> String {
    let mut out = String::from("|");
    for (i, column) in wide.iter().enumerate() {
        let cell = row.get(i).copied().unwrap_or("");
        out.push(' ');
        out.push_str(&cut(cell, *column));
        out.push_str(" |");
    }
    out
}

/// The dash row again, with each column's dashes and its ask kept.
fn dash_line(marks: &[&str], wide: &[usize]) -> String {
    let mut out = String::from("|");
    for (mark, column) in marks.iter().zip(wide) {
        let lead = mark.starts_with(':');
        let tail = mark.ends_with(':') && mark.len() > 1;
        let ends = usize::from(lead) + usize::from(tail);
        let fill = column.saturating_sub(ends).max(1);
        out.push(' ');
        if lead {
            out.push(':');
        }
        out.extend(std::iter::repeat_n('-', fill));
        if tail {
            out.push(':');
        }
        out.push_str(" |");
    }
    out
}

/// A cell as `column` cells at most, the cut marked with `…`.
fn cut(cell: &str, column: usize) -> String {
    if UnicodeWidthStr::width(cell) <= column {
        return cell.to_string();
    }
    let room = column.saturating_sub(1);
    let mut out = String::new();
    let mut used = 0;
    for c in cell.chars() {
        let cell_width = UnicodeWidthChar::width(c).unwrap_or(0);
        if used + cell_width > room {
            break;
        }
        out.push(c);
        used += cell_width;
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_that_fits_is_left_alone() {
        let text = "| a | b |\n|---|---|\n| 1 | 2 |";
        assert_eq!(fit(text, 40), text);
    }

    #[test]
    fn a_wide_table_comes_back_within_the_width() {
        let text = "| axis | baseline | after |\n|---|---|---|\n| code | thirty thousand lines | unchanged |";
        let fitted = fit(text, 30);
        // A cell is drawn between two cells of gap, and the pipes are the
        // markdown's, not the glass's: the rows as the marks measures them.
        for line in fitted.lines() {
            let row = cells(line).expect("a table row");
            let drawn: usize = row
                .iter()
                .map(|c| UnicodeWidthStr::width(*c))
                .sum::<usize>()
                + 2 * (row.len() - 1);
            assert!(drawn <= 30, "{line:?} draws {drawn} cells");
        }
        assert!(fitted.contains('…'));
        assert!(fitted.lines().nth(1).unwrap().contains('-'));
    }

    #[test]
    fn a_table_narrower_than_its_columns_is_handed_on_as_text() {
        let text = "| a | b |\n|---|---|\n| 1 | 2 |";
        assert_eq!(fit(text, 5), text);
    }
}
