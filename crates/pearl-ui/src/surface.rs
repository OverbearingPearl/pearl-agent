//! surface --- one frame of the PEARL surface: the queue and its report, then
//! a line for each thing the human is owed.
//!
//! Everything here is a pure function of the `App` and the frame: the event
//! loop owns the terminal, `runtime` owns the wait, and this module only
//! paints what the state says. The overlays (picker, read, help) are drawn
//! into the same ring the panes use.

use super::*;
use crate::paint::{self, Paint};
use pearl_core::NodeState;

/// One frame of the surface: the queue and its report, then a line for each
/// thing the human is owed -- a side answer, a refused key, and the keys.
pub(crate) fn draw(app: &App, frame: &mut ratatui::Frame) {
    draw_screen(app, frame);
}

/// The cell a surface with nothing to type into leaves its cursor on, hidden:
/// the left of the bottom row, where the input method's unconfirmed spelling
/// has a whole line's room. A composition started in the last column wraps,
/// and the bottom row wrapping scrolls the screen.
///
/// The frame names no caret on such a screen, so the backend's hide is what
/// parks; this is the one place the cell is spelled out.
pub(crate) fn draw_screen(app: &App, frame: &mut ratatui::Frame) {
    let area = frame.area();
    let surface = Surface::new(area);
    let inner = surface.width();
    app.set_draft_width(inner);
    if let Some(at) = app.picker {
        draw_picker(app, at, frame, area);
        return;
    }
    if app.help {
        draw_help(app, frame, area);
        return;
    }
    if app.telemetry {
        draw_telemetry(app, frame, area);
        return;
    }
    if app.files_open.is_some() {
        draw_files(app, frame, area);
        return;
    }
    if app.read {
        draw_read(app, frame, area);
        return;
    }
    let draft = app.draft_placed(inner, app.draft_cap(area.height as usize));
    let prompt_rows = draft.as_ref().map_or(1, |placed| placed.lines.len().max(1));
    let meter_items = app.meter_items();
    let examples = app.endpoint_examples();
    let fixed_rows = 1 + 2 + prompt_rows + if examples.is_some() { 2 } else { 0 };
    let notice_room = (area.height as usize).saturating_sub(fixed_rows).max(1);
    let notice = app
        .notice
        .as_deref()
        .map(|text| notice_lines(text, inner, notice_room));
    let mut constraints = vec![Constraint::Length(1)];
    constraints.push(Constraint::Min(2));
    if let Some(lines) = &notice {
        constraints.push(Constraint::Length(lines.len() as u16));
    }
    if examples.is_some() {
        constraints.push(Constraint::Length(2));
    }
    constraints.push(Constraint::Length(prompt_rows as u16));
    let chunks = Layout::vertical(constraints).split(area);
    let money = app.money();
    let mut s = app.settings_items();
    if money.is_some() {
        s.pop();
    }
    let scope = app.scope_items();
    let mut header = vec![wordmark().to_string()];
    header.extend(s.iter().take(4).cloned());
    header.extend(app.place_items());
    header.extend(scope);
    header.extend(s.iter().skip(4).cloned());
    header.extend(meter_items);
    let head = header_row(&header, money.as_deref(), inner);
    let head_line = styled_header(&head, &app.flash, |item| app.item_is_loud(item));
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_line(buf, area, &head_line, ratatui::style::Style::default());
        }),
        surface.row(chunks[0]),
    );
    let body = 1;
    render(app, frame, chunks[body]);
    let mut row = body + 1;
    if let Some(lines) = &notice {
        let notice = lines.join("\n");
        let area = chunks[row];
        frame.render_widget(
            Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
                paint::paragraph_text(buf, area, &notice, style::notice());
            }),
            Rect {
                height: lines.len() as u16,
                ..area
            },
        );
        row += 1;
    }
    if let Some(examples) = examples {
        for (i, line) in endpoint_example_lines(&examples).into_iter().enumerate() {
            frame.render_widget(
                Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
                    paint::paragraph_line(buf, area, &line, ratatui::style::Style::default());
                }),
                surface.line(chunks[row], i as u16),
            );
        }
        row += 1;
    }
    if app.is_prompting() {
        match draft {
            Some(placed) => {
                let focused = matches!(&app.mode, Mode::Input(input) if input.focused);
                let (label, _) = app.prompt_parts();
                let label_chars = format!(" {label}").chars().count();
                let hint = app.draft_hint();
                let last_row = placed.lines.len().saturating_sub(1);
                for (i, line) in placed.lines.iter().enumerate() {
                    let rail = Rect {
                        x: area.x,
                        y: chunks[row].y.saturating_add(i as u16),
                        width: 1,
                        height: 1,
                    };
                    let rail_line = Line::from(Span::styled(
                        "▌",
                        if focused {
                            style::cursor()
                        } else {
                            style::dim()
                        },
                    ));
                    frame.render_widget(
                        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
                            paint::paragraph_line(
                                buf,
                                area,
                                &rail_line,
                                ratatui::style::Style::default(),
                            );
                        }),
                        rail,
                    );
                    let spans = draft_spans(
                        line,
                        i,
                        &placed.marked,
                        &placed.found,
                        focused,
                        if i == 0 { label_chars } else { 0 },
                        if i == last_row { hint.as_deref() } else { None },
                    );
                    let line = Line::from(spans);
                    frame.render_widget(
                        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
                            paint::paragraph_line(
                                buf,
                                area,
                                &line,
                                ratatui::style::Style::default(),
                            );
                        }),
                        surface.line(chunks[row], i as u16),
                    );
                }
                if focused {
                    let (at_row, at_col) = placed.caret;
                    let at_col = at_col.min(inner) as u16;
                    let (x, y) = surface.point(chunks[row], at_col, at_row as u16);
                    frame.set_cursor_position((x, y));
                }
            }
            None => {
                let (label, body) = app.prompt_parts();
                let line = fit::label_keeping(&label, &body, inner);
                let caret = fit::width_of(&line).min(inner) as u16;
                let (x, y) = surface.point(chunks[row], caret, 0);
                frame.set_cursor_position((x, y));
                let rail = Rect {
                    x: area.x,
                    y: chunks[row].y,
                    width: 1,
                    height: 1,
                };
                let rail_line = Line::from(Span::styled("▌", style::cursor()));
                frame.render_widget(
                    Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
                        paint::paragraph_line(
                            buf,
                            area,
                            &rail_line,
                            ratatui::style::Style::default(),
                        );
                    }),
                    rail,
                );
                lit(frame, line, surface.row(chunks[row]));
            }
        }
    } else {
        let legend = fit::fit_keeping(
            &app.key_items(),
            inner,
            pearl_core::FIELD_SEP,
            &format!(
                "{}{}",
                pearl_core::FIELD_SEP,
                app.tail_items().join(pearl_core::FIELD_SEP)
            ),
        );
        let legend_line = styled_legend(&legend);
        frame.render_widget(
            Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
                paint::paragraph_line(buf, area, &legend_line, ratatui::style::Style::default());
            }),
            surface.row(chunks[row]),
        );
    }
}

