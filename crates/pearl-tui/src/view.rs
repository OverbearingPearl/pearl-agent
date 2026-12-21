//! view --- single-focus flat list: badges for awareness, one cursor for focus.
//!
//! The tree executes in parallel underneath, but the human sees one flat list
//! at the current level. Status is a badge you scan; the cursor is the one spot
//! your attention rests, and the pane below it is what that task reported.

use crate::app::{App, Panes};
use crate::frame::{Insets, Region, Surface};
use crate::style;
use pearl_core::{Form, NodeState, Queue, ViewRows};
use pearl_cost::{Bill};
use pearl_settings::{Keys};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, List, ListItem, Paragraph};
use unicode_width::UnicodeWidthChar;

/// A status badge: awareness at a glance, no attention demanded.
///
/// Every glyph here is East Asian Neutral or Narrow, so the one column `fit`
/// and `badge_at` budget is the column the glass draws: a terminal set to draw
/// ambiguous-width characters as two cells cannot overflow a row by the width
/// of its own badge (ADR 21 and 102's rule). The glyphs are also ones the
/// default monospace faces carry, so a badge is not left to a fallback font to
/// invent.
///
/// The meaning each one carries, in the order the eye reads a row:
/// `◌` a row not yet begun (hollow, so it asks for nothing), `◉` one in hand,
/// `?` one asking the human a question, `¦` a row stopped mid-way (a stem with
/// a break in it), `✓` settled, `✗` settled badly, `⊘` withdrawn.
pub fn badge(state: NodeState) -> &'static str {
    match state {
        NodeState::Queued => "◌",
        NodeState::Running => "◉",
        NodeState::AwaitingInput => "?",
        NodeState::Paused => "¦",
        NodeState::Done => "✓",
        NodeState::Failed => "✗",
        NodeState::Cancelled => "⊘",
    }
}

/// The badge of a queued row the human has held.
///
/// A held task is still `Queued`: the scheduler skips it and nothing about the
/// row's state changes, so before this glyph the press that stopped a row left
/// it drawing the same `·` as a row the runner was about to pick up. The two
/// rows mean opposite things -- one waits for the runner, one waits for the
/// human -- and a queue where they look alike makes the press invisible: the
/// human presses again, believing nothing was taken, or walks away believing a
/// row is stopped while the runner is already lifting it. `⋄` is hollow where
/// the queued row's `◌` is round, so the two are told apart in a monochrome
/// terminal, and it is no state's own badge: `¦` is a paused row, one that had
/// already begun. `⋄` U+22C4 is East Asian Neutral like every badge, which
/// `◇` U+25C7 was not -- a Chinese terminal may draw that one two cells wide
/// and the row would overflow by its own badge.
pub const HELD: &str = "⋄";

/// The badge of a settled row that moved the tree, and one whose commands
/// also left a commit behind.
///
/// `✓` said only "this row is done", which is the same glyph for a row that
/// read a file and one that rewrote the repository. A settled row carries two
/// more facts -- how many paths it changed, how many commits it left -- and a
/// single character has to hold them in order of what matters: a commit is the
/// heavier fact, since a commit implies changed files, and the tree moving
/// without one is still worth telling apart. Neither glyph is a state's own
/// badge, and both are plain ASCII-width symbols so a monochrome terminal can
/// tell them apart from `✓`.
pub const CHANGED: &str = "✎";
pub const COMMITTED: &str = "⏏";

/// The badge for the facts a row states: its state, and whether the human has
/// held it. A queued row that no one will pick up must not wear the badge of
/// one that will, so the second fact is read here rather than written on the
/// row as a trailing remark.
///
/// A topic wears none. It is a place, not a round: nothing starts or stops on
/// the row itself, `␠` is a word about its parts, and a badge there was a
/// state the human had to learn to ignore. What it does say is how far it has
/// got, in the count at its margin.
pub fn badge_of(node: &pearl_core::Node, guarded: bool) -> &'static str {
    if node.form == pearl_core::Form::Topic {
        return "";
    }
    // The hold that counts is the whole way down to the root: a shut topic
    // keeps everything inside it waiting, so a row under one is no more
    // runnable than a held row, and the screen must not offer `◌` for a row
    // the runner never picks up. The answer is handed in rather than asked
    // of the queue: a reader holding the tree already cannot take its lock
    // again, and this glyph is drawn beside both readers.
    match (node.state, guarded) {
        (NodeState::Queued, true) => HELD,
        (NodeState::Done | NodeState::Failed, _) if node.commits.unwrap_or(0) > 0 => COMMITTED,
        (NodeState::Done | NodeState::Failed, _) if node.changed.unwrap_or(0) > 0 => CHANGED,
        _ => badge(node.state),
    }
}

/// How a badge is drawn when the only palette we may trust is the human's:
/// the glyph carries the state, and the weight says how much of a look it asks
/// for. The styles in `style` are all the surface owns, so a state that needed
/// a colour would be a state that needed a better glyph.
///
/// A held queued row is drawn dim, like a paused one: both are rows the human
/// has stopped, and a row that asks for nothing should not carry the weight of
/// one the runner is about to lift.
fn badge_style(node: &pearl_core::Node, guarded: bool) -> Style {
    if let (NodeState::Queued, true) = (node.state, guarded) {
        return style::dim();
    }
    match node.state {
        NodeState::Running => style::running(),
        NodeState::AwaitingInput => style::asking(),
        // A task that ended badly is weight and its `✗`, not reverse: a block
        // of the terminal's other colour inside a list read line by line is a
        // mark the human never reached for, and the glyph already tells this
        // state from `Done` in a monochrome terminal.
        NodeState::Failed => style::failed(),
        NodeState::Done => style::ok(),
        NodeState::Paused => style::dim(),
        _ => Style::default(),
    }
}

/// Hard-wrap `text` at `cols` display columns, keeping every line.
///
/// Columns, not characters: a title written in Chinese draws two cells per
/// character, so a line wrapped by counting characters runs past the glass and
/// is clipped by the terminal without a mark -- the same mistake ADR 21 names
/// for `fit`, and the one that leaves half a wide character and a neighbour's
/// numbers on the frame, because the console's model of the screen stops
/// agreeing with the cells that are actually lit.
pub fn wrap(text: &str, cols: usize) -> Vec<String> {
    let glass = cols.max(1);
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut width = 0;
        for c in line.chars() {
            let cell = UnicodeWidthChar::width(c).unwrap_or(0);
            if width + cell > glass && !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                width = 0;
                // The space that broke the line belongs to the line it broke:
                // carrying it into the next one indents a wrapped sentence one
                // column past the key it hangs under.
                if c == ' ' {
                    continue;
                }
            }
            current.push(c);
            width += cell;
        }
        lines.push(current);
    }
    lines
}

/// A label and the things it names, filled into lines that break between names
/// and never inside one.
///
/// `wrap` counts cells and knows nothing of words, which is right for a
/// sentence and wrong for a path: `f10.txt` split after the `f` reads as two
/// paths, and a person checking the report would go looking for a file called
/// `10.txt`. So a name moves whole to the next line, hung two cells in, the way
/// a continued list is set anywhere else.
fn named(said: &str, names: &[String], width: usize) -> Vec<String> {
    let mut lines = vec![String::from(said)];
    let mut first = true;
    for name in names {
        let piece = if first {
            format!(" {name}")
        } else {
            format!(", {name}")
        };
        let line = lines.last_mut().expect("the label is a line");
        if crate::fit::width_of(line) + crate::fit::width_of(&piece) <= width.max(1) {
            line.push_str(&piece);
        } else {
            // A name too long for the room left moves whole, and only a name
            // longer than the glass is left for `wrap` to break.
            lines.push(format!("  {name}"));
        }
        first = false;
    }
    lines
}

/// How many paths the report names before it counts the rest. A command that
/// builds a tree touches hundreds of files; the human needs to know which tree
/// moved, not to read every leaf, and the count is on the same line for the
/// question the names cannot answer.
const NAMED_PATHS: usize = 5;

/// A round's chrome line with its `round N` label picked out: the number
/// is where the eye lands when comparing rounds, while the note and the bill
/// stay quiet. The text is the fitted line's own.
fn chrome_round(text: String, dim: Style) -> Line<'static> {
    if let Some(rest) = text.strip_prefix("round ") {
        let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
        let at = "round ".len() + digits;
        if digits > 0 && text[at..].starts_with("  ") {
            return Line::from(vec![
                Span::styled(text[..at].to_string(), style::key()),
                Span::styled(text[at..].to_string(), dim),
            ]);
        }
    }
    Line::styled(text, dim)
}

/// The column the moves' kinds are drawn in: the longest kind, so the
/// sentences after them start at one place.
const KINDS_WIDTH: usize = 6;

