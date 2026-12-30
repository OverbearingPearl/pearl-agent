//! telemetry --- the readings the status bar cannot hold, on a screen of
//! their own.
//!
//! The status row is a glance: what is in force, what the window holds and
//! what the directory has cost. The dashboard is the long look: spend over
//! time, tokens, latency, cache, memory, the queue, the house and the model.
//! It is read-only, drawn from the same `Gauge` and `Queue` as the rest of the
//! surface, and scrolls with the keyboard style the human chose.

use super::status::{SLOW_DECODE_PER_S, SLOW_TTFT_MS};
use super::*;
use crate::style;
use pearl_core::{Node, NodeState};
use pearl_cost::Cost;
use pearl_gauge::Charge;
use ratatui::text::{Line, Span};

/// The spans the curves can cover. The same three the status line's windows
/// name, in the same order: five minutes, an hour, a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Horizon {
    #[default]
    FiveMinutes,
    Hour,
    Day,
}

impl Horizon {
    pub fn next(self) -> Self {
        match self {
            Self::FiveMinutes => Self::Hour,
            Self::Hour => Self::Day,
            Self::Day => Self::FiveMinutes,
        }
    }

    pub fn span_ms(self) -> i64 {
        match self {
            Self::FiveMinutes => 300_000,
            Self::Hour => 3_600_000,
            Self::Day => 86_400_000,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FiveMinutes => "5m",
            Self::Hour => "1h",
            Self::Day => "24h",
        }
    }

    /// The halfway mark, so a chart's axis says where the middle of the span
    /// falls as well as where it starts and ends.
    pub fn mid_label(self) -> &'static str {
        match self {
            Self::FiveMinutes => "-2m30s",
            Self::Hour => "-30m",
            Self::Day => "-12h",
        }
    }
}

/// Width one cell of text takes on the glass.
fn width(text: &str) -> usize {
    crate::fit::width_of(text)
}

fn cut(text: &str, room: usize) -> String {
    crate::fit::head(text, room)
}

fn cut_mid(text: &str, room: usize) -> String {
    crate::fit::middle(text, room)
}

fn pad_right(text: &str, room: usize) -> String {
    let w = width(text);
    if w >= room {
        text.to_string()
    } else {
        format!("{text}{}", " ".repeat(room - w))
    }
}

fn pad_left(text: &str, room: usize) -> String {
    let w = width(text);
    if w >= room {
        text.to_string()
    } else {
        format!("{}{text}", " ".repeat(room - w))
    }
}

/// A label and a value in two aligned columns.
fn kv(label: &str, value: impl Into<String>, label_w: usize) -> Line<'static> {
    Line::from(vec![
        Span::styled(pad_right(label, label_w), style::dim()),
        Span::raw(value.into()),
    ])
}

fn kv_strong(label: &str, value: impl Into<String>, label_w: usize) -> Line<'static> {
    Line::from(vec![
        Span::styled(pad_right(label, label_w), style::dim()),
        Span::styled(value.into(), style::strong()),
    ])
}

/// One bordered section of the dashboard. The card carries only lines; the
/// surface decides how many columns fit and fits each line to the glass.
struct Card {
    title: String,
    lines: Vec<Line<'static>>,
}

impl Card {
    fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            lines: Vec::new(),
        }
    }

    fn push(&mut self, line: Line<'static>) -> &mut Self {
        self.lines.push(line);
        self
    }

    fn dim(&mut self, words: impl Into<String>) -> &mut Self {
        self.push(Line::styled(words.into(), style::dim()))
    }

    /// Draw the card at `width` cells with `rows` content rows inside its
    /// border. Rows the card does not use are blank so two cards beside one
    /// another end on the same line.
    fn render_with(&self, block: usize, rows: usize) -> Vec<Line<'static>> {
        let w = block.max(8);
        let inner = w.saturating_sub(4);
        let title = cut(&self.title.to_uppercase(), w.saturating_sub(5));
        let tw = width(&title);
        let fill = w.saturating_sub(5 + tw);
        let mut out = vec![Line::from(vec![
            Span::styled("╭─ ", style::border()),
            Span::styled(title, style::strong()),
            Span::styled(format!(" {}╮", "─".repeat(fill)), style::border()),
        ])];
        for row in 0..rows {
            let mut spans = vec![Span::styled("│ ", style::border())];
            let used = match self.lines.get(row) {
                Some(line) => {
                    let fitted = fit_spans(line.clone(), inner);
                    let used = spans_width(&fitted.spans);
                    spans.extend(fitted.spans);
                    used
                }
                None => 0,
            };
            if used < inner {
                spans.push(Span::raw(" ".repeat(inner - used)));
            }
            spans.push(Span::styled(" │", style::border()));
            out.push(Line::from(spans));
        }
        out.push(Line::from(Span::styled(
            format!("╰{}╯", "─".repeat(w.saturating_sub(2))),
            style::border(),
        )));
        out
    }

    fn render(&self, width: usize) -> Vec<Line<'static>> {
        self.render_with(width, self.lines.len())
    }
}