/// A row the human is working on, in the colour of the work.
fn lit(frame: &mut ratatui::Frame, text: String, at: Rect) {
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_text(buf, area, &text, ratatui::style::Style::default());
        }),
        at,
    );
}

/// The wordmark's own columns, which the rest of the header yields to.
/// The header row: the settings and the ground, then the money last.
///
/// The money survives a row that has no room for it, because a night's cost is
/// not something a long directory name gets to hide -- but not at the price of
/// the readings that carry a key. So the money gives up its time before the row
/// gives up the window, and gives up the row before the window's own name does.
/// Which of those happened is read off the drawn text rather than counted in
/// columns beforehand: a row that keeps `ctx` and `plain` is a row that still
/// says everything a hand needs, and one that does not is not.
fn header_row(header: &[String], money: Option<&str>, width: usize) -> String {
    let mem = header.iter().find(|item| item.starts_with("mem ")).cloned();
    let head: Vec<String> = header
        .iter()
        .filter(|item| !item.starts_with("mem "))
        .cloned()
        .collect();
    let sep = pearl_core::FIELD_SEP;
    let mut readings: Vec<String> = Vec::new();
    if let Some(mem) = &mem {
        readings.push(mem.clone());
    }
    let join = |parts: &[String]| -> String {
        parts
            .iter()
            .map(|part| format!("{sep}{part}"))
            .collect::<String>()
    };
    let named = |row: &str| head.len() > 4 && row.contains(&head[3]) && row.contains(&head[4]);
    let with = |tail_text: &str| fit::fit_keeping(&head, width, sep, tail_text);
    let Some(money) = money else {
        if readings.is_empty() {
            return fit::fit(&head, width, sep);
        }
        let row = with(&join(&readings));
        if named(&row) || head.len() <= 4 {
            return row;
        }
        for one in readings.iter().rev() {
            let row = with(&join(std::slice::from_ref(one)));
            if named(&row) {
                return row;
            }
        }
        return fit::fit(&head, width, sep);
    };
    let mut candidates: Vec<Vec<String>> = Vec::new();
    candidates.push(
        std::iter::once(money.to_string())
            .chain(readings.iter().cloned())
            .collect(),
    );
    if let Some((shot, _time)) = money.rsplit_once(' ') {
        candidates.push(
            std::iter::once(shot.to_string())
                .chain(readings.iter().cloned())
                .collect(),
        );
    }
    if !readings.is_empty() {
        candidates.push(readings.clone());
    }
    if let Some(mem) = &mem {
        candidates.push(vec![mem.clone()]);
    }
    for parts in candidates {
        let row = with(&join(&parts));
        if named(&row) {
            return row;
        }
    }
    fit::fit(&head, width, sep)
}

/// One dim row of furniture.
/// One row of a draft as spans: the label is furniture with weight, the
/// words are the terminal's ink, the hint at the far end is dim, and a mark
/// keeps the reverse that says it can be acted on. `label_chars` counts the
/// cells the label occupies on the first row; `hint` is only given on the
/// row the layout put it on.
fn draft_spans(
    line: &str,
    row: usize,
    marked: &[(usize, usize, usize)],
    found: &[(usize, usize, usize)],
    focused: bool,
    label_chars: usize,
    hint: Option<&str>,
) -> Vec<Span<'static>> {
    if !focused {
        return vec![Span::styled(line.to_string(), style::dim())];
    }
    let chars: Vec<char> = line.chars().collect();
    let total = chars.len();
    let hint_chars = match hint {
        Some(hint) if !hint.is_empty() && line.ends_with(hint) => hint.chars().count(),
        _ => 0,
    };
    let body_end = total.saturating_sub(hint_chars);
    let marks: Vec<(usize, usize)> = marked
        .iter()
        .filter(|(marked_row, _, _)| *marked_row == row)
        .map(|(_, from, to)| ((*from).min(total), (*to).min(total)))
        .collect();
    let finds: Vec<(usize, usize)> = found
        .iter()
        .filter(|(found_row, _, _)| *found_row == row)
        .map(|(_, from, to)| ((*from).min(total), (*to).min(total)))
        .collect();
    let style_at = |at: usize| -> ratatui::style::Style {
        if marks.iter().any(|(from, to)| at >= *from && at < *to) {
            style::chosen()
        } else if finds.iter().any(|(from, to)| at >= *from && at < *to) {
            style::typed()
        } else if at >= body_end && at >= label_chars {
            style::dim()
        } else if at < label_chars {
            style::key()
        } else {
            ratatui::style::Style::default()
        }
    };
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut at = 0usize;
    while at < total {
        let style = style_at(at);
        let mut end = at + 1;
        while end < total && style_at(end) == style {
            end += 1;
        }
        let words: String = chars[at..end].iter().collect();
        if style == ratatui::style::Style::default() {
            spans.push(Span::raw(words));
        } else {
            spans.push(Span::styled(words, style));
        }
        at = end;
    }
    spans
}

/// The style of one cell of a drawn frame, so a story can say what a single
/// character looks like: weight, dimness and the two colours the terminal
/// swapped, and nothing about a palette this surface does not own.
pub fn cell_style(
    app: &App,
    width: u16,
    height: u16,
    at: (u16, u16),
) -> (ratatui::style::Color, ratatui::style::Modifier) {
    let mut terminal = test_terminal(width, height);
    terminal.draw(|frame| draw(app, frame)).expect("draw");
    let buffer = terminal.backend().buffer().clone();
    let cell = &buffer[at];
    (cell.fg, cell.modifier)
}

/// Paint the header's fitted text in its parts: the wordmark, the model and
/// the money stand out; separators, paths and key hints stay quiet. The text
/// is untouched -- a story that reads the row sees the same words it did --
/// only the weight and the hue move.
fn styled_header(
    text: &str,
    flash: &pearl_tui::Flash,
    item_is_loud: impl Fn(&str) -> bool,
) -> Line<'static> {
    let sep = pearl_core::FIELD_SEP;
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (i, item) in text.split(sep).enumerate() {
        if i > 0 {
            spans.push(Span::styled(sep.to_string(), style::dim()));
        }
        // A label and its reading are one item; the reading is what a band
        // can leave, so the label keeps its plain weight and only the number
        // is painted. The bands -- a low balance, a cold cache minute, a slow
        // endpoint, a full context window -- are read from state rather than
        // spelled with a glyph; `alert` is the warning.
        let loud = item_is_loud(item) || over_mem(item) || at_ceiling(item) || unbounded(item);
        let base = if i == 0 {
            style::cursor()
        } else if i == 1
            || item.starts_with('↑')
            || item.starts_with("mem ")
            || item.starts_with("bal ")
        {
            style::strong()
        } else if item.starts_with("write:")
            || item.starts_with("git:")
            || item.starts_with("sandbox:")
            || item.starts_with("net:")
            || item.starts_with("scope")
        {
            style::dim()
        } else {
            ratatui::style::Style::default()
        };
        let flashing = (item.contains("(m|M)") && flash.is_active("model"))
            || (item.contains("(e)") && flash.is_active("effort"))
            || (item.ends_with("(\\)") && flash.is_active("keys"));
        if flashing {
            spans.push(Span::styled(item.to_string(), style::marked()));
        } else if loud {
            push_loud(&mut spans, item);
        } else {
            push_hint(&mut spans, item, base);
        }
    }
    Line::from(spans)
}

