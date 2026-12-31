//! view --- single-focus flat list: badges for awareness, one cursor for focus.
//!
//! The tree executes in parallel underneath, but the human sees one flat list
//! at the current list. Status is a badge you scan; the cursor is the one spot
//! your attention rests, and the pane below it is what that task reported.

use crate::app::{App, BalanceState, Panes};
use crate::frame::{Insets, Region, Surface};
use crate::paint::{self, Paint};
use crate::style;
use pearl_core::{NodeState, Queue, ViewRows};
use pearl_cost::Bill;
use pearl_settings::Keys;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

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
/// `?` one asking the human a question, `⏸` a row stopped mid-way (the two
/// uprights of a pause), `✓` settled, `✗` settled badly, `⊘` withdrawn.
pub fn badge(state: NodeState) -> &'static str {
    match state {
        NodeState::Queued => "◌",
        NodeState::Running => "◉",
        NodeState::AwaitingInput => "?",
        NodeState::Paused => "⏸",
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
/// terminal, and it is no state's own badge: `⏸` is a paused row, one that had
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

/// The badge of a row whose commit is in the baseline.
///
/// `⏏` says a commit exists on a branch; it does not say the branch reached the
/// baseline, and on the baseline itself the commit is already there -- the
/// eject promised a second step that never comes. `⤓` is that commit landed on
/// the bar: a row that committed on a baseline, a workline row whose line's
/// merge row settled Done (so its commit is in the baseline), and a merge row
/// that settled Done (its result names the commit that landed). A workline
/// whose merge is still waiting or failed keeps `⏏`. U+2913 is East Asian
/// Neutral like every badge and one cell wide in any terminal.
pub const LANDED: &str = "⤓";

/// What every badge on a task row means, in the order a row wears them, for
/// the queue frame's bottom rule.
///
/// The entries are built from the same glyphs `badge` and the mark constants
/// draw, so a glyph that moves cannot leave the legend naming an old shape.
/// The words match the glossary and the ADRs (`changed`, `committed`,
/// `landed`); the question mark says `asks` because `awaiting input` does not
/// fit the rule as a one-word legend.
fn badge_legend() -> Line<'static> {
    let entries = [
        (badge(NodeState::Queued), "queued"),
        (badge(NodeState::Running), "running"),
        (badge(NodeState::AwaitingInput), "asks"),
        (HELD, "held"),
        (badge(NodeState::Paused), "paused"),
        (badge(NodeState::Done), "done"),
        (badge(NodeState::Failed), "failed"),
        (badge(NodeState::Cancelled), "cancelled"),
        (CHANGED, "changed"),
        (COMMITTED, "committed"),
        (LANDED, "landed"),
    ];
    let mut spans = Vec::with_capacity(entries.len() * 3);
    for (i, (glyph, word)) in entries.into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled("\u{00b7} ", style::dim()));
        }
        // The legend sits on the frame's rule and wears the bottom row's
        // own style: the glyph is read like a key (heavier, and in the accent
        // hue where the terminal has colour), and the word naming it is the
        // furniture dim the rule's other words are.
        spans.push(Span::styled(glyph, style::key()));
        spans.push(Span::styled(" ", style::dim()));
        spans.push(Span::styled(word, style::dim()));
    }
    Line::from(spans)
}