fn spans_width(spans: &[Span<'_>]) -> usize {
    spans.iter().map(|span| width(&span.content)).sum()
}

fn fit_spans(line: Line<'static>, room: usize) -> Line<'static> {
    if room == 0 {
        return Line::default();
    }
    let mut used = 0usize;
    let mut out: Vec<Span<'static>> = Vec::new();
    for span in line.spans {
        let w = width(&span.content);
        if used + w <= room {
            used += w;
            out.push(span);
        } else {
            let take = room.saturating_sub(used);
            if take > 0 {
                let piece = cut(&span.content, take);
                out.push(Span::styled(piece, span.style));
            }
            break;
        }
    }
    Line::from(out)
}

/// Put two rendered cards side by side, leaving `gap` columns between them.
fn pair(
    left: &Card,
    right: &Card,
    left_w: usize,
    right_w: usize,
    gap: usize,
) -> Vec<Line<'static>> {
    let rows = left.lines.len().max(right.lines.len());
    let left = left.render_with(left_w, rows);
    let right = right.render_with(right_w, rows);
    let height = left.len().max(right.len());
    let mut out = Vec::with_capacity(height);
    for row in 0..height {
        let mut spans: Vec<Span<'static>> = Vec::new();
        match left.get(row) {
            Some(line) => spans.extend(line.spans.iter().cloned()),
            None => spans.push(Span::raw(" ".repeat(left_w))),
        }
        spans.push(Span::raw(" ".repeat(gap)));
        match right.get(row) {
            Some(line) => spans.extend(line.spans.iter().cloned()),
            None => spans.push(Span::raw(" ".repeat(right_w))),
        }
        out.push(Line::from(spans));
    }
    out
}

/// The time axis under a chart of `width` cells: where the span starts, where
/// its middle falls, and the present at the right edge. A label that does not
/// fit whole is dropped -- the middle first, then the start -- because the
/// right edge is what says which way time runs.
fn time_axis_spans(room: usize, horizon: Horizon) -> Vec<Span<'static>> {
    let left = format!("-{}", horizon.label());
    let mid = horizon.mid_label();
    let right = "now";
    let lw = width(&left);
    let mw = width(mid);
    let rw = width(right);
    if room < lw + rw + 1 {
        if room < rw {
            return Vec::new();
        }
        let mut spans = Vec::new();
        if room > rw {
            spans.push(Span::raw(" ".repeat(room - rw)));
        }
        spans.push(Span::styled(right.to_string(), style::dim()));
        return spans;
    }
    let mut spans = vec![Span::styled(left, style::dim())];
    if room >= lw + mw + rw + 4 {
        let mid_at = (room - mw) / 2;
        let gap = mid_at.saturating_sub(lw);
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(mid.to_string(), style::dim()));
        let rest = room.saturating_sub(lw + gap + mw + rw);
        spans.push(Span::raw(" ".repeat(rest)));
    } else {
        spans.push(Span::raw(" ".repeat(room - lw - rw)));
    }
    spans.push(Span::styled(right.to_string(), style::dim()));
    spans
}

fn state_style(state: NodeState) -> ratatui::style::Style {
    match state {
        NodeState::Running => style::running(),
        NodeState::AwaitingInput => style::asking(),
        NodeState::Failed => style::failed(),
        NodeState::Done => style::ok(),
        _ => style::dim(),
    }
}

fn state_word(state: NodeState) -> &'static str {
    match state {
        NodeState::Queued => "queued",
        NodeState::Running => "running",
        NodeState::AwaitingInput => "asking",
        NodeState::Paused => "paused",
        NodeState::Done => "done",
        NodeState::Failed => "failed",
        NodeState::Cancelled => "cancelled",
    }
}

/// One model's billed total, summed per currency: `unit` -> (nano, all
/// actual). Never one number with someone else's sign.
#[derive(Default)]
struct Group {
    cost: Cost,
    by_unit: std::collections::BTreeMap<String, (u64, bool)>,
}

impl Group {
    fn nano(&self) -> u64 {
        self.by_unit
            .values()
            .fold(0u64, |acc, (nano, _)| acc.saturating_add(*nano))
    }
}

/// Fold one price into a per-currency sum. The lookup borrows the unit the
/// price already carries, so a ledger priced per window does not allocate a
/// string for every bill; only the first bill of a currency names it.
pub(super) fn add_to(
    by_unit: &mut std::collections::BTreeMap<String, (u64, bool)>,
    price: crate::app::Price<'_>,
) {
    if let Some(entry) = by_unit.get_mut(price.unit) {
        entry.0 = entry.0.saturating_add(price.nano);
        entry.1 &= price.actual;
        return;
    }
    by_unit.insert(price.unit.to_string(), (price.nano, price.actual));
}

/// Say a per-currency sum the one way every surface says it: one currency is
/// its amount, several are `mixed (N currencies)`, none is an em dash.
pub(super) fn by_unit_said(by_unit: &std::collections::BTreeMap<String, (u64, bool)>) -> String {
    let live: Vec<(&str, (u64, bool))> = by_unit
        .iter()
        .filter(|(_, (nano, _))| *nano > 0)
        .map(|(unit, held)| (unit.as_str(), *held))
        .collect();
    match live.len() {
        0 => String::from("—"),
        1 => {
            let (unit, (nano, actual)) = live[0];
            money(nano, actual, unit)
        }
        n => format!("mixed ({n} currencies)"),
    }
}

/// The readings every card shares, gathered once per frame.
struct Board {
    now: i64,
    house: String,
    model: String,
    charges: Vec<Charge>,
    total: Cost,
    nodes: Vec<Node>,
    currency: String,
    span: Horizon,
    groups: Vec<(String, Group)>,
    recent: Vec<Charge>,
}

impl App {
    /// Move through the dashboard with the motion keys the current keyboard
    /// style already teaches. Tab changes the span; anything else closes.
    pub fn scroll_telemetry(&mut self, key: KeyEvent) -> bool {
        let style = self.settings.keys();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        if key.code == KeyCode::Tab && !ctrl && !alt {
            self.telemetry_horizon = self.telemetry_horizon.next();
            self.telemetry_at = 0;
            return true;
        }
        let page = 8isize;
        let line = match key.code {
            KeyCode::Down => 1,
            KeyCode::Up => -1,
            KeyCode::PageDown => page,
            KeyCode::PageUp => -page,
            KeyCode::Home => isize::MIN / 2,
            KeyCode::End => isize::MAX / 2,
            KeyCode::Char('j') if style == Keys::Vim && !alt && !ctrl => 1,
            KeyCode::Char('k') if style == Keys::Vim && !alt && !ctrl => -1,
            KeyCode::Char('f') if style == Keys::Vim && !alt && !ctrl => page,
            KeyCode::Char('b') if style == Keys::Vim && !alt && !ctrl => -page,
            KeyCode::Char('n') if style == Keys::Emacs && ctrl && !alt => 1,
            KeyCode::Char('p') if style == Keys::Emacs && ctrl && !alt => -1,
            KeyCode::Char('v') if style == Keys::Emacs && ctrl && !alt => page,
            KeyCode::Char('V') if style == Keys::Emacs && ctrl && alt => -page,
            KeyCode::Char('v') if style == Keys::Emacs && alt && !ctrl => -page,
            _ => return false,
        };
        let total = self.telemetry_total.get();
        let total = if total == 0 {
            self.telemetry_body(now_millis(), 100).len()
        } else {
            total
        };
        let page = self.telemetry_page.get().max(1);
        let last = total.saturating_sub(page);
        // Clamp the stored offset before moving, too: the glass may have grown
        // since the last draw, and a raw offset past the new end would swallow
        // the first step back up.
        let current = self.telemetry_at.min(last);
        self.telemetry_at = ((current as isize + line).max(0) as usize).min(last);
        true
    }

