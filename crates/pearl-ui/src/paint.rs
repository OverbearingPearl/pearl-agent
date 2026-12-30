//! Direct cell painting for the frame's hot path.
//!
//! `Paragraph`, `List` and `Block` each sweep their whole area with
//! `Buffer::set_style` before drawing -- even when the style is
//! `Style::default()` -- and re-segment every span into graphemes on every
//! frame. The surface writes the same cells itself: a base style only where
//! one exists, and an ASCII fast path for the common row.
//!
//! Widths come from `pearl_tui::fit`, never from `unicode-width` directly: a
//! terminal set to draw East Asian Ambiguous characters two columns wide
//! draws `╭`, `─`, `│` and `·` wider than the narrow table says, so a row
//! measured by the narrow count drifts left and leaves the previous frame
//! showing. The glyph paths clear the trailing cells a wide glyph covers, the
//! way `Span::render` does, so wide-cell semantics are kept.

use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;
use unicode_segmentation::UnicodeSegmentation;

use crate::fit;

/// Columns one grapheme takes on the glass, by the width the terminal draws.
fn grapheme_width(grapheme: &str) -> usize {
    if grapheme.is_ascii() {
        match grapheme.as_bytes()[0] {
            b if b < 0x20 || b == 0x7f => 0,
            _ => 1,
        }
    } else {
        grapheme.chars().map(fit::char_width).sum()
    }
}

/// A widget whose body paints its area directly, so `Frame::render_widget`
/// stays the one entry point for both the host loop and the snapshot path.
pub(crate) struct Paint<F>(pub F);

impl<F: for<'a> FnOnce(Rect, &'a mut Buffer)> Widget for Paint<F> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let area = area.intersection(buf.area);
        if !area.is_empty() {
            (self.0)(area, buf);
        }
    }
}

/// Offset of `(x, y)` in `buf.content`, or `None` when it is outside the
/// buffer.
#[inline]
fn at(buf: &Buffer, x: u16, y: u16) -> Option<usize> {
    let area = buf.area;
    if x < area.left() || x >= area.right() || y < area.top() || y >= area.bottom() {
        return None;
    }
    Some((y - area.top()) as usize * area.width as usize + (x - area.left()) as usize)
}

/// Clear the style underneath `area`, keeping the symbols there.
///
/// `Cell::set_style` merges, which is what a row's base style wants, but an
/// overlay drawn on a rule or a filled band wants its own cells: a reversed
/// badge over a dim grey border would otherwise be drawn in the border's dim,
/// grey foreground -- dark on dark once swapped -- and the words vanish.
pub(crate) fn clear_style(buf: &mut Buffer, area: Rect) {
    buf.set_style(area, Style::reset());
}

/// Write one symbol and its style into a cell.
#[inline]
fn put(buf: &mut Buffer, x: u16, y: u16, symbol: &str, style: Style) {
    if let Some(i) = at(buf, x, y) {
        let cell = &mut buf.content[i];
        cell.set_symbol(symbol);
        cell.set_style(style);
    }
}

/// Write one grapheme and clear the trailing cells a wide glyph covers, the
/// way `Span::render` does. Leaving the hidden cells alone would let an
/// underlying border or title show through after the glyph.
#[inline]
fn put_grapheme(buf: &mut Buffer, x: u16, y: u16, symbol: &str, width: u16, style: Style) {
    put(buf, x, y, symbol, style);
    for hidden in 1..width {
        if let Some(i) = at(buf, x.saturating_add(hidden), y) {
            buf.content[i].reset();
        }
    }
}

/// Fill `area` with `style`. A default style is already the buffer's reset
/// state, so only a non-default style pays for the sweep.
fn fill(buf: &mut Buffer, area: Rect, style: Style) {
    if style == Style::default() {
        return;
    }
    let area = area.intersection(buf.area);
    if area.is_empty() {
        return;
    }
    let stride = buf.area.width as usize;
    for y in area.top()..area.bottom() {
        let start =
            (y - buf.area.top()) as usize * stride + (area.left() - buf.area.left()) as usize;
        for cell in &mut buf.content[start..start + area.width as usize] {
            cell.set_style(style);
        }
    }
}

#[inline]
const fn indent_x(area: Rect, offset: u16) -> Rect {
    Rect {
        x: area.x.saturating_add(offset),
        width: area.width.saturating_sub(offset),
        ..area
    }
}