/// Whether a `mem` item has left the band, in megabytes: the number the item
/// says after its label, read the same way the status row spells it.
fn over_mem(item: &str) -> bool {
    let Some(rest) = item.strip_prefix("mem ") else {
        return false;
    };
    let number: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let scale = match rest[number.len()..].chars().next() {
        Some('G') => 1024.0,
        Some('M') => 1.0,
        _ => 0.0,
    };
    number.parse::<f64>().is_ok_and(|n| n * scale > 100.0)
}

/// A launch that turned the sandbox off: `full-access` says the shell may
/// write anywhere, so the item carries `alert` the way a ceiling does. A
/// confined launch reads `write:...`, `read-only` or `scratch-only` and stays
/// as quiet as the rest of the ground.
fn unbounded(item: &str) -> bool {
    let (reading, hint) = pearl_tui::style::split_hint(item);
    hint.is_none() && reading == "full-access"
}

/// A knob set to its ceiling: reasoning effort at `max` or the lane count at
/// its maximum. The ceiling is the most costly setting the knob takes, so the
/// reading carries `alert` the way a balance or cache share past its band does.
fn at_ceiling(item: &str) -> bool {
    let (reading, _) = pearl_tui::style::split_hint(item);
    if reading == "max" || reading.starts_with("max ") {
        return true;
    }
    if let Some(value) = reading.strip_prefix("lanes ") {
        return value.trim().parse::<usize>() == Ok(pearl_settings::MAX_LANES);
    }
    false
}

/// A reading past its band: its label stays quiet, the value carries `alert`,
/// and any key hint stays the furniture it was.
///
/// A balance carries a countdown to its next refresh beside the money. The
/// countdown is not what is low -- only the amount is -- so it keeps the
/// weight it has on a calm balance instead of taking `alert` with the money.
fn push_loud(spans: &mut Vec<Span<'static>>, item: &str) {
    let (reading, hint) = pearl_tui::style::split_hint(item);
    let alert = pearl_tui::style::alert();
    let (label, value) = match reading.split_once(' ') {
        Some((label, value))
            if label == "bal"
                || label == "mem"
                || label == "cache"
                || label == "ctx"
                || label == "lanes"
                || label == "ttft"
                || label == "dec" =>
        {
            (label, value)
        }
        _ => ("", reading),
    };
    if label.is_empty() {
        spans.push(Span::styled(reading.to_string(), alert));
    } else {
        spans.push(Span::styled(format!("{label} "), style::strong()));
        let countdown = (label == "bal")
            .then(|| value.rsplit_once(' '))
            .flatten()
            .filter(|(_, when)| is_countdown(when));
        if let Some((money, when)) = countdown {
            spans.push(Span::styled(money.to_string(), alert));
            spans.push(Span::styled(format!(" {when}"), style::strong()));
        } else {
            spans.push(Span::styled(value.to_string(), alert));
        }
    }
    if let Some(hint) = hint {
        spans.push(Span::styled(hint.to_string(), style::dim()));
    }
}

/// Whether a token closing a balance reading is its refresh countdown: a
/// whole number of seconds (`280s`) or the overdue word (`due`).
fn is_countdown(token: &str) -> bool {
    token == "due"
        || token
            .strip_suffix('s')
            .is_some_and(|secs| !secs.is_empty() && secs.bytes().all(|b| b.is_ascii_digit()))
}

/// The key hint at the end of a reading (`(m|M)`, `(N)`, `(\\)`) is
/// furniture: the value is what the eye reads, the parenthesis is what the
/// hand reaches for.
fn push_hint(spans: &mut Vec<Span<'static>>, item: &str, base: ratatui::style::Style) {
    if let Some(at) = item.rfind('(')
        && item.ends_with(')')
    {
        spans.push(Span::styled(item[..at].to_string(), base));
        spans.push(Span::styled(item[at..].to_string(), style::dim()));
    } else {
        spans.push(Span::styled(item.to_string(), base));
    }
}

/// Paint the bottom legend by item: the key is a little heavier, the words
/// that explain it stay dim, and the separators recede. The fitted string is
/// the source, so a narrow row that dropped items and appended `…` still
/// paints exactly what it drew.
fn styled_legend(text: &str) -> Line<'static> {
    let sep = pearl_core::FIELD_SEP;
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (i, item) in text.split(sep).enumerate() {
        if i > 0 {
            spans.push(Span::styled(sep.to_string(), style::dim()));
        }
        if item.starts_with("in hand:")
            || item.starts_with('→')
            || item.starts_with('…')
            || !item.contains(' ')
        {
            spans.push(Span::styled(item.to_string(), style::dim()));
            continue;
        }
        if let Some((key, rest)) = item.split_once(' ') {
            spans.push(Span::styled(key.to_string(), style::key()));
            spans.push(Span::styled(format!(" {rest}"), style::dim()));
        } else {
            spans.push(Span::styled(item.to_string(), style::dim()));
        }
    }
    Line::from(spans)
}

/// The notice wrapped to the width of the surface and the rows the window can
/// spare, marked with an ellipsis when even the window runs out of room.
///
/// A notice is one sentence -- an answer to the last act -- but an agent's
/// question can be a paragraph, and a question cut at the glass leaves the
/// human answering half of it. Wrapping keeps the whole question on screen;
/// the report keeps the rest when the question is taller than the window.
fn notice_lines(notice: &str, width: usize, room: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines: Vec<String> = Vec::new();
    for raw in notice.lines() {
        if raw.trim().is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut used = 0usize;
        for word in raw.split_whitespace() {
            let word_width = crate::fit::width_of(word);
            if word_width <= width {
                if !current.is_empty() && used + 1 + word_width > width {
                    lines.push(std::mem::take(&mut current));
                    used = 0;
                }
                if !current.is_empty() {
                    current.push(' ');
                    used += 1;
                }
                current.push_str(word);
                used += word_width;
                continue;
            }
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                used = 0;
            }
            for c in word.chars() {
                let cell = crate::fit::char_width(c);
                if !current.is_empty() && used + cell > width {
                    lines.push(std::mem::take(&mut current));
                    used = 0;
                }
                current.push(c);
                used += cell;
            }
        }
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    let room = room.max(1);
    if lines.len() > room {
        lines.truncate(room);
        if let Some(last) = lines.last_mut() {
            let mut cut = crate::fit::head(last, width.saturating_sub(1));
            cut.push('…');
            *last = cut;
        }
    }
    lines
}