/// One round's work and its bill, fitted to the window.
///
/// The work yields first -- `…` says it did -- because the bill is the reason
/// the line is printed at all, and a round whose note ate the numbers says it
/// was expensive without saying how.
/// One move and the key that takes it.
///
/// The key is written where the eye looks for a beginning, and the sentence
/// wraps under itself rather than under the key: a move is read as one thing to
/// do, and a second line that starts at the margin reads as a second move.
///
/// The kind is drawn in a column of its own between the key and the sentence,
/// one width for all four kinds, because three offers that differ only in what
/// taking them costs have to say that cost on the line the human compares:
/// `fix` writes, `check` runs, `read` looks, `commit` lands. A move the model
/// wrote without a kind leaves the column blank rather than guessing one.
fn move_rows(
    number: usize,
    mv: &pearl_core::next::Move,
    width: usize,
    dim: Style,
    keys: Keys,
) -> Vec<Line<'static>> {
    let badge = match mv.kind {
        Some(kind) => format!("{kind:<width$} ", width = KINDS_WIDTH),
        None => " ".repeat(KINDS_WIDTH + 1),
    };
    let lead = format!("{}{number} {badge}", key_name(keys));
    let hang = crate::fit::width_of(&lead);
    let room = width.saturating_sub(hang).max(1);
    wrap(&mv.said, room)
        .into_iter()
        .enumerate()
        .map(|(i, line)| {
            let pad = match i {
                0 => lead.clone(),
                _ => " ".repeat(hang),
            };
            Line::styled(format!("{pad}{line}"), dim)
        })
        .collect()
}

/// What the surface calls the modifier on the glass: `M-` where the human chose
/// an editor that writes meta that way, `Alt-` where they chose the plain
/// keyboard, whose own keys say `Alt`. The same key either way -- `Alt+1` and
/// `M-1` are one code -- so this is spelling, not behaviour.
pub fn key_name(keys: Keys) -> &'static str {
    match keys {
        Keys::Vim | Keys::Emacs => "M-",
        Keys::Plain => "Alt-",
    }
}

fn round_line(number: usize, note: &str, cost: &str, width: usize) -> String {
    let laid = lay_round(number, note, cost, width);
    format!(
        "{}{}{}{}",
        laid.lead,
        laid.note,
        " ".repeat(laid.gap),
        laid.cost
    )
}

/// A round's line in pieces: the `round 3` at the head, the note cut to its
/// room, the daylight and the bill. A bill that carries an outcome needs the
/// mark styled on its own, and taking the line apart again would be a guess.
struct RoundBox {
    lead: String,
    note: String,
    gap: usize,
    cost: String,
}

fn lay_round(number: usize, note: &str, cost: &str, width: usize) -> RoundBox {
    /// The least daylight between the work and its bill. Part of the chrome,
    /// not of the slack: a note long enough to fill its room used to end
    /// against the arrow, and `;}EOF↑5.0k` reads as one word.
    const GAP: usize = 2;
    let lead = format!("round {number}  ");
    // The bill stands in the same column the queue's readings stand in: one
    // margin in from the right, on every round. Numbers that start wherever
    // the note happened to end cannot be compared down a list of rounds, and
    // comparing rounds is what the column is for.
    let room =
        width.saturating_sub(2 + GAP + crate::fit::width_of(&lead) + crate::fit::width_of(cost));
    // Reads are counted in columns, and a break in the note is no column but
    // is still a break on the glass -- the older rows in a log carry notes
    // written before the runner kept them to one line.
    let note = crate::fit::middle(&pearl_core::one_line(note), room);
    let gap = GAP + room.saturating_sub(crate::fit::width_of(&note));
    RoundBox {
        lead,
        note,
        gap,
        cost: cost.to_string(),
    }
}

/// The round's bill as a drawn line.
///
/// A round whose tools did not do what was asked says so on its own line, in
/// the weight and the soft red the list gives a failed row: `✗ 101` beside the
/// `bash cargo test` that printed it. Weight rather than a coloured ground,
/// because a round's line is one of many a reader's eye passes over and a
/// background block there is noise (ADR 0024) -- and because a terminal with
/// no hue left still shows the heavier glyph. A round that worked says
/// nothing, so the page stays as quiet as it was.
fn bill_line(number: usize, paid: &Bill, width: usize) -> Line<'static> {
    let reading = match paid.estimate {
        Some(est) => format!(
            "{} [est ↑{} ↓{} {:.1}s]",
            paid.bill(),
            pearl_cost::tokens(est.up),
            pearl_cost::tokens(est.down),
            est.ms as f64 / 1000.0
        ),
        None => paid.bill(),
    };
    let mark = paid.outcome.as_ref().map(|outcome| outcome.mark());
    let note = match (&mark, paid.note.is_empty()) {
        (Some(mark), false) => format!("{}  {mark}", paid.note),
        (Some(mark), true) => mark.clone(),
        (None, _) => paid.note.clone(),
    };
    let laid = lay_round(number, &note, &reading, width);
    let rest = format!("{}{}{}", laid.note, " ".repeat(laid.gap), laid.cost);
    let digits = laid.lead.trim_start_matches("round ").len();
    let (head, tail) = laid.lead.split_at("round ".len() + digits);
    // The mark is at the note's tail and the cut keeps both ends, so the tail
    // of the cut is where it survives. A note squeezed past the mark loses it
    // and is printed plain: a `✗` on the wrong words would be a lie.
    let body = match mark.filter(|mark| rest.contains(mark.as_str())) {
        Some(mark) => {
            let at = rest.rfind(mark.as_str()).unwrap_or(0);
            let cut = at + mark.len();
            vec![
                Span::styled(rest[..at].to_string(), style::dim()),
                Span::styled(rest[at..cut].to_string(), style::failed()),
                Span::styled(rest[cut..].to_string(), style::dim()),
            ]
        }
        None => vec![Span::styled(rest, style::dim())],
    };
    let mut spans = vec![Span::styled(head.to_string(), style::key())];
    spans.push(Span::styled(tail.to_string(), style::dim()));
    spans.extend(body);
    Line::from(spans)
}

/// The round in hand, before there is a bill to print. It ends in the same
/// column a bill ends in, but says `so far` rather than showing tokens nobody
/// has billed yet: the number is the human's wait, not a charge.
fn live_line(number: usize, ms: u64, first: Option<u64>, width: usize) -> String {
    // Whole seconds, not tenths: a report that changed ten times a second
    // would lay itself out ten times a second for a digit nobody can read at
    // that rate. The queue's row keeps the finer reading; this one counts the
    // wait at the pace a person reads it. The first token is the exception:
    // it usually lands inside the first second, where tenths are the reading.
    let seconds = ms / 1_000;
    let time = if seconds < 60 {
        format!("{seconds}s")
    } else {
        format!("{}m{:02}s", seconds / 60, seconds % 60)
    };
    let reading = match first {
        Some(ttft) => format!("{time} so far · first {:.1}s", ttft as f64 / 1000.0),
        None => format!("{time} so far"),
    };
    round_line(number, "in flight", &reading, width)
}

/// Render the queue's current view into a frame: the list above, the report of
/// the focused task below. Reading is not a mode you enter.
/// How many rows each window gets. One function, because a page key that
/// jumps a different number of rows than the window shows is a page key that
/// lies about what a page is.
pub fn pane_rows(app: &App, height: u16) -> (u16, u16) {
    // A count, not the list: the panes are decided every frame, and the ids
    // were being walked and copied out of the queue just to be dropped the
    // line after. The count is the same walk without the allocation.
    let count = app.queue.view_len();
    // A hole is a row the list draws, so the list is sized with it: a pane that
    // counted only the queue's own rows would clip the hole it draws whenever
    // the list filled the pane exactly -- and the hole is the way back.
    let hole = app
        .queue
        .lifted()
        .is_some_and(|(_, parent, _)| {
            parent == app.queue.scope() || parent.is_some_and(|p| app.queue.shows(p))
        });
    let content_needed = u16::try_from(count)
        .unwrap_or(u16::MAX)
        .saturating_add(u16::from(hole));
    let half = (height / 2).max(2);
    let rows = match app.panes {
        // The box spends two rows on its borders; the content keeps the same
        // allowance it had under a single rule, so a full queue still shows
        // the rows it used to and a short one lets the report keep its share.
        Panes::Split => {
            let cap = half.saturating_sub(1).max(1);
            content_needed.clamp(1, cap).saturating_add(2).min(height)
        }
        Panes::Queue => height.saturating_sub(2).max(3).min(height),
        Panes::Report => 2,
    };
    (rows, height.saturating_sub(rows))
}

pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    // Two rings, one owner. The surface takes the rightmost column so a
    // character written there cannot arm the pending wrap, and each pane
    // keeps a bottom border for its rule. The rule's name and the rows it
    // heads are both drawn inside the surface's left column, so they line up
    // without either string having to carry a space of its own.
    let surface = Surface::new(area);
    let area = surface.content();
    let (rows, _) = pane_rows(app, area.height);
    let parts = Layout::vertical([Constraint::Length(rows), Constraint::Min(0)]).split(area);
    // Leave the measured windows where a wheel event can find them. The same
    // split the panes are drawn into is the one a pointer sees, so routing a
    // scroll by these rectangles agrees with what the eye was looking at.
    app.queue_rect.set(parts[0]);
    app.report_rect.set(parts[1]);
    render_list(app, frame, parts[0]);
    render_report(app, frame, parts[1]);
}

/// The short stretch of rule that opens a pane's name. The hint closes the
/// same line with a short stretch at the far right; opening the name the same
/// way frames what the rule labels instead of leaving the left end bare.
/// The leading column is the surface's now, not a space in this string.
const RULE_STUB: &str = "── ";