/// The badge legend dressed for the queue frame's bottom rule: one cell of
/// air at the left and the rule's closing stub at the right, kept only when
/// the whole legend fits the rule. Whole or nothing: half a legend leaves the
/// badges it names unexplained, and the top rule already yields its hint the
/// same way.
fn badge_legend_that_fits(area: Rect, legend: Line<'static>) -> Option<Line<'static>> {
    let width: usize = legend
        .spans
        .iter()
        .map(|span| crate::fit::width_of(span.content.as_ref()))
        .sum();
    // One cell of air at the left, a space and the closing `──` at the right.
    let room = area.width.saturating_sub(2) as usize;
    if width + 4 > room {
        return None;
    }
    let mut spans = Vec::with_capacity(legend.spans.len() + 2);
    spans.push(Span::raw(" "));
    spans.extend(legend.spans);
    spans.push(Span::styled(" ──", style::border()));
    Some(Line::from(spans))
}

/// The badge for the facts a row states: its state, whether the human has held
/// it, whether the row's line is a baseline, and whether that line's merge
/// already landed in the baseline. A queued row that no one will pick up must
/// not wear the badge of one that will, so the second fact is read here rather
/// than written on the row as a trailing remark. A commit is `⏏` until it
/// reaches the baseline: on a baseline it is `⤓` the moment it exists, on a
/// workline it becomes `⤓` once a merge row naming that line settled Done, and
/// a merge row that settled Done is `⤓` whatever line hosts it.
pub fn badge_of(
    node: &pearl_core::Node,
    guarded: bool,
    on_baseline: bool,
    landed: bool,
) -> &'static str {
    match (node.state, guarded) {
        (NodeState::Queued, true) => HELD,
        (NodeState::Done, _) if node.merge_of.is_some() => LANDED,
        (NodeState::Done | NodeState::Failed, _)
            if node.merge_of.is_none() && node.commits.unwrap_or(0) > 0 =>
        {
            if on_baseline || landed {
                LANDED
            } else {
                COMMITTED
            }
        }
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
            let cell = crate::fit::char_width(c);
            if width + cell > glass && !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                width = 0;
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

/// A sentence wrapped between its words rather than between its cells.
///
/// `wrap` counts cells and knows nothing of words, which is right for prose and
/// wrong for a move: with the room a narrow pane leaves beside the key, a cell
/// count splits `tighten` into `tighten`/` the loo`/`p`, and a move broken
/// mid-word is the one thing the three keys had to be compared on. A word
/// wider than the room is the only thing left whole past the margin, and with
/// the floor above it is never wider.
fn wrap_words(said: &str, room: usize) -> Vec<String> {
    let room = room.max(1);
    let mut rows: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut width = 0;
    for word in said.split_whitespace() {
        let cell = crate::fit::width_of(word);
        if !current.is_empty() && width + 1 + cell > room {
            rows.push(std::mem::take(&mut current));
            width = 0;
        }
        if !current.is_empty() {
            current.push(' ');
            width += 1;
        }
        current.push_str(word);
        width += cell;
    }
    if !current.is_empty() || rows.is_empty() {
        rows.push(current);
    }
    rows
}

/// A sentence wrapped between its words, and a word too wide for its room
/// broken between the slashes of a path before any of its segments is cut
/// mid-name.
///
/// `wrap_words` leaves a word wider than the room whole past the margin, which
/// is right for a move and wrong for the worktree a line's header names: the
/// cell cut turns `/Users/ada/Projects/rust/pearl-keys-playground` into
/// `/Users/ada/Pro`, `jects/rust/pearl-key`, `s-playground`, and a reader
/// looking for that directory finds three that do not exist. So a path breaks
/// after its `/`, and a segment wider than the room keeps a row of its own,
/// its right end marked with `…` rather than cut mid-name.
fn wrap_paths(said: &str, room: usize) -> Vec<String> {
    let room = room.max(1);
    let mut rows: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut width = 0usize;
    for word in said.split_whitespace() {
        let cell = crate::fit::width_of(word);
        if cell <= room {
            if !current.is_empty() && width + 1 + cell > room {
                rows.push(std::mem::take(&mut current));
                width = 0;
            }
            if !current.is_empty() {
                current.push(' ');
                width += 1;
            }
            current.push_str(word);
            width += cell;
            continue;
        }
        for (i, piece) in path_pieces(word, room).into_iter().enumerate() {
            if i == 0 && !current.is_empty() && width + 1 + crate::fit::width_of(&piece) <= room {
                current.push(' ');
                current.push_str(&piece);
                width += 1 + crate::fit::width_of(&piece);
            } else {
                if !current.is_empty() {
                    rows.push(std::mem::take(&mut current));
                }
                width = crate::fit::width_of(&piece);
                current = piece;
            }
        }
    }
    if !current.is_empty() || rows.is_empty() {
        rows.push(current);
    }
    rows
}

/// One word wider than its room, cut after its `/` so every piece but a
/// segment wider than the room ends on a separator the reader can follow. A
/// segment the room cannot hold stands on a row of its own and loses its right
/// end to `…`, which says the name is longer instead of inventing a shorter
/// one.
fn path_pieces(word: &str, room: usize) -> Vec<String> {
    let room = room.max(1);
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut width = 0usize;
    for seg in word.split_inclusive('/') {
        let cell = crate::fit::width_of(seg);
        if !current.is_empty() && width + cell > room {
            out.push(std::mem::take(&mut current));
            width = 0;
        }
        if cell > room {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
                width = 0;
            }
            out.push(crate::fit::head(seg.trim_end_matches('/'), room));
        } else {
            current.push_str(seg);
            width += cell;
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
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

/// The least daylight between the work and its bill. Part of the chrome,
/// not of the slack: a note long enough to fill its room used to end
/// against the arrow, and `;}EOF↑5.0k` reads as one word.
const ROUND_GAP: usize = 2;

/// The least room a working round's note is given beside its bill before the
/// bill takes a row of its own instead. Below this, a head cut to the room
/// left is an ellipsis that names nothing -- a row of `round 3  …` where the
/// round used to say what it did -- so the note keeps a row of its own there
/// and the bill closes it flush right, the way a failed round's bill does.
const ROUND_NOTE_LEAST: usize = 8;

fn round_lead(number: usize) -> String {
    format!("round {number}  ")
}

/// A round's line in pieces: the `round N` at the head, the note laid out
/// beside it, and the bill closing the row on the right.
///
/// A round that worked is one row: its note is cut to the room the window
/// leaves beside the bill, with `…` marking the cut, so a long command never
/// pushes the readings (`↑`, `↓`, the time, the estimate) off the right edge
/// or wraps the list of rounds into a wall of text. A round that failed is
/// the exception: its refusal is the news the human came for, so it wraps
/// under itself whole, however many rows it takes, with the bill closing the
/// last row or a flush-right row of its own.
struct RoundBox {
    rows: Vec<String>,
}

fn lay_round(number: usize, note: &str, cost: &str, width: usize, broken: bool) -> RoundBox {
    let lead = round_lead(number);
    let hang = crate::fit::width_of(&lead);
    let said = pearl_core::one_line(note);
    if !broken {
        // One row: the note takes what the bill and the gap leave, and the
        // bill is never covered. `head` puts its `…` inside the room it is
        // given, so the row still ends on the pane's own edge.
        let tail = crate::fit::width_of(cost);
        let beside = if cost.is_empty() { 0 } else { ROUND_GAP + tail };
        let room = width.saturating_sub(hang + beside);
        if cost.is_empty() || room >= ROUND_NOTE_LEAST {
            let mut row = format!("{lead}{}", crate::fit::head(&said, room));
            if !cost.is_empty() {
                let have = crate::fit::width_of(&row);
                if have + ROUND_GAP + tail <= width {
                    row.push_str(&" ".repeat(width - have - tail));
                    row.push_str(cost);
                    return RoundBox { rows: vec![row] };
                }
            }
            return RoundBox { rows: vec![row] };
        }
        // A pane too narrow to show a word of the note beside the bill: the
        // note takes its row and the bill closes the row under it, flush
        // right, never overlapping the words.
        let room = width.saturating_sub(hang).max(1);
        return RoundBox {
            rows: vec![
                format!("{lead}{}", crate::fit::head(&said, room)),
                format!("{}{cost}", " ".repeat(width.saturating_sub(tail))),
            ],
        };
    }
    // A failed round: the whole refusal, wrapped under itself word by word.
    let room = width.saturating_sub(hang).max(1);
    let mut bodies: Vec<String> = Vec::new();
    for row in wrap_words(&said, room) {
        // A word is what a move is read as, so words are kept whole -- but a
        // single token wider than the room (`a_flag=with_a_very_long_value`) is
        // still drawn on this report, so it breaks by cells instead of running
        // off the pane.
        if crate::fit::width_of(&row) <= room {
            bodies.push(row);
        } else {
            bodies.extend(wrap(&row, room));
        }
    }
    if bodies.is_empty() {
        bodies.push(String::new());
    }
    let mut rows: Vec<String> = bodies
        .into_iter()
        .enumerate()
        .map(|(i, body)| {
            if i == 0 {
                format!("{lead}{body}")
            } else {
                format!("{}{body}", " ".repeat(hang))
            }
        })
        .collect();
    if !cost.is_empty() {
        let tail = crate::fit::width_of(cost);
        let last = rows.pop().expect("a round has a row");
        let have = crate::fit::width_of(&last);
        if have + ROUND_GAP + tail <= width {
            rows.push(format!("{last}{}{cost}", " ".repeat(width - have - tail)));
        } else {
            // No room beside the last words: the bill takes a row of its own,
            // flush right, rather than shortening them.
            rows.push(last);
            rows.push(format!("{}{cost}", " ".repeat(width.saturating_sub(tail))));
        }
    }
    RoundBox { rows }
}

/// A laid round with its head and its outcome picked out: the number is where
/// the eye lands when comparing rounds, the note and the bill stay quiet, and a
/// failed round keeps the soft red the list gives a failed row (ADR 0024).
fn paint_round(laid: RoundBox, mark: Option<&str>) -> Vec<Line<'static>> {
    let head = laid
        .rows
        .first()
        .and_then(|row| row.strip_prefix("round "))
        .and_then(|rest| {
            let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
            (digits > 0 && rest[digits..].starts_with("  ")).then_some("round ".len() + digits)
        });
    // A refusal can be longer than a row, so its mark wraps over more than one
    // row. Searching each row for the whole mark would find nothing and leave
    // the failure dim, so the mark is spent across the rows in order, with the
    // space a row break swallowed skipped between them.
    let mut left = mark.unwrap_or("");
    laid.rows
        .into_iter()
        .enumerate()
        .map(|(i, row)| {
            let mut spans: Vec<Span<'static>> = Vec::new();
            let rest = match head {
                Some(at) if i == 0 => {
                    spans.push(Span::styled(row[..at].to_string(), style::key()));
                    &row[at..]
                }
                _ => row.as_str(),
            };
            if left.is_empty() {
                spans.push(Span::styled(rest.to_string(), style::dim()));
                return Line::from(spans);
            }
            left = left.trim_start();
            let body_at = rest.len() - rest.trim_start().len();
            if body_at > 0 {
                spans.push(Span::styled(rest[..body_at].to_string(), style::dim()));
            }
            let body = &rest[body_at..];
            let mut rest_left = left;
            let mut body_cut = 0;
            for (at, c) in body.char_indices() {
                match rest_left.strip_prefix(c) {
                    Some(tail) => {
                        rest_left = tail;
                        body_cut = at + c.len_utf8();
                    }
                    None => break,
                }
            }
            if body_cut > 0 {
                spans.push(Span::styled(body[..body_cut].to_string(), style::failed()));
            }
            if body_cut < body.len() {
                spans.push(Span::styled(body[body_cut..].to_string(), style::dim()));
            }
            left = rest_left;
            Line::from(spans)
        })
        .collect()
}

/// What the model said beside the round's tool calls, if it wrote anything.
/// It is the progress update the prompt asks for; the round's bill line still
/// names the tool it ran, so the two are not confused.
fn progress_lines(paid: &Bill, width: usize) -> Vec<Line<'static>> {
    let Some(said) = paid
        .turns
        .iter()
        .map(|turn| turn.said.trim())
        .find(|said| !said.is_empty())
    else {
        return Vec::new();
    };
    let said = pearl_core::one_line(said);
    if said.is_empty() {
        return Vec::new();
    }
    // The sentence is the model's own words, not furniture: it is drawn in the
    // report's normal ink, set into a rule that closes on the last row, so a
    // reader scanning the rounds sees where one round's report ends and the
    // next begins -- `├─ ` opens the aside, `│  ` carries it on, and the last
    // row trails a stretch of rule to the pane's edge.
    let first = "  ├─ ";
    let hang = "  │  ";
    let bar = crate::fit::width_of(first);
    let room = width.saturating_sub(bar).max(1);
    let mut bodies: Vec<String> = Vec::new();
    for row in wrap_words(&said, room) {
        if crate::fit::width_of(&row) <= room {
            bodies.push(row);
        } else {
            bodies.extend(wrap(&row, room));
        }
    }
    if bodies.is_empty() {
        bodies.push(String::new());
    }
    let last = bodies.len() - 1;
    bodies
        .into_iter()
        .enumerate()
        .map(|(i, body)| {
            let lead = if i == 0 { first } else { hang };
            if width <= bar {
                return Line::styled(crate::fit::head(&body, width), Style::default());
            }
            let used = bar + crate::fit::width_of(&body);
            let mut spans = vec![
                Span::styled(lead.to_string(), style::border()),
                Span::styled(body, Style::default()),
            ];
            // The rule closes the last row, one cell of air after the words.
            let dash = crate::fit::char_width('\u{2500}').max(1);
            if i == last && width >= used + 1 + dash {
                let fill = (width - used - 1) / dash;
                spans.push(Span::styled(
                    format!(" {}", "\u{2500}".repeat(fill)),
                    style::border(),
                ));
            }
            Line::from(spans)
        })
        .collect()
}

/// The round's bill as drawn lines.
///
/// A round whose tools did not do what was asked says so at the head of its
/// note, in the weight and the soft red the list gives a failed row: `✗ 101`
/// ahead of the `bash cargo test` that printed it -- the state is what the eye
/// scans for, and a mark behind the words would move to the next row the
/// moment a long command wrapped. Weight rather than a coloured ground,
/// because a round's line is one of many a reader's eye passes over and a
/// background block there is noise (ADR 0024) -- and because a terminal with
/// no hue left still shows the heavier glyph. A round that worked says
/// nothing, so the page stays as quiet as it was.
fn bill_line(number: usize, paid: &Bill, money: Option<&str>, width: usize) -> Vec<Line<'static>> {
    let plain = paid.bill();
    let mark = paid.outcome.as_ref().map(|outcome| outcome.mark());
    // The price rides beside the tokens whenever a card can price the round: no
    // note is shortened to make room for it any more, so there is no reason to
    // leave it off. A round no card can price shows no amount at all.
    let reading = match money {
        Some(money) => format!("{plain} {money}"),
        None => plain,
    };
    // The outcome leads the note rather than trailing it: the eye scans for the
    // state first, and a mark hung at the end of the words would move to the
    // next row the moment the words wrapped.
    let note = match (&mark, paid.note.is_empty()) {
        (Some(mark), false) => format!("{mark}  {}", paid.note),
        (Some(mark), true) => mark.clone(),
        (None, _) => paid.note.clone(),
    };
    paint_round(
        lay_round(number, &note, &reading, width, mark.is_some()),
        mark.as_deref(),
    )
}

/// What a round's bill knows beyond its line, laid under it when the human
/// asked to see it: the prompt split between fresh and cache, thinking and
/// image counts, the wait to the first and the last token, and the house and
/// model that billed the round beside what the loop expected before it went
/// out, including how much of that prompt it expected to hit the cache. Each
/// part is printed only when the bill carries it, so a log written
/// before a reading was kept draws a shorter detail than a line of zeroes.
fn round_detail(number: usize, paid: &Bill, width: usize) -> Vec<Line<'static>> {
    let cost = &paid.cost;
    let lead = round_lead(number);
    let indent = " ".repeat(crate::fit::width_of(&lead));
    let room = width.saturating_sub(crate::fit::width_of(&indent)).max(1);
    // The reading is laid in groups rather than one run of `·`-joined parts:
    // what the round spent, who billed it and how long it took, and the guess
    // the loop made before it went out. One long run wrapped mid-word over
    // three rows and read as a wall; short rows each say one thing.
    let mut parts: Vec<String> = Vec::new();
    let mut tail: Vec<String> = Vec::new();
    let mut guess: Vec<String> = Vec::new();
    let fresh = match paid.added {
        Some(added) if added < cost.up => Some(added),
        _ => None,
    };
    let cached = cost.cached.min(cost.up);
    match (fresh, cached) {
        (Some(fresh), cached) if cached > 0 => parts.push(format!(
            "fresh {} · cached {}",
            pearl_cost::tokens(fresh),
            pearl_cost::tokens(cached)
        )),
        (Some(fresh), _) => parts.push(format!("fresh {}", pearl_cost::tokens(fresh))),
        (None, cached) if cached > 0 => {
            parts.push(format!("cached {}", pearl_cost::tokens(cached)))
        }
        _ => {}
    }
    if cost.reasoning > 0 {
        parts.push(format!("thinking {}", pearl_cost::tokens(cost.reasoning)));
    }
    if cost.images > 0 {
        parts.push(match cost.images {
            1 => String::from("1 image"),
            n => format!("{n} images"),
        });
    }
    if let Some(ttft) = cost.ttft_ms {
        parts.push(format!("first {:.1}s", ttft as f64 / 1000.0));
    }
    if let Some(decode_ms) = cost.gen_ms
        && decode_ms > 0
        && cost.down > 0
    {
        parts.push(format!(
            "decode {:.0}/s",
            cost.down as f64 * 1000.0 / decode_ms as f64
        ));
    }
    if cost.tool_ms > 0 {
        parts.push(format!("tools {:.1}s", cost.tool_ms as f64 / 1000.0));
    }
    // The round's own line above already prints the wait, so the detail under
    // it keeps to who billed the round: the same `0.5s` under `0.5s` read as
    // one fact told twice and spent a row a short pane did not have.
    let billed = match (&paid.house, &paid.model) {
        (Some(house), Some(model)) => Some(format!("{house} · {model}")),
        (Some(house), None) => Some(house.clone()),
        (None, Some(model)) => Some(model.clone()),
        (None, None) => None,
    };
    if let Some(billed) = billed {
        tail.push(billed);
    }
    if let Some(estimate) = &paid.estimate {
        // The loop's guess and the bill above are read as one: a prompt the
        // loop thought would be served from cache reads as `cached 400` beside
        // the up and down counts, so a miss is seen against what was expected.
        let cached = match estimate.cached {
            0 => String::new(),
            cached => format!(" cached {}", pearl_cost::tokens(cached)),
        };
        guess.push(format!(
            "expected ↑{}{cached} ↓{} {:.1}s",
            pearl_cost::tokens(estimate.up),
            pearl_cost::tokens(estimate.down),
            estimate.ms as f64 / 1000.0
        ));
    }
    if let Some(pearl_cost::RoundOutcome::Refused(why)) = &paid.outcome {
        let why = pearl_core::one_line(why);
        if !why.is_empty() {
            guess.push(why);
        }
    }
    let mut rows: Vec<Line<'static>> = Vec::new();
    for parts in [parts, tail, guess] {
        if parts.is_empty() {
            continue;
        }
        let said = parts.join(" · ");
        for row in wrap_words(&said, room).into_iter().flat_map(|row| {
            if crate::fit::width_of(&row) <= room {
                vec![row]
            } else {
                wrap(&row, room)
            }
        }) {
            rows.push(Line::styled(format!("{indent}{row}"), style::dim()));
        }
    }
    // What the round was, under what it cost: the thinking it did, the words
    // it spoke and the calls it asked for with what the tools answered. Each
    // block is named by its own row and its body wrapped to the room left by
    // the pane, so a long command reads whole instead of being cut in the
    // middle where its arguments are.
    let deep = " ".repeat(crate::fit::width_of(&indent) + 2);
    // Every name pads to the widest block name, so every body starts in one
    // column and a name rides on its body's first row instead of spending a row
    // of its own: four names on four rows pushed the round's own line off a
    // short pane, and a name in a column reads as a table where a name over the
    // body reads as a heading.
    const NAME: usize = 8;
    let deep_room = width
        .saturating_sub(crate::fit::width_of(&deep) + NAME + 2)
        .max(1);
    let block = |rows: &mut Vec<Line<'static>>, name: &str, body: &str, words: bool| {
        if body.trim().is_empty() {
            return;
        }
        let broken: Vec<String> = if words {
            wrap_words(body.trim(), deep_room)
                .into_iter()
                .flat_map(|row| {
                    if crate::fit::width_of(&row) <= deep_room {
                        vec![row]
                    } else {
                        wrap(&row, deep_room)
                    }
                })
                .collect()
        } else {
            wrap(body.trim(), deep_room)
        };
        for (at, row) in broken.into_iter().enumerate() {
            let name = if at == 0 { name } else { "" };
            rows.push(Line::from(vec![
                Span::styled(format!("{deep}{name:NAME$}  "), style::key()),
                Span::styled(row, style::dim()),
            ]));
        }
    };
    if let Some(thought) = &paid.thought {
        block(&mut rows, "thinking", thought, true);
    }
    for turn in &paid.turns {
        block(&mut rows, "said", &turn.said, true);
        // A command reads by its words: hard wrapping it broke `HEAD` into
        // `H` and `EAD`, which is not how anyone types or greps for it.
        block(&mut rows, "call", &turn.call, true);
        block(&mut rows, "result", &turn.result, false);
    }
    rows
}