    /// The three spend windows as their own readings, not folded together:
    /// the dashboard has the room for three rows and a reader wants to see
    /// each span's number where it stands. The ledger is walked once, the same
    /// way the status row reads it, so a dashboard redraw does not clone three
    /// windows of every bill in the log.
    pub fn window_totals_at(&self, now: i64) -> [(&'static str, String); 3] {
        let ctx = self.price_context();
        let windows = self.spend_windows(now, &ctx);
        let labels = ["5m", "1h", "24h"];
        std::array::from_fn(|i| {
            let window = &windows[i];
            let text = if !window.any || !window.priced || window.nano() == 0 {
                String::from("—")
            } else {
                window.say()
            };
            (labels[i], text)
        })
    }

    fn board(&self, now: i64) -> Board {
        let house = self.house_for_selection();
        let model = self.settings.chosen().model;
        let ctx = PriceContext {
            house: house.clone(),
            model: model.clone(),
        };
        let charges = self.gauge.charges();
        let nodes = self.queue.all_nodes();
        let currency = self
            .card_for(&house, &model)
            .map(|card| card.currency.clone())
            .unwrap_or_else(|| String::from("USD"));
        // Group by borrowing the house and model names the charges already
        // hold: building a fresh "house/model" string per bill allocated once
        // per round on every dashboard frame.
        let mut groups: std::collections::BTreeMap<(&str, &str), Group> =
            std::collections::BTreeMap::new();
        for charge in &charges {
            let key = (
                charge.house.as_deref().unwrap_or(&house),
                charge.model.as_deref().unwrap_or(&model),
            );
            let group = groups.entry(key).or_default();
            group.cost.add(charge.cost);
            if let Some(price) = self.price_charge(charge, &ctx) {
                add_to(&mut group.by_unit, price);
            }
        }
        let mut groups: Vec<(String, Group)> = groups
            .into_iter()
            .map(|((house, model), group)| (format!("{house}/{model}"), group))
            .collect();
        groups.sort_by(|a, b| {
            b.1.nano()
                .cmp(&a.1.nano())
                .then_with(|| b.1.cost.rounds.cmp(&a.1.cost.rounds))
        });
        // Only the newest six bills are ever drawn. Sort their indices instead
        // of cloning the whole ledger to sort a copy of it; equal timestamps
        // keep their ledger order, as a stable sort of the full list did.
        let mut recent_at: Vec<usize> = Vec::with_capacity(6);
        for (at, charge) in charges.iter().enumerate() {
            let pos = recent_at.partition_point(|&i| charges[i].at >= charge.at);
            if pos < 6 {
                recent_at.insert(pos, at);
                if recent_at.len() > 6 {
                    recent_at.pop();
                }
            }
        }
        let recent: Vec<Charge> = recent_at
            .into_iter()
            .map(|at| charges[at].clone())
            .collect();
        Board {
            now,
            house,
            model,
            charges,
            total: self.gauge.cost(),
            nodes,
            currency,
            span: self.telemetry_horizon,
            groups,
            recent,
        }
    }

    /// The dashboard body: cards fitted to the glass, two columns on a wide
    /// terminal and one on a narrow one.
    pub fn telemetry_body(&self, now: i64, width: usize) -> Vec<Line<'static>> {
        let width = width.max(12);
        let data = self.board(now);
        let mut out: Vec<Line<'static>> = Vec::new();
        if width >= 96 {
            let gap = 2;
            let avail = width.saturating_sub(gap);
            let left_w = (avail * 55 / 100).max(24);
            let right_w = avail.saturating_sub(left_w).max(24);
            let left = self.spend_card(&data, left_w.saturating_sub(4));
            let right = self.activity_card(&data, right_w.saturating_sub(4));
            out.extend(pair(&left, &right, left_w, right_w, gap));
            out.push(Line::raw(""));

            let left_w = avail / 2;
            let right_w = avail.saturating_sub(left_w);
            let left = self.context_card(&data, left_w.saturating_sub(4));
            let right = self.model_card(&data, right_w.saturating_sub(4));
            out.extend(pair(&left, &right, left_w, right_w, gap));
            out.push(Line::raw(""));

            let left_w = (avail * 44 / 100).max(24);
            let right_w = avail.saturating_sub(left_w).max(24);
            let left = self.queue_card(&data, left_w.saturating_sub(4));
            let right = self.ledger_card(&data, right_w.saturating_sub(4));
            out.extend(pair(&left, &right, left_w, right_w, gap));
        } else {
            let cards = [
                self.spend_card(&data, width.saturating_sub(4)),
                self.activity_card(&data, width.saturating_sub(4)),
                self.context_card(&data, width.saturating_sub(4)),
                self.model_card(&data, width.saturating_sub(4)),
                self.queue_card(&data, width.saturating_sub(4)),
                self.ledger_card(&data, width.saturating_sub(4)),
            ];
            for (i, card) in cards.iter().enumerate() {
                if i > 0 {
                    out.push(Line::raw(""));
                }
                out.extend(card.render(width));
            }
        }
        out
    }

    fn priced_total(&self, data: &Board) -> String {
        let mut by_unit: std::collections::BTreeMap<String, (u64, bool)> =
            std::collections::BTreeMap::new();
        let ctx = PriceContext {
            house: data.house.clone(),
            model: data.model.clone(),
        };
        for charge in &data.charges {
            if let Some(price) = self.price_charge(charge, &ctx) {
                add_to(&mut by_unit, price);
            }
        }
        by_unit_said(&by_unit)
    }

    fn group_price(group: &Group) -> String {
        by_unit_said(&group.by_unit)
    }