/// A topic whose rule also carries the keys that move the window it heads.
///
/// The hint sits at the rule's right end, opposite the name of what the window
/// shows, so the two read as one line: what this is on the left, what moves it
/// on the right. A window too narrow for both keeps the name and drops the
/// hint whole -- a caption cut mid-key teaches half a key, and `?` still has
/// the sentence. The row paid for these keys out of the width its operations
/// needed; the rule has the width anyway, because it is drawn either way.
///
/// Both ends breathe: a space between the name and its rule, two cells between
/// the rule and the hint, and two characters of rule left at the far corner,
/// because a hint that runs into the edge reads as a line that was severed
/// rather than one that ends. The gap is two cells rather than one: a rule's
/// own glyph bleeds into the cell beside it in most monospace fonts, and a
/// single space between `─` and a key is a space nobody can see.
fn headed(title: String, hint: Option<String>) -> Block<'static> {
    let mut block = Block::default()
        .borders(Borders::BOTTOM)
        .border_style(style::border());
    block = block.title_bottom(rule_title(&title));
    if let Some(hint) = hint {
        block = block.title_bottom(rule_hint(&hint).right_aligned());
    }
    block
}

/// A rule's opening name: the short dash stub is rule, the name is a heading.
fn rule_title(title: &str) -> Line<'static> {
    if title.is_empty() {
        return Line::default();
    }
    if let Some(rest) = title.strip_prefix(RULE_STUB) {
        Line::from(vec![
            Span::styled(RULE_STUB, style::border()),
            Span::styled(rest.to_string(), style::strong()),
        ])
    } else {
        Line::styled(title.to_string(), style::strong())
    }
}

/// The keys a window owns, painted as key-and-sentence pairs between the
/// rule's air and its closing stub. The text is the hint's own; only the
/// weight says where the fingers go.
fn rule_hint(hint: &str) -> Line<'static> {
    let (body, tail) = match hint.strip_suffix(" ──") {
        Some(body) => (body, Some(" ──")),
        None => (hint, None),
    };
    let lead_len = body.len() - body.trim_start_matches(' ').len();
    let (lead, rest) = body.split_at(lead_len);
    let sep = pearl_core::FIELD_SEP;
    let mut spans: Vec<Span<'static>> = Vec::new();
    if !lead.is_empty() {
        spans.push(Span::raw(lead.to_string()));
    }
    for (i, item) in rest.split(sep).enumerate() {
        if i > 0 {
            spans.push(Span::styled(sep.to_string(), style::dim()));
        }
        if let Some((key, said)) = item.split_once(' ') {
            spans.push(Span::styled(key.to_string(), style::key()));
            spans.push(Span::styled(format!(" {said}"), style::dim()));
        } else {
            spans.push(Span::styled(item.to_string(), style::key()));
        }
    }
    if let Some(tail) = tail {
        spans.push(Span::styled(tail.to_string(), style::border()));
    }
    Line::from(spans)
}

/// The queue's frame: a rounded box around the working list. The report
/// stays unboxed so a pointer can select across its lines; the queue is the
/// one pane that is a discrete list and earns a card of its own.
/// The queue's title is the one light the surface moves: `phase` is the event
/// loop's pulse while work is running and zero when it rests, so the sweep
/// says "something is going" in the pane that says it, and the wordmark, the
/// header and the rows all stay still. Its stub is one dash rather than the
/// report's two, so the rounded corner reads as the frame it is.
fn queue_block(title: String, hint: Option<String>, phase: u64) -> Block<'static> {
    let title = match title.strip_prefix(RULE_STUB) {
        Some(rest) => {
            let mut spans = vec![Span::styled("─ ", style::border())];
            if phase > 0 {
                spans.extend(style::shimmer_spans(rest, style::dim(), phase));
            } else {
                spans.push(Span::styled(rest.to_string(), style::strong()));
            }
            Line::from(spans)
        }
        None => rule_title(&title),
    };
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(style::border())
        .title_top(title);
    if let Some(hint) = hint {
        block = block.title_top(rule_hint(&hint).right_aligned());
    }
    block
}

/// The hint, dressed for the rule: padded by a space at each end and closed by
/// a short stretch of rule so the line ends rather than runs out. Kept only if
/// the rule can hold it beside its name with a stretch of rule between them.
/// Whole or nothing: half a hint is a key nobody presses.
fn hint_that_fits(area: Rect, title: &str, hint: String) -> Option<String> {
    let dressed = format!("  {hint} ──");
    let need = crate::fit::width_of(title) + crate::fit::width_of(&dressed) + 3;
    (need <= area.width as usize).then_some(dressed)
}

/// A laid-out report and the readings it was laid out from. Kept between
/// frames because a live round redraws while it runs whether or not a word
/// changed, and laying out an answer costs about a hundred times the answer's
/// own size in small allocations -- for a forty-kilobyte answer, three and a
/// half thousand of them, every frame, on a screen nobody is typing on.
#[derive(Debug, Clone)]
pub struct Laid {
    /// Everything the rows were made of, in one number: the node's words and
    /// its state, the width they were fitted to, and whether thinking is shown.
    digest: u64,
    lines: std::sync::Arc<Vec<Line<'static>>>,
    /// The row the answer begins on, once the task has settled: the window
    /// rests there rather than at the bottom of a long answer.
    answer: Option<usize>,
}

/// Fold one reading into a digest. FNV-1a: no allocation, and a collision
/// costs a stale row until the next change rather than a wrong one forever.
fn fold(hash: u64, bytes: &[u8]) -> u64 {
    let mut h = hash;
    for byte in bytes {
        h ^= u64::from(*byte);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn fold_u64(hash: u64, value: u64) -> u64 {
    fold(hash, &value.to_le_bytes())
}

fn fold_u32(hash: u64, value: u32) -> u64 {
    fold(hash, &value.to_le_bytes())
}

/// A `Display` sink writing into a stack buffer: an id is thirty-six bytes,
/// and a `String` per row per frame is the bill this cache is here to stop.
struct Folding<'a> {
    buf: &'a mut [u8; 64],
    at: usize,
}

impl std::fmt::Write for Folding<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let bytes = s.as_bytes();
        if self.at + bytes.len() > self.buf.len() {
            return Err(std::fmt::Error);
        }
        self.buf[self.at..self.at + bytes.len()].copy_from_slice(bytes);
        self.at += bytes.len();
        Ok(())
    }
}

/// The id folded without an allocation, as the bytes `Display` writes.
fn fold_id(hash: u64, id: pearl_core::NodeId) -> u64 {
    let mut buf = [0u8; 64];
    let at = {
        let mut sink = Folding {
            buf: &mut buf,
            at: 0,
        };
        let _ = std::fmt::Write::write_fmt(&mut sink, format_args!("{id}"));
        sink.at
    };
    fold(hash, &buf[..at])
}

/// The state as one byte: the tag reaches the digest without a clone, and a
/// row that changed state is a row whose glyph and weight both move.
fn state_tag(state: NodeState) -> u8 {
    match state {
        NodeState::Queued => 0,
        NodeState::Running => 1,
        NodeState::AwaitingInput => 2,
        NodeState::Paused => 3,
        NodeState::Done => 4,
        NodeState::Failed => 5,
        NodeState::Cancelled => 6,
    }
}

/// Every figure a row's readings are drawn from: the ledger is printed from
/// the cost's own counts, and a cost that grew while the digest stood still is
/// a row that keeps saying it never folded.
fn fold_cost(hash: u64, cost: &pearl_cost::Cost) -> u64 {
    let mut h = fold_u32(hash, cost.rounds);
    h = fold_u32(h, cost.up);
    h = fold_u32(h, cost.down);
    h = fold_u32(h, cost.cached);
    h = fold_u32(h, cost.images);
    h = fold_u64(h, cost.ms);
    h = fold_u32(h, cost.folded);
    h = fold_u32(h, cost.window_full);
    h = fold_u32(h, cost.left_out);
    fold_u64(h, cost.actual_usd_nano.unwrap_or(0))
}