/// The round in hand, before there is a bill to print. It ends in the same
/// column a bill ends in, but says `so far` rather than showing tokens nobody
/// has billed yet: the number is the human's wait, not a charge.
fn live_line(number: usize, ms: u64, first: Option<u64>, width: usize) -> Vec<Line<'static>> {
    let time = pearl_cost::duration_seconds(ms);
    let reading = match first {
        Some(ttft) => format!("{time} so far · first {:.1}s", ttft as f64 / 1000.0),
        None => format!("{time} so far"),
    };
    paint_round(lay_round(number, "in flight", &reading, width, false), None)
}

/// Render the queue's current view into a frame: the list above, the report of
/// the focused task below. Reading is not a mode you enter.
/// How many rows each window gets. One function, because a page key that
/// jumps a different number of rows than the window shows is a page key that
/// lies about what a page is.
pub fn pane_rows(app: &App, height: u16, width: u16) -> (u16, u16) {
    let (has_lines, rows_shown, groups) = app.queue.with_view_rows(|view| {
        if view.line_count() == 0 {
            return (false, view.len(), 0);
        }
        let shown: std::collections::HashSet<pearl_core::NodeId> =
            view.shown_lines_in(app.focus_scope()).into_iter().collect();
        let visible = view
            .nodes()
            .filter(|node| {
                view.line_of(node)
                    .is_some_and(|line| shown.contains(&line.id))
            })
            .count();
        (true, visible, shown.len())
    });
    let _ = width;
    // Every shown line wears its header above its rows, and the overview sits
    // above them all.
    let need = if has_lines {
        rows_shown + 1 + groups
    } else {
        rows_shown
    };
    let content_needed = u16::try_from(need).unwrap_or(u16::MAX);
    let half = (height / 2).max(2);
    let rows = match app.panes {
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
    let surface = Surface::new(area);
    let area = surface.content();
    let (rows, _) = pane_rows(app, area.height, area.width);
    let parts = Layout::vertical([Constraint::Length(rows), Constraint::Min(0)]).split(area);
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

/// A rule's opening name: the short dash stub is rule, and the name is the
/// rule's own word -- furniture dim, the same reading the bottom row's words
/// wear, so nothing on a rule outshouts the reading the rule frames.
fn rule_title(title: &str) -> Line<'static> {
    if title.is_empty() {
        return Line::default();
    }
    if let Some(rest) = title.strip_prefix(RULE_STUB) {
        Line::from(vec![
            Span::styled(RULE_STUB, style::border()),
            Span::styled(rest.to_string(), style::dim()),
        ])
    } else {
        Line::styled(title.to_string(), style::dim())
    }
}

/// The keys a window owns, painted as key-and-sentence pairs between the
/// rule's air and its closing stub. The text is the hint's own, and the
/// split is the bottom row's: `style::key()` for the part the hand reaches
/// for, `style::dim()` for the sentence that explains it.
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
        // A rule's words read the way the bottom row's do: the key is the
        // heavier end of the pair (`style::key()`: furniture dim plus weight,
        // and the accent hue where the terminal has colour), and the sentence
        // beside it is plain furniture dim -- which is the rule's own ink, so
        // a word here is no louder than the frame it is written on.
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
    /// The row the window rests on, once the task has settled: the answer,
    /// or the head of the first door `T` has open, so the key shows what it
    /// just unfolded rather than rows above the window. The pane rests there
    /// rather than at the bottom of a long answer.
    answer: Option<usize>,
    /// What the report title has to say about what is folded away on the
    /// page: how many lines the thinking has and how many rounds carry a
    /// bill. Kept here so the report title needs no second lock of the queue.
    doors: Doors,
}

/// What `T` has a door on in this task's report: the thinking's lines, when
/// the node has any, how many rounds were billed, and how many rows the act on
/// hand would take when it is more than one. A task that thought for nobody,
/// spent nothing and runs a one-row act has none, and its title names no door.
#[derive(Debug, Clone, Copy, Default)]
struct Doors {
    /// How many lines the focused task's thinking has, when it has any.
    thought_lines: Option<usize>,
    /// How many rounds carry a bill, the rows the round detail stands under.
    rounds: usize,
    /// How many rows the running act's command takes, when it takes more than
    /// one: folded it is shown as one row and the rest waits behind `T`.
    command_lines: Option<usize>,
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
/// a row whose report never refreshed.
fn fold_cost(hash: u64, cost: &pearl_cost::Cost) -> u64 {
    let mut h = fold_u32(hash, cost.rounds);
    h = fold_u32(h, cost.up);
    h = fold_u32(h, cost.down);
    h = fold_u32(h, cost.cached);
    h = fold_u32(h, cost.images);
    h = fold_u64(h, cost.ms);
    h = fold_u32(h, cost.reasoning);
    h = fold_u64(h, cost.ttft_ms.unwrap_or(u64::MAX));
    h = fold_u64(h, cost.gen_ms.unwrap_or(u64::MAX));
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
    // The house and model fall back for bills that named neither, and the
    // rate snapshot, are read once. Folding them into the digest lets a
    // refreshed card move the pane without pricing every round on every frame
    // just to discover the pane did not move.
    let ctx = app.price_context();
    let cards_epoch = app.cards_epoch();
    queue.with_focused_task_guarded_in(
        app.focus_scope(),
        |focus_id, node, guarded, focused_line, focused_line_is_default| {
            let mut digest = 0xcbf2_9ce4_8422_2325;
            digest = fold(digest, &width.to_le_bytes());
            digest = fold(digest, &[u8::from(app.show_thinking)]);
            digest = fold(digest, &[u8::from(app.show_rounds)]);
            digest = fold(digest, &[u8::from(app.show_command)]);
            digest = fold(
                digest,
                crate::view::key_name(app.settings.keys()).as_bytes(),
            );
            digest = fold_u64(digest, cards_epoch);
            digest = fold(digest, ctx.house.as_bytes());
            digest = fold(digest, ctx.model.as_bytes());
            // Two rows can read alike; the report belongs to the row under
            // the cursor, and a hidden cursor has no report at all.
            digest = fold(digest, &[u8::from(focus_id.is_some())]);
            if let Some(id) = focus_id {
                digest = fold_id(digest, id);
            }
            if let Some(n) = node {
                // The queue's report version moves on every write a report is
                // made of, so a live round costs one integer fold rather than
                // folding a forty-kilobyte answer on every frame. The cheap
                // readings below are a second line of defence for mutations
                // that are not versioned directly, and the live round clock
                // moves on its own between writes.
                digest = fold_u64(digest, n.report_version);
                digest = fold(
                    digest,
                    &[
                        state_tag(n.state),
                        u8::from(guarded),
                        u8::from(n.is_settled()),
                        u8::from(n.plan.is_some()),
                        u8::from(n.question.is_some()),
                        u8::from(n.handover.is_some()),
                    ],
                );
                digest = fold_u64(digest, n.round_ms().unwrap_or(0).div_euclid(1_000));
                digest = fold_u64(digest, n.round_ttft_ms().unwrap_or(0).div_euclid(1_000));
                digest = fold_cost(digest, &n.cost);
                digest = fold_u32(digest, n.changed.unwrap_or(0));
                digest = fold_u64(digest, n.changed_paths.len() as u64);
                digest = fold_u64(digest, n.bills.len() as u64);
                for bill in &n.bills {
                    digest = fold_cost(digest, &bill.cost);
                    // A card's price depends on the hour the bill landed,
                    // the house that billed it and the model asked for, so
                    // those move the digest too; the card snapshot itself is
                    // folded once above.
                    digest = fold_u64(digest, bill.at.unwrap_or(0) as u64);
                    for text in [bill.house.as_deref(), bill.model.as_deref()] {
                        digest = fold_u64(digest, text.map_or(0, str::len) as u64);
                        digest = fold(digest, text.unwrap_or("").as_bytes());
                    }
                    if let Some(outcome) = &bill.outcome {
                        digest = fold(digest, outcome.mark().as_bytes());
                        if let pearl_cost::RoundOutcome::Refused(why) = outcome {
                            digest = fold(digest, why.as_bytes());
                        }
                    }
                    match &bill.estimate {
                        Some(estimate) => {
                            digest = fold(digest, &[1u8]);
                            digest = fold_u32(digest, estimate.up);
                            digest = fold_u32(digest, estimate.cached);
                            digest = fold_u32(digest, estimate.down);
                            digest = fold_u64(digest, estimate.ms);
                        }
                        None => digest = fold(digest, &[0u8]),
                    }
                    digest = fold_u64(digest, bill.added.map_or(u64::MAX, u64::from));
                    digest = fold_u64(digest, bill.tool_output_chars);
                    digest = fold_u64(digest, bill.note.len() as u64);
                    // What the round thought, asked for and got back is drawn
                    // under the bill, so a log that joins them moves the pane.
                    digest = fold_u64(digest, bill.thought.as_deref().map_or(0, str::len) as u64);
                    if let Some(thought) = &bill.thought {
                        digest = fold(digest, thought.as_bytes());
                    }
                    digest = fold_u64(digest, bill.turns.len() as u64);
                    for turn in &bill.turns {
                        for text in [turn.said.as_str(), turn.call.as_str(), turn.result.as_str()] {
                            digest = fold_u64(digest, text.len() as u64);
                            digest = fold(digest, text.as_bytes());
                        }
                    }
                }
                // What the report's oneshot opening is made of: the row's own
                // readings and the status bar's, since a reading that follows
                // the bar changes the line without touching the row.
                if let Some(o) = &n.oneshot {
                    digest = fold(digest, &[1u8]);
                    for text in [o.model.as_deref(), o.effort.as_deref()] {
                        digest = fold_u64(digest, text.map_or(0, str::len) as u64);
                        digest = fold(digest, text.unwrap_or("").as_bytes());
                    }
                    if let Some(endpoint) = &o.endpoint {
                        digest = fold_u64(digest, endpoint.len() as u64);
                        digest = fold(digest, endpoint.as_bytes());
                    }
                    digest = fold_u64(digest, o.rounds.map_or(u64::MAX, |r| r as u64));
                    digest = fold_u64(digest, o.tokens.unwrap_or(u64::MAX));
                    digest = fold_u64(digest, o.spend.unwrap_or(u64::MAX));
                    if let Some(unit) = &o.spend_unit {
                        digest = fold_u64(digest, unit.len() as u64);
                        digest = fold(digest, unit.as_bytes());
                    }
                } else {
                    digest = fold(digest, &[0u8]);
                }
                digest = fold(digest, app.settings.model().as_bytes());
                digest = fold_u32(digest, app.settings.context_window());
                if let Some(BalanceState::Ready(b) | BalanceState::Stale(b)) = &app.balance {
                    digest = fold(digest, b.unit.as_bytes());
                }
                if let Some(unit) = app.slot_balance_unit() {
                    digest = fold(digest, unit.as_bytes());
                }
                digest = fold_u64(digest, n.said.len() as u64);
                digest = fold_u64(digest, n.notices.len() as u64);
                digest = fold_u64(digest, n.images.len() as u64);
                for words in [
                    n.result.as_deref(),
                    n.error.as_deref(),
                    n.activity.as_deref(),
                    n.reasoning.as_deref(),
                    n.question.as_deref(),
                    n.handover.as_deref(),
                ] {
                    digest = fold_u64(digest, words.map_or(0, str::len) as u64);
                }
                if let Some(plan) = n.plan {
                    digest = fold_u32(digest, plan.rounds);
                    digest = fold_u32(digest, plan.tokens);
                    digest = fold_u32(digest, plan.minutes);
                }
                if let Some(line) = focused_line {
                    digest = fold_id(digest, line.id);
                    digest = fold(digest, line.name.as_bytes());
                    digest = fold(digest, line.checkout().as_bytes());
                    digest = fold(digest, line.branch.as_bytes());
                }
                digest = fold(digest, &[u8::from(focused_line_is_default)]);
            }
            if let Some(kept) = kept_laid(app, digest) {
                return kept;
            }
            let (lines, answer, doors) = lay_out(
                app,
                node,
                focused_line,
                focused_line_is_default,
                width,
                &ctx,
            );
            let lines = std::sync::Arc::new(lines);
            hold_laid(
                app,
                Laid {
                    digest,
                    lines: std::sync::Arc::clone(&lines),
                    answer,
                    doors,
                },
            );
            lines
        },
    )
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

/// How many laid-out reports are kept between frames. Moving the cursor down
/// the queue walks back over rows just read, and each one's document is the
/// same rows it was a moment ago: keeping a few of them means the walk lays
/// nothing out again. Bounded so a long session of wide answers cannot grow
/// without end -- the least recent visit is the one dropped.
const REPORT_SLOTS: usize = 8;

/// A report already laid out from exactly these readings, if one is still
/// held. The digest folds the focused row, the width and everything the rows
/// were made of, so a hit is a document that would come out byte for byte the
/// same; the entry moves to the back, where the next eviction will not take
/// it while a staler one is still held.
fn kept_laid(app: &App, digest: u64) -> Option<std::sync::Arc<Vec<Line<'static>>>> {
    let mut slots = app.report_slots.borrow_mut();
    let at = slots.iter().position(|laid| laid.digest == digest)?;
    let hit = slots.remove(at);
    let lines = std::sync::Arc::clone(&hit.lines);
    slots.push(hit.clone());
    drop(slots);
    *app.report.borrow_mut() = Some(hit);
    Some(lines)
}

/// Keep a freshly laid-out report, as the one the report pane reads its
/// answer row and thinking count from, and as a slot the cursor can come back
/// to without laying it out again.
fn hold_laid(app: &App, laid: Laid) {
    *app.report.borrow_mut() = Some(laid.clone());
    let mut slots = app.report_slots.borrow_mut();
    slots.push(laid);
    if slots.len() > REPORT_SLOTS {
        slots.remove(0);
    }
}

/// The rows themselves, from the node as it stood when they were asked for.
/// A oneshot row's readings as the report opens: one line a reading, each
/// saying whether the row's own word or the status bar decides it. A human who
/// opened the row from the status bar, or pressed `R` on it later, must be able
/// to see which of the bar's settings this row is not obeying.
fn oneshot_lines(app: &App, o: &pearl_core::node::Oneshot, width: usize) -> Vec<Line<'static>> {
    let dim = style::dim();
    let bar = &app.settings;
    let own = "this row";
    let bar_said = "the status bar";
    let mut rows: Vec<(&str, String, &str)> = Vec::new();
    match (&o.model, &o.endpoint) {
        (Some(m), Some(endpoint)) => rows.push((
            "model",
            pearl_settings::Candidate::new(endpoint.clone(), m.clone()).label(),
            own,
        )),
        (Some(m), None) => rows.push(("model", m.clone(), own)),
        (None, _) => rows.push(("model", bar.model(), bar_said)),
    }
    let effort = match &o.effort {
        Some(word) => (word.clone(), own),
        None => (
            bar.effort()
                .map(|e| e.as_str().to_string())
                .unwrap_or_else(|| String::from("auto")),
            bar_said,
        ),
    };
    rows.push(("effort", effort.0, effort.1));
    let window = match (&o.model, &o.endpoint) {
        (Some(model), Some(endpoint)) => bar.context_window_for_endpoint(model, endpoint),
        (Some(model), None) => bar.context_window_for(model),
        (None, _) => bar.context_window(),
    };
    rows.push(("window", window.to_string(), "the model"));
    let infinity = pearl_settings::INFINITY;
    match o.rounds {
        Some(n) => rows.push(("rounds", n.to_string(), own)),
        None => rows.push(("rounds", String::from(infinity), "no ceiling")),
    }
    match o.tokens {
        Some(n) => rows.push(("tokens", n.to_string(), own)),
        None => rows.push(("tokens", String::from(infinity), "no ceiling")),
    }
    if o.spend.is_some() || app.oneshot_cost_known() {
        match o.spend {
            Some(nano) => rows.push(("spend", app.oneshot_money(nano), own)),
            None => rows.push(("spend", String::from(infinity), "no ceiling")),
        }
    }
    let mut lines: Vec<Line<'static>> = Vec::new();
    let head = String::from(
        "  settles in this row · nothing is dispatched but its merge back to the baseline",
    );
    lines.push(Line::from(vec![
        Span::styled("oneshot", style::key()),
        Span::styled(head, dim),
    ]));
    for (name, value, source) in rows {
        let said = format!("· {name:<7} {value} · {source}");
        for piece in wrap(&said, width) {
            lines.push(Line::styled(piece, dim));
        }
    }
    lines.push(Line::default());
    lines
}

