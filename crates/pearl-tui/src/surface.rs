//! surface --- one frame of the flow surface: the queue and its report, then
//! a line for each thing the human is owed.
//!
//! Everything here is a pure function of the `App` and the frame: the event
//! loop owns the terminal, `runtime` owns the wait, and this module only
//! paints what the state says. The overlays (picker, read, help) are drawn
//! into the same ring the panes use.

use super::*;

/// One frame of the surface: the queue and its report, then a line for each
/// thing the human is owed -- a side answer, a refused key, and the keys.
pub(crate) fn draw(app: &App, frame: &mut ratatui::Frame) {
    draw_screen(app, frame);
}

fn draw_screen(app: &App, frame: &mut ratatui::Frame) {
    // Each frame says where its own caret went, or that it drew none: a caret
    // left over from the last prompt is a cell a story and a loop would go on
    // believing in.
    app.caret.set(None);
    let area = frame.area();
    // The surface owns the left and right edges. Nothing painted on it may
    // borrow a character from either column, and no line has to spell out
    // that rule as a space of its own. The panes are two columns narrower
    // than the glass, so report that through the one width entry: a draw and
    // a resize then set the editors through the same path.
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
    if app.read {
        draw_read(app, frame, area);
        return;
    }
    let aside = app.aside_line();
    // Two rows of furniture, one at each edge: the header says what and where,
    // the footer says how. Everything between them is the work.
    // The draft takes the rows it needs before the panes see any: what the
    // human is writing is the thing that cannot be recovered if it is cut.
    let draft = app.draft_placed(inner, app.draft_cap(area.height as usize));
    let prompt_rows = draft.as_ref().map_or(1, |placed| placed.lines.len().max(1));
    // The windows are another reading on the same row as the balance and the
    // total: a second furniture row for two amounts cost a whole line of the
    // work. The meter joins the header at its end, where a narrow window
    // drops it before it drops a key or the ground.
    let meter_items = app.meter_items();
    let mut constraints = vec![Constraint::Length(1)];
    constraints.push(Constraint::Min(2));
    if aside.is_some() {
        constraints.push(Constraint::Length(1));
    }
    if app.notice.is_some() {
        constraints.push(Constraint::Length(1));
    }
    // The address stage is the one place a human has to produce a URL from
    // memory, so it shows two whole ones and which part of each is theirs.
    if app.endpoint_examples().is_some() {
        constraints.push(Constraint::Length(2));
    }
    constraints.push(Constraint::Length(prompt_rows as u16));
    let chunks = Layout::vertical(constraints).split(area);
    // The path yields from the left, because the tail of a path is what
    // identifies a directory. Only the ground's own item: a context reading
    // also contains a slash and is not a path.
    let money = app.money();
    let mut s = app.settings_items();
    if money.is_some() {
        s.pop();
    }
    let mut place = app.place_items();
    let scope = app.scope_items();
    // The money is counted here and kept out of the row's own list: it closes
    // the row whether or not anything else fits, because a night's cost is not
    // something a long directory name gets to hide. Each field pays for the
    // `⋮ ` before it, whatever that mark costs in columns.
    let sep_cols = columns(pearl_core::FIELD_SEP);
    let money_width = money
        .as_ref()
        .map(|m| m.chars().count() + sep_cols)
        .unwrap_or(0);
    let others: usize = s
        .iter()
        .map(|i| i.chars().count() + sep_cols)
        .sum::<usize>()
        + place
            .iter()
            .skip(1)
            .map(|i| i.chars().count() + sep_cols)
            .sum::<usize>()
        + money_width
        + scope
            .iter()
            .map(|i| i.chars().count() + sep_cols)
            .sum::<usize>()
        + pearl_tui_wordmark_len();
    if let Some(path) = place.first_mut() {
        // The path is budgeted against the glass, then `header_row` fits the
        // whole row again inside the surface's content. The extra two cells
        // are slack for that second fit, not two columns the path may print.
        let room = (area.width as usize).saturating_sub(others).max(10);
        // Keep the policy's word: `write:` is what makes the directory
        // a boundary rather than just a location.
        if let Some(rest) = path.strip_prefix("write:").map(String::from) {
            let short = fit::tail_path(&rest, room.saturating_sub(6));
            *path = format!("write:{short}");
        } else {
            *path = fit::tail_path(path, room);
        }
    }
    let mut header = vec![wordmark().to_string()];
    // The settings stand together, and the ground comes after them: on a row
    // with no column to spare, `w/W` is what a person reaches for while the
    // window is on their mind, and the directory under it is read once a day.
    header.extend(s.iter().take(4).cloned());
    header.extend(place);
    header.extend(scope);
    header.extend(s.iter().skip(4).cloned());
    header.extend(meter_items);
    // The streaming readings are the first things a narrow header drops: a
    // session can be read without them, and money and the meter cannot.
    header.extend(app.timing_items());
    // The surface keeps the left column of air before the furniture and the
    // last column of every row empty: a character written into it arms the
    // terminal's pending wrap, and the next thing written, often the input
    // method's composition, takes the wrap and scrolls the screen.
    let head = header_row(&header, money.as_deref(), inner);
    frame.render_widget(
        Paragraph::new(styled_header(app, &head)),
        surface.row(chunks[0]),
    );
    let body = 1;
    render(app, frame, chunks[body]);
    let mut row = body + 1;
    if let Some(line) = aside {
        let widget = Paragraph::new(line);
        frame.render_widget(widget, surface.row(chunks[row]));
        row += 1;
    }
    if let Some(line) = &app.notice {
        let widget = Paragraph::new(line.clone()).style(style::notice());
        frame.render_widget(widget, surface.row(chunks[row]));
        row += 1;
    }
    if let Some(examples) = app.endpoint_examples() {
        for (i, line) in endpoint_example_lines(&examples).into_iter().enumerate() {
            frame.render_widget(Paragraph::new(line), surface.line(chunks[row], i as u16));
        }
        row += 1;
    }
    // Help and quit survive every width: a window that hides how to leave is
    // a window the human has to kill. While the human is typing, the bottom row
    // is the prompt and it is furniture no longer: a legend that covers what
    // you are writing is a legend that ate your input, and dimming the words
    // you are choosing is dimming the thing you are looking at.
    if app.is_prompting() {
        match draft {
            Some(placed) => {
                let focused = matches!(&app.mode, Mode::Input(input) if input.focused);
                let (label, _) = app.prompt_parts();
                let label_chars = format!(" {label}").chars().count();
                let hint = app.draft_hint();
                let last_row = placed.lines.len().saturating_sub(1);
                for (i, line) in placed.lines.iter().enumerate() {
                    // The accent rail in the surface's left margin: the input
                    // owns these rows the way the card owns its frame, and no
                    // column of the words moves for it.
                    let rail = Rect {
                        x: area.x,
                        y: chunks[row].y.saturating_add(i as u16),
                        width: 1,
                        height: 1,
                    };
                    frame.render_widget(
                        Paragraph::new(Span::styled(
                            "▌",
                            if focused {
                                style::cursor()
                            } else {
                                style::dim()
                            },
                        )),
                        rail,
                    );
                    // A mark is drawn while the keys are in the draft and not
                    // after: a selection the human cannot act on is a rule on
                    // words they have stopped writing.
                    let spans = draft_spans(
                        line,
                        i,
                        &placed.marked,
                        &placed.found,
                        focused,
                        if i == 0 { label_chars } else { 0 },
                        if i == last_row { hint.as_deref() } else { None },
                    );
                    frame.render_widget(
                        Paragraph::new(Line::from(spans)),
                        surface.line(chunks[row], i as u16),
                    );
                }
                if focused {
                    // `caret` is (row within the draft, column of cells) from
                    // the draft's own origin. The surface moves that point by
                    // its left edge, so the caret and the words agree on where
                    // column zero is. The caret is a cell this surface paints,
                    // not a cursor it hands the terminal: the loop redraws
                    // thirty times a second while work is moving, and a
                    // terminal cursor placed on each of those frames restarts
                    // its blink every time and flickers under the human's
                    // hands.
                    let (at_row, at_col) = placed.caret;
                    let at_col = at_col.min(inner) as u16;
                    let (x, y) = surface.point(chunks[row], at_col, at_row as u16);
                    paint_caret(app, frame, x, y);
                }
            }
            None => {
                let (label, body) = app.prompt_parts();
                let line = fit::label_keeping(&label, &body, inner);
                let caret = fit::width_of(&line).min(inner) as u16;
                let (x, y) = surface.point(chunks[row], caret, 0);
                paint_caret(app, frame, x, y);
                let rail = Rect {
                    x: area.x,
                    y: chunks[row].y,
                    width: 1,
                    height: 1,
                };
                frame.render_widget(Paragraph::new(Span::styled("▌", style::cursor())), rail);
                lit(frame, line, surface.row(chunks[row]));
            }
        }
    } else {
        // The surface leaves the last column of every row empty: a character
        // written into it arms the terminal's pending wrap, and the next thing
        // to be written -- an input method's composition, which the surface
        // neither sees nor can hold back -- takes the wrap and scrolls the
        // whole screen by one line.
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
        frame.render_widget(
            Paragraph::new(styled_legend(&legend)),
            surface.row(chunks[row]),
        );
    }
}