/// A list screen on its own. The rows keep the product's own words, the
/// checked value is marked, the highlighted row is reversed, and the whole
/// list sits inside a rounded card. Numbered rows are also direct choices:
/// pressing the number is the same commit as pressing Enter on that row.
fn draw_picker(app: &App, at: usize, frame: &mut ratatui::Frame, area: Rect) {
    let surface = Surface::new(area);
    let width = surface.width();
    let content = surface.content();
    if content.height == 0 || width < 4 {
        return;
    }
    let rows = app.picker_rows();
    let at = at.min(rows.len().saturating_sub(1));
    let total = rows.len();
    let motion = app.list_motion();
    let title = match app.pick_kind {
        Pick::Model => "models",
        Pick::Lines => "lines",
        Pick::Endpoint(row) => match row {
            Some(_) => "address",
            None => "new address",
        },
        Pick::Oneshot => "oneshot",
        Pick::Split => "split",
    };
    let hint = match app.pick_kind {
        Pick::Model => format!("{motion} move  ⏎/1-9 pick  a add  e edit  d drop"),
        Pick::Lines => {
            format!("{motion} move  ⏎/1-9 pick  m move  c copy  L new line")
        }
        Pick::Endpoint(row) => match row.and_then(|n| app.settings.candidates().get(n).cloned()) {
            Some(c) => format!("for {}  {motion} move  ⏎/1-9 pick", c.label()),
            None => format!("for a new row  {motion} move  ⏎/1-9 pick"),
        },
        Pick::Oneshot => format!(
            "{motion} move  {} change  ⏎ edit / write the task",
            app.change_motion()
        ),
        Pick::Split => String::from("⏎ split  ⎋ keep as one row"),
    };
    let room = content.height.saturating_sub(2) as usize;
    let (start, end) = pearl_tui::window(total, at, room.max(1));
    let heading = if total == 0 {
        format!("{title}  {hint}")
    } else {
        format!("{title}  [{}-{}/{}]  {hint}", start + 1, end, total)
    };
    let top = card_top(&heading, width);
    if content.height == 1 {
        frame.render_widget(
            Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
                paint::paragraph_line(buf, area, &top, ratatui::style::Style::default())
            }),
            content,
        );
        return;
    }
    let top_area = Rect {
        height: 1,
        ..content
    };
    let body_area = Rect {
        y: content.y + 1,
        height: content.height.saturating_sub(2),
        ..content
    };
    let foot_area = Rect {
        y: content.y + content.height - 1,
        height: 1,
        ..content
    };
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_line(buf, area, &top, ratatui::style::Style::default())
        }),
        top_area,
    );

    let count_width = total.to_string().len();
    // A ceiling typed on its row keeps the page up: the row under the cursor
    // shows the live buffer with the caret in it, and nothing is drawn on the
    // footer but the refusal, if the last keystroke made one.
    let editing = match (app.pick_kind, &app.oneshot_edit) {
        (Pick::Oneshot, Some(edit)) => {
            let row = App::oneshot_field_row(edit.field);
            Some((row, edit))
        }
        _ => None,
    };
    let body: Vec<Line<'static>> = (start..end)
        .map(|i| {
            if let Some((row, edit)) = editing
                && row == i
            {
                return picker_edit_line(
                    i + 1,
                    count_width,
                    App::oneshot_field_label(edit.field),
                    &edit.buffer,
                    edit.caret,
                    width,
                );
            }
            picker_body_line(
                i + 1,
                count_width,
                i == at,
                app.picker_row_is_human_line(i),
                rows.get(i).map(String::as_str).unwrap_or(""),
                width,
            )
        })
        .collect();
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_lines(buf, area, &body, ratatui::style::Style::default())
        }),
        body_area,
    );

    let close = format!("{} close", app.close_label());
    let left = match editing {
        Some((_, edit)) => format!(
            "{}  ⏎ keep  {} cancel",
            edit.error.as_deref().unwrap_or("digits or ∞"),
            app.close_label()
        ),
        None if app.pick_kind == Pick::Split => format!(
            "{} row(s) from this draft  ⏎ split  {} keep as one row",
            app.picker_rows().len(),
            app.close_label()
        ),
        None => app
            .notice
            .as_deref()
            .unwrap_or("1-9 pick  ⏎ choose")
            .to_string(),
    };
    let footer = card_footer(Some(&left), &close, width);
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_line(buf, area, &footer, ratatui::style::Style::default())
        }),
        foot_area,
    );
}

/// One numbered row inside the picker card. The `Pick::Lines` rows already
/// carry their owner prefix in their own text, so this renderer adds no mark
/// beside them.
fn picker_body_line(
    number: usize,
    count_width: usize,
    selected: bool,
    human_line: bool,
    body: &str,
    width: usize,
) -> Line<'static> {
    let inner = width.saturating_sub(4);
    // The cursor opens on the value in force, so a `*` beside it would only
    // repeat what the highlighted row already says.
    let prefix = format!("{number:>count_width$}  ");
    let prefix_width = fit::width_of(&prefix);
    let body = fit::head(body, inner.saturating_sub(prefix_width));
    let used = prefix_width + fit::width_of(&body);
    let pad = inner.saturating_sub(used);
    let marker_style = if selected {
        style::marked()
    } else {
        style::key()
    };
    // A line the human owns -- the launch line or a branch they brought --
    // is underlined and weighted, so it reads apart from the Pearl-cut lines
    // in the same list. The selected row's reverse wins over both, since the
    // hand is already sitting on it.
    let body_style = if selected {
        style::marked()
    } else if human_line {
        style::typed()
    } else {
        ratatui::style::Style::default()
    };
    let pad_style = if selected {
        style::marked()
    } else {
        ratatui::style::Style::default()
    };
    let mut spans = vec![
        Span::styled("│ ", style::border()),
        Span::styled(prefix, marker_style),
        Span::styled(body, body_style),
    ];
    if pad > 0 {
        spans.push(Span::styled(" ".repeat(pad), pad_style));
    }
    spans.push(Span::styled(" │", style::border()));
    Line::from(spans)
}

/// One numbered row being typed in place: the ceiling's own row, with its
/// buffer drawn where its value stands and the caret reversed in the middle
/// of it. Nothing about the rest of the card changes.
fn picker_edit_line(
    number: usize,
    count_width: usize,
    label: &str,
    buffer: &str,
    caret: usize,
    width: usize,
) -> Line<'static> {
    let inner = width.saturating_sub(4);
    let prefix = format!("{number:>count_width$}  ");
    let prefix_width = fit::width_of(&prefix);
    let room = inner.saturating_sub(prefix_width + fit::width_of(label));
    let mut spans = vec![
        Span::styled("│ ", style::border()),
        Span::styled(prefix, style::marked()),
        Span::styled(label.to_string(), style::marked()),
    ];
    let mut used = 0usize;
    for (i, c) in buffer.chars().enumerate() {
        if used >= room {
            break;
        }
        let s = c.to_string();
        if i == caret {
            spans.push(Span::styled(s, style::cursor()));
        } else {
            spans.push(Span::styled(s, style::marked()));
        }
        used += 1;
    }
    if caret >= buffer.chars().count() && used < room {
        spans.push(Span::styled(" ".to_string(), style::cursor()));
        used += 1;
    }
    let pad = room.saturating_sub(used);
    if pad > 0 {
        spans.push(Span::styled(" ".repeat(pad), style::marked()));
    }
    spans.push(Span::styled(" │", style::border()));
    Line::from(spans)
}