/// The report as the pane draws it: the whole document, in order, whether or
/// not it fits. The pane shows the window its offset names, and a story can
/// read what is beyond the glass without a terminal to scroll.
///
/// The rows are the same rows on a screen that changed nothing, so they are
/// laid out once and handed back until something they were made of moves.
pub fn report_lines(app: &App, width: usize) -> std::sync::Arc<Vec<Line<'static>>> {
    let queue = &app.queue;
    // The node is read through the lock rather than copied out of it: a row
    // that has run twenty rounds carries every note, the answer and the
    // thinking, and the window asks for it ten times a second to draw the same
    // words.
    queue.with_task_guarded(queue.focus().unwrap_or_default(), |node, guarded| {
        let mut digest = 0xcbf2_9ce4_8422_2325;
        digest = fold(digest, &width.to_le_bytes());
        digest = fold(digest, &[u8::from(app.show_thinking)]);
        // The moves are drawn on their keys, and the keys are spelled the way
        // the human's editor spells meta: a style changed mid-run changes the
        // rows, or the pane would keep `Alt-1` under an emacs hand.
        digest = fold(
            digest,
            crate::view::key_name(app.settings.keys()).as_bytes(),
        );
        if let Some(n) = node {
            digest = fold(digest, n.title.as_bytes());
            digest = fold(digest, badge_of(n, guarded).as_bytes());
            // A shut place above the row changes its badge, so the walk to
            // the root is part of what the report is made of.
            digest = fold(digest, &[u8::from(guarded)]);
            // The badge reads the two facts below, so a change to either has
            // to reach the digest even when the glyph itself stays put.
            digest = fold(digest, &n.changed.unwrap_or(0).to_le_bytes());
            digest = fold(digest, &n.commits.unwrap_or(0).to_le_bytes());
            // The live round is drawn in the report. Its clock is folded by
            // the second: the pane asks for the same rows ten times a second,
            // and a tick finer than the reading would lay out an unchanged
            // answer again and again just to print the same number.
            digest = fold(
                digest,
                &n.round_ms().unwrap_or(0).div_euclid(1_000).to_le_bytes(),
            );
            digest = fold(digest, &(n.bills.len() as u64).to_le_bytes());
            for words in [
                n.result.as_deref(),
                n.error.as_deref(),
                n.activity.as_deref(),
                n.reasoning.as_deref(),
            ] {
                digest = fold(digest, words.unwrap_or("").as_bytes());
            }
            for bill in &n.bills {
                digest = fold(digest, bill.note.as_bytes());
                // Whether the round worked is written after the bill was
                // charged -- the tools run once the completion has landed --
                // so the note alone does not move when the runner fills this
                // in. Tagged, so a round that failed reads differently from
                // one that has said nothing yet, and the `✗` reaches the
                // glass the frame it lands rather than the next change.
                match &bill.outcome {
                    Some(outcome) => {
                        digest = fold(digest, &[1]);
                        digest = fold(digest, outcome.mark().as_bytes());
                    }
                    None => digest = fold(digest, &[0]),
                }
            }
            // The ledger is drawn from the cost's own counts, and a cost that
            // grew without the digest growing is a row that keeps saying it
            // never folded.
            digest = fold(digest, &n.cost.folded.to_le_bytes());
            digest = fold(digest, &n.cost.window_full.to_le_bytes());
            digest = fold(digest, &n.cost.left_out.to_le_bytes());
            for notice in &n.notices {
                digest = fold(digest, notice.as_bytes());
            }
            for image in &n.images {
                digest = fold(digest, image.label.as_bytes());
                digest = fold(digest, image.name.as_bytes());
            }
            // The promise line is drawn above the rounds and only from a plan:
            // an unpriced row draws none at all, so the plan landing is the
            // one move that changes what stands above the bills.
            digest = fold(digest, &[u8::from(n.plan.is_some())]);
            if let Some(plan) = n.plan {
                digest = fold(digest, &plan.rounds.to_le_bytes());
                digest = fold(digest, &plan.tokens.to_le_bytes());
                digest = fold(digest, &plan.minutes.to_le_bytes());
            }
            digest = fold(digest, n.question.as_deref().unwrap_or("").as_bytes());
            for path in &n.changed_paths {
                digest = fold(digest, path.as_bytes());
            }
            if let Some(wt) = n.worktree.as_deref() {
                digest = fold(digest, wt.repo.as_bytes());
                digest = fold(digest, wt.path.as_bytes());
                digest = fold(digest, wt.branch.as_bytes());
            }
            // The words the human steered with are drawn from `said`, which
            // only moves when the boundary drains the steering -- so a second
            // sentence read at the same length would lay out the first one's
            // report again and the human reads back a row obeying a sentence
            // they cannot see. Folded in order, and counted, so the same words
            // said twice do not fold the same as once.
            digest = fold_u64(digest, n.said.len() as u64);
            for said in &n.said {
                digest = fold(digest, said.as_bytes());
                digest = fold(digest, &[0]);
            }
        }
        let laid = app.report.borrow();
        if let Some(laid) = laid.as_ref()
            && laid.digest == digest
        {
            return std::sync::Arc::clone(&laid.lines);
        }
        let (lines, answer) = lay_out(app, node, width);
        let lines = std::sync::Arc::new(lines);
        drop(laid);
        *app.report.borrow_mut() = Some(Laid {
            digest,
            lines: std::sync::Arc::clone(&lines),
            answer,
        });
        lines
    })
}

/// The report's rows from the last drawing, if one has laid them out. The
/// whole document, not only the window the glass showed: a snapshot hands
/// the pages past the pane to a reader with no terminal to scroll.
pub(crate) fn cached_report_lines(app: &App) -> Option<std::sync::Arc<Vec<Line<'static>>>> {
    app.report
        .borrow()
        .as_ref()
        .map(|laid| std::sync::Arc::clone(&laid.lines))
}