    fn spend_card(&self, data: &Board, inner: usize) -> Card {
        let mut card = Card::new("Spend");
        let total = self.priced_total(data);
        card.push(Line::from(vec![
            Span::styled(pad_right("session", 10), style::dim()),
            Span::styled(total, style::cursor()),
            Span::styled(format!("  {}", data.total.describe()), style::dim()),
        ]));
        let windows = self.window_totals_at(data.now);
        if inner >= 46 {
            let mut spans = vec![Span::styled(pad_right("windows", 10), style::dim())];
            for (i, (label, value)) in windows.iter().enumerate() {
                if i > 0 {
                    spans.push(Span::raw("   "));
                }
                spans.push(Span::styled(format!("{label} "), style::dim()));
                spans.push(Span::styled(value.clone(), style::strong()));
            }
            card.push(Line::from(spans));
        } else {
            card.dim(pad_right("windows", 10));
            for (label, value) in &windows {
                card.push(Line::from(vec![
                    Span::raw(format!("  {}", pad_right(label, 4))),
                    Span::styled(value.clone(), style::strong()),
                ]));
            }
        }
        if !data.groups.is_empty() {
            let key_w = inner.saturating_sub(30).clamp(8, 30);
            for (i, (key, group)) in data.groups.iter().take(3).enumerate() {
                let priced = Self::group_price(group);
                let round_word = if group.cost.rounds == 1 {
                    "round"
                } else {
                    "rounds"
                };
                card.push(Line::from(vec![
                    Span::styled(
                        pad_right(if i == 0 { "by model" } else { "" }, 10),
                        style::dim(),
                    ),
                    Span::raw(pad_right(&cut_mid(key, key_w), key_w)),
                    Span::styled(pad_left(&priced, 10), style::strong()),
                    Span::styled(
                        format!("  {} {round_word}", group.cost.rounds),
                        style::dim(),
                    ),
                ]));
            }
        }
        let span_label = data.span.label();
        let cols = inner.max(1);
        let ctx = PriceContext {
            house: data.house.clone(),
            model: data.model.clone(),
        };
        let series = buckets(
            &data.charges,
            data.now,
            data.span.span_ms(),
            cols,
            |charge| self.price_charge(charge, &ctx).map(|price| price.nano),
        );
        let peak = series.iter().copied().max().unwrap_or(0);
        card.push(Line::from(vec![
            Span::styled(format!("spend · last {span_label}"), style::dim()),
            Span::styled(
                if peak > 0 {
                    format!("   peak {}", money(peak, false, &data.currency))
                } else {
                    String::new()
                },
                style::dim(),
            ),
        ]));
        if peak == 0 {
            card.dim("  no priced spend in this span");
        } else {
            for line in column_chart(&series, 4) {
                card.push(line);
            }
            card.push(Line::from(time_axis_spans(inner, data.span)));
        }
        card
    }