/// What the row under the cursor touched: a rounded card listing the paths it
/// changed, read from the queue on every frame so a row still writing files
/// keeps the list current. The row's state badge opens the heading, each path
/// is set with its directory dimmed so the file name carries the line, and the
/// footer summarizes the count and the commits while it stays put under a
/// long list.
fn draw_files(app: &App, frame: &mut ratatui::Frame, area: Rect) {
    let surface = Surface::new(area);
    let width = surface.width();
    let content = surface.content();
    if content.height == 0 || width < 4 {
        return;
    }
    let Some(id) = app.files_open else {
        return;
    };
    let (title, state, paths, changed, commits) = app.queue.with_task(id, |node| match node {
        Some(n) => (
            n.title.clone(),
            n.state,
            n.changed_paths.clone(),
            n.changed.unwrap_or(0) as usize,
            n.commits.unwrap_or(0),
        ),
        None => (
            String::from("that row"),
            NodeState::Queued,
            Vec::new(),
            0,
            0,
        ),
    });
    let signal = badge(state);
    let hint = format!("({} scroll, y copies)", app.read_motion());
    let lead = format!("files  {signal} ");
    let room =
        width.saturating_sub(card_chrome() + fit::width_of(&lead) + fit::width_of(&hint) + 2);
    let heading = format!("{lead}{}  {hint}", fit::head(&title, room));
    let top = card_top(&heading, width);
    if content.height == 1 {
        frame.render_widget(
            Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
                paint::paragraph_line(buf, area, &top, ratatui::style::Style::default())
            }),
            content,
        );
        return;
    }
    let top_area = Rect {
        height: 1,
        ..content
    };
    let body_area = Rect {
        y: content.y + 1,
        height: content.height.saturating_sub(2),
        ..content
    };
    let foot_area = Rect {
        y: content.y + content.height - 1,
        height: 1,
        ..content
    };
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_line(buf, area, &top, ratatui::style::Style::default())
        }),
        top_area,
    );
    let room = body_area.height as usize;
    // Each row carries the index of the file it draws, or `None` for a note or
    // a spacer, so the footer can say which files of the list are on the glass
    // without counting a note as a file.
    let mut body: Vec<(Option<usize>, Line<'static>)> = Vec::new();
    if paths.is_empty() {
        let empty = match state {
            NodeState::Queued => "this row has not run yet  --  space runs it",
            NodeState::Running => "no file written yet",
            _ => "finished without touching the tree",
        };
        let pad = room.saturating_sub(1) / 2;
        for _ in 0..pad {
            body.push((
                None,
                card_plain("", width, ratatui::style::Style::default()),
            ));
        }
        body.push((
            None,
            card_plain(&format!("{signal} {empty}"), width, style::dim()),
        ));
    } else {
        for (i, path) in paths.iter().enumerate() {
            body.push((Some(i), file_line(path, width)));
        }
        if changed > paths.len() {
            let extra = changed - paths.len();
            body.push((
                None,
                card_plain(
                    &format!("… {extra} more  --  git status in the worktree names the rest"),
                    width,
                    style::dim(),
                ),
            ));
        }
    }
    app.files_page.set(room.max(1));
    app.files_total.set(body.len());
    let scrolling = body.len() > room && room > 0;
    let at = if scrolling {
        app.files_at.min(body.len().saturating_sub(room))
    } else {
        0
    };
    let total_files = changed.max(paths.len());
    let (mut first_shown, mut last_shown) = (None, None);
    let mut lines: Vec<Line<'static>> = Vec::new();
    for (index, line) in body.iter().skip(at).take(room) {
        if let Some(i) = index {
            first_shown.get_or_insert(*i);
            last_shown = Some(*i);
        }
        lines.push(line.clone());
    }
    // Keep the card's side edges down to the footer, even under the last path:
    // a frame that stops drawing its sides halfway down reads as a broken box.
    while lines.len() < room {
        lines.push(card_plain("", width, ratatui::style::Style::default()));
    }
    if body_area.height > 0 {
        frame.render_widget(
            Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
                paint::paragraph_lines(buf, area, &lines, ratatui::style::Style::default())
            }),
            body_area,
        );
    }
    let mut summary: Vec<String> = Vec::new();
    if paths.is_empty() {
        summary.push(match state {
            NodeState::Queued
            | NodeState::Running
            | NodeState::AwaitingInput
            | NodeState::Paused => String::from("no files yet"),
            _ => String::from("0 files"),
        });
    } else if scrolling {
        if let (Some(first), Some(last)) = (first_shown, last_shown) {
            summary.push(format!(
                "files {}-{} of {}",
                first + 1,
                last + 1,
                total_files
            ));
        } else {
            summary.push(format_files(total_files));
        }
    } else if total_files > paths.len() {
        summary.push(format!("showing {} of {} files", paths.len(), total_files));
    } else {
        summary.push(format_files(paths.len()));
    }
    if !paths.is_empty() && commits > 0 {
        summary.push(if commits == 1 {
            String::from("1 commit")
        } else {
            format!("{commits} commits")
        });
    }
    let left = summary.join(" · ");
    let close = format!("{} close", app.close_label());
    let footer = card_footer(Some(&left), &close, width);
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_line(buf, area, &footer, ratatui::style::Style::default())
        }),
        foot_area,
    );
}

/// One path on the files card, set with its directory dim and its file name in
/// ink so the eye reads the leaf first; a path too wide for the card yields
/// its left end to `fit::tail_path`, keeping the leaf whole where it fits.
fn file_line(path: &str, width: usize) -> Line<'static> {
    let inner = card_inner(width);
    let bullet = "· ";
    let room = inner.saturating_sub(fit::width_of(bullet));
    let shown = fit::tail_path(path, room);
    let (dir, name) = match shown.rfind('/') {
        Some(at) => (&shown[..=at], &shown[at + 1..]),
        None => ("", shown.as_str()),
    };
    let used = fit::width_of(bullet) + fit::width_of(dir) + fit::width_of(name);
    let mut spans = vec![
        Span::styled("│ ", style::border()),
        Span::styled(bullet, style::dim()),
    ];
    if !dir.is_empty() {
        spans.push(Span::styled(dir.to_string(), style::dim()));
    }
    spans.push(Span::raw(name.to_string()));
    if used < inner {
        spans.push(Span::raw(" ".repeat(inner - used)));
    }
    spans.push(Span::styled(" │", style::border()));
    Line::from(spans)
}

fn format_files(count: usize) -> String {
    if count == 1 {
        String::from("1 file")
    } else {
        format!("{count} files")
    }
}