/// The rows themselves, from the node as it stood when they were asked for.
fn lay_out(
    app: &App,
    node: Option<&pearl_core::Node>,
    width: usize,
) -> (Vec<Line<'static>>, Option<usize>) {
    let thought = node.and_then(|n| n.reasoning.clone());
    // The model's answer ends with the block naming its moves, and the block is
    // not part of the answer: it is read out here, so the words are drawn as
    // the model meant them and the moves are drawn as keys instead of as a code
    // block nobody can press.
    let (said, moves) = match node.and_then(|n| n.result.as_deref()) {
        Some(result) => {
            let (said, offer) = pearl_core::next::split(result);
            let moves = offer.moves;
            (Some(said.to_string()), moves)
        }
        None => (None, Vec::new()),
    };
    let answer = said
        .or_else(|| node.and_then(|n| n.error.clone()))
        .or_else(|| node.and_then(|n| n.activity.clone()))
        .unwrap_or_else(|| String::from("no report yet"));
    // Thinking reads before the answer and dimmer than it: it is how the
    // answer was reached, not the answer, and the eye lands on the answer.
    let dim = style::dim();
    let mut lines: Vec<Line<'static>> = Vec::new();
    // Pictures the human handed this row. They are evidence, not part of the
    // answer, so they read before it and in the dim style: the eye still lands
    // on what the model said about them.
    if let Some(n) = node
        && !n.images.is_empty()
    {
        for image in &n.images {
            let said = format!(
                "📎 {} {} · {} KB",
                image.label,
                image.name,
                image.size.saturating_add(512) / 1024
            );
            for piece in wrap(&said, width) {
                lines.push(Line::styled(piece, dim));
            }
        }
        lines.push(Line::default());
    }
    // What the human steered this row with, before the bills those rounds ran
    // up: it is what the money was spent on. The words stay after the boundary
    // has read them into the conversation, because the row is then obeying a
    // sentence that is no longer anywhere on the screen -- a human checking
    // whether they said "serde" or "serde_json" had no way to tell, and said
    // it again.
    if let Some(n) = node
        && !n.said.is_empty()
    {
        lines.push(Line::styled(String::from("you said"), style::key()));
        for said in &n.said {
            let said = format!("· {said}");
            for piece in wrap(&said, width) {
                lines.push(Line::styled(piece, dim));
            }
        }
        lines.push(Line::default());
    }
    // Each round's own bill, before the answer it paid for. A task's total
    // tells you what it cost; the bills tell you which round was expensive.
    if let Some(n) = node {
        // What the row said the work would cost, above what each round has
        // paid for it: a promise read after the spend is not a promise. Only a
        // plan makes a promise line. An unpriced row draws none -- "estimating"
        // and "nothing" were one absence said two ways, and the top of the
        // report changed its words while the bills under it stood still, which
        // reads as an estimate that moved.
        if let Some(wt) = n.worktree.as_deref() {
            lines.push(Line::from(vec![
                Span::styled("worktree", style::key()),
                Span::styled(format!("  {} · {} · {}", wt.repo, wt.path, wt.branch), dim),
            ]));
        }
        if let Some(plan) = n.plan {
            lines.push(Line::from(vec![
                Span::styled("promised", style::key()),
                Span::styled(format!(" {plan}"), dim),
            ]));
        }
        for (i, bill) in n.bills.iter().enumerate() {
            // The bill comes back already dressed: the round's number on its
            // key, the note on the quiet style, and the mark of a round that
            // did not work on its own.
            lines.push(bill_line(i + 1, bill, width));
        }
        // A bill is written at the end of a round, so without this line the
        // report goes quiet for the whole wait the human is living through.
        // The activity says what the runner asked for; this says how long it
        // has been asking, in the column the bill will occupy when it lands.
        if n.state == pearl_core::NodeState::Running
            && let Some(ms) = n.round_ms()
        {
            lines.push(chrome_round(
                live_line(n.bills.len() + 1, ms, n.round_ttft_ms(), width),
                dim,
            ));
        }
        if !n.bills.is_empty() || n.round_ms().is_some() {
            lines.push(Line::default());
        }
    }
    // What the row's own history cost it, said once for the whole row: the
    // fold is invisible in every round's bill, because a folded round and an
    // unfolded one are billed the same way and only the size differs. Two
    // readings, both of which a person acts on -- how much of what it sent the
    // cache had already, and whether the fold kept up with the night -- and
    // neither printed until it has something to say.
    if let Some(n) = node
        && let Some(ledger) = n.cost.ledger()
    {
        lines.push(Line::from(vec![
            Span::styled("ledger", style::key()),
            Span::styled(format!("  {ledger}"), dim),
        ]));
        lines.push(Line::default());
    }
    // What the environment did to this task: a write the sandbox refused, a
    // history folded to fit the window. Neither is the model's words, and an
    // answer shaped by them is not the whole record without them.
    if let Some(n) = node
        && !n.notices.is_empty()
    {
        lines.push(Line::styled(String::from("noted"), style::key()));
        for notice in &n.notices {
            // The bullet hangs two cells in, the way the round bills do, so
            // the eye that scans the left edge finds the topic once.
            let said = format!("· {notice}");
            lines.extend(wrap(&said, width).into_iter().map(|l| Line::styled(l, dim)));
        }
        lines.push(Line::default());
    }
    // What the row did to the tree, said before its answer: an answer is
    // words, and the fact a human checks first is whether anything is
    // different now. A row that ended with the tree as it found it says so,
    // because that is the commonest way a row ends with nothing to show.
    if let Some(n) = node
        && n.state == pearl_core::NodeState::Done
        && let Some(paths) = n.changed
    {
        let mut said = match paths {
            0 => String::from("nothing in the tree changed"),
            1 => String::from("one path changed"),
            n => format!("{n} paths changed"),
        };
        let mut names: Vec<String> = n.changed_paths.iter().take(NAMED_PATHS).cloned().collect();
        let rest = (paths as usize).saturating_sub(names.len());
        if rest > 0 {
            names.push(format!("and {rest} more"));
        }
        if !names.is_empty() {
            said.push(':');
        }
        // A row that promised three rounds, spent one and changed nothing is
        // the shape of an answer that announced work instead of doing it --
        // and of a question that was answered, which is why this states the
        // numbers and not a judgement. The two are one line apart on the
        // screen, which is what lets a person tell them apart at a glance.
        if paths == 0
            && let Some(plan) = n.plan
            && plan.rounds > n.cost.rounds
        {
            said.push_str(&format!(
                "; promised ~{} rounds, spent {}",
                plan.rounds, n.cost.rounds
            ));
        }
        for line in named(&said, &names, width) {
            for piece in wrap(&line, width) {
                lines.push(Line::styled(piece, dim));
            }
        }
        lines.push(Line::default());
    }
    // What the row leaves the row after it: the line a later request reads
    // instead of these rounds. Drawn because it is a promise about what the
    // next row will know, and a promise the human cannot read is one they
    // cannot tell was kept.
    if let Some(n) = node
        && let Some(handover) = &n.handover
    {
        for said in wrap(handover, width) {
            lines.push(Line::styled(said, dim));
        }
        lines.push(Line::default());
    }
    let mut answer_at = lines.len();
    // A question standing is the news. The row names it in one line; the
    // report carries it whole -- the options a question offers are the words
    // the answer is chosen from, and a first line alone is a question half
    // asked. It reads before the activity under it, because answering it is
    // what the human is here to do.
    if let Some(n) = node
        && n.state == NodeState::AwaitingInput
        && let Some(question) = n.question.as_deref()
    {
        lines.push(Line::styled(String::from("question"), style::key()));
        lines.extend(wrap(question, width).into_iter().map(|l| Line::from(l)));
        lines.push(Line::default());
    }
    if let (Some(t), true) = (&thought, app.show_thinking) {
        lines.push(Line::styled(String::from("thinking"), style::key()));
        // Thinking is drawn plainly: it is how the answer was reached, and the
        // marks in it are the model thinking aloud rather than a document.
        lines.extend(wrap(t, width).into_iter().map(|l| Line::styled(l, dim)));
        lines.push(Line::default());
        // The header belongs to the answer: a window that started under it
        // would open on the first sentence without saying what it is.
        answer_at = lines.len();
        lines.push(Line::styled(String::from("answer"), style::strong()));
    }
    // The answer is the terminal's own ink: it is what the human came to
    // read, and a colour of its own made it dimmer than the chrome around it.
    let failed = node.is_some_and(|n| n.state == NodeState::Failed);
    // A failed answer is not painted in a colour of ours either: the `✗` and
    // the words carry the failure, and a red on a theme whose errors are orange
    // is a colour that means something else.
    let ink = if failed {
        style::strong()
    } else {
        Style::default()
    };
    // The answer is drawn through its own marks: a topic, a list and a code
    // block arrive as the model wrote them, and the human reads a document
    // rather than the syntax of one. Every row still comes back no wider than
    // the pane, because a line the terminal clips at a cell it did not choose
    // is how a wide character loses its second half.
    lines.extend(crate::marks::lines(&answer, width, ink));
    // A running task has no answer to rest on: its activity line is the news,
    // and the window keeps following the bottom until the task settles.
    let settled = node.is_some_and(|n| n.is_settled());
    // The moves come after the answer because that is where the reading ends:
    // the human finishes the words and the next thing on the page is what to do
    // with them. Each one sits on its key, so the offer is visible before it
    // is pressed. A task still running offers nothing -- no answer is written.
    if settled && !moves.is_empty() {
        lines.push(Line::default());
        for (i, mv) in moves.iter().enumerate() {
            lines.extend(move_rows(i + 1, mv, width, dim, app.settings.keys()));
        }
    }
    (lines, settled.then_some(answer_at))
}

/// Where the report's window starts, in document rows. One function, because
/// a window that starts anywhere but here is a window the selection and the
/// drawing would disagree about.
pub fn report_offset(app: &App, height: usize, len: usize) -> usize {
    // A window is exactly `height` rows tall and slides over the document, so
    // it can only sit where a whole screen still fits. Past the first screen
    // there is no place further back: clamped as a distance from the end of
    // the text, the window shrank as it went and finished in blank pages.
    let room = len.saturating_sub(height);
    // A settled task is read from its answer. The rounds and the notes are how
    // the answer was reached, and a window that opens on the last line of a
    // long answer opens in the middle of it. Following the task while it runs
    // still means the bottom, because there is no answer yet and the newest
    // line is the news.
    if app.report_held() == 0
        && !app.report_moved
        && let Some(answer) = report_answer(app)
    {
        return answer.min(room);
    }
    len.saturating_sub(app.report_held().min(room))
        .saturating_sub(height)
}

/// Where a settled task's answer begins in the report's rows, when the pane is
/// following and has one: the resting place of the window after a task ends.
pub fn report_answer(app: &App) -> Option<usize> {
    app.report.borrow().as_ref().and_then(|laid| laid.answer)
}

fn render_report(app: &App, frame: &mut Frame, area: Rect) {
    // Only the title needs the node, and a title is one word: the node itself
    // is read through the queue rather than copied into every frame.
    let thought = app
        .queue
        .focus()
        .map(|id| {
            app.queue
                .with_task(id, |node| node.and_then(|n| n.reasoning.clone()))
        })
        .unwrap_or_default();
    // The topic's rule is the same whatever the title says, so the width the
    // text wraps at is known before the title is: the count of lines decides
    // how far back "the oldest line" is, and only the drawing can count them.
    // The pane is a box whose bottom ring is the rule; its content is the
    // rectangle inside that ring, with no space borrowed from the words.
    let pane = Region::new(area).border(Insets::new(0, 0, 1, 0));
    let inner = pane.content();
    let lines = report_lines(app, pane.width());
    app.report_len.set(lines.len());
    // A page is the pane's own height, so a page key moves the window by
    // exactly one screenful. Measured here because the drawing is the only
    // place that knows how many rows the pane got.
    let page = (inner.height as usize).max(1);
    app.report_page.set(page);
    let start = report_offset(app, page, lines.len());
    let end = (start + page).min(lines.len());
    let back = lines.len().saturating_sub(end);
    let mut title = format!("{RULE_STUB}report ");
    if let Some(t) = &thought {
        title = if app.show_thinking {
            format!("{RULE_STUB}report (thinking open) ")
        } else {
            format!(
                "{RULE_STUB}report (+thinking, {} lines) ",
                t.lines().count()
            )
        };
    }
    if back > 0 {
        title = format!("{title}(+{back} newer) ");
    }
    let (_, motions) = app.motion_hints();
    let block = headed(title.clone(), hint_that_fits(area, &title, motions));
    let shown: Vec<Line> = lines[start..end].to_vec();
    frame.render_widget(block, pane.border_box());
    frame.render_widget(Paragraph::new(shown), inner);
}

/// The queue as the pane draws it: one row per task, in order, whether or not
/// the pane is tall enough. The cursor glyph follows the focus, so a copy of
/// the rows reads the way the screen did.
pub fn list_lines(queue: &Queue, width: usize) -> Vec<String> {
    list_rows(queue, width)
        .into_iter()
        .map(|(_, text)| text)
        .collect()
}

/// Whether the hand's hole has a row to be drawn in.
///
/// The hole belongs to the level the row came from, and that level is on the
/// screen when its own rows are: the level on screen itself, or, at the root,
/// any topic -- the list draws a topic's parts under it, so a part lifted out
/// of one keeps its hole where the hand found it. A root row lifted while the
/// human looks inside a topic has no row of its level on the screen, and a hole
/// at the bottom of someone else's topic would say it came from there.
fn hole_has_a_row(view: &ViewRows, parent: Option<pearl_core::NodeId>) -> bool {
    parent == view.scope() || parent.is_some_and(|p| view.shows(p))
}