    fn activity_card(&self, data: &Board, inner: usize) -> Card {
        let mut card = Card::new("Activity");
        let avg = if data.total.rounds == 0 {
            0.0
        } else {
            data.total.ms as f64 / f64::from(data.total.rounds)
        };
        let cache = self
            .gauge
            .cache_window()
            .map(|window| format!("{}%", window.average))
            .unwrap_or_else(|| String::from("—"));
        let timing = timing_summary(&data.charges);
        let ttft = timing
            .ttft_ms
            .map(duration_label)
            .unwrap_or_else(|| String::from("—"));
        let tpot = timing
            .tpot_ms
            .map(|ms| format!("{ms:.0}ms"))
            .unwrap_or_else(|| String::from("—"));
        let budget = self.settings.context_budget();
        let context = self.gauge.fill(budget.window);
        let metrics = [
            ("rounds", data.total.rounds.to_string()),
            ("avg round", format!("{avg:.0}ms")),
            ("ttft", ttft),
            ("tpot", tpot),
            ("cache", cache),
            ("context", context),
        ];
        if inner >= 38 {
            let half = inner.saturating_sub(2) / 2;
            for pair in metrics.chunks(2) {
                let mut spans: Vec<Span<'static>> = Vec::new();
                for (i, (label, value)) in pair.iter().enumerate() {
                    if i > 0 {
                        spans.push(Span::raw("  "));
                    }
                    let label_w = 12.min(half.saturating_sub(4));
                    spans.push(Span::styled(pad_right(label, label_w), style::dim()));
                    let room = if i == 0 {
                        half.saturating_sub(label_w)
                    } else {
                        inner
                            .saturating_sub(half)
                            .saturating_sub(2)
                            .saturating_sub(label_w)
                    };
                    spans.push(Span::styled(cut(value, room.max(1)), style::strong()));
                }
                card.push(Line::from(spans));
            }
        } else {
            for (label, value) in metrics {
                card.push(kv_strong(label, value, 11));
            }
        }
        // Absolute volume beside the percentage: a 96% cache hit on a 381k
        // context is still a large amount of tokens, and the cache alone does
        // not say how much tool output the model was made to read.
        if data.total.rounds > 0 {
            let rounds = data.total.rounds;
            let avg_ctx = data.total.up / rounds;
            let avg_fresh = data.total.fresh() / rounds;
            let tool_chars = self.gauge.tool_output_chars();
            card.push(kv_strong(
                "up",
                format!(
                    "{}  \u{b7}  out {}",
                    pearl_cost::tokens_u64(u64::from(data.total.up)),
                    pearl_cost::tokens_u64(u64::from(data.total.down))
                ),
                11,
            ));
            card.push(kv_strong(
                "avg ctx",
                format!(
                    "{}/rd  \u{b7}  fresh {}/rd",
                    pearl_cost::tokens(avg_ctx),
                    pearl_cost::tokens(avg_fresh)
                ),
                11,
            ));
            card.push(kv_strong(
                "tools",
                format!("{} chars", pearl_cost::tokens_u64(tool_chars)),
                11,
            ));
        }
        // The endpoint's own state beside the averages above: the average
        // the status row shows and the worst sample of the last minute that
        // drives its warning. The threshold is shared with the status row.
        if let Some(window) = self.gauge.endpoint_window() {
            let mut spans: Vec<Span<'static>> =
                vec![Span::styled(pad_right("last 1m", 11), style::dim())];
            spans.push(Span::styled("ttft ", style::dim()));
            spans.push(Span::styled(
                format!(
                    "{} (worst {})",
                    duration_label(f64::from(window.ttft_avg_ms)),
                    duration_label(f64::from(window.ttft_worst_ms))
                ),
                if window.ttft_worst_ms >= SLOW_TTFT_MS {
                    style::alert()
                } else {
                    style::strong()
                },
            ));
            if let Some(decode) = window.decode_avg_per_s {
                spans.push(Span::raw("  "));
                spans.push(Span::styled("dec ", style::dim()));
                spans.push(Span::styled(
                    format!(
                        "{decode}/s (worst {}/s)",
                        window.decode_worst_per_s.unwrap_or(decode)
                    ),
                    if window.decode_worst_per_s.unwrap_or(decode) <= SLOW_DECODE_PER_S {
                        style::alert()
                    } else {
                        style::strong()
                    },
                ));
            }
            card.push(Line::from(spans));
        }
        let label_w = 8;
        let gap = 2usize;
        let min_spark = 12usize;
        let series_at = |cols: usize| -> Vec<(&'static str, Vec<f64>)> {
            let tokens: Vec<f64> = buckets(
                &data.charges,
                data.now,
                data.span.span_ms(),
                cols,
                |charge| Some(u64::from(charge.cost.up) + u64::from(charge.cost.down)),
            )
            .into_iter()
            .map(|value| value as f64)
            .collect();
            let latency = buckets_f(
                &data.charges,
                data.now,
                data.span.span_ms(),
                cols,
                |charge| {
                    if charge.cost.rounds == 0 {
                        0.0
                    } else {
                        charge.cost.ms as f64 / f64::from(charge.cost.rounds)
                    }
                },
            );
            let cache = buckets_f(
                &data.charges,
                data.now,
                data.span.span_ms(),
                cols,
                |charge| {
                    if charge.cost.up == 0 {
                        0.0
                    } else {
                        f64::from(charge.cost.cached.min(charge.cost.up)) * 100.0
                            / f64::from(charge.cost.up)
                    }
                },
            );
            let ttft = buckets_ratio(
                &data.charges,
                data.now,
                data.span.span_ms(),
                cols,
                |charge| {
                    charge
                        .cost
                        .ttft_ms
                        .map(|ms| (ms as f64, f64::from(charge.cost.rounds.max(1))))
                },
            );
            let tpot = buckets_ratio(
                &data.charges,
                data.now,
                data.span.span_ms(),
                cols,
                |charge| match (charge.cost.gen_ms, charge.cost.down) {
                    (Some(decode), down) if down > 0 => Some((decode as f64, f64::from(down))),
                    _ => None,
                },
            );
            vec![
                ("tokens", tokens),
                ("latency", latency),
                ("ttft", ttft),
                ("tpot", tpot),
                ("cache %", cache),
            ]
        };
        let peak_text = |label: &str, values: &[f64]| -> String {
            let peak = values.iter().copied().fold(0.0f64, f64::max);
            let said = match label {
                "tokens" => pearl_cost::tokens(peak.round().min(f64::from(u32::MAX)) as u32),
                "latency" => duration_label(peak),
                "ttft" | "tpot" if peak <= 0.0 => String::from("—"),
                "ttft" | "tpot" => duration_label(peak),
                _ => format!("{peak:.0}%"),
            };
            format!("peak {said}")
        };
        let measure = |cols: usize| -> usize {
            series_at(cols)
                .iter()
                .map(|(label, values)| width(&peak_text(label, values)))
                .max()
                .unwrap_or(0)
        };
        let fallback_cols = inner.saturating_sub(label_w).max(1);
        let mut stat_w = measure(inner.saturating_sub(label_w + gap).max(1));
        let mut show_scale = inner >= label_w + min_spark + gap + stat_w;
        let mut spark_cols = if show_scale {
            inner - label_w - gap - stat_w
        } else {
            fallback_cols
        };
        while show_scale && spark_cols >= min_spark {
            let need = measure(spark_cols);
            if need <= stat_w {
                break;
            }
            stat_w = need;
            if inner < label_w + min_spark + gap + stat_w {
                show_scale = false;
                spark_cols = fallback_cols;
                break;
            }
            spark_cols = inner - label_w - gap - stat_w;
        }
        if show_scale && spark_cols < min_spark {
            show_scale = false;
            spark_cols = fallback_cols;
        }
        for (label, values) in series_at(spark_cols) {
            let mut spans: Vec<Span<'static>> =
                vec![Span::styled(pad_right(label, label_w), style::dim())];
            spans.extend(sparkline_spans(&values));
            if show_scale {
                let peak = peak_text(label, &values);
                spans.push(Span::raw(" ".repeat(gap)));
                if let Some(value) = peak.strip_prefix("peak ") {
                    spans.push(Span::styled("peak ", style::dim()));
                    spans.push(Span::styled(value.to_string(), style::strong()));
                }
            }
            card.push(Line::from(spans));
        }
        let mut axis = vec![Span::raw(" ".repeat(label_w))];
        axis.extend(time_axis_spans(spark_cols, data.span));
        card.push(Line::from(axis));
        card
    }

    fn context_card(&self, data: &Board, inner: usize) -> Card {
        let mut card = Card::new("Context");
        let budget = self.settings.context_budget();
        let window = budget.window;
        let threshold = budget.compress_at;
        let fill = self.gauge.peak_prompt_tokens();
        let bar_w = inner.clamp(10, 64);
        let fill_cells =
            (u64::from(fill) * bar_w as u64 / u64::from(window.max(1))).min(bar_w as u64) as usize;
        let threshold_cell = (u64::from(threshold) * bar_w as u64 / u64::from(window.max(1)))
            .min(bar_w.saturating_sub(1) as u64) as usize;
        let mut bar: Vec<Span<'static>> = Vec::new();
        for i in 0..bar_w {
            if i < fill_cells {
                bar.push(Span::styled(
                    "█",
                    if budget.reached(fill) {
                        style::alert()
                    } else {
                        style::cursor()
                    },
                ));
            } else if i == threshold_cell {
                bar.push(Span::styled("┊", style::asking()));
            } else {
                bar.push(Span::styled("░", style::dim()));
            }
        }
        card.push(Line::from(bar));
        let pct = u64::from(fill) * 100 / u64::from(window.max(1));
        card.push(Line::from(vec![
            Span::styled(pad_right("window", 10), style::dim()),
            Span::styled(
                self.gauge.fill(window),
                if budget.reached(fill) {
                    style::alert()
                } else {
                    style::strong()
                },
            ),
            Span::styled(
                format!(
                    " {pct}% full  ·  compress at {}",
                    pearl_cost::tokens(threshold)
                ),
                style::dim(),
            ),
        ]));
        let prompt_total = self.gauge.prompt_total();
        let cache_hit = self.gauge.cache_hit();
        let cached = match self.gauge.cache_rate() {
            Some(rate) => format!(
                "{rate}%  ({} of {})",
                pearl_cost::tokens(cache_hit.min(u64::from(u32::MAX)) as u32),
                pearl_cost::tokens(prompt_total.min(u64::from(u32::MAX)) as u32),
            ),
            None => String::from("—"),
        };
        card.push(kv_strong("cached", cached, 10));
        card.push(kv_strong(
            "memory",
            self.footprint.clone().unwrap_or_else(|| String::from("—")),
            10,
        ));
        let balance = self
            .balance_item_at(data.now)
            .map(|item| item.trim_start_matches("bal ").to_string())
            .unwrap_or_else(|| String::from("—"));
        card.push(kv_strong("balance", balance, 10));
        let scope = self
            .scope_items()
            .first()
            .cloned()
            .unwrap_or_else(|| String::from("default"));
        card.push(kv(
            "keys",
            format!("{}  ·  scope {scope}", self.settings.keys().as_str()),
            10,
        ));
        card
    }