/// The row's absolute usage, on its own line: a cache percentage alone can
/// read as healthy while the row re-reads hundreds of thousands of tokens a
/// round. `up` is the whole prompt billed, not the cache share; `fresh` is
/// what each round added without the cache; `tools` is the result text the
/// model was shown.
fn volume_lines(n: &pearl_core::Node, width: usize) -> Vec<Line<'static>> {
    let rounds = n.cost.rounds;
    if rounds == 0 {
        return Vec::new();
    }
    let tools: u64 = n
        .bills
        .iter()
        .map(|bill| {
            if bill.tool_output_chars > 0 {
                bill.tool_output_chars
            } else {
                bill.turns
                    .iter()
                    .map(|turn| turn.result.chars().count() as u64)
                    .sum()
            }
        })
        .sum();
    let avg_ctx = n.cost.up / rounds;
    let avg_fresh = n.cost.fresh() / rounds;
    let said = format!(
        "up {} \u{b7} avg ctx {} \u{b7} fresh {}/rd \u{b7} out {} \u{b7} tools {} chars",
        pearl_cost::tokens_u64(u64::from(n.cost.up)),
        pearl_cost::tokens(avg_ctx),
        pearl_cost::tokens(avg_fresh),
        pearl_cost::tokens_u64(u64::from(n.cost.down)),
        pearl_cost::tokens_u64(tools),
    );
    let lead = "volume";
    let hang = "  ";
    let room = width
        .saturating_sub(crate::fit::width_of(lead) + crate::fit::width_of(hang))
        .max(1);
    let dim = style::dim();
    let mut rows: Vec<Line<'static>> = Vec::new();
    for (i, piece) in wrap_words(&said, room).into_iter().enumerate() {
        if i == 0 {
            rows.push(Line::from(vec![
                Span::styled(lead, style::key()),
                Span::styled(format!("{hang}{piece}"), dim),
            ]));
        } else {
            rows.push(Line::styled(
                format!(
                    "{}{piece}",
                    " ".repeat(crate::fit::width_of(lead) + crate::fit::width_of(hang))
                ),
                dim,
            ));
        }
    }
    rows
}

fn lay_out(
    app: &App,
    node: Option<&pearl_core::Node>,
    focused_line: Option<&pearl_core::Line>,
    focused_line_is_default: bool,
    width: usize,
    ctx: &crate::app::PriceContext,
) -> (Vec<Line<'static>>, Option<usize>, Doors) {
    let said = node.and_then(|n| n.result.clone());
    let error = node.and_then(|n| n.error.clone());
    // The act on hand is a reading, not a document: folded it is one row
    // whatever the command is, so a multi-line command alternating with a
    // one-line one no longer grows and shrinks the report under a window that
    // rests at its end. `T` lays the whole command out.
    let act = node
        .and_then(|n| n.activity.as_deref())
        .filter(|_| said.is_none() && error.is_none());
    let act_rows = act.map(|act| act.lines().count()).filter(|rows| *rows > 1);
    let doors = Doors {
        thought_lines: node
            .and_then(|n| n.reasoning.as_deref())
            .map(|text| text.lines().count()),
        rounds: node.map_or(0, |n| n.bills.len()),
        command_lines: act_rows,
    };
    let thought = node.and_then(|n| n.reasoning.clone());
    let act = act.map(|act| {
        if app.show_command {
            act.to_string()
        } else {
            folded_act(act, width)
        }
    });
    let answer = said
        .or(error)
        .or(act)
        .unwrap_or_else(|| String::from("no report yet"));
    let dim = style::dim();
    let mut lines: Vec<Line<'static>> = Vec::new();
    // Where the detail under the rounds begins, when it stands open above
    // the answer: the head of the first door `T` opens.
    let mut rounds_at: Option<usize> = None;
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
    if let Some(n) = node {
        if let Some(line) = focused_line {
            let path = crate::app::line_place(line);
            let kind = crate::app::line_kind(line, focused_line_is_default)
                .map(|kind| format!(" · {kind}"))
                .unwrap_or_default();
            let branch = if line.branch.is_empty() {
                String::new()
            } else {
                format!(" · branch ⎇ {}", line.branch)
            };
            let merge = if !line.is_workline() || line.branch.is_empty() {
                String::new()
            } else {
                format!(" · merge: git merge {}", line.branch)
            };
            // The line row names the worktree and its branch, and both can run
            // long: on a narrow pane the row used to be clipped by the panel
            // and the branch and merge command fell off the glass. It wraps
            // between its words like a round's note, the rest of the sentence
            // hung two cells in under the key.
            let said = format!(
                "⑂ {} · worktree ▣ {}{}{}{}",
                line.name, path, kind, branch, merge
            );
            let lead = "line";
            let hang = "  ";
            let room = width
                .saturating_sub(crate::fit::width_of(lead) + crate::fit::width_of(hang))
                .max(1);
            let mut bodies: Vec<String> = Vec::new();
            for row in wrap_words(&said, room) {
                if crate::fit::width_of(&row) <= room {
                    bodies.push(row);
                } else {
                    bodies.extend(wrap(&row, room));
                }
            }
            if bodies.is_empty() {
                bodies.push(String::new());
            }
            for (i, body) in bodies.into_iter().enumerate() {
                if i == 0 {
                    lines.push(Line::from(vec![
                        Span::styled(lead, style::key()),
                        Span::styled(format!("{hang}{body}"), dim),
                    ]));
                } else {
                    lines.push(Line::styled(format!("{hang}{body}"), dim));
                }
            }
        }
        if let Some(plan) = n.plan {
            lines.push(Line::from(vec![
                Span::styled("promised", style::key()),
                Span::styled(format!(" {plan}"), dim),
            ]));
        }
        if let Some(o) = &n.oneshot {
            lines.extend(oneshot_lines(app, o, width));
        }
        if n.cost.rounds > 0 {
            lines.extend(volume_lines(n, width));
            lines.push(Line::default());
        }
        if app.show_rounds && !n.bills.is_empty() {
            rounds_at = Some(lines.len());
        }
        for (i, bill) in n.bills.iter().enumerate() {
            let money = app.round_money_with(bill, ctx);
            lines.extend(bill_line(i + 1, bill, money.as_deref(), width));
            // The model's own sentence beside its tool call is the human's
            // progress report; it stays visible without opening the round.
            lines.extend(progress_lines(bill, width));
            if app.show_rounds {
                lines.extend(round_detail(i + 1, bill, width));
            }
        }
        if n.state == pearl_core::NodeState::Running
            && let Some(ms) = n.round_ms()
        {
            lines.extend(live_line(n.bills.len() + 1, ms, n.round_ttft_ms(), width));
        }
        if !n.bills.is_empty() || n.round_ms().is_some() {
            lines.push(Line::default());
        }
    }
    if let Some(n) = node
        && let Some(ledger) = n.cost.ledger()
    {
        lines.push(Line::from(vec![
            Span::styled("ledger", style::key()),
            Span::styled(format!("  {ledger}"), dim),
        ]));
        lines.push(Line::default());
    }
    if let Some(n) = node
        && !n.notices.is_empty()
    {
        lines.push(Line::styled(String::from("noted"), style::key()));
        for notice in &n.notices {
            let said = format!("· {notice}");
            lines.extend(wrap(&said, width).into_iter().map(|l| Line::styled(l, dim)));
        }
        lines.push(Line::default());
    }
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
    if let Some(n) = node
        && let Some(handover) = &n.handover
    {
        for said in wrap(handover, width) {
            lines.push(Line::styled(said, dim));
        }
        lines.push(Line::default());
    }
    // The human's own words come last of the notes and right above the answer:
    // the window rests at the answer, and a steering sentence the row obeyed
    // belongs beside the words it shaped rather than at the top of a long
    // page the reader has already scrolled past.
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
    let mut answer_at = lines.len();
    if let Some(n) = node
        && n.state == NodeState::AwaitingInput
        && let Some(question) = n.question.as_deref()
    {
        lines.push(Line::styled(String::from("question"), style::key()));
        lines.extend(wrap(question, width).into_iter().map(|l| Line::from(l)));
        lines.push(Line::default());
    }
    let mut thought_at: Option<usize> = None;
    if let (Some(t), true) = (&thought, app.show_thinking) {
        thought_at = Some(lines.len());
        lines.push(Line::styled(String::from("thinking"), style::key()));
        lines.extend(wrap(t, width).into_iter().map(|l| Line::styled(l, dim)));
        lines.push(Line::default());
        answer_at = lines.len();
        lines.push(Line::styled(String::from("answer"), style::strong()));
    }
    // The one line the thinking is named by, above the answer and whether or
    // not the thinking is open: a row that thought for a minute and wrote one
    // sentence left nothing on the page to say what the round was doing, and
    // the count on the rule (`+thinking, N lines`) told the human a door
    // existed without saying what was behind it. The title is the last round's
    // own first line, because that is the round whose words the answer came
    // from; when the thinking is open the whole text follows and the title is
    // its own first line again, so it is dropped there.
    if !app.show_thinking
        && let Some(title) = thought.as_deref().and_then(thought_title)
    {
        for piece in wrap(&format!("◇ {title}"), width) {
            lines.push(Line::styled(piece, dim));
        }
    }
    let failed = node.is_some_and(|n| n.state == NodeState::Failed);
    let ink = if failed {
        style::strong()
    } else {
        Style::default()
    };
    let settled = node.is_some_and(|n| n.is_settled());
    let fitted = crate::tables::fit(&answer, width);
    lines.extend(crate::marks::lines(&fitted, width, ink));
    if settled {
        lines.push(Line::default());
        lines.push(end_of_report(width.max(1)));
    }
    // With a door open the window rests at the head of the earliest one:
    // both doors stand above the answer, so a window left at the answer
    // shows the title say `thinking open` over the very rows it unfolded
    // and not one row of them. The rounds section is laid out above the
    // thinking, so when `T` opens both, rounds come first. Folded again,
    // the answer is the rest.
    let rest_at = if app.show_rounds
        && let Some(at) = rounds_at
    {
        at
    } else if app.show_thinking
        && let Some(at) = thought_at
    {
        at
    } else {
        answer_at
    };
    (lines, settled.then_some(rest_at), doors)
}