/// Suffix of `s` that fits in `max_width`, with the width it actually uses.
/// Mirrors `unicode_truncate_start`.
fn truncate_start(s: &str, max_width: usize) -> (&str, usize) {
    let mut sum = 0usize;
    let mut best = (s.len(), 0usize);
    for (byte_index, grapheme) in s.grapheme_indices(true).rev() {
        let Some(next) = sum.checked_add(grapheme_width(grapheme)) else {
            break;
        };
        if next > max_width {
            break;
        }
        sum = next;
        best = (byte_index, sum);
    }
    (&s[best.0..], best.1)
}

/// Paint one span with `Span::render` semantics inside `area`.
fn write_span(buf: &mut Buffer, area: Rect, content: &str, style: Style) {
    let area = area.intersection(buf.area);
    if area.is_empty() {
        return;
    }
    if content.is_ascii() {
        let right = area.right();
        let mut x = area.x;
        for (i, &b) in content.as_bytes().iter().enumerate() {
            if b < 0x20 || b == 0x7f {
                continue;
            }
            let next = x.saturating_add(1);
            if next > right {
                break;
            }
            put(buf, x, area.y, &content[i..=i], style);
            x = next;
        }
        return;
    }
    let right = area.right();
    let mut x = area.x;
    for grapheme in content.graphemes(true) {
        if grapheme.contains(char::is_control) {
            continue;
        }
        let width = grapheme_width(grapheme);
        if width > usize::from(area.width) {
            continue;
        }
        let advance = u16::try_from(width).unwrap_or(u16::MAX);
        if x.saturating_add(advance) > right {
            break;
        }
        if width > 0 {
            put_grapheme(buf, x, area.y, grapheme, advance, style);
        }
        x = x.saturating_add(advance);
    }
}