/// Stand the caret on the cell the next letter will land in, and remember
/// where it went so the loop and the stories can read it back. The cell's
/// glyph stays: a reverse on the character it is over is the caret, and a
/// caret that chewed the character out from under itself would be a draft the
/// human cannot read where they are writing.
fn paint_caret(app: &App, frame: &mut ratatui::Frame, x: u16, y: u16) {
    app.caret.set(Some((x, y)));
    let area = frame.area();
    if x >= area.width || y >= area.height {
        return;
    }
    let cell = &mut frame.buffer_mut()[(x, y)];
    let style = cell.style().patch(style::caret());
    cell.set_style(style);
}

/// A row the human is working on, in the colour of the work.
fn lit(frame: &mut ratatui::Frame, text: String, at: Rect) {
    let widget = Paragraph::new(text);
    frame.render_widget(widget, at);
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
    let folded = header
        .iter()
        .find(|item| item.starts_with("folded "))
        .cloned();
    let mem = header.iter().find(|item| item.starts_with("mem ")).cloned();
    // The count and the footprint ride in the protected tail with the money:
    // the count is the only sign the window gave history up, and the footprint
    // is what the process is costing the machine while it works. The rest of
    // the row yields before any of them does.
    let head: Vec<String> = header
        .iter()
        .filter(|item| !item.starts_with("folded ") && !item.starts_with("mem "))
        .cloned()
        .collect();
    let sep = pearl_core::FIELD_SEP;
    let mut readings: Vec<String> = Vec::new();
    if let Some(mem) = &mem {
        readings.push(mem.clone());
    }
    if let Some(count) = &folded {
        readings.push(count.clone());
    }
    let join = |parts: &[String]| -> String {
        parts
            .iter()
            .map(|part| format!("{sep}{part}"))
            .collect::<String>()
    };
    // The two items whose key a person reaches for: the window and the way out
    // of whatever mode they are in. Their own text is the test, so no count of
    // separators can drift from what `fit` actually drew.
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
    // Try the protected tail in order: with the bill, and then with the parts
    // that can still be named beside the keys when the bill cannot. The bill's
    // own time is the first thing it gives up; a path, a scope count or the
    // metered windows never displace the footprint or the bill.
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
    if let (Some(folded), Some(_)) = (&folded, &mem) {
        candidates.push(vec![folded.clone()]);
        candidates.push(vec![mem.clone().unwrap_or_default()]);
    }
    for parts in candidates {
        let row = with(&join(&parts));
        if named(&row) {
            return row;
        }
    }
    fit::fit(&head, width, sep)
}