/// The report's title: the pane's name, then what `T` has open or folded
/// away on this task. The thinking speaks of its lines only when the node has
/// any; the round detail speaks only when a round was billed, and the act
/// speaks only when its command takes more than one row, so a task that has
/// nothing behind a door never advertises one. All parts join in one pair of
/// parentheses: `report (thinking open, +rounds)`.
fn report_title(
    doors: Doors,
    show_thinking: bool,
    show_rounds: bool,
    show_command: bool,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(lines) = doors.thought_lines {
        parts.push(if show_thinking {
            String::from("thinking open")
        } else {
            format!("+thinking, {lines} lines")
        });
    }
    if doors.rounds > 0 {
        parts.push(if show_rounds {
            String::from("rounds open")
        } else {
            String::from("+rounds")
        });
    }
    if let Some(lines) = doors.command_lines {
        parts.push(if show_command {
            String::from("command open")
        } else {
            format!("+command, {lines} lines")
        });
    }
    if parts.is_empty() {
        format!("{RULE_STUB}report ")
    } else {
        format!("{RULE_STUB}report ({}) ", parts.join(", "))
    }
}

/// The act on hand as one row: its first line, cut where the glass ends, and
/// a note of how many rows the whole command takes when it takes more than
/// one. The report window rests at its end while a row runs, so an act that
/// changed height between tool calls pushed the whole page up and down.
fn folded_act(act: &str, width: usize) -> String {
    let rows = act.lines().count();
    let first = act.lines().next().unwrap_or_default().trim();
    let more = format!(" (+{} lines)", rows - 1);
    let more_width = crate::fit::width_of(&more);
    if rows <= 1 || width <= more_width {
        return crate::fit::head(first, width);
    }
    format!("{}{more}", crate::fit::head(first, width - more_width))
}

/// The one line the row's thinking is named by: the first line of the last
/// thought written on it.
///
/// A round writes its title as one line, and a row that took several rounds
/// holds them one per paragraph, so the last paragraph is the round the answer
/// came from. A log from before titles were written holds the whole thought
/// there, and its first line is the best name it has. Clipped to a single
/// row's worth of words so one thought cannot become a paragraph of its own.
fn thought_title(text: &str) -> Option<String> {
    const TITLE_WORD: usize = 100;
    let tail = text.rsplit("\n\n").find(|part| !part.trim().is_empty())?;
    let line = tail.lines().map(str::trim).find(|line| !line.is_empty())?;
    let bare = line.trim_matches('*').trim();
    let line = pearl_core::one_line(if bare.is_empty() { line } else { bare });
    if line.is_empty() {
        return None;
    }
    Some(match line.char_indices().nth(TITLE_WORD) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line,
    })
}

/// The mark that closes a settled report: a heavy rule with `END OF REPORT`
/// set into the middle of it.
///
/// It used to be a dim rule with a lowercase `end` in the right half, and a
/// quiet grey rule is a line the eye scrolls straight past -- which is the
/// one thing an end mark must not be. The words now sit in the middle of the
/// rule and are capitals, because nothing after this line is prose, and the
/// whole row carries weight, an underline and the accent hue: the attribute
/// survives a monochrome terminal, the hue reads at a glance on a colour one.
///
/// A screen too narrow for the label keeps the rule alone rather than a cut
/// sentence.
fn end_of_report(width: usize) -> Line<'static> {
    const LABEL: &str = " END OF REPORT ";
    // `━` is East Asian Ambiguous: on a console set to draw it two columns
    // wide, `repeat(columns)` draws twice the columns. The count is glyphs,
    // so it is taken from the glyph's own width.
    let heavy = crate::fit::char_width('━').max(1);
    let label = crate::fit::width_of(LABEL);
    let rule = width.saturating_sub(label);
    let drawn = if rule < 4 {
        "━".repeat(width / heavy)
    } else {
        let left = (rule / 2) / heavy;
        let right = (rule - rule / 2) / heavy;
        format!("{}{LABEL}{}", "━".repeat(left), "━".repeat(right))
    };
    Line::styled(drawn, style::typed())
}

/// Where the report's window starts, in document rows. One function, because
/// a window that starts anywhere but here is a window the selection and the
/// drawing would disagree about.
pub fn report_offset(app: &App, height: usize, len: usize) -> usize {
    let room = len.saturating_sub(height);
    if app.report_held() == 0
        && !app.report_moved
        && let Some(answer) = report_answer(app)
    {
        return answer.min(room);
    }
    len.saturating_sub(app.report_held().min(room))
        .saturating_sub(height)
}

/// Where a settled task's report rests in its rows, when the pane is following
/// and has one: the answer, or the head of the first door `T` has open.
pub fn report_answer(app: &App) -> Option<usize> {
    app.report.borrow().as_ref().and_then(|laid| laid.answer)
}

fn render_report(app: &App, frame: &mut Frame, area: Rect) {
    let pane = Region::new(area).border(Insets::new(0, 0, 1, 0));
    let inner = pane.content();
    let lines = report_lines(app, pane.width());
    let doors = app
        .report
        .borrow()
        .as_ref()
        .map_or_else(Doors::default, |laid| laid.doors);
    app.report_len.set(lines.len());
    let page = (inner.height as usize).max(1);
    app.report_page.set(page);
    let start = report_offset(app, page, lines.len());
    let end = (start + page).min(lines.len());
    let back = lines.len().saturating_sub(end);
    let mut title = report_title(doors, app.show_thinking, app.show_rounds, app.show_command);
    if back > 0 {
        title = format!("{title}(+{back} newer) ");
    }
    // The rule draws the title as far as the pane is wide and stops mid-word
    // there (`paint::titles`), which cut the closing `)` of a long report name
    // in a narrow window. Elide it here instead so it ends in `…`.
    let title = crate::fit::head(&title, area.width as usize);
    let (_, motions) = app.motion_hints();
    let title_line = rule_title(&title);
    let hint_line =
        hint_that_fits(area, &title, motions).map(|hint| rule_hint(&hint).right_aligned());
    let page_lines = &lines[start..end];
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::bottom_rule(
                &mut *buf,
                area,
                &title_line,
                hint_line.as_ref(),
                style::border(),
            );
            paint::paragraph_lines(buf, inner, page_lines, Style::default());
        }),
        pane.border_box(),
    );
}

/// The queue as the pane draws it: one row per task, in order, whether or not
/// the pane is tall enough. The cursor glyph follows the focus, so a copy of
/// the rows reads the way the screen did.
pub fn list_lines(queue: &Queue, width: usize) -> Vec<String> {
    list_rows(queue, width)
}

/// The rows the list draws, in order, one string per task.
pub fn list_rows(queue: &Queue, width: usize) -> Vec<String> {
    queue.with_view_rows(|view| {
        // The rows as text, with no rate card in hand: a reading of the queue
        // alone cannot price a round, so the tail stays the tokens it always
        // was. The pane goes through `shown`, which has the `App`'s card.
        list_rows_in(&view, width, &|_| None)
            .into_iter()
            .map(|row| row.text)
            .collect()
    })
}

/// The same rows from the borrowed view, so a frame that draws the list once
/// clones no node out of the queue.
fn list_rows_in(view: &ViewRows, width: usize, money: Money<'_>) -> Vec<RowView> {
    let focus = view.focus();
    let busy = view.busy_lines();
    view.nodes()
        .map(|node| {
            let on_baseline = view.line_of(node).is_some_and(|line| line.is_baseline());
            let landed = view
                .line_of(node)
                .is_some_and(|line| view.merged_line(line.id));
            row_view(
                node,
                width,
                focus,
                money(node).as_deref(),
                on_baseline,
                landed,
                wait_note(view.wait_reason(node.id, &busy)),
            )
        })
        .collect()
}

/// The words a row wears when the dispatch scan will not take it yet, or
/// nothing when it is ready. The reason is `Queue::wait_reason`'s own, so a
/// phrase drawn here cannot promise a turn the runner will not give; the
/// wording is this surface's, and the reason decides which sentence it is.
fn wait_note(reason: Option<pearl_core::WaitReason>) -> &'static str {
    match reason {
        None | Some(pearl_core::WaitReason::NotQueued) => "",
        Some(pearl_core::WaitReason::Held) => "",
        Some(pearl_core::WaitReason::ParentQueued(_)) => "waiting on its parent",
        Some(pearl_core::WaitReason::SourceBusy(_)) => "waiting on the source line",
        Some(pearl_core::WaitReason::LineBusy) => "line is busy",
    }
}

/// What the list says about one task's money, or nothing when no card can
/// price every round it billed. The list has no rate card of its own: the
/// `App` hands the reading in, so the row's key folds the price and a
/// refreshed card moves the row rather than leaving yesterday's money on it.
type Money<'a> = &'a dyn Fn(&pearl_core::Node) -> Option<String>;

/// One drawn row, laid out and ready to paint.
#[derive(Debug, Clone)]
struct DrawnRow {
    row: RowView,
    line: Option<pearl_core::NodeId>,
    /// Whether the cursor stood on this row when it was drawn. Focus changes
    /// only re-lay the two rows involved.
    focused: bool,
    /// The weight the whole line wears: the cursor's, the dim of a place the
    /// work opened, or none.
    base: Style,
    /// The row's styled spans, cut once when the row is laid out.
    spans: Vec<Span<'static>>,
}