/// Paint spans the way `Line::render` does: each span's Unicode width moves
/// the next span's origin, after an optional left-skip (right/centre aligned
/// overflow).
fn render_spans(buf: &mut Buffer, area: Rect, spans: &[Span<'_>], skip_width: usize) {
    let mut area = area;
    let mut skip = skip_width;
    for span in spans {
        let span_width = fit::width_of(span.content.as_ref());
        if skip >= span_width {
            skip -= span_width;
            continue;
        }
        let available = span_width - skip;
        skip = 0;
        if span_width <= available {
            if area.is_empty() {
                break;
            }
            write_span(buf, area, span.content.as_ref(), span.style);
            let advance = u16::try_from(span_width).unwrap_or(u16::MAX);
            area = indent_x(area, advance);
        } else {
            let (content, actual) = truncate_start(span.content.as_ref(), available);
            let offset = u16::try_from(available - actual).unwrap_or(u16::MAX);
            area = indent_x(area, offset);
            if area.is_empty() {
                break;
            }
            write_span(buf, area, content, span.style);
            let advance = u16::try_from(actual).unwrap_or(u16::MAX);
            area = indent_x(area, advance);
        }
    }
}

/// The text of one line, which is what its width is measured from.
fn line_text(line: &Line<'_>) -> String {
    line.spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect()
}

/// One `Line` widget: `Line::render` with no parent alignment.
pub(crate) fn line(buf: &mut Buffer, area: Rect, line: &Line<'_>) {
    let area = area.intersection(buf.area);
    if area.is_empty() {
        return;
    }
    let area = Rect { height: 1, ..area };
    let line_width = fit::width_of(&line_text(line));
    if line_width == 0 {
        return;
    }
    fill(buf, area, line.style);
    let area_width = usize::from(area.width);
    if line_width <= area_width {
        let indent = match line.alignment {
            Some(Alignment::Center) => (area_width - line_width) / 2,
            Some(Alignment::Right) => area_width - line_width,
            Some(Alignment::Left) | None => 0,
        };
        let area = indent_x(area, u16::try_from(indent).unwrap_or(u16::MAX));
        render_spans(buf, area, &line.spans, 0);
    } else {
        let skip = match line.alignment {
            Some(Alignment::Center) => (line_width - area_width) / 2,
            Some(Alignment::Right) => line_width - area_width,
            Some(Alignment::Left) | None => 0,
        };
        render_spans(buf, area, &line.spans, skip);
    }
}

/// One list row: the whole row first wears `base` (the cursor or the dim of a
/// place the work opened), then the row's spans are painted over it.
pub(crate) fn row(buf: &mut Buffer, area: Rect, base: Style, spans: &[Span<'_>]) {
    let area = area.intersection(buf.area);
    if area.is_empty() {
        return;
    }
    fill(buf, area, base);
    let line_width: usize = spans
        .iter()
        .map(|span| fit::width_of(span.content.as_ref()))
        .sum();
    if line_width == 0 {
        return;
    }
    render_spans(buf, area, spans, 0);
}

/// One line of a `Paragraph` (no wrap, no scroll, left/right/centre as the
/// line asks) with the paragraph's own style painted under it.
fn paragraph_line_at(buf: &mut Buffer, area: Rect, y: u16, line: &Line<'_>, alignment: Alignment) {
    let max_width = area.width;
    if max_width == 0 {
        return;
    }
    let offset = if alignment == Alignment::Left {
        0
    } else {
        let mut total = 0u16;
        'measure: for span in &line.spans {
            let content = span.content.as_ref();
            if content.is_ascii() {
                for &b in content.as_bytes() {
                    if b < 0x20 || b == 0x7f {
                        continue;
                    }
                    if total >= max_width {
                        break 'measure;
                    }
                    total += 1;
                }
            } else {
                for grapheme in content.graphemes(true) {
                    if grapheme.contains(char::is_control) {
                        continue;
                    }
                    let width = grapheme_width(grapheme) as u16;
                    if width > max_width {
                        continue;
                    }
                    if total.saturating_add(width) > max_width {
                        break 'measure;
                    }
                    total += width;
                }
            }
        }
        match alignment {
            Alignment::Center => (max_width / 2).saturating_sub(total / 2),
            Alignment::Right => max_width.saturating_sub(total),
            Alignment::Left => 0,
        }
    };

    let mut cur = 0u16;
    'paint: for span in &line.spans {
        let style = line.style.patch(span.style);
        let content = span.content.as_ref();
        if content.is_ascii() {
            for (i, &b) in content.as_bytes().iter().enumerate() {
                if b < 0x20 || b == 0x7f {
                    continue;
                }
                if cur >= max_width {
                    break 'paint;
                }
                let x = area.x.saturating_add(offset).saturating_add(cur);
                put(buf, x, y, &content[i..=i], style);
                cur += 1;
            }
        } else {
            for grapheme in content.graphemes(true) {
                if grapheme.contains(char::is_control) {
                    continue;
                }
                let width = grapheme_width(grapheme) as u16;
                if width > max_width {
                    continue;
                }
                if cur.saturating_add(width) > max_width {
                    break 'paint;
                }
                if width > 0 {
                    let x = area.x.saturating_add(offset).saturating_add(cur);
                    put_grapheme(buf, x, y, grapheme, width, style);
                }
                cur += width;
            }
        }
    }
}