fn pearl_tui_wordmark_len() -> usize {
    wordmark().chars().count() + columns(pearl_core::FIELD_SEP)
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
fn styled_header(app: &App, text: &str) -> Line<'static> {
    let sep = pearl_core::FIELD_SEP;
    let phase = if app.busy() { app.pulse.get() } else { 0 };
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (i, item) in text.split(sep).enumerate() {
        if i > 0 {
            spans.push(Span::styled(sep.to_string(), style::dim()));
        }
        if i == 0 && phase > 0 {
            spans.extend(style::shimmer_spans(item, style::dim(), phase));
            continue;
        }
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
            || item.starts_with("folded ")
        {
            style::dim()
        } else {
            ratatui::style::Style::default()
        };
        push_hint(&mut spans, item, base);
    }
    Line::from(spans)
}

/// The key hint at the end of a reading (`(m|M)`, `(w|W)`, `(\)`) is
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

/// The models to choose between, on a screen of their own. The row in force
/// is marked, the highlighted row is reversed, and a row whose key cannot be
/// found says so -- choosing it is allowed, being surprised by it is not.
fn draw_picker(app: &App, at: usize, frame: &mut ratatui::Frame, area: Rect) {
    let rows = app.picker_rows();
    let motion = app.list_motion();
    let topic = match app.pick_kind {
        Pick::Model => format!("models  ({motion} move  ⏎ choose  a add  e edit  d drop  ␛ close)"),
        Pick::Effort => format!(
            "effort  ({motion} move  ⏎ choose  ␛ close)  {}",
            app.settings.dialect().describe()
        ),
        Pick::Window => {
            format!("window  ({motion} move  ⏎ choose  ␛ close)  tokens of prompt before a fold")
        }
        // The list is opened from a row, and that row is behind the list: the
        // topic is the only thing that says which row is being sent
        // somewhere new. Adding has no row yet, so the topic says what it
        // will be.
        Pick::Endpoint(row) => match row.and_then(|n| app.settings.candidates().get(n).cloned()) {
            Some(c) => format!(
                "address for {}  ({motion} move  ⏎ choose  ␛ close)",
                c.label()
            ),
            None => format!("address for a new row  ({motion} move  ⏎ choose  ␛ close)"),
        },
    };
    let mut lines = vec![Line::styled(topic, style::strong())];
    // The mark and the opening cursor are the same answer, so they are read
    // from the same place: a row marked one thing and opened on another makes
    // the first press a jump.
    let at_now = app.picker_start();
    let count = rows.len().to_string().len();
    for (i, row) in rows.into_iter().enumerate() {
        let mark = if i == at_now { "*" } else { " " };
        let n = i + 1;
        let text = format!("{mark} {n:>count$}  {row}");
        lines.push(if i == at {
            Line::styled(text, style::marked())
        } else {
            Line::raw(text)
        });
    }
    // What the last press did. The list owns the screen, so the sentence
    // that says a row was dropped has to be drawn here or nowhere.
    if let Some(note) = &app.notice {
        lines.push(Line::styled(note.clone(), style::notice()));
    }
    let room = area.height as usize;
    if lines.len() > room && room > 1 {
        let hidden = lines.len() - (room - 1);
        lines.truncate(room - 1);
        lines.push(Line::styled(
            format!("+{hidden} more -- enlarge the window"),
            style::dim(),
        ));
    }
    frame.render_widget(Paragraph::new(lines), Surface::new(area).content());
}