/// The list's rows and the readings they were laid out from.
///
/// A row is laid out once and kept until something it was made of moves. The
/// list revision moves only for row-visible writes (and the cursor), so a live
/// round writing activity, bills or thoughts into the focused report does not
/// re-lay the list; a running row's clock moves its own row and nothing else's.
/// Per-row list versions let a one-row change reuse every other drawn row
/// without even hashing its fields. The flat text a task reads back is built
/// on demand from the same rows.
#[derive(Debug, Clone)]
pub struct Listed {
    list_revision: u64,
    clock: u64,
    width: usize,
    scope: pearl_core::RowsShown,
    ids: Vec<pearl_core::NodeId>,
    keys: Vec<u64>,
    versions: Vec<u64>,
    clocks: Vec<u64>,
    rows: std::sync::Arc<Vec<std::sync::Arc<DrawnRow>>>,
    /// Per-row `landed` reading: whether the row's workline already has a
    /// Done merge row. A merge landing moves that row and nothing else in the
    /// tree, so the fast path has to compare this itself.
    merged: Vec<bool>,
    /// Per-row wait phrase: the words the row wears when the dispatch scan
    /// will not take it yet. A line being held or released moves this row
    /// without writing the row itself, so the fast path compares it itself.
    waits: Vec<&'static str>,
    text: std::cell::RefCell<Option<std::sync::Arc<String>>>,
    /// The rate snapshot and the selected house/model fallback the rows were
    /// priced against. A row key folds these, and the fast path checks them,
    /// so a refreshed card or a model switch moves the money on the rows.
    cards_epoch: u64,
    house: String,
    model: String,
    focus_row: Option<usize>,
    /// The line whose header holds the cursor, when the cursor is not on a row.
    focus_line: Option<pearl_core::NodeId>,
    /// Per-line `(running, waiting, held, serial, activity)` readings taken in
    /// the same pass that laid the rows out.
    line_stats: std::sync::Arc<
        std::collections::HashMap<pearl_core::NodeId, (usize, usize, usize, u64, u64)>,
    >,
    running_count: usize,
    waiting_count: usize,
    /// Every fixed work line, read in the same tree pass as the rows, so a
    /// draw does not walk the fence again for each line it draws.
    lines: std::sync::Arc<Vec<pearl_core::Line>>,
    /// The line ids shown under `scope`, in the order the list groups them.
    shown_lines: std::sync::Arc<Vec<pearl_core::NodeId>>,
}

/// What a frame draws: the cached rows, where the cursor stands among them,
/// how many rows the list holds, and the line readings from the same pass.
struct Shown {
    rows: std::sync::Arc<Vec<std::sync::Arc<DrawnRow>>>,
    focus_row: Option<usize>,
    focus_line: Option<pearl_core::NodeId>,
    lines: std::sync::Arc<Vec<pearl_core::Line>>,
    shown_lines: std::sync::Arc<Vec<pearl_core::NodeId>>,
    line_stats: std::sync::Arc<
        std::collections::HashMap<pearl_core::NodeId, (usize, usize, usize, u64, u64)>,
    >,
    running_count: usize,
    waiting_count: usize,
}

/// Every field a drawn row is made of, as one number. Two rows with the same
/// key lay out to the same cells and wear the same weights, so the drawn one
/// is handed back without being built again.
fn row_key(
    view: &ViewRows,
    node: &pearl_core::Node,
    width: usize,
    focus: Option<pearl_core::NodeId>,
    wait: &str,
    price_key: (u64, &str, &str),
) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    hash = fold_u64(hash, width as u64);
    hash = fold_id(hash, node.id);
    let at_focus = Some(node.id) == focus;
    let on_baseline = view.line_of(node).is_some_and(|line| line.is_baseline());
    let landed = view
        .line_of(node)
        .is_some_and(|line| view.merged_line(line.id));
    hash = fold(
        hash,
        badge_of(node, node.held, on_baseline, landed).as_bytes(),
    );
    hash = fold(
        hash,
        &[
            state_tag(node.state),
            u8::from(at_focus),
            u8::from(node.held),
            u8::from(node.pearl_opened()),
        ],
    );
    hash = fold(hash, node.title.as_bytes());
    hash = fold(hash, wait.as_bytes());
    if let Some(line) = view.line_of(node) {
        hash = fold_id(hash, line.id);
        hash = fold(hash, line.name.as_bytes());
        if line.name.is_empty() {
            hash = fold(hash, line.worktree.as_deref().unwrap_or("").as_bytes());
            hash = fold(hash, line.repo.as_bytes());
        }
    }
    hash = fold_u32(hash, node.changed.unwrap_or(0));
    hash = fold_u32(hash, node.commits.unwrap_or(0));
    hash = fold_u32(hash, node.steering.len() as u32);
    hash = fold(hash, node.question.as_deref().unwrap_or("").as_bytes());
    hash = fold_cost(hash, &node.cost);
    hash = fold_u64(
        hash,
        if node.state == NodeState::Running {
            node.worked_ms().div_euclid(1_000)
        } else {
            0
        },
    );
    hash = fold_u64(hash, node.bills.len() as u64);
    for bill in &node.bills {
        hash = fold_cost(hash, &bill.cost);
        hash = fold(hash, bill.note.as_bytes());
        hash = fold_u64(hash, bill.at.unwrap_or(0) as u64);
        for text in [bill.house.as_deref(), bill.model.as_deref()] {
            hash = fold_u64(hash, text.map_or(0, str::len) as u64);
            hash = fold(hash, text.unwrap_or("").as_bytes());
        }
    }
    // A row's price is read off the rate card and the selected house/model
    // fallback, not the bill alone, so those readings are in the key without
    // pricing every row: a card refreshed while a task sat still would
    // otherwise leave the drawn row saying the money it said yesterday.
    let (cards_epoch, house, model) = price_key;
    hash = fold_u64(hash, cards_epoch);
    hash = fold(hash, house.as_bytes());
    hash = fold(hash, model.as_bytes());
    hash
}