/// The request in front of the cursor, wrapped, on a screen of its own. The
/// rounded card has exactly two chrome rows -- the title rule and the footer
/// rule -- so the body keeps the same page height the scroll keys were built
/// around.
fn draw_read(app: &App, frame: &mut ratatui::Frame, area: Rect) {
    let surface = Surface::new(area);
    let width = surface.width();
    let content = surface.content();
    if content.height == 0 || width < 4 {
        return;
    }
    let title = match &app.read_title {
        Some(title) => title.as_str(),
        None if app.read_text.is_some() => "files",
        None => "request",
    };
    let heading = format!("{title}  ({} scroll, y copies)", app.read_motion());
    let top = card_top(&heading, width);
    if content.height == 1 {
        frame.render_widget(
            Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
                paint::paragraph_line(buf, area, &top, ratatui::style::Style::default())
            }),
            content,
        );
        return;
    }

    let owned = app.read_text.is_none().then(|| app.request_text());
    let text = app.read_text.as_deref().or(owned.as_deref()).unwrap_or("");
    let inner = width.saturating_sub(4);
    let body: Vec<String> = crate::view::wrap(text, inner);
    let room = content.height as usize;
    let page = room.saturating_sub(2).max(1);
    app.read_page.set(page);
    app.read_total.set(body.len());
    let scrolling = body.len() + 2 > room && room > 2;
    let at = if scrolling {
        app.read_at.min(body.len().saturating_sub(page))
    } else {
        0
    };
    let shown_end = if scrolling {
        (at + page).min(body.len())
    } else {
        body.len()
    };

    let top_area = Rect {
        height: 1,
        ..content
    };
    let body_area = Rect {
        y: content.y + 1,
        height: content.height.saturating_sub(2),
        ..content
    };
    let foot_area = Rect {
        y: content.y + content.height - 1,
        height: 1,
        ..content
    };
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_line(buf, area, &top, ratatui::style::Style::default())
        }),
        top_area,
    );
    if body_area.height > 0 {
        let lines: Vec<Line<'static>> = if scrolling {
            body.iter()
                .skip(at)
                .take(page)
                .map(|line| card_plain(line, width, ratatui::style::Style::default()))
                .collect()
        } else {
            body.iter()
                .take(body_area.height as usize)
                .map(|line| card_plain(line, width, ratatui::style::Style::default()))
                .collect()
        };
        frame.render_widget(
            Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
                paint::paragraph_lines(buf, area, &lines, ratatui::style::Style::default())
            }),
            body_area,
        );
    }
    let position = if scrolling {
        format!("{shown_end} of {} lines", body.len())
    } else {
        format!("{} lines", body.len())
    };
    let close = format!("{} close", app.close_label());
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_line(
                buf,
                area,
                &card_footer(Some(&position), &close, width),
                ratatui::style::Style::default(),
            )
        }),
        foot_area,
    );
}

/// The telemetry dashboard: a fixed title strip, a scrollable body of
/// bordered cards, and a fixed hint strip. Wide windows get two columns;
/// narrow ones stack the cards.
fn draw_telemetry(app: &App, frame: &mut ratatui::Frame, area: Rect) {
    let surface = Surface::new(area);
    let width = surface.width();
    let content = surface.content();
    let chunks = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(content);
    let body_height = chunks[1].height as usize;
    let lines = app.telemetry_body(crate::app::now_millis(), width);
    app.telemetry_total.set(lines.len());
    app.telemetry_page.set(body_height.max(1));
    let last = lines.len().saturating_sub(body_height);
    let at = app.telemetry_at.min(last);
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_line(
                buf,
                area,
                &telemetry_header(app, width),
                ratatui::style::Style::default(),
            )
        }),
        chunks[0],
    );
    let shown: Vec<Line<'static>> = lines.into_iter().skip(at).take(body_height).collect();
    let visible = shown.len();
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_lines(buf, area, &shown, ratatui::style::Style::default())
        }),
        chunks[1],
    );
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_line(
                buf,
                area,
                &telemetry_footer(app, width, at, visible, body_height),
                ratatui::style::Style::default(),
            )
        }),
        chunks[2],
    );
}

fn telemetry_header(app: &App, width: usize) -> Line<'static> {
    use crate::app::telemetry::Horizon;
    let zh = app.help_lang == Lang::Zh;
    let title = if zh { "◈ 遥测" } else { "◈ TELEMETRY" };
    let tabs = [
        ("5m", Horizon::FiveMinutes),
        ("1h", Horizon::Hour),
        ("24h", Horizon::Day),
    ];
    let mut spans: Vec<Span<'static>> = vec![
        Span::styled(title.to_string(), style::cursor()),
        Span::raw("  "),
    ];
    for (label, horizon) in tabs {
        let active = app.telemetry_horizon == horizon;
        spans.push(Span::styled(
            format!(" {label} "),
            if active {
                style::marked()
            } else {
                style::dim()
            },
        ));
        spans.push(Span::raw(" "));
    }
    let right = if zh { "◉ 实时" } else { "◉ live" };
    let used: usize = spans.iter().map(|span| fit::width_of(&span.content)).sum();
    let rw = fit::width_of(right);
    if width >= used + rw + 1 {
        spans.push(Span::raw(" ".repeat(width - used - rw)));
        spans.push(Span::styled(right.to_string(), style::ok()));
    }
    Line::from(spans)
}

fn telemetry_footer(
    app: &App,
    width: usize,
    at: usize,
    visible: usize,
    page: usize,
) -> Line<'static> {
    let zh = app.help_lang == Lang::Zh;
    let hint = format!(
        "{} {}  ·  Tab {}  ·  {} {}",
        app.read_motion(),
        if zh { "滚动" } else { "scroll" },
        if zh { "切换跨度" } else { "span" },
        app.close_label(),
        if zh { "关闭" } else { "close" },
    );
    let total = app.telemetry_total.get();
    let right = if total > page {
        format!(
            "{}-{}/{}",
            (at + 1).min(total),
            (at + visible).min(total),
            total
        )
    } else {
        format!("{total}{}", if zh { " 行" } else { " lines" })
    };
    let hw = fit::width_of(&hint);
    let rw = fit::width_of(&right);
    let mut spans = vec![Span::styled(fit::head(&hint, width), style::dim())];
    if width >= hw + rw + 2 {
        spans.push(Span::raw(" ".repeat(width - hw - rw)));
        spans.push(Span::styled(right, style::dim()));
    }
    Line::from(spans)
}

/// The key screen: a fixed title strip, a scrolling body of rounded group
/// cards, and a fixed hint strip with the position. The table is the same
/// groups and the same words as the row; only the frame and the weights are
/// the screen's own.
fn draw_help(app: &App, frame: &mut ratatui::Frame, area: Rect) {
    let surface = Surface::new(area);
    let width = surface.width();
    let content = surface.content();
    let chunks = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(content);
    let lines = help_body(app, width);
    let room = chunks[1].height as usize;
    app.help_page.set(room.max(1));
    app.help_total.set(lines.len());
    let last = lines.len().saturating_sub(room);
    let at = app.help_at.min(last);
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_line(
                buf,
                area,
                &help_header(app, width),
                ratatui::style::Style::default(),
            )
        }),
        chunks[0],
    );
    let shown: Vec<Line<'static>> = lines.into_iter().skip(at).take(room).collect();
    let visible = shown.len();
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_lines(buf, area, &shown, ratatui::style::Style::default())
        }),
        chunks[1],
    );
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::paragraph_line(
                buf,
                area,
                &help_footer(app, width, at, visible, room),
                ratatui::style::Style::default(),
            )
        }),
        chunks[2],
    );
}