    fn model_card(&self, data: &Board, inner: usize) -> Card {
        let mut card = Card::new("House & Model");
        let label_w = 10;
        card.push(kv_strong("model", self.model_label(), label_w));
        card.push(kv("house", data.house.clone(), label_w));
        let endpoint = {
            let endpoint = self.settings.endpoint();
            if endpoint.trim().is_empty() {
                if self.launch.is_empty() {
                    String::from("—")
                } else {
                    self.launch.clone()
                }
            } else {
                endpoint
            }
        };
        card.push(kv(
            "endpoint",
            cut_mid(&endpoint, inner.saturating_sub(label_w)),
            label_w,
        ));
        let dialect = self
            .settings
            .stated_dialect()
            .map(|d| d.as_str().to_string())
            .unwrap_or_else(|| String::from("auto"));
        let effort = self.settings.effort().map(|e| e.as_str()).unwrap_or("auto");
        card.push(kv(
            "dialect",
            format!("{dialect}  ·  effort {effort}"),
            label_w,
        ));
        let budget = self.settings.context_budget();
        card.push(kv(
            "window",
            format!(
                "{}  ·  compress at {}",
                self.gauge.fill(budget.window),
                pearl_cost::tokens(budget.compress_at)
            ),
            label_w,
        ));
        if let Some(rate_card) = self.card_for(&data.house, &data.model) {
            let pm = |rate: u64| {
                format!(
                    "{}/M",
                    pearl_price::money(
                        &format!("{:.4}", rate as f64 / 1000.0),
                        &rate_card.currency
                    )
                )
            };
            card.push(kv(
                "price",
                format!(
                    "in {}  ·  out {}",
                    pm(rate_card.rate.prompt),
                    pm(rate_card.rate.completion)
                ),
                label_w,
            ));
            card.push(kv(
                "cached",
                format!(
                    "{}  ·  vision {}",
                    pm(rate_card.rate.cached),
                    if rate_card.vision { "yes" } else { "no" }
                ),
                label_w,
            ));
            card.push(kv(
                "source",
                cut_mid(&rate_card.source, inner.saturating_sub(label_w)),
                label_w,
            ));
        } else {
            card.push(kv("price", "no rate card for this model", label_w));
        }
        card
    }

    fn queue_card(&self, data: &Board, inner: usize) -> Card {
        let nodes_word = if data.nodes.len() == 1 {
            "node"
        } else {
            "nodes"
        };
        let mut card = Card::new(format!("Queue · {} {nodes_word}", data.nodes.len()));
        let mut counts = [0usize; 7];
        for node in &data.nodes {
            counts[state_index(node.state)] += 1;
        }
        let order = [
            NodeState::Running,
            NodeState::Queued,
            NodeState::AwaitingInput,
            NodeState::Paused,
            NodeState::Done,
            NodeState::Failed,
            NodeState::Cancelled,
        ];
        let mut entries: Vec<(NodeState, usize)> = order
            .into_iter()
            .map(|state| (state, counts[state_index(state)]))
            .filter(|(_, count)| *count > 0)
            .collect();
        if entries.is_empty() {
            card.dim("queue is empty");
        } else {
            let rows: Vec<Vec<(NodeState, usize)>> =
                vec![entries.drain(..entries.len().min(4)).collect(), entries];
            for row in rows {
                if row.is_empty() {
                    continue;
                }
                let mut spans: Vec<Span<'static>> = Vec::new();
                for (i, (state, count)) in row.iter().enumerate() {
                    if i > 0 {
                        spans.push(Span::raw("   "));
                    }
                    spans.push(Span::styled(
                        format!("{} {count}", crate::view::badge(*state)),
                        state_style(*state),
                    ));
                    spans.push(Span::styled(
                        format!(" {}", state_word(*state)),
                        style::dim(),
                    ));
                }
                card.push(Line::from(spans));
            }
        }
        card.dim("top tasks · by tokens");
        let mut spenders: Vec<&Node> = data
            .nodes
            .iter()
            .filter(|node| !node.cost.is_empty())
            .collect();
        spenders.sort_by(|a, b| {
            let tokens = |node: &Node| u64::from(node.cost.up) + u64::from(node.cost.down);
            tokens(b)
                .cmp(&tokens(a))
                .then_with(|| b.cost.ms.cmp(&a.cost.ms))
        });
        if spenders.is_empty() {
            card.dim("  no billed task yet");
            return card;
        }
        let cost_texts: Vec<String> = spenders
            .iter()
            .take(4)
            .map(|node| node.cost.describe())
            .collect();
        let room = inner.saturating_sub(2);
        let bill_w = cost_texts
            .iter()
            .map(|text| width(text))
            .max()
            .unwrap_or(0)
            .min(room.saturating_sub(10));
        let title_w = room.saturating_sub(bill_w + 2);
        for (node, cost) in spenders.iter().take(4).zip(cost_texts.iter()) {
            let on_baseline = self
                .queue
                .line(node.id)
                .is_some_and(|line| line.is_baseline());
            let landed = self
                .queue
                .line(node.id)
                .is_some_and(|line| self.queue.merged_line(line.id));
            let badge =
                crate::view::badge_of(node, self.queue.guarded(node.id), on_baseline, landed);
            let title = pearl_core::one_line(&node.title);
            card.push(Line::from(vec![
                Span::styled(format!("{badge} "), state_style(node.state)),
                Span::raw(pad_right(&cut(&title, title_w), title_w)),
                Span::raw("  "),
                Span::styled(pad_left(&cut(cost, bill_w), bill_w), style::dim()),
            ]));
        }
        card
    }