/// The request in front of the cursor, wrapped, on a screen of its own. A
/// queue row shortens a title where the glass ends and says so; this is where
/// the rest of that sentence lives, so a cut is a shortening and not a loss.
fn draw_read(app: &App, frame: &mut ratatui::Frame, area: Rect) {
    let surface = Surface::new(area);
    let width = surface.width();
    let title = if app.read_text.is_some() {
        "files"
    } else {
        "request"
    };
    let mut lines = vec![Line::styled(
        format!(
            "{title}  ({} scroll, any other key closes)",
            app.read_motion()
        ),
        style::strong(),
    )];
    let text = match &app.read_text {
        Some(text) => text.clone(),
        None => app.request_text(),
    };
    let body: Vec<Line> = crate::view::wrap(&text, width)
        .into_iter()
        .map(Line::raw)
        .collect();
    let room = area.height as usize;
    if body.len() + 2 > room && room > 2 {
        let last = body.len().saturating_sub(room - 2);
        let at = app.read_at.min(last);
        lines.extend(body.iter().skip(at).take(room - 2).cloned());
        lines.push(Line::styled(
            format!("{} of {} lines", at + room - 2, body.len()),
            style::dim(),
        ));
    } else {
        lines.extend(body);
    }
    frame.render_widget(Paragraph::new(lines), surface.content());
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
    frame.render_widget(Paragraph::new(telemetry_header(app, width)), chunks[0]);
    let shown: Vec<Line<'static>> = lines.into_iter().skip(at).take(body_height).collect();
    let visible = shown.len();
    frame.render_widget(Paragraph::new(shown), chunks[1]);
    frame.render_widget(
        Paragraph::new(telemetry_footer(app, width, at, visible, body_height)),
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
    let right = if zh { "● 实时" } else { "● live" };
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
        "{} {}  ·  Tab {}  ·  {}",
        app.read_motion(),
        if zh { "滚动" } else { "scroll" },
        if zh { "切换跨度" } else { "span" },
        if zh {
            "其它键关闭"
        } else {
            "any other key closes"
        },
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
    let last = lines.len().saturating_sub(room);
    let at = app.help_at.min(last);
    frame.render_widget(Paragraph::new(help_header(app, width)), chunks[0]);
    let shown: Vec<Line<'static>> = lines.into_iter().skip(at).take(room).collect();
    let visible = shown.len();
    frame.render_widget(Paragraph::new(shown), chunks[1]);
    frame.render_widget(
        Paragraph::new(help_footer(app, width, at, visible, room)),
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
    let right = if zh {
        "其它键关闭"
    } else {
        "any other key closes"
    };
    let used: usize = spans.iter().map(|span| fit::width_of(&span.content)).sum();
    let rw = fit::width_of(right);
    if width >= used + rw + 2 {
        spans.push(Span::raw(" ".repeat(width - used - rw)));
        spans.push(Span::styled(right.to_string(), style::dim()));
    }
    Line::from(spans)
}

fn help_footer(app: &App, width: usize, at: usize, visible: usize, page: usize) -> Line<'static> {
    let zh = app.help_lang == Lang::Zh;
    let total = app.help_len();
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
        // A narrow footer keeps the page position and the scroll hint; the
        // motion list is already taught by the keys themselves.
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
    let inner = width.saturating_sub(4);
    let mut out = about_card(lang, width);
    for (en, zh, entries) in app.help_groups() {
        out.push(Line::raw(""));
        let name = match lang {
            Lang::En => en,
            Lang::Zh => zh,
        };
        out.push(card_top(name, width, style::cursor()));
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
        card_top(&name, width, style::cursor()),
        card_plain(tagline, width, style::dim()),
        card_bottom(width),
    ]
}

/// A card's top edge: a rounded corner, the name of what the card holds, and
/// a rule running to the far corner. The name is cut before the edge is, so a
/// long name never pushes the box past the glass.
fn card_top(title: &str, width: usize, paint: ratatui::style::Style) -> Line<'static> {
    let title = fit::head(title, width.saturating_sub(5));
    let fill = width.saturating_sub(5 + fit::width_of(&title));
    Line::from(vec![
        Span::styled("╭─ ", style::border()),
        Span::styled(title, paint),
        Span::styled(format!(" {}╮", "─".repeat(fill)), style::border()),
    ])
}

/// A card's bottom edge, as wide as its top.
fn card_bottom(width: usize) -> Line<'static> {
    Line::from(Span::styled(
        format!("╰{}╯", "─".repeat(width.saturating_sub(2))),
        style::border(),
    ))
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
    let inner = width.saturating_sub(4);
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