/// The rows the list draws, and the node each is for. A lifted row leaves a
/// placeholder behind: the hole and its title stay on the screen, but no
/// cursor can stand in it, because the row is in the hand.
pub fn list_rows(queue: &Queue, width: usize) -> Vec<(Option<pearl_core::NodeId>, String)> {
    queue.with_view_rows(|view| {
        list_rows_in(&view, width)
            .into_iter()
            .map(|(id, row)| (id, row.text))
            .collect()
    })
}

/// The same rows from the borrowed view, so a frame that draws the list once
/// clones no node out of the tree for the offset, the count and the hole.
fn list_rows_in(view: &ViewRows, width: usize) -> Vec<(Option<pearl_core::NodeId>, RowView)> {
    let focus = view.focus();
    let mut rows: Vec<(Option<pearl_core::NodeId>, RowView)> = view
        .nodes()
        .map(|node| (Some(node.id), row_view(view, node, width, focus)))
        .collect();
    if let Some((at, row)) = hole_row(view, width) {
        rows.insert(at.min(rows.len()), (None, row));
    }
    rows
}

/// One drawn row, laid out and ready to paint.
#[derive(Debug, Clone)]
struct DrawnRow {
    id: Option<pearl_core::NodeId>,
    row: RowView,
    /// The weight the whole line wears: the cursor's, the dim of a place the
    /// work opened, or none.
    base: Style,
    /// The badge's own weight, when the row has one.
    badge: Option<Style>,
}

/// The list's rows and the readings they were laid out from.
///
/// A row is laid out once and kept until something it was made of moves. The
/// keys are checked against the tree's write revision; a running row's clock
/// moves its own key and nothing else's, so a live round re-lays one row
/// instead of the whole list, and a frame that moved nothing hands back what
/// it drew before without taking the tree's lock or walking a node. The flat
/// text a task reads back is built on demand from the same rows.
#[derive(Debug, Clone)]
pub struct Listed {
    revision: u64,
    clock: u64,
    width: usize,
    ids: Vec<pearl_core::NodeId>,
    keys: Vec<u64>,
    node_rows: Vec<std::sync::Arc<DrawnRow>>,
    rows: std::sync::Arc<Vec<std::sync::Arc<DrawnRow>>>,
    text: std::cell::RefCell<Option<std::sync::Arc<String>>>,
    nodes_len: usize,
    focus_row: usize,
}

/// What a frame draws: the cached rows, where the cursor stands among them,
/// and how many rows the level holds.
struct Shown {
    rows: std::sync::Arc<Vec<std::sync::Arc<DrawnRow>>>,
    nodes_len: usize,
    focus_row: usize,
}

/// Every field a drawn row is made of, as one number. Two rows with the same
/// key lay out to the same cells and wear the same weights, so the drawn one
/// is handed back without being built again.
fn row_key(
    view: &ViewRows,
    node: &pearl_core::Node,
    width: usize,
    focus: Option<pearl_core::NodeId>,
) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    hash = fold_u64(hash, width as u64);
    hash = fold_id(hash, node.id);
    let at_focus = Some(node.id) == focus;
    let guarded = view.guarded(node.id);
    hash = fold(hash, badge_of(node, guarded).as_bytes());
    hash = fold(
        hash,
        &[
            state_tag(node.state),
            u8::from(at_focus),
            u8::from(guarded),
            u8::from(node.held),
            u8::from(node.opened_after.is_some()),
            u8::from(node.form == Form::Topic),
            u8::from(node.dropping),
        ],
    );
    hash = fold(hash, node.title.as_bytes());
    hash = fold(
        hash,
        node.worktree
            .as_deref()
            .map(worktree_mark)
            .unwrap_or_default()
            .as_bytes(),
    );
    hash = fold_u64(hash, view.depth_of(node.parent) as u64);
    hash = fold_u64(hash, view.settled_children(node) as u64);
    hash = fold_u64(hash, node.children.len() as u64);
    hash = fold_u32(hash, node.changed.unwrap_or(0));
    hash = fold_u32(hash, node.commits.unwrap_or(0));
    hash = fold_u32(hash, node.steering.len() as u32);
    hash = fold(hash, node.question.as_deref().unwrap_or("").as_bytes());
    hash = fold_cost(hash, &node.cost);
    // A running row's wait is printed to the tenth of a second; its own key
    // carries the tick, and no other row's does.
    hash = fold_u64(
        hash,
        if node.state == NodeState::Running {
            node.worked_ms().div_euclid(100)
        } else {
            0
        },
    );
    hash = fold_u64(hash, node.bills.len() as u64);
    for bill in &node.bills {
        hash = fold_cost(hash, &bill.cost);
        hash = fold(hash, bill.note.as_bytes());
    }
    hash
}

/// The rows as the list draws them, handed back as they were while nothing
/// they were made of moved.
fn shown(app: &App, width: usize) -> Shown {
    let queue = &app.queue;
    let revision = queue.revision();
    let clock = queue.running_clock();
    if let Some(listed) = app.list.borrow().as_ref()
        && listed.revision == revision
        && listed.clock == clock
        && listed.width == width
    {
        return Shown {
            rows: std::sync::Arc::clone(&listed.rows),
            nodes_len: listed.nodes_len,
            focus_row: listed.focus_row,
        };
    }
    let previous = app.list.borrow().clone();
    let reusable = previous.as_ref().filter(|listed| listed.width == width);
    let (ids, keys, node_rows, rows, nodes_len, focus_row) = queue.with_view_rows(|view| {
        let focus = view.focus();
        let nodes_len = view.len();
        let focus_row = focus.and_then(|id| view.position(id)).unwrap_or(0);
        let mut ids = Vec::with_capacity(nodes_len);
        let mut keys = Vec::with_capacity(nodes_len);
        let mut node_rows = Vec::with_capacity(nodes_len);
        for (at, node) in view.nodes().enumerate() {
            let key = row_key(&view, node, width, focus);
            let kept = reusable.and_then(|listed| {
                (listed.keys.get(at) == Some(&key) && listed.ids.get(at) == Some(&node.id))
                    .then(|| std::sync::Arc::clone(&listed.node_rows[at]))
            });
            ids.push(node.id);
            keys.push(key);
            node_rows.push(kept.unwrap_or_else(|| std::sync::Arc::new(drawn_row(&view, node, width, focus))));
        }
        let mut rows: Vec<std::sync::Arc<DrawnRow>> = node_rows.clone();
        if let Some((at, row)) = hole_row(&view, width) {
            rows.insert(
                at.min(rows.len()),
                std::sync::Arc::new(DrawnRow {
                    id: None,
                    row,
                    base: crate::style::dim(),
                    badge: None,
                }),
            );
        }
        (ids, keys, node_rows, rows, nodes_len, focus_row)
    });
    let rows = std::sync::Arc::new(rows);
    *app.list.borrow_mut() = Some(Listed {
        revision,
        clock,
        width,
        ids,
        keys,
        node_rows,
        rows: std::sync::Arc::clone(&rows),
        text: std::cell::RefCell::new(None),
        nodes_len,
        focus_row,
    });
    Shown {
        rows,
        nodes_len,
        focus_row,
    }
}