fn help_header(app: &App, width: usize) -> Line<'static> {
    let zh = app.help_lang == Lang::Zh;
    let title = if zh { "◈ 按键" } else { "◈ keys" };
    let mut spans: Vec<Span<'static>> = vec![
        Span::styled(title.to_string(), style::cursor()),
        Span::raw("   "),
        Span::styled("Tab ", style::dim()),
        Span::styled("Eng|中", style::key()),
    ];
    let right = format!(
        "{} {}",
        app.close_label(),
        if zh { "关闭" } else { "close" }
    );
    let used: usize = spans.iter().map(|span| fit::width_of(&span.content)).sum();
    let rw = fit::width_of(&right);
    if width >= used + rw + 2 {
        spans.push(Span::raw(" ".repeat(width - used - rw)));
        spans.push(Span::styled(right, style::dim()));
    }
    Line::from(spans)
}

fn help_footer(app: &App, width: usize, at: usize, visible: usize, page: usize) -> Line<'static> {
    let zh = app.help_lang == Lang::Zh;
    let total = match app.help_total.get() {
        0 => app.help_len(),
        total => total,
    };
    let left = format!(
        "{} {}",
        app.read_motion(),
        if zh { "滚动" } else { "scroll" }
    );
    let right = if total > page {
        format!(
            "{}-{}/{total}  {}",
            (at + 1).min(total),
            (at + visible).min(total),
            if zh { "⇧⇩ 更多" } else { "⇧⇩ more" }
        )
    } else {
        format!("{total}{}", if zh { " 行" } else { " lines" })
    };
    let lw = fit::width_of(&left);
    let rw = fit::width_of(&right);
    let mut spans: Vec<Span<'static>> = Vec::new();
    if width >= lw + rw + 2 {
        spans.push(Span::styled(left, style::dim()));
        spans.push(Span::raw(" ".repeat(width - lw - rw)));
        spans.push(Span::styled(right, style::dim()));
    } else {
        spans.push(Span::styled(fit::head(&right, width), style::dim()));
    }
    Line::from(spans)
}

/// The about card is three lines: its top edge, its one row and its bottom.
/// The key screen scrolls by `help_len`, which counts it before the cards.
pub(crate) const ABOUT_CARD_LINES: usize = 3;

fn help_body(app: &App, width: usize) -> Vec<Line<'static>> {
    let lang = app.help_lang;
    let width = width.max(10);
    let inner = card_inner(width);
    let mut out = about_card(lang, width);
    for (en, zh, entries) in app.help_groups() {
        out.push(Line::raw(""));
        let name = match lang {
            Lang::En => en,
            Lang::Zh => zh,
        };
        out.push(card_top(name, width));
        for row in entries {
            out.push(card_row(&row.keys, row.text(lang), inner));
        }
        out.push(card_bottom(width));
    }
    if let Some(note) = &app.notice {
        out.push(Line::styled(note.clone(), style::notice()));
    }
    out
}

/// The first card on the key screen: the name, the version answering, and one
/// line saying what the program is. The name and version sit in the top edge
/// the way the groups' names do, so the version is the first number the eye
/// finds and the reason the screen was opened.
fn about_card(lang: Lang, width: usize) -> Vec<Line<'static>> {
    let name = format!("{}  v{}", wordmark(), VERSION);
    let tagline = match lang {
        Lang::En => "a queue-centric agent development environment",
        Lang::Zh => "以队列为中心的智能体开发环境",
    };
    vec![
        card_top(&name, width),
        card_plain(tagline, width, style::dim()),
        card_bottom(width),
    ]
}

/// A rule filling `cells` columns. `─` is East Asian Ambiguous: a console
/// that draws it two columns wide needs half as many glyphs to fill a row.
fn rule(cells: usize) -> String {
    "─".repeat(cells / crate::fit::char_width('─').max(1))
}

/// A card's top edge: a rounded corner, the name of what the card holds, and
/// a rule running to the far corner. The name is cut before the edge is, so a
/// long name never pushes the box past the glass.
///
/// The name is written into the card's own rule, so it wears the border's ink:
/// the bottom row's furniture dim, with a key the hand reaches for heavier.
/// Words on a border are read without outshouting the rows they frame.
fn card_top(title: &str, width: usize) -> Line<'static> {
    let chrome = card_chrome();
    let title = fit::head(title, width.saturating_sub(chrome));
    let fill = width.saturating_sub(chrome + fit::width_of(&title));
    let mut spans = vec![Span::styled("╭─ ", style::border())];
    spans.extend(rule_words(&title));
    spans.push(Span::styled(format!(" {}╮", rule(fill)), style::border()));
    Line::from(spans)
}

/// Words written into a border, painted the way the bottom row paints its own:
/// the words are furniture dim and a key is `style::key()`, so a border never
/// raises its voice. Pairs are separated by two cells of air and each pair is a
/// key and the sentence that explains it; a run of words that opens with no
/// key -- a name, a count, what the screen is saying -- is dim throughout.
fn rule_words(text: &str) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let gap = rest.find("  ").map_or(rest.len(), |at| at);
        let (item, tail) = rest.split_at(gap);
        match item.split_once(' ').filter(|(key, _)| is_key(key)) {
            Some((key, said)) => {
                spans.push(Span::styled(key.to_string(), style::key()));
                spans.push(Span::styled(format!(" {said}"), style::dim()));
            }
            None => spans.push(Span::styled(item.to_string(), style::dim())),
        }
        let air = tail.len() - tail.trim_start_matches(' ').len();
        if air > 0 {
            spans.push(Span::styled(tail[..air].to_string(), style::dim()));
        }
        rest = &tail[air..];
    }
    spans
}

/// Whether a word opening a border's pair is a key the hand reaches for.
///
/// A key is a chord (a `|`, `/`, `-`, `+`, `^`, `\` or `?` in it), a run of
/// arrow marks (`⇧⇩`, `⏎`, `⎋`), or a bare letter or digit or two. Everything
/// else on a border is prose -- a card's name, a count, a page range, a
/// state badge -- and prose is furniture dim.
fn is_key(word: &str) -> bool {
    if word.is_empty() || word.starts_with('[') {
        return false;
    }
    if word
        .chars()
        .any(|c| matches!(c, '|' | '/' | '-' | '+' | '^' | '\\' | '?'))
    {
        return true;
    }
    const ARROWS: &str = "⇧⇩↑↓←→⏎⎋⇥⌫";
    if word.chars().all(|c| ARROWS.contains(c)) {
        return true;
    }
    word.chars().all(|c| c.is_ascii_alphanumeric()) && word.chars().count() <= 2
}

/// Columns the rounded top edge spends before and after its title: `╭─ `, the
/// space before `╮`, and the corner itself. `╭`, `─` and `╮` are East Asian
/// Ambiguous, so a console that draws them two columns wide spends more here
/// than the narrow count says.
fn card_chrome() -> usize {
    fit::width_of("╭─ ") + 1 + fit::char_width('╮')
}

/// Columns a row inside the card has for words, after the two side borders.
fn card_inner(width: usize) -> usize {
    width.saturating_sub(fit::width_of("│ ") + fit::width_of(" │"))
}