    fn ledger_card(&self, data: &Board, inner: usize) -> Card {
        let mut card = Card::new("Recent bills");
        if data.recent.is_empty() {
            card.dim("no bill yet");
            return card;
        }
        let rows: Vec<&Charge> = data.recent.iter().take(6).collect();
        let ctx = PriceContext {
            house: data.house.clone(),
            model: data.model.clone(),
        };
        let priced: Vec<String> = rows
            .iter()
            .map(|charge| {
                self.price_charge(charge, &ctx)
                    .map(|price| price.say())
                    .unwrap_or_else(|| String::from("—"))
            })
            .collect();
        let full: Vec<String> = rows.iter().map(|c| c.cost.describe()).collect();
        let compact: Vec<String> = rows
            .iter()
            .map(|c| {
                format!(
                    "↑{} ↓{}",
                    pearl_cost::tokens(c.cost.up),
                    pearl_cost::tokens(c.cost.down)
                )
            })
            .collect();
        let ages: Vec<String> = rows.iter().map(|c| age(data.now, c.at)).collect();
        let age_w = ages
            .iter()
            .map(|text| width(text))
            .max()
            .unwrap_or(0)
            .max(3);
        let cost_w = priced
            .iter()
            .map(|text| width(text))
            .max()
            .unwrap_or(0)
            .max(4);
        let full_w = full.iter().map(|text| width(text)).max().unwrap_or(0);
        let compact_w = compact.iter().map(|text| width(text)).max().unwrap_or(0);
        let min_model = 10usize;
        let (detail, detail_w) = if inner >= age_w + cost_w + full_w + min_model + 6 {
            (full, full_w)
        } else if inner >= age_w + cost_w + compact_w + min_model + 6 {
            (compact, compact_w)
        } else {
            (Vec::new(), 0)
        };
        let gaps = if detail_w > 0 { 6 } else { 4 };
        let model_w = inner
            .saturating_sub(age_w + cost_w + detail_w + gaps)
            .max(4);
        let mut head = vec![
            Span::styled(pad_left("AGE", age_w), style::dim()),
            Span::raw("  "),
            Span::styled(pad_right("HOUSE/MODEL", model_w), style::dim()),
        ];
        if detail_w > 0 {
            head.push(Span::raw("  "));
            head.push(Span::styled(
                pad_right("TOKENS / TIME", detail_w),
                style::dim(),
            ));
        }
        head.push(Span::raw("  "));
        head.push(Span::styled(pad_left("COST", cost_w), style::dim()));
        card.push(Line::from(head));
        for (i, charge) in rows.iter().enumerate() {
            let model = format!(
                "{}/{}",
                charge.house.as_deref().unwrap_or(&data.house),
                charge.model.as_deref().unwrap_or(&data.model)
            );
            let mut spans = vec![
                Span::styled(pad_left(&ages[i], age_w), style::dim()),
                Span::raw("  "),
                Span::raw(pad_right(&cut_mid(&model, model_w), model_w)),
            ];
            if detail_w > 0 {
                spans.push(Span::raw("  "));
                spans.push(Span::raw(pad_right(&cut(&detail[i], detail_w), detail_w)));
            }
            spans.push(Span::raw("  "));
            spans.push(Span::styled(
                pad_left(&cut(&priced[i], cost_w), cost_w),
                style::strong(),
            ));
            card.push(Line::from(spans));
        }
        card
    }
}

fn state_index(state: NodeState) -> usize {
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

/// One amount and its unit as the surface spells it: `pearl_price::money`
/// picks the sign for a currency and writes credits bare. The unit is always
/// known -- an invoice the vendor reported is USD, an estimate carries its
/// card's currency -- so nothing here guesses one.
pub(super) fn money(nano: u64, actual: bool, unit: &str) -> String {
    let amount = format!("{}", nano as f64 / 1e9);
    let said = pearl_price::money(&amount, unit);
    if actual { said } else { format!("≈{said}") }
}

fn age(now: i64, at: i64) -> String {
    let age = (now - at).max(0);
    if age < 60_000 {
        format!("{}s", age / 1000)
    } else if age < 3_600_000 {
        format!("{}m", age / 60_000)
    } else if age < 86_400_000 {
        format!("{}h", age / 3_600_000)
    } else {
        format!("{}d", age / 86_400_000)
    }
}

/// Put charges into equal time buckets ending at `now`, newest at the right.
fn buckets(
    charges: &[Charge],
    now: i64,
    span: i64,
    cols: usize,
    value: impl Fn(&Charge) -> Option<u64>,
) -> Vec<u64> {
    let cols = cols.max(1);
    let mut out = vec![0u64; cols];
    for charge in charges {
        let Some(index) = bucket_index(now, charge.at, span, cols) else {
            continue;
        };
        if let Some(v) = value(charge) {
            out[index] = out[index].saturating_add(v);
        }
    }
    out
}

fn buckets_f(
    charges: &[Charge],
    now: i64,
    span: i64,
    cols: usize,
    value: impl Fn(&Charge) -> f64,
) -> Vec<f64> {
    let cols = cols.max(1);
    let mut sum = vec![0.0f64; cols];
    let mut weight = vec![0.0f64; cols];
    for charge in charges {
        let Some(index) = bucket_index(now, charge.at, span, cols) else {
            continue;
        };
        let w = f64::from(charge.cost.rounds.max(1));
        sum[index] += value(charge) * w;
        weight[index] += w;
    }
    sum.into_iter()
        .zip(weight)
        .map(|(sum, weight)| if weight > 0.0 { sum / weight } else { 0.0 })
        .collect()
}

fn bucket_index(now: i64, at: i64, span: i64, cols: usize) -> Option<usize> {
    if at > now || now - at >= span {
        return None;
    }
    let age = (now - at) as i128;
    let offset = (age * cols as i128 / span.max(1) as i128) as usize;
    Some(cols.saturating_sub(1).saturating_sub(offset.min(cols - 1)))
}

/// A duration as a chart label: milliseconds under a second, seconds after.
pub(crate) fn duration_label(ms: f64) -> String {
    if ms >= 1000.0 {
        format!("{:.1}s", ms / 1000.0)
    } else {
        format!("{ms:.0}ms")
    }
}

/// How the measured charges spent their streaming time. A charge written
/// before streaming, or answered whole, carries no timing and is left out of
/// the averages rather than counted as a zero that never happened.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct TimingSummary {
    /// Mean wait for the first content delta, in milliseconds.
    pub ttft_ms: Option<f64>,
    /// Mean time per output token during generation, in milliseconds.
    pub tpot_ms: Option<f64>,
}