/// The list as text, from the same rows the pane draws, flattened once per
/// change.
pub(crate) fn cached_list_text(app: &App, width: usize) -> std::sync::Arc<String> {
    let shown = shown(app, width);
    if let Some(listed) = app.list.borrow().as_ref()
        && let Some(text) = listed.text.borrow().as_ref()
    {
        return std::sync::Arc::clone(text);
    }
    let text = std::sync::Arc::new(
        shown
            .rows
            .iter()
            .map(|drawn| drawn.row.text.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
    );
    if let Some(listed) = app.list.borrow().as_ref() {
        *listed.text.borrow_mut() = Some(std::sync::Arc::clone(&text));
    }
    text
}

/// One row's words and weights. The cursor and the dim of a row the work
/// opened are decided here, where the node is already in hand, so the frame
/// that draws the row needs no second read of the tree.
fn drawn_row(
    view: &ViewRows,
    node: &pearl_core::Node,
    width: usize,
    focus: Option<pearl_core::NodeId>,
) -> DrawnRow {
    let row = row_view(view, node, width, focus);
    let at_focus = Some(node.id) == focus;
    let base = if at_focus {
        crate::style::cursor()
    } else {
        Style::default()
    };
    let mine = node.opened_after.is_some()
        && !matches!(
            node.state,
            NodeState::Running | NodeState::Failed | NodeState::AwaitingInput
        )
        && !at_focus;
    let badge = if mine {
        style::dim()
    } else {
        badge_style(node, view.guarded(node.id))
    };
    let base = if mine { style::dim() } else { base };
    DrawnRow {
        id: Some(node.id),
        row,
        base,
        badge: Some(badge),
    }
}

/// The placeholder a row in hand leaves, where it lands among the level's
/// rows, or nothing when the hand is empty or its level is not on screen.
fn hole_row(view: &ViewRows, width: usize) -> Option<(usize, RowView)> {
    let (id, parent, index) = view.lifted()?;
    let node = view.get(id)?;
    let title = node.title.lines().next().unwrap_or_default().to_string();
    // A hole is a row standing where its row stood, so it wears what the row
    // wears in the first cell: the cross for a place, the state's mark for a
    // task. A place has no state, and a hole that wore `·` said the hand held
    // a row the runner was about to lift -- which is the one thing a place
    // never is.
    let mark = match node.form {
        Form::Topic => "◈",
        _ => "◌",
    };
    // The level's own rows in drawing order, so the placeholder lands where
    // the row will go back rather than after its neighbours' children.
    if !hole_has_a_row(view, parent) {
        return None;
    }
    let at = view
        .nodes()
        .enumerate()
        .filter(|(_, n)| n.parent == parent)
        .nth(index)
        .map(|(position, _)| position)
        .unwrap_or_else(|| {
            // The node was the level's only row, so nothing of that level is
            // left to stand after: the hole goes under the row that held it --
            // a topic's own row, or the end of the roots.
            //
            // "Under" is the whole of that row, not its first line: a topic
            // draws its parts beneath itself, so the hole of a row taken from
            // after that topic belongs after the parts too. Landing between
            // the topic and its first part said the row came from inside it.
            (0..view.len())
                .rev()
                .find(|position| {
                    view.node(*position)
                        .is_some_and(|n| n.parent == parent)
                })
                .or_else(|| {
                    parent.and_then(|p| {
                        view.nodes()
                            .enumerate()
                            .position(|(_, n)| n.id == p)
                    })
                })
                .map_or(view.len(), |position| past_subtree(view, position))
        });
    // The hole is drawn where the row stood, so it steps in under its topic the
    // way the row does: an indent of its own is the only thing that says "this
    // one lives inside that one" now that the row itself is off the list.
    // The hole keeps the cursor's column empty, as it did while the row that
    // lived there wore the cursor: the badge of a hole stands where the badges
    // of the rows around it stand.
    let indent = "  ".repeat(view.depth_of(parent));
    let line = format!(
        "  {indent}{mark} {} (in hand)",
        crate::fit::head(&title, width.saturating_sub(16 + indent.len()))
    );
    Some((
        at.min(view.len()),
        RowView {
            text: line,
            badge_at: None,
            hint: None,
            tail_at: None,
        },
    ))
}

/// The row just past the last row of `at`'s subtree, in the list's order.
///
/// The view is depth first, so a topic's parts follow it directly. A hole that
/// wants to stand after a topic has to step over them: an insert at the
/// topic's own row plus one lands between the topic and its first part, which
/// reads as a row taken out of that topic rather than one taken from below it.
fn past_subtree(view: &ViewRows, at: usize) -> usize {
    let mut end = at + 1;
    let Some(held) = view.node(at) else {
        return end;
    };
    // Within the topic's own subtree every ancestor is in the view, because a
    // node is only drawn with the chain that reaches it.
    let under = |mut node: Option<pearl_core::NodeId>| {
        while let Some(parent) = node {
            if parent == held.id {
                return true;
            }
            node = view.get(parent).and_then(|n| n.parent);
        }
        false
    };
    while view.node(end).is_some_and(|n| under(n.parent)) {
        end += 1;
    }
    end
}

/// One drawn row and the cells the surface paints differently: the state
/// badge, the `(v shows it all)` hint, and the right-aligned readings. The
/// string is exactly what `row_text` returns; the offsets are in characters,
/// because the spans are cut from the same characters the string carries.
#[derive(Debug, Clone)]
struct RowView {
    text: String,
    badge_at: Option<usize>,
    hint: Option<(usize, usize)>,
    tail_at: Option<usize>,
}

/// Prime the row labels a restored queue already knows from its changed
/// paths. This runs once when the surface opens, reads only `.gitmodules`
/// from disk, and never spawns git, so a restart names `pearl-agent` again
/// without paying for a submodule walk on every cursor move.
pub fn prime_worktree_labels(queue: &Queue) {
    let mut shelves: std::collections::HashMap<std::path::PathBuf, Vec<String>> =
        std::collections::HashMap::new();
    for (wt, paths) in queue.worktree_changes() {
        let repo = std::path::PathBuf::from(&wt.repo);
        let subs = shelves
            .entry(repo.clone())
            .or_insert_with(|| pearl_tools::worktree::submodule_paths(&repo));
        let mut targets: Vec<String> = Vec::new();
        for path in &paths {
            for sub in subs.iter() {
                if path == sub || path.starts_with(&format!("{sub}/")) {
                    if !targets.contains(sub) {
                        targets.push(sub.clone());
                    }
                    break;
                }
            }
        }
        if !targets.is_empty() {
            pearl_tools::worktree::remember_worktree_label(
                std::path::Path::new(&wt.path),
                &targets,
                &repo,
            );
        }
    }
}

/// The reading a topic row wears once the runner has cut a worktree of its
/// own: the fork mark and the repositories the topic is working in.
///
/// The label was computed when the runner prepared the worktree or committed
/// a row; drawing reads that cached name and never runs git, so moving the
/// cursor stays cheap even in a workspace with many submodules. The report
/// beside the row spells out the repository, the directory and the branch.
pub fn worktree_mark(wt: &pearl_core::Worktree) -> String {
    let name = pearl_tools::worktree::cached_worktree_label(
        std::path::Path::new(&wt.path),
        std::path::Path::new(&wt.repo),
    );
    format!("⑂ {name}")
}

fn row_view(
    view: &ViewRows,
    node: &pearl_core::Node,
    width: usize,
    focus: Option<pearl_core::NodeId>,
) -> RowView {
    // The gutter belongs to the hand, so it must not borrow a badge's glyph: a
    // `▶` here read as the same mark as a running task's, and a row that is
    // both told the eye two things at once. `⟶` is the cursor's own, and it is
    // the longest mark a row can open with, so a row with nothing else on it
    // still shows where the hand is.
    let cursor = if Some(node.id) == focus { "❯ " } else { "  " };
    // A part steps in under its topic behind a `↳` and at its own depth, so
    // the whole row -- badge, words and bill -- moves right together. An
    // indent on the words alone left the badge straight under the topic's,
    // which reads as a sibling.
    let depth = view.depth_of(node.parent);
    let step = if depth == 0 { "" } else { "↳ " };
    let indent = "  ".repeat(depth);
    // The cursor stands before the indent, not after it: a mark that steps in
    // with the row moves under the hand from one row to the next, and the eye
    // looking for it has to hunt a column that changes with the depth. At
    // column 0 it is one place through the whole list.
    let badge = badge_of(node, view.guarded(node.id));
    let head_of_row = if badge.is_empty() {
        format!("{cursor}{indent}{step}")
    } else {
        format!("{cursor}{indent}{badge} {step}")
    };
    // The readings stand at the right, one margin in from the edge: a column
    // of bills that floats after the words is read as part of the sentence,
    // and a column that touches the edge is read as the edge. The margin is
    // the same one the header keeps, so the two rows line up.
    let room = width.saturating_sub(2 + crate::fit::width_of(&head_of_row));
    // The bill and the child count are readings: a row that drops them
    // to make room for a title has hidden what the task cost. So the
    // title yields first, and yields with a mark that says it did.
    let mut tail = String::new();
    // A topic always says how far it has got, even at 0/0: a topic
    // with no reading is a folder, and the human cannot see whether the
    // line of work is finished without opening it.
    if node.form == pearl_core::Form::Topic {
        let done = view.settled_children(node);
        tail.push_str(&format!("  {done}/{}", node.children.len()));
        if let Some(wt) = node.worktree.as_deref() {
            tail.push_str("  ");
            tail.push_str(&worktree_mark(wt));
        }
        if node.dropping {
            tail.push_str("  merging to drop");
        }
    } else if !node.children.is_empty() {
        tail.push_str(&format!("  [{}]", node.children.len()));
    }
    // What the human has said and the task has not read yet. A correction that
    // was taken but not yet read looks exactly like no correction at all on a
    // row that says nothing, and the human says it again -- or worse, believes
    // the direction has changed when it has not. The count disappears when the
    // runner drains it at a round boundary, so it is also the only proof that
    // the words arrived at all.
    if !node.steering.is_empty() {
        tail.push_str(&format!("  {} to read", node.steering.len()));
    }
    // The last reading on a row is how long it took. While the task is
    // at work that same reading counts up in the same place, so nothing
    // new appears on the row and nothing has to be learned twice.
    if node.state == pearl_core::NodeState::Running {
        let mut live = node.cost;
        live.ms = node.worked_ms();
        tail.push_str("  ");
        if node.cost.is_empty() {
            tail.push_str(&live.describe_time());
        } else {
            tail.push_str(&live.describe());
        }
    } else if !node.cost.is_empty() {
        tail.push_str("  ");
        tail.push_str(&node.cost.describe());
    }
    // A task waiting on the human says so on its own row, with the
    // question: a badge that only says "waiting" makes them hunt.
    if let (NodeState::AwaitingInput, Some(question)) = (node.state, &node.question) {
        tail.push_str("  ");
        tail.push_str(&format!(
            "? {}",
            question.lines().next().unwrap_or_default()
        ));
    }
    // A row is one line tall whatever was written: a draft may hold
    // paragraphs, and the row shows the sentence they open with. The
    // rest is in the report and behind `v` -- the row is a place in a
    // queue, not a page.
    let mut first = node.title.lines().next().unwrap_or_default().to_string();
    if node.form == pearl_core::Form::Topic {
        first.insert_str(0, "◈ ");
    }
    let shortened = node.title.lines().count() > 1;
    let title = if shortened {
        format!("{first}…")
    } else {
        first
    };
    // A cut row says where the rest of the sentence went. The mark
    // alone admits the loss without offering the remedy, and a key
    // nobody is told about is a key nobody presses. A line break cuts
    // a title as surely as a narrow window does: its first line may
    // fit whole while the rest wait behind `v`.
    let mut hint = "";
    if shortened || crate::fit::width_of(&title) > room.saturating_sub(crate::fit::width_of(&tail))
    {
        const SAID: &str = "  (v shows it all)";
        // Only where a few columns of title survive it: a row that
        // spends its whole width explaining itself has not helped.
        if crate::fit::width_of(&tail) + crate::fit::width_of(SAID) + 8 <= room {
            hint = SAID;
        }
    }
    let title_room = room.saturating_sub(crate::fit::width_of(&tail) + crate::fit::width_of(hint));
    // The badge sits at one column so the eye can read the states down
    // the pane, and what is left of the row after the title is spent
    // between the words and the readings rather than on their right.
    let head = crate::fit::head(&title, title_room);
    // A row with no reading is not padded out to the column: trailing spaces
    // are invisible, and a row that ends in them is one a `$` cannot see the
    // end of.
    let gap = if tail.is_empty() {
        String::new()
    } else {
        " ".repeat(
            room.saturating_sub(crate::fit::width_of(&head) + crate::fit::width_of(hint))
                .saturating_sub(crate::fit::width_of(&tail)),
        )
    };
    let text = format!("{head_of_row}{head}{hint}{gap}{tail}");
    let badge_at = if badge.is_empty() {
        None
    } else {
        Some(cursor.chars().count() + indent.chars().count())
    };
    let hint_len = hint.chars().count();
    let hint_at = head_of_row.chars().count() + head.chars().count();
    let tail_at = if tail.is_empty() {
        None
    } else {
        Some(hint_at + hint_len + gap.chars().count())
    };
    RowView {
        text,
        badge_at,
        hint: (hint_len > 0).then_some((hint_at, hint_len)),
        tail_at,
    }
}

/// The spans of one row: raw text by default, the badge in its state's
/// style, the hint and the readings dim. The text is sliced by character so
/// the painted row joins back into exactly the string `row_text` built.
fn row_spans(row: &RowView, badge: Option<Style>) -> Vec<Span<'static>> {
    let chars: Vec<char> = row.text.chars().collect();
    let mut marks: Vec<(usize, usize, Option<Style>)> = Vec::new();
    if let Some(at) = row.badge_at {
        marks.push((at, at + 1, badge));
    }
    if let Some((at, len)) = row.hint {
        marks.push((at, at + len, Some(style::dim())));
    }
    if let Some(at) = row.tail_at {
        marks.push((at, chars.len(), Some(style::dim())));
    }
    let mut spans: Vec<Span<'static>> = Vec::new();
    let plain = |spans: &mut Vec<Span<'static>>, words: String| {
        spans.push(Span::raw(words));
    };
    let mut cursor = 0usize;
    for (from, to, style) in marks {
        let from = from.min(chars.len());
        let to = to.min(chars.len());
        if from > cursor {
            plain(&mut spans, chars[cursor..from].iter().collect::<String>());
        }
        let piece: String = chars[from..to].iter().collect();
        match style {
            Some(style) => spans.push(Span::styled(piece, style)),
            None => plain(&mut spans, piece),
        }
        cursor = to;
    }
    if cursor < chars.len() {
        plain(&mut spans, chars[cursor..].iter().collect::<String>());
    }
    spans
}