/// A card's bottom edge with one line of text inside it: what the screen is
/// saying on the left and the key that closes it on the right. The rule still
/// runs to the corners, so the screen keeps its rounded frame even when it has
/// something to say. Both ends are written into a border, so both wear the
/// border's ink -- the bottom row's dim, with a key heavier.
fn card_footer(left: Option<&str>, right: &str, width: usize) -> Line<'static> {
    let edges = fit::width_of("╰─ ") + fit::width_of(" ─╯");
    if width < edges + 2 {
        return card_bottom(width);
    }
    let room = width.saturating_sub(edges);
    let right = fit::head(right, room);
    let rw = fit::width_of(&right);
    let left_room = room.saturating_sub(rw + 2);
    let left = fit::head(left.unwrap_or(""), left_room);
    let lw = fit::width_of(&left);
    let mut spans = vec![Span::styled("╰─ ", style::border())];
    if lw > 0 && rw > 0 {
        spans.extend(rule_words(&left));
        spans.push(Span::styled(" ", style::border()));
        spans.push(Span::styled(
            rule(room.saturating_sub(lw + rw + 2)),
            style::border(),
        ));
        spans.push(Span::styled(" ", style::border()));
        spans.extend(rule_words(&right));
    } else if lw > 0 {
        spans.extend(rule_words(&left));
        spans.push(Span::styled(rule(room.saturating_sub(lw)), style::border()));
    } else if rw > 0 {
        spans.push(Span::styled(
            rule(room.saturating_sub(rw + 1)),
            style::border(),
        ));
        spans.push(Span::styled(" ", style::border()));
        spans.extend(rule_words(&right));
    } else {
        spans.push(Span::styled(rule(room), style::border()));
    }
    spans.push(Span::styled(" ─╯", style::border()));
    Line::from(spans)
}

/// A card's bottom edge, as wide as its top.
fn card_bottom(width: usize) -> Line<'static> {
    let corners = fit::char_width('╰') + fit::char_width('╯');
    Line::from(vec![
        Span::styled("╰", style::border()),
        Span::styled(rule(width.saturating_sub(corners)), style::border()),
        Span::styled("╯", style::border()),
    ])
}

/// One row inside a card. The key waits in the ten-column gutter so every
/// sentence starts on the same column; a key that fills the gutter still
/// needs a space before its sentence, or the two read as one word.
fn card_row(keys: &str, text: &str, inner: usize) -> Line<'static> {
    let key_cell = if fit::width_of(keys) >= 10 {
        format!("{keys} ")
    } else {
        format!("{keys:<10}")
    };
    let key_cell = fit::head(&key_cell, inner);
    let key_w = fit::width_of(&key_cell);
    let body = fit::head(text, inner.saturating_sub(key_w));
    let used = key_w + fit::width_of(&body);
    let mut spans = vec![
        Span::styled("│ ", style::border()),
        Span::styled(key_cell, style::key()),
        Span::raw(body),
    ];
    if used < inner {
        spans.push(Span::raw(" ".repeat(inner - used)));
    }
    spans.push(Span::styled(" │", style::border()));
    Line::from(spans)
}

/// A row with no key gutter: the about card's tagline.
fn card_plain(text: &str, width: usize, paint: ratatui::style::Style) -> Line<'static> {
    let inner = card_inner(width);
    let body = fit::head(text, inner);
    let used = fit::width_of(&body);
    let mut spans = vec![
        Span::styled("│ ", style::border()),
        Span::styled(body, paint),
    ];
    if used < inner {
        spans.push(Span::raw(" ".repeat(inner - used)));
    }
    spans.push(Span::styled(" │", style::border()));
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted(item: &str) -> Vec<(String, ratatui::style::Style)> {
        let mut spans = Vec::new();
        push_loud(&mut spans, item);
        spans
            .into_iter()
            .map(|span| (span.content.into_owned(), span.style))
            .collect()
    }

    #[test]
    fn a_low_balance_alerts_only_the_money() {
        let spans = painted("bal ¥4.8 280s");
        assert_eq!(
            spans,
            vec![
                ("bal ".to_string(), style::strong()),
                ("¥4.8".to_string(), style::alert()),
                (" 280s".to_string(), style::strong()),
            ]
        );
    }

    #[test]
    fn a_stale_low_balance_keeps_its_tilde_and_countdown_beside_alert_money() {
        let spans = painted("bal ~¥4.8 due");
        assert_eq!(
            spans,
            vec![
                ("bal ".to_string(), style::strong()),
                ("~¥4.8".to_string(), style::alert()),
                (" due".to_string(), style::strong()),
            ]
        );
    }

    #[test]
    fn a_money_unit_with_a_space_stays_with_the_alert_money() {
        let spans = painted("bal 7.5 SGD 280s");
        assert_eq!(
            spans,
            vec![
                ("bal ".to_string(), style::strong()),
                ("7.5 SGD".to_string(), style::alert()),
                (" 280s".to_string(), style::strong()),
            ]
        );
    }

    #[test]
    fn a_low_balance_with_a_countdown_reaches_the_alert_style_through_the_header() {
        let text = format!("model(m|M){}bal 6.7 280s", pearl_core::FIELD_SEP);
        let line = styled_header(&text, &pearl_tui::Flash::default(), |item| {
            item.starts_with("bal ")
        });
        let spans: Vec<(String, ratatui::style::Style)> = line
            .spans
            .into_iter()
            .map(|span| (span.content.into_owned(), span.style))
            .collect();
        assert!(
            spans
                .iter()
                .any(|(text, style)| text == "6.7" && *style == style::alert()),
            "the alert money was not painted: {spans:?}"
        );
        assert!(
            spans
                .iter()
                .all(|(text, _)| text != "6.7!" && text != "!6.7"),
            "a glyph survived in the painted reading: {spans:?}"
        );
    }

    #[test]
    fn a_loud_memory_reading_stays_whole_under_alert() {
        let spans = painted("mem 128M");
        assert_eq!(
            spans,
            vec![
                ("mem ".to_string(), style::strong()),
                ("128M".to_string(), style::alert()),
            ]
        );
    }

    #[test]
    fn a_full_access_boundary_takes_the_alert_style() {
        let spans = painted("full-access");
        assert_eq!(spans, vec![("full-access".to_string(), style::alert())]);
        assert!(unbounded("full-access"));
        assert!(!unbounded("write:~/proj"));
        assert!(!unbounded("read-only"));
        assert!(!unbounded("scratch-only"));
    }

    #[test]
    fn a_low_cache_share_alerts_only_the_percentage() {
        let spans = painted("cache 87%");
        assert_eq!(
            spans,
            vec![
                ("cache ".to_string(), style::strong()),
                ("87%".to_string(), style::alert()),
            ]
        );
    }

    #[test]
    fn a_slow_first_token_alerts_only_the_reading() {
        let spans = painted("ttft 5.2s");
        assert_eq!(
            spans,
            vec![
                ("ttft ".to_string(), style::strong()),
                ("5.2s".to_string(), style::alert()),
            ]
        );
    }

    #[test]
    fn a_slow_decode_rate_alerts_only_the_reading() {
        let spans = painted("dec 150/s");
        assert_eq!(
            spans,
            vec![
                ("dec ".to_string(), style::strong()),
                ("150/s".to_string(), style::alert()),
            ]
        );
    }
}