/// The rows as the list draws them, handed back as they were while nothing
/// they were made of moved.
fn shown(app: &App, width: usize) -> Shown {
    let queue = &app.queue;
    // One lock for the list revision and the running clock. Report-only writes
    // move the report cache, not this reading, so a live round does not cost
    // the list a rebuild every tick.
    let (list_revision, clock) = queue.list_state();
    let scope = app.focus_scope();
    let ctx = app.price_context();
    let cards_epoch = app.cards_epoch();
    if let Some(listed) = app.list.borrow().as_ref()
        && listed.list_revision == list_revision
        && listed.clock == clock
        && listed.width == width
        && listed.scope == scope
        && listed.cards_epoch == cards_epoch
        && listed.house == ctx.house
        && listed.model == ctx.model
    {
        return Shown {
            rows: std::sync::Arc::clone(&listed.rows),
            focus_row: listed.focus_row,
            focus_line: listed.focus_line,
            lines: std::sync::Arc::clone(&listed.lines),
            shown_lines: std::sync::Arc::clone(&listed.shown_lines),
            line_stats: std::sync::Arc::clone(&listed.line_stats),
            running_count: listed.running_count,
            waiting_count: listed.waiting_count,
        };
    }
    let previous = app.list.borrow().clone();
    // A view switch keeps the laid-out rows; only the cursor differs. A card
    // refresh or a model switch cannot reuse a row priced under the old
    // reading, so those rows are built again.
    let reusable = previous.as_ref().filter(|listed| {
        listed.width == width
            && listed.cards_epoch == cards_epoch
            && listed.house == ctx.house
            && listed.model == ctx.model
    });
    let (running_count, waiting_count) = queue.queue_counts();
    let (
        ids,
        keys,
        versions,
        clocks,
        merged,
        waits,
        rows,
        focus_row,
        focus_line,
        line_stats,
        lines,
        shown_lines,
    ) = queue.with_view_rows(|view| {
        let focus = view.focus_in(scope);
        let focus_line = view.focus_line_in(scope);
        let busy = view.busy_lines();
        let nodes_len = view.len();
        let mut ids = Vec::with_capacity(nodes_len);
        let mut keys = Vec::with_capacity(nodes_len);
        let mut versions = Vec::with_capacity(nodes_len);
        let mut clocks = Vec::with_capacity(nodes_len);
        let mut merged = Vec::with_capacity(nodes_len);
        let mut waits: Vec<&'static str> = Vec::with_capacity(nodes_len);
        let mut rows: Vec<std::sync::Arc<DrawnRow>> = Vec::with_capacity(nodes_len);
        let mut line_stats: std::collections::HashMap<
            pearl_core::NodeId,
            (usize, usize, usize, u64, u64),
        > = std::collections::HashMap::new();
        let mut focus_row = None;
        for (at, node) in view.nodes().enumerate() {
            let at_focus = Some(node.id) == focus;
            if at_focus {
                focus_row = Some(at);
            }
            let landed = view
                .line_of(node)
                .is_some_and(|line| view.merged_line(line.id));
            let worked_secs = if node.state == NodeState::Running {
                node.worked_ms().div_euclid(1_000)
            } else {
                0
            };
            let note = wait_note(view.wait_reason(node.id, &busy));
            // Fast path: the same row, untouched since its last write, and
            // with the same focus and running second. No hashing, no build.
            let cached = reusable.and_then(|listed| {
                let old = listed.rows.get(at)?;
                (listed.ids.get(at) == Some(&node.id)
                    && listed.versions.get(at) == Some(&node.list_version)
                    && listed.clocks.get(at) == Some(&worked_secs)
                    && listed.merged.get(at) == Some(&landed)
                    && listed.waits.get(at) == Some(&note)
                    && old.focused == at_focus)
                    .then(|| (listed.keys[at], std::sync::Arc::clone(old)))
            });
            let (key, drawn) = match cached {
                Some((key, drawn)) => (key, drawn),
                None => {
                    // The key folds the pricing inputs without pricing the
                    // row, so a row whose cells would come out identical is
                    // handed back without reading a single card. Only a
                    // row that is actually built pays for its money.
                    let key = row_key(
                        &view,
                        node,
                        width,
                        focus,
                        note,
                        (cards_epoch, &ctx.house, &ctx.model),
                    );
                    let kept = reusable.and_then(|listed| {
                        (listed.keys.get(at) == Some(&key)
                            && listed.ids.get(at) == Some(&node.id)
                            && listed
                                .rows
                                .get(at)
                                .is_some_and(|old| old.focused == at_focus))
                        .then(|| std::sync::Arc::clone(&listed.rows[at]))
                    });
                    (
                        key,
                        kept.unwrap_or_else(|| {
                            let money = app.node_money_with(node, &ctx);
                            std::sync::Arc::new(drawn_row(
                                &view,
                                node,
                                width,
                                focus,
                                money.as_deref(),
                                note,
                            ))
                        }),
                    )
                }
            };
            if let Some(line) = view.line_of(node) {
                let entry = line_stats.entry(line.id).or_default();
                let (running, waiting, held, serial, activity) = entry;
                *serial = (*serial).max(node.serial);
                *activity = activity
                    .saturating_add(node.cost.rounds as u64)
                    .saturating_add(node.bills.len() as u64);
                match node.state {
                    NodeState::Running => *running += 1,
                    NodeState::Queued if !node.held => *waiting += 1,
                    NodeState::Paused | NodeState::AwaitingInput => *held += 1,
                    _ if node.held => *held += 1,
                    _ => {}
                }
            }
            ids.push(node.id);
            keys.push(key);
            versions.push(node.list_version);
            clocks.push(worked_secs);
            merged.push(landed);
            waits.push(note);
            rows.push(drawn);
        }
        let lines = view.lines();
        let shown_lines = view.shown_lines_in(scope);
        (
            ids,
            keys,
            versions,
            clocks,
            merged,
            waits,
            rows,
            focus_row,
            focus_line,
            line_stats,
            lines,
            shown_lines,
        )
    });
    let rows = std::sync::Arc::new(rows);
    let line_stats = std::sync::Arc::new(line_stats);
    let lines = std::sync::Arc::new(lines);
    let shown_lines = std::sync::Arc::new(shown_lines);
    *app.list.borrow_mut() = Some(Listed {
        list_revision,
        clock,
        width,
        scope,
        ids,
        keys,
        versions,
        clocks,
        merged,
        waits,
        rows: std::sync::Arc::clone(&rows),
        text: std::cell::RefCell::new(None),
        cards_epoch,
        house: ctx.house,
        model: ctx.model,
        focus_row,
        focus_line,
        line_stats: std::sync::Arc::clone(&line_stats),
        running_count,
        waiting_count,
        lines: std::sync::Arc::clone(&lines),
        shown_lines: std::sync::Arc::clone(&shown_lines),
    });
    Shown {
        rows,
        focus_row,
        focus_line,
        lines,
        shown_lines,
        line_stats,
        running_count,
        waiting_count,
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
    let mut flat = String::new();
    for (at, drawn) in shown.rows.iter().enumerate() {
        if at > 0 {
            flat.push('\n');
        }
        flat.push_str(&drawn.row.text);
    }
    let text = std::sync::Arc::new(flat);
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
    money: Option<&str>,
    wait: &str,
) -> DrawnRow {
    let on_baseline = view.line_of(node).is_some_and(|line| line.is_baseline());
    let landed = view
        .line_of(node)
        .is_some_and(|line| view.merged_line(line.id));
    let row = row_view(node, width, focus, money, on_baseline, landed, wait);
    let at_focus = Some(node.id) == focus;
    let base = if at_focus {
        crate::style::cursor()
    } else {
        Style::default()
    };
    let mine = node.pearl_opened()
        && !matches!(
            node.state,
            NodeState::Running | NodeState::Failed | NodeState::AwaitingInput
        )
        && !at_focus;
    let badge = if mine {
        style::dim()
    } else {
        badge_style(node, node.held)
    };
    let base = if mine { style::dim() } else { base };
    let spans = row_spans(&row, Some(badge));
    DrawnRow {
        row,
        line: view.line_of(node).map(|line| line.id),
        focused: at_focus,
        base,
        spans,
    }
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

pub fn worktree_mark(line: &pearl_core::Line) -> String {
    if !line.name.is_empty() {
        return format!("⑂ line:{}", line.name);
    }
    let name = pearl_git::worktree::cached_worktree_label(
        std::path::Path::new(line.checkout()),
        std::path::Path::new(&line.repo),
    );
    format!("⑂ line:{name}")
}

/// The first line that holds a word, not the first line of the string.
///
/// A title or a question that opens with a blank line -- stored before the
/// commit started dropping those, or typed as a paste -- would otherwise fold
/// to a bare `…` and hide the words it holds one line below.
fn first_filled_line(text: &str) -> &str {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
}

fn row_view(
    node: &pearl_core::Node,
    width: usize,
    focus: Option<pearl_core::NodeId>,
    money: Option<&str>,
    on_baseline: bool,
    landed: bool,
    wait: &str,
) -> RowView {
    // The cursor cell is the only mark gutter: there is no `*` column, and
    // the cursor keeps column 0 whether it stands on a line header or on a
    // row. `↳` is what hangs a row off its line, and the line wears `⑂` for
    // its worktree, so the two sit in the same column: `❯ ▾ ⑂ line:a` over
    // `❯   ↳ ● title`. The two cells between the cursor and the mark are the
    // header's `▾ `, which a row has no fold state to fill.
    let cursor = if Some(node.id) == focus {
        String::from("❯ ")
    } else {
        String::from("  ")
    };
    let hang = format!("{cursor}  ↳ ");
    let badge = badge_of(node, node.held, on_baseline, landed);
    let head_of_row = if badge.is_empty() {
        hang.clone()
    } else {
        format!("{hang}{badge} ")
    };
    let room = width.saturating_sub(2 + crate::fit::width_of(&head_of_row));
    let mut tail = String::new();
    if !wait.is_empty() {
        tail.push_str(wait);
    }
    if !node.steering.is_empty() {
        tail.push_str(&format!("  {} to read", node.steering.len()));
    }
    if node.state == pearl_core::NodeState::Running {
        let mut live = node.cost;
        live.ms = node.worked_ms();
        tail.push_str("  ");
        if node.cost.is_empty() {
            tail.push_str(&live.describe_time_seconds());
        } else {
            tail.push_str(&live.describe_seconds());
        }
    } else if !node.cost.is_empty() {
        tail.push_str("  ");
        tail.push_str(&node.cost.describe());
    }
    // The task's money rides in the same right-hand reading as its tokens, the
    // way a round's line carries its own: one column of numbers the eye can
    // run down, not a second column bolted onto the end of the row.
    if let Some(money) = money {
        tail.push_str("  ");
        tail.push_str(money);
    }
    if let (NodeState::AwaitingInput, Some(question)) = (node.state, &node.question) {
        tail.push_str("  ");
        tail.push_str(&format!("? {}", first_filled_line(question)));
    }
    let first = first_filled_line(&node.title).to_string();
    let shortened = node.title.lines().count() > 1;
    let title = if shortened {
        format!("{first}…")
    } else {
        first
    };
    let mut hint = "";
    if shortened || crate::fit::width_of(&title) > room.saturating_sub(crate::fit::width_of(&tail))
    {
        const SAID: &str = "  (v shows it all)";
        if crate::fit::width_of(&tail) + crate::fit::width_of(SAID) + 8 <= room {
            hint = SAID;
        }
    }
    let title_room = room.saturating_sub(crate::fit::width_of(&tail) + crate::fit::width_of(hint));
    let head = crate::fit::head(&title, title_room);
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
        Some(hang.chars().count())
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

/// One-line parallel overview above the queue: up to four most relevant lines
/// (cursor line, running, then most recently added), with a tail
/// `+N more · l list`; colour is state (green running, yellow runnable, dim
/// idle, neutral held), never identity.
fn state_ink(running: usize, waiting: usize, held: usize) -> Style {
    if running > 0 {
        Style::default()
            .fg(Color::Indexed(78))
            .add_modifier(Modifier::BOLD)
    } else if waiting > 0 {
        Style::default()
            .fg(Color::Indexed(179))
            .add_modifier(Modifier::BOLD)
    } else if held == 0 {
        style::dim()
    } else {
        style::strong()
    }
}

fn line_overview(
    width: usize,
    focused: Option<pearl_core::NodeId>,
    all_lines: &[pearl_core::Line],
    stats: &std::collections::HashMap<pearl_core::NodeId, (usize, usize, usize, u64, u64)>,
) -> Line<'static> {
    // Compare borrowed names instead of cloning one per key extraction: this
    // runs whenever the queue cache rebuilds, and the order must stay exactly
    // `(running, waiting, held, activity, serial, focus, name)`. `held` sits
    // ahead of `activity` so a line holding carried rows for the human stays
    // in the stripped overview instead of folding into `+N more`: a held row
    // is the one thing waiting on a keypress rather than on time.
    let mut lines: Vec<&pearl_core::Line> = all_lines.iter().collect();
    lines.sort_by(|a, b| {
        let key = |l: &pearl_core::Line| {
            let (running, waiting, held, serial, activity) =
                stats.get(&l.id).copied().unwrap_or_default();
            let focus = usize::from(Some(l.id) != focused);
            (
                std::cmp::Reverse(running),
                std::cmp::Reverse(waiting),
                std::cmp::Reverse(held),
                std::cmp::Reverse(activity),
                std::cmp::Reverse(serial),
                focus,
            )
        };
        key(a).cmp(&key(b)).then_with(|| a.name.cmp(&b.name))
    });
    let token = |line: &pearl_core::Line| {
        let (running, waiting, held, _, _) = stats.get(&line.id).copied().unwrap_or_default();
        let mut counts = String::new();
        if running > 0 {
            counts.push_str(&format!(" ◉{running}"));
        }
        if waiting > 0 {
            counts.push_str(&format!(" ◌{waiting}"));
        }
        if held > 0 {
            counts.push_str(&format!(" ⋄{held}"));
        }
        // `›` is the single line the cursor is on: either the header it rests
        // on, or the line of the row it rests on.
        let mark = if Some(line.id) == focused { "›" } else { "" };
        (
            format!("{mark}⑂ line:{}{counts}", line.name),
            state_ink(running, waiting, held),
        )
    };
    let prefix = "lines ";
    let avail = width.saturating_sub(crate::fit::width_of(prefix));
    let mut spans = vec![Span::styled(prefix, style::key())];
    let mut used = 0usize;
    let mut shown = 0usize;
    let line_count = lines.len();
    for line in lines {
        let (text, ink) = token(line);
        let tail = if line_count > shown + 1 { 22 } else { 0 };
        let extra = crate::fit::width_of(&text) + usize::from(shown > 0) * 2;
        if shown > 0 && used + extra + tail > avail {
            break;
        }
        if shown > 0 {
            spans.push(Span::raw("  "));
        }
        spans.push(Span::styled(text, ink));
        used += extra;
        shown += 1;
    }
    if line_count > shown {
        spans.push(Span::styled(
            format!("  +{} more · l list", line_count - shown),
            style::dim(),
        ));
    }
    Line::from(spans)
}

/// A line's group header, wrapped between its words on a pane too narrow to
/// hold the branch and the worktree.
///
/// The `▾ ⑂ line:name` head stays one strong span on the first row; the dim
/// facts that follow wrap like the report's `line` row, the rest of the
/// sentence hung two cells in under the cursor gutter, so `⎇ branch` and the
/// worktree path are read on a narrow pane instead of clipped by the panel.
fn group_header(
    line: &pearl_core::Line,
    rows: usize,
    cursor: bool,
    launch_root: &str,
    width: usize,
) -> Vec<Line<'static>> {
    let tail = if rows == 0 {
        String::from(" · empty · a adds a task here")
    } else {
        format!(" · {rows} row(s) serial queue")
    };
    let branch = if line.branch.is_empty() {
        String::new()
    } else {
        format!(" · ⎇ {}", line.branch)
    };
    let place = crate::app::line_place(line);
    let is_default = !launch_root.is_empty() && line.is_default(launch_root);
    let kind = crate::app::line_kind(line, is_default)
        .map(|kind| format!(" · {kind}"))
        .unwrap_or_default();
    // Every header keeps the cursor gutter the rows use, so a header the cursor
    // rests on wears `❯` without moving its `▾` or `⑂` column: `❯ ▾ ⑂ line:a`
    // and `  ▾ ⑂ line:b` align with each other, and their `⑂` stands in the
    // column a task row's `↳` occupies, so a line's rows read as hanging from
    // its own mark.
    let lead = format!("{}▾ ⑂ line:{}", if cursor { "❯ " } else { "  " }, line.name);
    let hang = "  ";
    let room = width
        .saturating_sub(crate::fit::width_of(&lead) + crate::fit::width_of(hang))
        .max(1);
    let said = pearl_core::one_line(&format!("{branch}{tail} · ▣ {place}{kind}"));
    let mut bodies = wrap_paths(&said, room);
    if bodies.is_empty() {
        bodies.push(String::new());
    }
    let mut heads: Vec<Line<'static>> = Vec::with_capacity(bodies.len());
    for (i, body) in bodies.into_iter().enumerate() {
        if i == 0 {
            heads.push(Line::from(vec![
                Span::styled(lead.clone(), style::strong()),
                Span::styled(format!(" {body}"), style::dim()),
            ]));
        } else {
            heads.push(Line::styled(format!("{hang}{body}"), style::dim()));
        }
    }
    heads
}

fn render_list(app: &App, frame: &mut Frame, area: Rect) {
    let queue = &app.queue;
    // The rounded frame's inner area: Borders::ALL with no padding.
    let inner = Rect {
        x: area.x.saturating_add(1).min(area.right()),
        y: area.y.saturating_add(1).min(area.bottom()),
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    };
    // The rows and the lines are read in one tree pass, so a frame draws what
    // it was handed: no walk of the fence, no clone of every line, per draw.
    let laid = shown(app, inner.width.saturating_sub(2) as usize);
    let all_lines: &[pearl_core::Line] = laid.lines.as_slice();
    let has_lines = !all_lines.is_empty();
    let cursor_line = laid.focus_line.or_else(|| {
        laid.focus_row
            .and_then(|at| laid.rows.get(at))
            .and_then(|row| row.line)
    });
    let overview = (has_lines && inner.height >= 2).then(|| {
        line_overview(
            inner.width as usize,
            cursor_line,
            all_lines,
            &laid.line_stats,
        )
    });
    let strip_rows = usize::from(overview.is_some());
    let rows = (inner.height as usize).saturating_sub(strip_rows).max(1);
    let content = Rect {
        x: inner.x.saturating_add(1),
        y: inner.y.saturating_add(strip_rows as u16),
        width: inner.width.saturating_sub(2),
        height: inner.height.saturating_sub(strip_rows as u16),
    };
    app.queue_page.set(rows.max(1));
    enum Item {
        Header(pearl_core::NodeId),
        Row(usize),
    }
    let shown_lines = &laid.shown_lines;
    let mut by_line: std::collections::HashMap<pearl_core::NodeId, Vec<usize>> =
        std::collections::HashMap::with_capacity(shown_lines.len());
    for (at, row) in laid.rows.iter().enumerate() {
        if let Some(line) = row.line {
            by_line.entry(line).or_default().push(at);
        }
    }
    let mut items: Vec<Item> = Vec::new();
    let mut counts: std::collections::HashMap<pearl_core::NodeId, usize> =
        std::collections::HashMap::with_capacity(all_lines.len());
    let mut total = 0usize;
    if has_lines {
        for line in all_lines {
            if !shown_lines.contains(&line.id) {
                continue;
            }
            items.push(Item::Header(line.id));
            for at in by_line.remove(&line.id).unwrap_or_default() {
                total += 1;
                *counts.entry(line.id).or_default() += 1;
                items.push(Item::Row(at));
            }
        }
        // A row without a line belongs to no group; keep it visible at the
        // tail rather than dropping it from the list it was counted in.
        for (at, row) in laid.rows.iter().enumerate() {
            if row.line.is_none() {
                total += 1;
                items.push(Item::Row(at));
            }
        }
    } else {
        for at in 0..laid.rows.len() {
            total += 1;
            items.push(Item::Row(at));
        }
    }
    let focus_item = laid
        .focus_row
        .and_then(|at| {
            items
                .iter()
                .position(|item| matches!(item, Item::Row(row) if *row == at))
        })
        .or_else(|| {
            laid.focus_line.and_then(|id| {
                items
                    .iter()
                    .position(|item| matches!(item, Item::Header(line) if *line == id))
            })
        })
        .unwrap_or(0);
    // A row the cursor can sit on is never the window's last row while another
    // item waits below it: a row PEARL places under the cursor lands in the
    // one spare row instead of off the glass. Only on the list's own tail may
    // the cursor reach the bottom edge (ADR 205).
    let keep_below = usize::from(rows > 1 && focus_item + 1 < items.len());
    let mut start = app.list_top.get().min(items.len().saturating_sub(rows));
    if focus_item < start {
        start = focus_item;
    } else if focus_item + keep_below >= start + rows {
        start = focus_item + keep_below + 1 - rows;
    }
    start = start.min(items.len().saturating_sub(rows));
    app.list_top.set(start);
    enum Visible {
        Header(Vec<Line<'static>>),
        Row(usize),
    }
    let mut visible: Vec<Visible> = Vec::with_capacity(rows.min(items.len().saturating_sub(start)));
    let (mut before_rows, mut in_rows) = (0usize, 0usize);
    for item in &items[..start] {
        if matches!(item, Item::Row(_)) {
            before_rows += 1;
        }
    }
    // A group header wraps on a narrow pane, so it may take more than the one
    // row it was counted as: the page fills with the rows it draws, and the
    // focused item is never pushed off the bottom by the wrapping above it.
    let header_width = content.width as usize;
    let mut used = 0usize;
    for (i, item) in items.iter().enumerate().skip(start) {
        let want = match *item {
            Item::Header(id) => all_lines.iter().find(|line| line.id == id).map(|line| {
                group_header(
                    line,
                    *counts.get(&id).unwrap_or(&0),
                    laid.focus_line == Some(id),
                    app.queue.launch_root().as_str(),
                    header_width,
                )
            }),
            Item::Row(_) => None,
        };
        let need = match *item {
            Item::Header(_) => want.as_ref().map_or(0, Vec::len),
            Item::Row(_) => 1,
        };
        if used + need > rows && i > focus_item {
            break;
        }
        used += need;
        match *item {
            Item::Header(_) => {
                if let Some(heads) = want {
                    visible.push(Visible::Header(heads));
                }
            }
            Item::Row(at) => {
                visible.push(Visible::Row(at));
                in_rows += 1;
            }
        }
    }
    let range = if total == 0 {
        String::from("queue 0 of 0")
    } else if in_rows == 0 {
        format!("queue 0 of {total}")
    } else {
        format!(
            "queue {}-{} of {total}",
            before_rows + 1,
            before_rows + in_rows
        )
    };
    let mut parts = vec![range];
    // The reading names the view. The key that changes it rides in the rule's
    // hint with the keys that move the queue, because the row leaves Tab out --
    // it changes the shape of the list, not the row in front of the cursor
    // (ADR 74) -- and the title's dim shimmer is no place for a key to be
    // learned.
    parts.push(format!("view:{}", app.line_view.as_str()));
    let (running_n, waiting) = (laid.running_count, laid.waiting_count);
    if running_n > 0 {
        parts.push(format!("{running_n} running"));
    }
    if waiting > 0 {
        parts.push(format!("{waiting} waiting"));
    }
    // The overview names the cursor line but not its branch or worktree, so
    // the banner adds those when there is room beside the motion hint, which
    // is the part the human needs to find the view key.
    let (motions, _) = app.motion_hints();
    let hint_room = crate::fit::width_of(&motions) + 8;
    let room = (area.width as usize).saturating_sub(hint_room);
    if let Some(banner) = app.line_banner() {
        let already = parts.iter().any(|p| p.contains("⑂ line:"));
        let base = format!("{RULE_STUB}{} ", parts.join(" · "));
        let used = crate::fit::width_of(&base) + crate::fit::width_of(&banner) + 3;
        if !already && used <= room {
            parts.push(banner);
        }
    }
    let shown = format!("{RULE_STUB}{} ", parts.join(" · "));
    let (motions, _) = app.motion_hints();
    let phase = if laid.running_count > 0 && !app.is_prompting() {
        app.pulse.get()
    } else {
        0
    };
    let title_line = match shown.strip_prefix(RULE_STUB) {
        Some(rest) => {
            let mut spans = vec![Span::styled("─ ", style::border())];
            if phase > 0 {
                // The quiet cells keep the rule's own dim, which is what every
                // word on a border wears, and the crest lights its way across
                // them.
                spans.extend(style::shimmer_spans(rest, style::dim(), phase));
            } else {
                spans.push(Span::styled(rest.to_string(), style::dim()));
            }
            Line::from(spans)
        }
        None => rule_title(&shown),
    };
    let hint_line =
        hint_that_fits(area, &shown, motions).map(|hint| rule_hint(&hint).right_aligned());
    let legend = badge_legend_that_fits(area, badge_legend());
    frame.render_widget(
        Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
            paint::rounded_box(
                buf,
                area,
                &title_line,
                hint_line.as_ref(),
                legend.as_ref(),
                style::border(),
            )
        }),
        area,
    );
    if let Some(id) = app.flashing_line()
        && let Some(line) = queue.line(id)
    {
        let badge = format!(" ⑂ line:{} ", line.name);
        let width = crate::fit::width_of(&badge).min(area.width.saturating_sub(1) as usize) as u16;
        let badge_line = Line::from(Span::styled(badge, style::marked()));
        frame.render_widget(
            Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
                paint::clear_style(buf, area);
                paint::paragraph_line(buf, area, &badge_line, Style::default())
            }),
            Rect {
                x: area.x.saturating_add(1),
                y: area.y,
                width,
                height: 1,
            },
        );
    }
    if let Some(id) = app.flashing_carrier()
        && let Some(line) = queue.line_of(id).and_then(|at| queue.line(at))
    {
        let held = queue.with_task(id, |node| node.is_some_and(|n| n.held));
        let badge = if held {
            format!(" \u{21e2} line:{} {} ", line.name, HELD)
        } else {
            format!(" \u{21e2} line:{} ", line.name)
        };
        let width = crate::fit::width_of(&badge).min(area.width.saturating_sub(1) as usize) as u16;
        let badge_line = Line::from(Span::styled(badge, style::marked()));
        frame.render_widget(
            Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
                paint::clear_style(buf, area);
                paint::paragraph_line(buf, area, &badge_line, Style::default())
            }),
            Rect {
                x: area.x.saturating_add(1),
                y: area.y,
                width,
                height: 1,
            },
        );
    }
    if let Some(overview) = overview {
        let overview_rect = Rect {
            x: inner.x,
            y: inner.y,
            width: inner.width,
            height: 1,
        };
        frame.render_widget(
            Paint(|area: Rect, buf: &mut ratatui::buffer::Buffer| {
                paint::paragraph_line(buf, area, &overview, Style::default())
            }),
            overview_rect,
        );
    }
    frame.render_widget(
        Paint(|_: Rect, buf: &mut ratatui::buffer::Buffer| {
            let mut at = 0u16;
            for item in visible.iter() {
                if at >= content.height {
                    break;
                }
                match item {
                    Visible::Header(lines) => {
                        for line in lines {
                            if at >= content.height {
                                break;
                            }
                            let rect = Rect {
                                x: content.x,
                                y: content.y + at,
                                width: content.width,
                                height: 1,
                            };
                            paint::line(buf, rect, line);
                            at += 1;
                        }
                    }
                    Visible::Row(at_row) => {
                        let rect = Rect {
                            x: content.x,
                            y: content.y + at,
                            width: content.width,
                            height: 1,
                        };
                        let row = &laid.rows[*at_row];
                        paint::row(buf, rect, row.base, &row.spans);
                        at += 1;
                    }
                }
            }
        }),
        content,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_badge_is_one_narrow_cell() {
        for state in [
            NodeState::Queued,
            NodeState::Running,
            NodeState::AwaitingInput,
            NodeState::Paused,
            NodeState::Done,
            NodeState::Failed,
            NodeState::Cancelled,
        ] {
            let glyph = badge(state);
            assert_eq!(
                glyph.chars().count(),
                1,
                "badge for {state:?} is not one character: {glyph:?}"
            );
            assert_eq!(
                crate::fit::width_of(glyph),
                1,
                "badge for {state:?} is not one cell: {glyph:?}"
            );
        }
        for glyph in [HELD, CHANGED, COMMITTED, LANDED] {
            assert_eq!(
                glyph.chars().count(),
                1,
                "mark is not one character: {glyph:?}"
            );
            assert_eq!(
                crate::fit::width_of(glyph),
                1,
                "mark is not one cell: {glyph:?}"
            );
        }
    }

    #[test]
    fn a_long_path_wraps_at_a_slash_before_it_is_cut_in_cells() {
        let said = "· ⎇ main · 1 row(s) serial queue · ▣ /Users/ada/Projects/rust/pearl-emacs · submodule baseline";
        let rows = wrap_paths(said, 20);
        for row in &rows {
            assert!(
                crate::fit::width_of(row) <= 20,
                "a wrapped row runs past the room: {row:?}"
            );
        }
        assert!(
            rows.iter().any(|row| row == "/Users/ada/Projects/"),
            "the path was not broken after a slash: {rows:?}"
        );
        assert!(
            rows.iter()
                .all(|row| !row.starts_with("jects/") && !row.starts_with("emacs")),
            "a path segment was cut mid-name: {rows:?}"
        );
    }

    #[test]
    fn a_wide_path_segment_keeps_its_row_and_ends_in_an_ellipsis() {
        let said =
            "· ⎇ main · ▣ /Users/ada/Projects/rust/pearl-keys-playground · submodule baseline";
        let rows = wrap_paths(said, 20);
        for row in &rows {
            assert!(
                crate::fit::width_of(row) <= 20,
                "a wrapped row runs past the room: {row:?}"
            );
        }
        assert!(
            rows.iter().any(|row| row == "pearl-keys-playgrou…"),
            "the wide segment was not elided on its own row: {rows:?}"
        );
        assert!(
            rows.iter()
                .all(|row| !row.contains("playgroun") || row.ends_with('…')),
            "a wide segment was cut without marking it: {rows:?}"
        );
    }

    #[test]
    fn a_commit_lands_on_a_baseline_or_a_merged_workline_and_waits_on_a_workline() {
        let mut node = pearl_core::Node::new(pearl_core::NodeId::new(), None, "row");
        node.state = NodeState::Done;
        node.commits = Some(1);
        assert_eq!(badge_of(&node, false, true, false), LANDED);
        assert_eq!(badge_of(&node, false, false, false), COMMITTED);
        // A workline whose merge row settled Done shows its commit landed.
        assert_eq!(badge_of(&node, false, false, true), LANDED);
        let mut merge = node.clone();
        merge.merge_of = Some(pearl_core::NodeId::new());
        assert_eq!(badge_of(&merge, false, true, false), LANDED);
        merge.state = NodeState::Failed;
        assert_eq!(
            badge_of(&merge, false, true, false),
            badge(NodeState::Failed)
        );
        node.commits = None;
        node.changed = Some(1);
        assert_eq!(badge_of(&node, false, true, false), CHANGED);
    }
}