pub(crate) fn timing_summary(charges: &[Charge]) -> TimingSummary {
    let mut ttft_sum = 0u64;
    let mut ttft_rounds = 0u64;
    let mut gen_sum = 0u64;
    let mut gen_tokens = 0u64;
    for charge in charges {
        let cost = &charge.cost;
        if let Some(ttft) = cost.ttft_ms {
            ttft_sum = ttft_sum.saturating_add(ttft);
            ttft_rounds = ttft_rounds.saturating_add(u64::from(cost.rounds.max(1)));
        }
        if let Some(decode) = cost.gen_ms {
            if cost.down > 0 {
                gen_sum = gen_sum.saturating_add(decode);
                gen_tokens = gen_tokens.saturating_add(u64::from(cost.down));
            }
        }
    }
    TimingSummary {
        ttft_ms: (ttft_rounds > 0).then(|| ttft_sum as f64 / ttft_rounds as f64),
        tpot_ms: (gen_tokens > 0).then(|| gen_sum as f64 / gen_tokens as f64),
    }
}

/// Buckets that hold a ratio of two summed weights (a per-round average, a
/// per-token time), leaving a bucket with no measured charge at zero.
fn buckets_ratio(
    charges: &[Charge],
    now: i64,
    span: i64,
    cols: usize,
    value: impl Fn(&Charge) -> Option<(f64, f64)>,
) -> Vec<f64> {
    let cols = cols.max(1);
    let mut sum = vec![0.0f64; cols];
    let mut weight = vec![0.0f64; cols];
    for charge in charges {
        let Some(index) = bucket_index(now, charge.at, span, cols) else {
            continue;
        };
        let Some((v, w)) = value(charge) else {
            continue;
        };
        if w <= 0.0 {
            continue;
        }
        sum[index] += v;
        weight[index] += w;
    }
    sum.into_iter()
        .zip(weight)
        .map(|(sum, weight)| if weight > 0.0 { sum / weight } else { 0.0 })
        .collect()
}

/// Eight rising blocks, from one eighth to a whole cell.
const LEVELS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// A run of chart cells in one weight: filled blocks carry the data, dots
/// mark the empty buckets and stay quiet, and blanks are the space above a
/// bar.
fn chart_kind_span(kind: u8, text: String) -> Span<'static> {
    match kind {
        1 => Span::styled(text, style::dim()),
        2 => Span::styled(text, style::cursor()),
        _ => Span::raw(text),
    }
}

/// One unbroken sparkline row: every bucket is a cell, and an empty bucket
/// sits on the dim baseline instead of breaking the line. A value above zero
/// rises at least one level, so a small charge is never invisible.
fn sparkline_spans(values: &[f64]) -> Vec<Span<'static>> {
    let max = values.iter().copied().fold(0.0f64, f64::max);
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut run = String::new();
    let mut kind = 0u8;
    for &value in values {
        let (glyph, next) = if max <= 0.0 || value <= 0.0 {
            ('▁', 1u8)
        } else {
            let index = ((value / max * 7.0).ceil() as usize).min(7);
            (LEVELS[index], 2u8)
        };
        if next != kind && !run.is_empty() {
            spans.push(chart_kind_span(kind, std::mem::take(&mut run)));
        }
        kind = next;
        run.push(glyph);
    }
    if !run.is_empty() {
        spans.push(chart_kind_span(kind, run));
    }
    spans
}

/// A column chart of `rows` rows, one cell per bucket, with the tallest
/// bucket filling the chart. A bucket with any value is drawn from its
/// baseline up, with a partial block at its top, so heights compare across
/// the span; every empty bucket is a dim baseline cell, so quiet time reads
/// as a continuous baseline rather than as a break in the chart.
fn column_chart(values: &[u64], rows: usize) -> Vec<Line<'static>> {
    let max = values.iter().copied().max().unwrap_or(0);
    if rows == 0 {
        return Vec::new();
    }
    (0..rows)
        .rev()
        .map(|row| {
            let height = rows as f64;
            let mut spans: Vec<Span<'static>> = Vec::new();
            let mut run = String::new();
            let mut kind = 0u8;
            for &value in values {
                let (glyph, next) = if value == 0 {
                    if row == 0 { ('▁', 1u8) } else { (' ', 0u8) }
                } else {
                    let cell = value as f64 / max as f64 * height - row as f64;
                    if cell >= 1.0 {
                        ('█', 2u8)
                    } else if cell <= 0.0 {
                        (' ', 0u8)
                    } else {
                        let index = ((cell * 8.0).ceil() as usize).clamp(1, 8) - 1;
                        (LEVELS[index], 2u8)
                    }
                };
                if next != kind && !run.is_empty() {
                    spans.push(chart_kind_span(kind, std::mem::take(&mut run)));
                }
                kind = next;
                run.push(glyph);
            }
            if !run.is_empty() {
                spans.push(chart_kind_span(kind, run));
            }
            Line::from(spans)
        })
        .collect()
}

#[cfg(test)]
mod continuity_tests {
    use super::*;

    #[test]
    fn empty_buckets_are_continuous_baseline_cells() {
        let spark = sparkline_spans(&[4.0, 0.0, 0.0, 2.0]);
        let text: String = spark.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text.chars().count(), 4);
        assert!(!text.contains('·'));
        assert_eq!(text.chars().filter(|c| *c == '▁').count(), 2);
        let chart = column_chart(&[4, 0, 0, 2], 4);
        let bottom: String = chart[3].spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(bottom.chars().filter(|c| *c == '▁').count(), 2);
        assert!(!bottom.contains('·'));
    }
}