fn render_list(app: &App, frame: &mut Frame, area: Rect) {
    let queue = &app.queue;
    let measuring = queue_block(String::new(), None, 0);
    let inner = measuring.inner(area);
    let rows = inner.height as usize;
    // One cell of air inside each vertical border, the way the telemetry
    // cards keep theirs: a row that touches the frame reads as clipped.
    let content = Rect {
        x: inner.x.saturating_add(1),
        y: inner.y,
        width: inner.width.saturating_sub(2),
        height: inner.height,
    };
    // The page is the drawn height here too: a page key that moved by any
    // other number would not land a screen away from where the eye was.
    app.queue_page.set(rows.max(1));
    let width = content.width as usize;
    let laid = shown(app, width);
    let drawn = &laid.rows;
    // The hole is the one row with no node behind it, and it stands where the
    // lifted row stood, so a row after it is one place earlier in the view.
    let hole_at = drawn.iter().position(|row| row.id.is_none());
    let total = drawn.len();
    // The window is fixed: it sits where the human left it and moves only
    // when the cursor walks past an edge. Centering the cursor on every step
    // scrolled the whole list under the eye while the human was reading it.
    let height = rows.max(1);
    let focus_at = match hole_at {
        Some(hole) if laid.focus_row >= hole => laid.focus_row + 1,
        _ => laid.focus_row,
    };
    let mut start = app.list_top.get().min(total.saturating_sub(height));
    if focus_at < start {
        start = focus_at;
    } else if focus_at >= start + height {
        start = focus_at + 1 - height;
    }
    start = start.min(total.saturating_sub(height));
    app.list_top.set(start);
    let end = start.saturating_add(rows).min(total);
    let mut items: Vec<ListItem> = Vec::with_capacity(end.saturating_sub(start));
    for row in drawn.iter().take(end).skip(start) {
        if row.id.is_none() {
            // The placeholder is a hole, not a row: no badge, no weight.
            items.push(ListItem::new(Line::raw(row.row.text.clone())).style(row.base));
            continue;
        }
        let spans = row_spans(&row.row, row.badge);
        items.push(ListItem::new(Line::from(spans)).style(row.base));
    }
    // Where the window sits in the whole, so a long queue is not a mystery.
    // The count is of rows the cursor can stand on: a placeholder left by a
    // lift is a hole, not a task, and counting it would make the list claim a
    // row the human cannot reach.
    let holes_before = usize::from(hole_at.is_some_and(|hole_at| hole_at < start));
    let before = start.saturating_sub(holes_before);
    let in_window = (end - start).saturating_sub(usize::from(
        hole_at.is_some_and(|hole_at| (start..end).contains(&hole_at)),
    ));
    let shown = if laid.nodes_len == 0 {
        format!("{RULE_STUB}queue ")
    } else {
        if in_window == 0 {
            format!("{RULE_STUB}queue 0 of {} ", laid.nodes_len)
        } else {
            format!(
                "{RULE_STUB}queue {}-{} of {} ",
                before + 1,
                before + in_window,
                laid.nodes_len
            )
        }
    };
    // What the list is doing right now, beside where the eye is: how many
    // rows the runner is carrying and how many are waiting for it. A row off
    // the visible window still counts -- the question is about the whole
    // list, not the ten rows on the glass -- and a still list says nothing.
    let (running, waiting) = queue.queue_counts();
    let shown = if running == 0 && waiting == 0 {
        shown
    } else {
        let mut doing = Vec::new();
        if running > 0 {
            doing.push(format!("{running} running"));
        }
        if waiting > 0 {
            doing.push(format!("{waiting} waiting"));
        }
        format!("{shown}· {} ", doing.join(" · "))
    };
    // Two questions, and the header used to answer one with the other: the
    // list is a level (`in "parser"` while it is narrowed into one), and the
    // words are aimed at a level, which is the cursor's reading and can be a
    // topic the list is not inside. So the view names itself, and the aim is
    // added only when it is not the same place -- `→ in "parser"` on a list of
    // roots says `a` goes in there, which `in "parser"` alone would have said
    // about the rows themselves.
    let view = queue.scope();
    let title_of = |id| queue.with_task(id, |node| node.map(|n| n.title.clone()));
    let shown = match view.and_then(title_of) {
        Some(title) => format!("{shown}in \"{title}\" "),
        None => shown,
    };
    let aim = queue.place_level();
    let shown = if aim == view {
        shown
    } else {
        match aim.and_then(title_of) {
            Some(title) => format!("{shown}→ in \"{title}\" "),
            None => format!("{shown}→ at the root "),
        }
    };
    let (motions, _) = app.motion_hints();
    // The light, and only this: the title flows while a row is actually
    // running (`◉`). A queued row, a row waiting for the human's answer and a
    // side question are waiting, not working, and a light that flows over them
    // says work is going when nothing is.
    let phase = if queue.running() && !app.is_prompting() {
        app.pulse.get()
    } else {
        0
    };
    let block = queue_block(shown.clone(), hint_that_fits(area, &shown, motions), phase);
    frame.render_widget(block, area);
    frame.render_widget(List::new(items), content);
}