/// `Paragraph::new(lines)` with no block or wrap: each input line occupies
/// one row of `area`, truncated to the area width.
pub(crate) fn paragraph_lines(buf: &mut Buffer, area: Rect, lines: &[Line<'_>], para_style: Style) {
    let area = area.intersection(buf.area);
    if area.is_empty() {
        return;
    }
    fill(buf, area, para_style);
    let mut y = area.y;
    for line in lines {
        if y >= area.bottom() {
            break;
        }
        let alignment = line.alignment.unwrap_or(Alignment::Left);
        paragraph_line_at(buf, area, y, line, alignment);
        y += 1;
    }
}

/// `Paragraph::new(line)` for one line.
pub(crate) fn paragraph_line(buf: &mut Buffer, area: Rect, line: &Line<'_>, para_style: Style) {
    paragraph_lines(buf, area, std::slice::from_ref(line), para_style);
}

/// `Paragraph::new(text)` for a raw string: the text is split into lines the
/// same way `Text::raw` splits it.
pub(crate) fn paragraph_text(buf: &mut Buffer, area: Rect, text: &str, para_style: Style) {
    let area = area.intersection(buf.area);
    if area.is_empty() {
        return;
    }
    fill(buf, area, para_style);
    let mut y = area.y;
    for raw in text.lines() {
        if y >= area.bottom() {
            break;
        }
        let mut cur = 0u16;
        if raw.is_ascii() {
            for (i, &b) in raw.as_bytes().iter().enumerate() {
                if b < 0x20 || b == 0x7f {
                    continue;
                }
                if cur >= area.width {
                    break;
                }
                put(
                    buf,
                    area.x.saturating_add(cur),
                    y,
                    &raw[i..=i],
                    Style::default(),
                );
                cur += 1;
            }
        } else {
            for grapheme in raw.graphemes(true) {
                if grapheme.contains(char::is_control) {
                    continue;
                }
                let width = grapheme_width(grapheme) as u16;
                if width > area.width {
                    continue;
                }
                if cur.saturating_add(width) > area.width {
                    break;
                }
                if width > 0 {
                    put_grapheme(
                        buf,
                        area.x.saturating_add(cur),
                        y,
                        grapheme,
                        width,
                        Style::default(),
                    );
                }
                cur += width;
            }
        }
        y += 1;
    }
}

/// Left and right titles on one rule row, as a `Block` lays them out.
///
/// Each run is written over the rule, so the cells it covers are cleared of the
/// rule's own style first: a title, a key hint or a legend written into a dim
/// grey border otherwise keeps that dimness and that grey (`Cell::set_style`
/// merges), and the words a reader most needs on the line are the darkest on
/// the screen.
fn titles(buf: &mut Buffer, span: Rect, title: &Line<'_>, hint: Option<&Line<'_>>) {
    if span.width == 0 {
        return;
    }
    let title_width = fit::width_of(&line_text(title)).min(u16::MAX as usize) as u16;
    let width = title_width.min(span.width);
    let at = Rect { width, ..span };
    clear_style(buf, at);
    line(buf, at, title);
    if let Some(hint) = hint {
        right_hint(buf, span, hint);
    }
}

/// A right-aligned hint inside one rule's span.
fn right_hint(buf: &mut Buffer, span: Rect, hint: &Line<'_>) {
    let hint_width = fit::width_of(&line_text(hint)).min(u16::MAX as usize) as u16;
    let x = span.right().saturating_sub(hint_width).max(span.x);
    let width = hint_width.min(span.width);
    let at = Rect { x, width, ..span };
    clear_style(buf, at);
    line(buf, at, hint);
}

/// The queue's rounded frame with its top rule and optional bottom legend.
/// Same cells as a rounded `Block` with `Borders::ALL`, without the
/// area-wide style sweep.
pub(crate) fn rounded_box(
    buf: &mut Buffer,
    area: Rect,
    title: &Line<'_>,
    hint: Option<&Line<'_>>,
    legend: Option<&Line<'_>>,
    edge: Style,
) {
    let area = area.intersection(buf.area);
    if area.is_empty() {
        return;
    }
    let left = area.left();
    let top = area.top();
    let right = area.right() - 1;
    let bottom = area.bottom() - 1;
    for y in top..=bottom {
        put(buf, left, y, "\u{2502}", edge);
    }
    for x in left..=right {
        put(buf, x, top, "\u{2500}", edge);
    }
    for y in top..=bottom {
        put(buf, right, y, "\u{2502}", edge);
    }
    for x in left..=right {
        put(buf, x, bottom, "\u{2500}", edge);
    }
    put(buf, right, bottom, "\u{256f}", edge);
    put(buf, right, top, "\u{256e}", edge);
    put(buf, left, bottom, "\u{2570}", edge);
    put(buf, left, top, "\u{256d}", edge);
    let span = Rect {
        x: left.saturating_add(1),
        y: top,
        width: area.width.saturating_sub(2),
        height: 1,
    };
    titles(buf, span, title, hint);
    if let Some(legend) = legend {
        // The bottom rule's right end carries the legend, mirroring the top
        // rule's hint: the closing `──` stands in for the corner's stub just
        // before `╯`, and the rule itself stays between the two ends.
        let span = Rect {
            x: left.saturating_add(1),
            y: bottom,
            width: area.width.saturating_sub(2),
            height: 1,
        };
        right_hint(buf, span, legend);
    }
}

/// The report's bottom rule with its heading. Same cells as a
/// bottom-bordered `Block`, without the area-wide style sweep.
pub(crate) fn bottom_rule(
    buf: &mut Buffer,
    area: Rect,
    title: &Line<'_>,
    hint: Option<&Line<'_>>,
    edge: Style,
) {
    let area = area.intersection(buf.area);
    if area.is_empty() {
        return;
    }
    let y = area.bottom() - 1;
    for x in area.left()..area.right() {
        put(buf, x, y, "\u{2500}", edge);
    }
    titles(
        buf,
        Rect {
            x: area.x,
            y,
            width: area.width,
            height: 1,
        },
        title,
        hint,
    );
}
