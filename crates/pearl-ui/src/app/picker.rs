//! picker --- the lists, the prompts and the placement of a request.
//!
//! A setting chosen from a list, a draft committed into the queue, and a row
//! put back in a new place: the forms that turn a choice into a queue edit.

use super::*;
use pearl_core::ForkAt;
use std::sync::atomic::{AtomicU64, Ordering};

/// A ceiling amount as an exact decimal, trailing zeros trimmed: the human
/// typed a number and must read that number back, not a two-figure brief.
fn format_ceiling_nano(nano: u64) -> String {
    let whole = nano / 1_000_000_000;
    let frac = nano % 1_000_000_000;
    if frac == 0 {
        return whole.to_string();
    }
    let digits = format!("{frac:09}");
    format!("{whole}.{}", digits.trim_end_matches('0'))
}

/// A ceiling amount with its unit spelled the way the surface spells money,
/// without rounding it to a status-line brief.
fn exact_money(value: &str, unit: &str) -> String {
    match pearl_price::symbol(unit) {
        Some(sign) => format!("{sign}{value}"),
        None => {
            let points = unit.is_empty()
                || unit.eq_ignore_ascii_case("credit")
                || unit.eq_ignore_ascii_case("credits")
                || unit.eq_ignore_ascii_case("point")
                || unit.eq_ignore_ascii_case("points");
            if points {
                value.to_string()
            } else {
                format!("{value} {unit}")
            }
        }
    }
}

/// The characters a ceiling typed on its row takes: digits, a sign, a
/// decimal point, a space between amount and unit, the unit's letters and
/// the `∞` of an unlimited ceiling.
fn oneshot_edit_takes(c: char) -> bool {
    c.is_ascii_digit() || c.is_ascii_alphabetic() || matches!(c, '.' | '-' | '+' | '∞' | ' ')
}

/// The words the settings file reads as no ceiling at all, so the row does
/// not call a buffer wrong that Enter would keep.
fn is_unlimited_word(text: &str) -> bool {
    matches!(
        text.trim().to_ascii_lowercase().as_str(),
        "∞" | "inf" | "infinity" | "unlimited" | "none" | "-"
    )
}

impl App {
    /// The rows of the model list, each saying whether a key was found. A row
    /// that cannot be paid for is still choosable -- a local endpoint needs no
    /// key -- but it must not look like one that can.
    /// The values the open list offers, in the order the stepping key walks
    /// them. A list that offered a different set from the cycle would make the
    /// two keys disagree about what the setting can be.
    pub fn picker_rows(&self) -> Vec<String> {
        match self.pick_kind {
            Pick::Lines => {
                let lines = self.queue.lines();
                let launch_root = {
                    let recorded = self.queue.launch_root();
                    if !recorded.is_empty() {
                        recorded
                    } else {
                        self.line_repos
                            .first()
                            .map(|(_, path)| path.to_string_lossy().to_string())
                            .unwrap_or_default()
                    }
                };
                let (stats, default_line) = self.queue.with_view_rows(|view| {
                    let default = view.default_line();
                    // (total, settled, running, runnable, held, first question)
                    type Stats = (usize, usize, usize, usize, usize, Option<String>);
                    let mut stats: std::collections::HashMap<NodeId, Stats> =
                        std::collections::HashMap::with_capacity(lines.len());
                    for n in view.nodes() {
                        let Some(owner) = n.line.or(default) else {
                            continue;
                        };
                        let entry = stats.entry(owner).or_insert((0, 0, 0, 0, 0, None));
                        entry.0 += 1;
                        if n.is_settled() {
                            entry.1 += 1;
                        } else if n.state == NodeState::Running {
                            entry.2 += 1;
                        } else if n.state == NodeState::Queued && !n.held {
                            entry.3 += 1;
                        } else {
                            entry.4 += 1;
                        }
                        if entry.5.is_none() {
                            entry.5 = line_topic(&n.title);
                        }
                    }
                    (stats, default)
                });
                // Every line row says who owns it, what state its rows are in,
                // where its branch and worktree stand, and how its work
                // reaches the main line. The cursor is the only "current
                // line"; there is no mark to reserve columns for here.
                lines
                    .into_iter()
                    .map(|line| {
                        let default = Some(line.id) == default_line;
                        let is_default = !launch_root.is_empty() && line.is_default(&launch_root);
                        let (rows, settled, running, runnable, held, topic) = stats
                            .get(&line.id)
                            .map(|(rows, settled, running, runnable, held, topic)| {
                                (
                                    *rows,
                                    *settled,
                                    *running,
                                    *runnable,
                                    *held,
                                    topic.as_deref(),
                                )
                            })
                            .unwrap_or((0, 0, 0, 0, 0, None));
                        let topic = topic.unwrap_or("(no rows yet)");
                        let merge = line.is_workline() && !line.branch.is_empty();
                        // Who owns the workspace: `default` for the launch
                        // line, `yours` for a human-made line, `pearl` for one
                        // Pearl cut for transient work (a fork, an auto line).
                        // The human owns the first two; only those need a
                        // hand's mark.
                        let owner = if default {
                            "default"
                        } else if line.owned {
                            "pearl"
                        } else {
                            "yours"
                        };
                        let state = if rows == 0 {
                            String::from("empty")
                        } else {
                            let mut parts: Vec<String> = Vec::new();
                            if running > 0 {
                                parts.push(format!("{running} running"));
                            }
                            if runnable > 0 {
                                parts.push(format!("{runnable} runnable"));
                            }
                            if held > 0 {
                                parts.push(format!("{held} held"));
                            }
                            if settled > 0 {
                                parts.push(format!("{settled} settled"));
                            }
                            if parts.is_empty() {
                                parts.push(format!("{rows} queued"));
                            }
                            parts.join(", ")
                        };
                        // The branch and merge hint come before the long
                        // worktree path: at narrower widths the path is the
                        // part that truncates, never the question or the
                        // branch the line would merge.
                        let branch = if line.branch.is_empty() {
                            String::new()
                        } else if merge {
                            format!("merge: git merge {}", line.branch)
                        } else {
                            format!("⎇ {}", line.branch)
                        };
                        let place = super::line_place(&line);
                        let kind = super::line_kind(&line, is_default)
                            .map(|kind| format!(" · {kind}"))
                            .unwrap_or_default();
                        let mut fields = vec![
                            format!("{owner} line:{}", line.name),
                            state,
                            format!("{settled}/{rows} row(s)"),
                        ];
                        if !branch.is_empty() {
                            fields.push(branch);
                        }
                        fields.push(format!("first question: {topic}"));
                        fields.push(format!("▣ {place}{kind}"));
                        fields.join(" · ")
                    })
                    .collect()
            }
            Pick::Model => self.model_rows(),
            Pick::Endpoint(_) => {
                let rows: Vec<(String, String, Option<&str>)> = self
                    .endpoint_choices()
                    .iter()
                    .map(|e| self.endpoint_row(e))
                    .collect();
                let width = rows
                    .iter()
                    .map(|(house, _, _)| crate::fit::width_of(house))
                    .max()
                    .unwrap_or(0);
                let mut lines: Vec<String> = rows
                    .iter()
                    .map(|(house, address, note)| {
                        let pad = " ".repeat(width - crate::fit::width_of(house));
                        match note {
                            Some(note) => format!("{house}{pad}  {address}  ({note})"),
                            None => format!("{house}{pad}  {address}"),
                        }
                    })
                    .collect();
                lines.push(String::from("enter an address of your own"));
                lines
            }
            Pick::Oneshot => self.oneshot_rows(),
            Pick::Split => self
                .pending_split
                .as_ref()
                .map(|split| split.tasks.clone())
                .unwrap_or_default(),
        }
    }

    /// The rows of the split card: the tasks the draft would become, numbered
    /// by the picker like any list. Each is one future row's whole text.
    ///
    /// The rows of the oneshot page: the readings a oneshot row carries, each
    /// beside the value it would take, and the action row that writes the
    /// task. The context window is a fact about the chosen model and has no
    /// row here. The spend row is shown only when the surface can name its
    /// unit: an amount with no cost reading would be a number without a
    /// meaning.
    pub(super) fn oneshot_rows(&self) -> Vec<String> {
        let o = self.settings.oneshot();
        let model = self.settings.oneshot_model_label();
        let effort = o
            .effort
            .or(self.settings.effort())
            .map(|e| e.as_str().to_string())
            .unwrap_or_else(|| String::from("auto"));
        let rounds = o
            .rounds
            .map(|n| n.to_string())
            .unwrap_or_else(|| String::from(pearl_settings::INFINITY));
        let tokens = o
            .tokens
            .map(|n| n.to_string())
            .unwrap_or_else(|| String::from(pearl_settings::INFINITY));
        let mut rows = vec![
            format!("model    {model}"),
            format!("effort   {effort}"),
            format!("rounds   {rounds}"),
            format!("tokens   {tokens}"),
        ];
        if self.oneshot_cost_known() {
            let spend = match o.spend {
                Some(nano) => self.oneshot_money(nano),
                None => String::from(pearl_settings::INFINITY),
            };
            rows.push(format!("spend    {spend}"));
        }
        rows.push(String::from("write the task"));
        rows
    }

    /// Whether the surface can name the unit a oneshot spend ceiling is in.
    /// Without one, the oneshot page offers rounds and fresh tokens only.
    pub(crate) fn oneshot_cost_known(&self) -> bool {
        self.oneshot_unit().is_some()
    }

    /// The unit a oneshot spend ceiling takes: an explicit setting first, then
    /// the live balance, then the selected row's rate card. `None` when no
    /// cost reading exists; no currency is guessed.
    pub(crate) fn oneshot_unit(&self) -> Option<String> {
        if let Some(unit) = self.settings.oneshot_spend_unit() {
            return Some(unit);
        }
        if let Some(unit) = self.slot_balance_unit() {
            return Some(unit);
        }
        if let Some(BalanceState::Ready(b) | BalanceState::Stale(b)) = &self.balance {
            return Some(b.unit.clone());
        }
        let ctx = self.price_context();
        self.card_for(&ctx.house, &ctx.model)
            .map(|card| card.currency.clone())
    }

    /// A oneshot ceiling amount in the unit the surface knows. A bare number
    /// when no unit can be named, never an invented currency.
    pub(crate) fn oneshot_money(&self, nano: u64) -> String {
        let value = format_ceiling_nano(nano);
        match self.oneshot_unit() {
            Some(unit) => exact_money(&value, &unit),
            None => value,
        }
    }

    /// Step one reading of the oneshot page to the next rung on its ladder.
    /// Only the model and effort have a ladder; the three ceilings are typed
    /// as values instead.
    fn cycle_oneshot_field(&mut self, at: usize, forward: bool) {
        let o = self.settings.oneshot();
        let mut next = o.clone();
        let step = |i: usize, n: usize| {
            if forward {
                (i + 1) % n
            } else {
                (i + n - 1) % n
            }
        };
        match at {
            0 => {
                let c = self.settings.candidates();
                let chosen = self.settings.chosen();
                let i = match (&o.model, &o.endpoint) {
                    (Some(model), Some(endpoint)) => c
                        .iter()
                        .position(|x| &x.model == model && &x.endpoint == endpoint),
                    (Some(model), None) => c
                        .iter()
                        .position(|x| &x.model == model && x.endpoint == chosen.endpoint)
                        .or_else(|| c.iter().position(|x| &x.model == model)),
                    (None, _) => c
                        .iter()
                        .position(|x| x.model == chosen.model && x.endpoint == chosen.endpoint),
                }
                .unwrap_or(0);
                let i = step(i, c.len());
                next.model = Some(c[i].model.clone());
                next.endpoint = Some(c[i].endpoint.clone());
            }
            1 => {
                let mut ladder: Vec<Option<pearl_settings::Effort>> = vec![None];
                ladder.extend(self.settings.dialect().rungs().iter().copied().map(Some));
                let now = o.effort.or(self.settings.effort());
                let i = ladder.iter().position(|e| *e == now).unwrap_or(0);
                next.effort = ladder[step(i, ladder.len())];
            }
            _ => return,
        }
        self.settings.set_oneshot(next);
    }

    /// The readings the oneshot page holds, as the row carries them. A spend
    /// ceiling is carried only when the page could name its unit; otherwise
    /// the row runs with rounds and fresh tokens alone.
    fn oneshot_spec(&self) -> pearl_core::node::Oneshot {
        let o = self.settings.oneshot();
        let cost_known = self.oneshot_cost_known();
        pearl_core::node::Oneshot {
            model: o.model,
            endpoint: o.endpoint,
            effort: o.effort.map(|e| e.as_str().to_string()),
            rounds: o.rounds,
            tokens: o.tokens,
            spend: if cost_known { o.spend } else { None },
            spend_unit: if cost_known { o.spend_unit } else { None },
        }
    }

    /// A spend ceiling typed into the oneshot page. A positive amount needs a
    /// unit -- typed here or already known from the balance or a rate card. A
    /// zero, a negative number or an infinity word means no ceiling and needs
    /// no unit.
    fn commit_oneshot_spend(&self, value: &str) -> Result<String, String> {
        let mut parts = value.split_whitespace();
        let amount = parts.next().unwrap_or(pearl_settings::INFINITY);
        let unit = parts.next();
        if parts.next().is_some() {
            return Err(String::from(
                "spend takes an amount and an optional unit, like `5 USD`",
            ));
        }
        if let Some(unit) = unit {
            return self
                .settings
                .apply(&format!("oneshot spend {amount} {unit}"));
        }
        let digits = amount.strip_prefix('+').unwrap_or(amount);
        let positive = !digits.is_empty()
            && digits.chars().all(|c| c.is_ascii_digit() || c == '.')
            && digits.parse::<f64>().is_ok_and(|n| n > 0.0);
        if positive {
            if let Some(unit) = self.oneshot_unit() {
                return self
                    .settings
                    .apply(&format!("oneshot spend {amount} {unit}"));
            }
            return Err(String::from(
                "spend needs a unit when no cost reading is available: type `5 USD` or `500 credits`",
            ));
        }
        self.settings.apply(&format!("oneshot spend {amount}"))
    }

    /// The addresses on offer, in the order they are shown: every address a
    /// row already names, then the launch endpoint, then the ones the major
    /// houses publish. The last row of the list is the way to an address that
    /// is none of these, so this is not the whole list.
    ///
    /// An address the config already names is not offered twice, and the
    /// launch endpoint keeps its own row: a suggestion is a place requests can
    /// go, and a place already on the list is not a second place.
    pub(super) fn endpoint_choices(&self) -> Vec<String> {
        let mut rows: Vec<String> = Vec::new();
        for c in self.settings.candidates() {
            if c.endpoint.is_empty() || rows.contains(&c.endpoint) {
                continue;
            }
            rows.push(c.endpoint.clone());
        }
        rows.push(String::new());
        let launch = pearl_settings::catalog::normalize_endpoint(&self.launch);
        for address in &self.suggested {
            if address != &launch && !rows.contains(address) {
                rows.push(address.clone());
            }
        }
        for address in pearl_settings::catalog::WELL_KNOWN {
            let address = address.to_string();
            if !rows.contains(&address) && address != launch {
                rows.push(address);
            }
        }
        rows
    }

    /// What an endpoint row shows: the house the address belongs to, the
    /// address itself, and the one thing neither can say -- that this is the
    /// place the process was launched against, which `-` names in the grammar
    /// and a sentence names on screen. The house is read off the address
    /// rather than stored, so the word is the one the header and the key
    /// lookup use; a host that belongs to no company is this machine.
    pub(super) fn endpoint_row(&self, endpoint: &str) -> (String, String, Option<&'static str>) {
        if endpoint.is_empty() {
            let launch = pearl_settings::catalog::normalize_endpoint(&self.launch);
            return match launch.is_empty() {
                true => (String::from("-"), String::from("the launch endpoint"), None),
                false => (
                    self.house(&launch),
                    pearl_settings::catalog::wire_url(&launch),
                    Some("the launch endpoint"),
                ),
            };
        }
        (
            self.house(endpoint),
            pearl_settings::catalog::wire_url(endpoint),
            None,
        )
    }

    /// The house an address belongs to, as one word the human already meets in
    /// the header and in the name of the key: `api.deepseek.com` is `deepseek`.
    pub(super) fn house(&self, endpoint: &str) -> String {
        pearl_settings::catalog::house_of(endpoint).unwrap_or_else(|| String::from("local"))
    }

    /// Where the open list starts: on the value in force, so choosing nothing
    /// and pressing Enter is not a change. The mark on the screen is the same
    /// answer -- a list that marked one row and started on another would make
    /// the first press a jump.
    pub(crate) fn picker_start(&self) -> usize {
        match self.pick_kind {
            Pick::Model => self
                .settings
                .candidates()
                .iter()
                .position(|c| *c == self.settings.chosen())
                .unwrap_or(0),
            // The cursor starts on the line new tasks go to. Asking
            // target_line() here keeps the mark and the cursor agreeing.
            Pick::Lines => {
                let lines = self.queue.lines();
                let chosen = self.target_line_if_any();
                chosen
                    .and_then(|id| lines.iter().position(|l| l.id == id))
                    .unwrap_or(0)
            }
            Pick::Endpoint(row) => {
                let now = row
                    .and_then(|n| {
                        self.settings
                            .candidates()
                            .get(n)
                            .map(|c| c.endpoint.clone())
                    })
                    .unwrap_or_default();
                self.endpoint_choices()
                    .iter()
                    .position(|e| *e == now)
                    .unwrap_or(0)
            }
            Pick::Oneshot => 0,
            // A split card opens on its first row: that row is the draft's
            // first task, so Enter there is the same yes as Enter anywhere.
            Pick::Split => 0,
        }
    }

    /// Open the values of one setting, on the value already in force.
    pub(super) fn open_picker(&mut self, kind: Pick) {
        // A split card belongs to the draft that asked it. Opening any other
        // page drops a card left standing rather than leaving the draft to
        // land somewhere the human never answered on.
        if kind != Pick::Split && self.pending_split.is_some() {
            self.decline_split();
        }
        self.pick_kind = kind;
        self.picker = Some(self.picker_start());
        self.notice = None;
    }

    /// The human said no to a split: the draft lands whole, as one row, on the
    /// line and in the place it was typed for.
    pub(super) fn decline_split(&mut self) {
        self.picker = None;
        if let Some(split) = self.pending_split.take() {
            self.place_pending_split(split, true);
        }
    }

    /// Place the rows a split card promised -- or the whole draft, when the
    /// human said no -- and keep any notice the draft carried in.
    fn place_pending_split(&mut self, split: PendingSplit, as_one: bool) {
        let PendingSplit {
            kind,
            line,
            whole,
            tasks,
            readings,
            position,
            repeat,
        } = split;
        let verb = match kind {
            InputKind::Append => "append",
            InputKind::InsertNow => "insert",
            _ => "oneshot",
        };
        let titles = if as_one { vec![whole] } else { tasks };
        let requests: Vec<Request> = titles
            .into_iter()
            .map(|title| {
                let mut request = Request::task(title);
                request.line = line;
                request.oneshot = readings.clone();
                request
            })
            .collect();
        if requests.len() == 1 {
            let _ = self.place_in_view(verb, requests.into_iter().next().unwrap(), position);
        } else {
            let _ = self.place_tasks_in_view(verb, requests, position);
        }
        if let Some(said) = repeat {
            self.note_after(&said);
        }
    }

    /// Whether the line picker's row `row` names a line the human owns -- the
    /// launch line or a branch they brought themselves -- rather than one
    /// Pearl cut for transient work. Such a row is drawn in the surface's
    /// human-line style so the two are told apart at a glance.
    pub fn picker_row_is_human_line(&self, row: usize) -> bool {
        if self.pick_kind != Pick::Lines {
            return false;
        }
        let lines = self.queue.lines();
        lines.get(row).is_some_and(|line| !line.owned)
    }

    /// How many rows the open list carries, without formatting any of them.
    fn picker_row_count(&self) -> usize {
        match self.pick_kind {
            Pick::Model => self.settings.candidates().len(),
            Pick::Lines => self.queue.line_count(),
            Pick::Endpoint(_) => self.endpoint_choices().len() + 1,
            Pick::Oneshot => 5 + usize::from(self.oneshot_cost_known()),
            Pick::Split => self
                .pending_split
                .as_ref()
                .map(|split| split.tasks.len())
                .unwrap_or(0),
        }
    }

    pub(super) fn model_rows(&self) -> Vec<String> {
        self.settings
            .candidates()
            .iter()
            .map(|c| {
                let found = match (&self.key_probe, c.endpoint.is_empty()) {
                    (Some(probe), false) => (probe.0)(&c.endpoint),
                    _ => true,
                };
                if found {
                    c.label()
                } else {
                    format!("{}  (no key)", c.label())
                }
            })
            .collect()
    }

    /// Keys while a list is open. The rows are the product's own letters,
    /// so they mean the same thing here as anywhere else. Digits choose the
    /// numbered row directly; every other movement stays allocation-free on
    /// the hot path, so a held arrow key never formats the list.
    pub(super) fn handle_picker_key(&mut self, key: KeyEvent) {
        if self.oneshot_edit.is_some() {
            self.handle_oneshot_edit_key(key);
            return;
        }
        let rows = self.picker_row_count();
        let at = self.picker.unwrap_or(0).min(rows.saturating_sub(1));
        self.picker = Some(at);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        let bare = !ctrl && !alt;
        let ctrl_only = ctrl && !alt;
        let style = self.settings.keys();
        let emacs_close = style == Keys::Emacs && ctrl_only && key.code == KeyCode::Char('g');
        // A split card is a yes/no about rows the draft would become, not a
        // list to choose from: no row can be picked out of it, so every key
        // but the two answers is ignored. `no` keeps the whole draft as one
        // row, which is what the human typed before the card appeared. The
        // card is closed before the list's own close key, so closing it never
        // drops the draft the card belongs to.
        if self.pick_kind == Pick::Split && self.pending_split.is_some() {
            if emacs_close {
                self.decline_split();
                return;
            }
            match key.code {
                KeyCode::Enter if bare => {
                    if let Some(split) = self.pending_split.take() {
                        self.picker = None;
                        self.place_pending_split(split, false);
                    }
                }
                KeyCode::Esc | KeyCode::Char('q') if bare => self.decline_split(),
                KeyCode::Char('n') | KeyCode::Char('N') if bare => self.decline_split(),
                _ => {}
            }
            return;
        }
        if emacs_close {
            self.picker = None;
            return;
        }
        let up = (key.code == KeyCode::Up && bare)
            || (style == Keys::Vim && key.code == KeyCode::Char('k') && bare)
            || (style == Keys::Emacs && key.code == KeyCode::Char('p') && ctrl_only);
        let down = (key.code == KeyCode::Down && bare)
            || (style == Keys::Vim && key.code == KeyCode::Char('j') && bare)
            || (style == Keys::Emacs && key.code == KeyCode::Char('n') && ctrl_only);
        let back_step = (key.code == KeyCode::Left && bare)
            || (style == Keys::Vim && key.code == KeyCode::Char('h') && bare)
            || (style == Keys::Emacs && ctrl_only && key.code == KeyCode::Char('b'));
        let forward_step = (key.code == KeyCode::Right && bare)
            || (style == Keys::Vim && key.code == KeyCode::Char('l') && bare)
            || (style == Keys::Emacs && ctrl_only && key.code == KeyCode::Char('f'));
        let page = (key.code == KeyCode::PageDown && bare)
            || (style != Keys::Plain && ctrl_only && key.code == KeyCode::Char('d'));
        let back = (key.code == KeyCode::PageUp && bare)
            || (style != Keys::Plain && ctrl_only && key.code == KeyCode::Char('u'));
        match key.code {
            _ if up => {
                if rows > 0 {
                    self.picker = Some(if at == 0 { rows - 1 } else { at - 1 });
                    self.notice = None;
                }
            }
            _ if down => {
                if rows > 0 {
                    self.picker = Some((at + 1) % rows);
                    self.notice = None;
                }
            }
            _ if back => {
                if rows > 0 {
                    self.picker = Some(at.saturating_sub(10));
                    self.notice = None;
                }
            }
            _ if page => {
                if rows > 0 {
                    self.picker = Some((at + 10).min(rows - 1));
                    self.notice = None;
                }
            }
            KeyCode::Home if bare => {
                if rows > 0 {
                    self.picker = Some(0);
                    self.notice = None;
                }
            }
            KeyCode::End if bare => {
                if rows > 0 {
                    self.picker = Some(rows - 1);
                    self.notice = None;
                }
            }
            KeyCode::Enter if bare => self.commit_picker(at, rows),
            KeyCode::Char(c) if bare && c.is_ascii_digit() => {
                let number = c.to_digit(10).unwrap_or(0) as usize;
                if (1..=rows.min(9)).contains(&number) {
                    self.commit_picker(number - 1, rows);
                }
            }
            KeyCode::Char('d') if bare && self.pick_kind == Pick::Model => {
                if rows == 0 {
                    return;
                }
                let said = self.settings.apply(&format!("remove {}", at + 1));
                self.notice = Some(match said {
                    Ok(s) | Err(s) => s,
                });
                let left = self.settings.candidates().len();
                self.picker = Some(at.min(left.saturating_sub(1)));
            }
            KeyCode::Char('a') if bare && self.pick_kind == Pick::Model => {
                self.open_picker(Pick::Endpoint(None));
            }
            KeyCode::Char('e') if bare && self.pick_kind == Pick::Model => {
                if rows > 0 {
                    self.open_picker(Pick::Endpoint(Some(at)));
                }
            }
            KeyCode::Char('m') if bare && self.pick_kind == Pick::Lines => {
                self.move_focused_to_picked_line(at);
            }
            KeyCode::Char('c') if bare && self.pick_kind == Pick::Lines => {
                self.carry_focused_to_picked_line(at);
            }
            KeyCode::Char('L') if bare && self.pick_kind == Pick::Lines => {
                self.fork_picked_line(at);
            }
            _ if self.pick_kind == Pick::Oneshot && at < 4 && back_step => {
                self.cycle_oneshot_field(at, false);
            }
            _ if self.pick_kind == Pick::Oneshot && at < 4 && forward_step => {
                self.cycle_oneshot_field(at, true);
            }
            KeyCode::Esc | KeyCode::Char('q') if bare => self.picker = None,
            KeyCode::Char('M') if bare && self.pick_kind == Pick::Model => self.picker = None,
            _ => {}
        }
    }

    /// Fork the line under the picker cursor and keep the list open on the new
    /// empty line. The source row stays focused, so `m` moves it here and `c`
    /// carries it here without leaving the picker; Enter commits the new line
    /// as the cursor's line. The cursor names the line to fork, the way `m`
    /// names the line to move onto: pointing at `tokenizer` and pressing `L`
    /// must not silently fork whatever line the queue was aimed at.
    fn fork_picked_line(&mut self, at: usize) {
        let Some(target) = self.queue.lines().into_iter().nth(at) else {
            self.notice = Some(String::from(
                "line: choose a line row to fork a new line from",
            ));
            return;
        };
        let (id, name, branch, base) = self.fork_line(&target, ForkAt::Last);
        let from = fork_base_note(&base);
        self.line_view = LineView::All;
        self.flash.flash(format!("line:{id}"));
        let new_at = self
            .queue
            .lines()
            .iter()
            .position(|line| line.id == id)
            .unwrap_or(0);
        self.picker = Some(new_at);
        self.notice = Some(format!(
            "created line:{name} · branch ⑂ {branch}{from} · wt pending (first run) · m moves the focused row here · c copies it here · ⏎ focuses it"
        ));
    }

    /// Commit the row under the cursor through the same path for Enter and a
    /// bare digit. Keeping one path means a number is not a shortcut with
    /// different side effects: it chooses exactly what Enter would choose.
    fn commit_picker(&mut self, at: usize, rows: usize) {
        if rows == 0 {
            return;
        }
        self.notice = None;
        let said = match self.pick_kind {
            Pick::Model => self.settings.choose(at + 1).map(|_| String::new()),
            Pick::Lines => {
                if let Some(line) = self.queue.lines().into_iter().nth(at) {
                    // The cursor moves to the line's header. From there `a`
                    // adds to this line, and it is the only state that says so.
                    let _ = self.queue.focus_line_on(line.id);
                    self.notice = Some(format!("focused line:{}; new tasks go there", line.name));
                }
                Ok(String::new())
            }
            Pick::Endpoint(row) => {
                let choices = self.endpoint_choices();
                self.picker = None;
                return match choices.get(at) {
                    Some(endpoint) => self.open_model_stage(row, endpoint.clone()),
                    None => self.open_endpoint_stage(row),
                };
            }
            Pick::Split => {
                if let Some(split) = self.pending_split.take() {
                    self.place_pending_split(split, false);
                }
                Ok(String::new())
            }
            Pick::Oneshot => {
                let spend_row = self.oneshot_cost_known().then_some(4);
                let action_row = 4 + usize::from(spend_row.is_some());
                if at == action_row {
                    self.picker = None;
                    self.prompt(InputKind::Oneshot);
                } else if at >= 2 {
                    let field = match at {
                        2 => OneshotField::Rounds,
                        3 => OneshotField::Tokens,
                        _ => OneshotField::Spend,
                    };
                    // The ceiling is typed on its own row, not in a draft
                    // and not on the footer: the page stays up under it,
                    // `∞` on its own line does not throw the reader back to
                    // the queue, and cancel loses nothing above it.
                    self.begin_oneshot_edit(field);
                } else {
                    self.cycle_oneshot_field(at, true);
                }
                return;
            }
        };
        if let Err(why) = said {
            self.notice = Some(why);
        }
        self.picker = None;
    }

    /// `C`: put the cursor on the newest carried row. The cursor's line is
    /// pinned in every queue view, so focusing the carrier brings its line
    /// into view without changing the chosen view.
    pub(super) fn jump_to_latest_carrier(&mut self) {
        self.notice = None;
        let Some(id) = self.queue.latest_carrier() else {
            self.notice = Some(String::from("carry: no carried row waits"));
            return;
        };
        let name = self
            .queue
            .line_of(id)
            .and_then(|line| self.queue.line(line))
            .map(|line| line.name)
            .unwrap_or_default();
        match self.queue.focus_on(id) {
            Ok(()) => {
                let held = self
                    .queue
                    .with_task(id, |node| node.is_some_and(|n| n.held));
                self.notice = Some(if held {
                    format!("carried row on line {name}: ␠ sends it, c drops it")
                } else {
                    format!("carried row on line {name} is already sent")
                });
                self.flash.flash(format!("carried:{id}"));
            }
            Err(why) => self.notice = Some(format!("carry: {}", self.reason(&why))),
        }
    }

    /// Carry the focused row's answer onto the line under the picker cursor:
    /// a held row naming its gap, pointed at the source by `carried_from`. The
    /// source keeps its line and its worktree; nothing is paid until `␠`.
    fn carry_focused_to_picked_line(&mut self, at: usize) {
        self.notice = None;
        let Some(id) = self.focused() else {
            self.notice = Some(String::from("carry: nothing is focused to carry"));
            return;
        };
        let Some(line) = self.queue.lines().into_iter().nth(at) else {
            self.notice = Some(String::from(
                "carry: choose a line row to carry the focused row onto",
            ));
            return;
        };
        if self.queue.line_of(id) == Some(line.id) {
            self.notice = Some(format!(
                "carry: focused row is already on line {}; m moves it now",
                line.name
            ));
            return;
        }
        let title = carried_title(self, id);
        match self.queue.carry_to(id, line.id, title) {
            Ok((carried, _)) => {
                let _ = self.queue.mark_human(carried);
                self.notice = Some(format!(
                    "carried onto line {} as a held row: ␠ sends it, c on it drops it",
                    line.name
                ));
                self.picker = None;
            }
            Err(e) => self.notice = Some(format!("carry: {}", self.reason(&e))),
        }
    }

    /// Move the focused row onto the line under the picker cursor, and make
    /// every refusal say why the row stayed where it was.
    fn move_focused_to_picked_line(&mut self, at: usize) {
        self.notice = None;
        let Some(id) = self.focused() else {
            self.notice = Some(String::from("line: nothing is focused to move"));
            return;
        };
        let Some(line) = self.queue.lines().into_iter().nth(at) else {
            self.notice = Some(String::from(
                "line: choose a line row to move the focused row onto",
            ));
            return;
        };
        let running = self.queue.with_task(id, |node| {
            node.is_some_and(|n| n.state == NodeState::Running)
        });
        if running {
            self.notice = Some(String::from(
                "line: a running row cannot move; wait for it to settle first",
            ));
            return;
        }
        if self.queue.line_of(id) == Some(line.id) {
            self.notice = Some(format!(
                "line: focused row is already on line {}",
                line.name
            ));
            return;
        }
        match self.queue.assign_line(id, line.id) {
            Ok(()) => {
                self.notice = Some(format!(
                    "moved focused row to line {} (queue only; git commits stay on the old branch)",
                    line.name
                ));
                self.picker = None;
            }
            Err(e) => self.notice = Some(format!("line: {e}")),
        }
    }

    /// The second stage of a candidate row: the id, typed by hand, against
    /// the address just chosen. An empty address is the launch endpoint.
    pub(super) fn open_model_stage(&mut self, row: Option<usize>, endpoint: String) {
        let model = row
            .and_then(|n| self.settings.candidates().get(n).map(|c| c.model.clone()))
            .unwrap_or_default();
        let wire;
        let where_ = if endpoint.is_empty() {
            "the launch endpoint"
        } else {
            wire = pearl_settings::catalog::wire_url(&endpoint);
            wire.as_str()
        };
        self.notice = Some(match row {
            Some(_) => format!("model id for {where_}"),
            None => format!("model id {where_} serves"),
        });
        self.mode = Mode::Input(Input::new(InputKind::ModelOf { row, endpoint }, model));
        self.recenter = None;
    }

    /// The first stage, typed: an address the list did not have.
    pub(super) fn open_endpoint_stage(&mut self, row: Option<usize>) {
        let endpoint = row
            .and_then(|n| {
                self.settings
                    .candidates()
                    .get(n)
                    .map(|c| c.endpoint.clone())
            })
            .unwrap_or_default();
        self.notice = Some(String::from(
            "the address this row sends requests to -- two examples:",
        ));
        self.mode = Mode::Input(Input::new(InputKind::Endpoint(row), endpoint));
        self.recenter = None;
    }

    /// The row on the oneshot page a ceiling is written on.
    pub(crate) fn oneshot_field_row(field: OneshotField) -> usize {
        match field {
            OneshotField::Rounds => 2,
            OneshotField::Tokens => 3,
            OneshotField::Spend => 4,
        }
    }

    /// The name column a ceiling's row carries, as the row itself spells it.
    pub(crate) fn oneshot_field_label(field: OneshotField) -> &'static str {
        match field {
            OneshotField::Rounds => "rounds   ",
            OneshotField::Tokens => "tokens   ",
            OneshotField::Spend => "spend    ",
        }
    }

    /// Start typing a ceiling in place on its own row. The page stays open and
    /// the buffer starts as the value in force, so a correction is a keystroke
    /// away and Enter with no change is no change.
    fn begin_oneshot_edit(&mut self, field: OneshotField) {
        // A ceiling at ∞ opens on an empty buffer, so the number the human
        // means goes straight in; Enter on nothing keeps ∞, and Esc leaves the
        // reading as it stood.
        let buffer = match field {
            OneshotField::Rounds => self
                .settings
                .oneshot_rounds()
                .map(|n| n.to_string())
                .unwrap_or_default(),
            OneshotField::Tokens => self
                .settings
                .oneshot_tokens()
                .map(|n| n.to_string())
                .unwrap_or_default(),
            OneshotField::Spend => self
                .settings
                .oneshot_spend()
                .map(format_ceiling_nano)
                .unwrap_or_default(),
        };
        let caret = buffer.chars().count();
        self.oneshot_edit = Some(OneshotEdit {
            field,
            buffer,
            caret,
            error: None,
        });
        self.notice = None;
    }

    /// One key while a ceiling is typed on its row. Nothing here touches
    /// `Mode::Input` or `input.draft`: the page stays up, the cursor never
    /// leaves the card, and a sentence being typed elsewhere is not disturbed.
    fn handle_oneshot_edit_key(&mut self, key: KeyEvent) {
        let Some(mut edit) = self.oneshot_edit.take() else {
            return;
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        let bare = !ctrl && !alt;
        let ctrl_only = ctrl && !alt;
        let style = self.settings.keys();
        let len = edit.buffer.chars().count();
        match key.code {
            KeyCode::Esc if bare => {
                self.notice = None;
                return;
            }
            KeyCode::Char('g') if style == Keys::Emacs && ctrl_only => {
                self.notice = None;
                return;
            }
            KeyCode::Enter if bare => {
                self.commit_oneshot_edit(edit);
                return;
            }
            KeyCode::Char('a') if style == Keys::Emacs && ctrl_only => edit.caret = 0,
            KeyCode::Char('e') if style == Keys::Emacs && ctrl_only => edit.caret = len,
            KeyCode::Backspace if bare => {
                if edit.caret > 0 {
                    let mut chars: Vec<char> = edit.buffer.chars().collect();
                    chars.remove(edit.caret - 1);
                    edit.caret -= 1;
                    edit.buffer = chars.into_iter().collect();
                }
            }
            KeyCode::Delete if bare => {
                if edit.caret < len {
                    let mut chars: Vec<char> = edit.buffer.chars().collect();
                    chars.remove(edit.caret);
                    edit.buffer = chars.into_iter().collect();
                }
            }
            KeyCode::Left if bare => edit.caret = edit.caret.saturating_sub(1),
            KeyCode::Right if bare => edit.caret = (edit.caret + 1).min(len),
            KeyCode::Home if bare => edit.caret = 0,
            KeyCode::End if bare => edit.caret = len,
            KeyCode::Char(c) if bare && oneshot_edit_takes(c) => {
                let mut chars: Vec<char> = edit.buffer.chars().collect();
                chars.insert(edit.caret.min(chars.len()), c);
                edit.caret += 1;
                edit.buffer = chars.into_iter().collect();
            }
            _ => {}
        }
        edit.error = self.oneshot_edit_error(&edit);
        self.oneshot_edit = Some(edit);
    }

    /// What the buffer says is wrong before Enter is pressed, in the words the
    /// committed line would refuse it with. `None` while the buffer parses.
    fn oneshot_edit_error(&self, edit: &OneshotEdit) -> Option<String> {
        let text = edit.buffer.trim();
        if text.is_empty() {
            return None;
        }
        match edit.field {
            OneshotField::Rounds | OneshotField::Tokens => {
                let what = match edit.field {
                    OneshotField::Rounds => "rounds",
                    _ => "tokens",
                };
                if is_unlimited_word(text) {
                    return None;
                }
                let digits = text
                    .strip_prefix('-')
                    .or_else(|| text.strip_prefix('+'))
                    .unwrap_or(text);
                if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
                    return Some(format!(
                        "{what} is a whole number, 0, or {}",
                        pearl_settings::INFINITY
                    ));
                }
                if digits.parse::<u64>().is_err() {
                    return Some(String::from("that ceiling is too large to count"));
                }
                None
            }
            OneshotField::Spend => {
                let mut parts = text.split_whitespace();
                let amount = parts.next().unwrap_or("0");
                let unit = parts.next();
                if parts.next().is_some() {
                    return Some(String::from(
                        "spend takes an amount and an optional unit, like `5 USD`",
                    ));
                }
                if let Some(unit) = unit {
                    if unit.is_empty() || unit.len() > 32 {
                        return Some(String::from(
                            "spend unit is a short word like USD or credits",
                        ));
                    }
                    if is_unlimited_word(amount) {
                        return None;
                    }
                }
                if is_unlimited_word(amount) {
                    return None;
                }
                let digits = amount
                    .strip_prefix('-')
                    .or_else(|| amount.strip_prefix('+'))
                    .unwrap_or(amount);
                let (whole, frac) = digits.split_once('.').unwrap_or((digits, ""));
                if (whole.is_empty() && frac.is_empty())
                    || frac.len() > 9
                    || !whole.chars().all(|c| c.is_ascii_digit())
                    || !frac.chars().all(|c| c.is_ascii_digit())
                {
                    return Some(format!(
                        "spend is an amount, 0, or {}",
                        pearl_settings::INFINITY
                    ));
                }
                let positive = digits.parse::<f64>().is_ok_and(|n| n > 0.0);
                if positive && unit.is_none() && self.oneshot_unit().is_none() {
                    return Some(String::from(
                        "spend needs a unit when no cost reading is available: type `5 USD` or `500 credits`",
                    ));
                }
                None
            }
        }
    }

    /// Enter on a ceiling typed on its row: the same setting line the
    /// configuration grammar takes, so the page and the file agree. A refusal
    /// stays on the row with the buffer intact.
    fn commit_oneshot_edit(&mut self, mut edit: OneshotEdit) {
        let typed = edit.buffer.trim();
        let value = if typed.is_empty() {
            pearl_settings::INFINITY
        } else {
            typed
        };
        let outcome = match edit.field {
            OneshotField::Rounds => self.settings.apply(&format!("oneshot rounds {value}")),
            OneshotField::Tokens => self.settings.apply(&format!("oneshot tokens {value}")),
            OneshotField::Spend => self.commit_oneshot_spend(value),
        };
        match outcome {
            Ok(said) => {
                self.notice = Some(said);
                self.oneshot_edit = None;
                self.pick_kind = Pick::Oneshot;
                let row = Self::oneshot_field_row(edit.field);
                self.picker = Some(row.min(self.picker_row_count().saturating_sub(1)));
            }
            Err(why) => {
                edit.error = Some(why);
                self.oneshot_edit = Some(edit);
            }
        }
    }

    pub(super) fn prompt(&mut self, kind: InputKind) {
        if matches!(self.mode, Mode::Input(_)) {
            self.notice = Some(String::from(
                "a draft is open: ⏎ back to it, or ␛ to drop it",
            ));
            return;
        }
        let buffer = match &kind {
            InputKind::Redirect(id) => self.queue.with_task(*id, |node| {
                node.map(|n| n.title.clone()).unwrap_or_default()
            }),
            _ => String::new(),
        };
        // The draft belongs to the line the cursor names as the key is pressed.
        // A row that settles while the words are typed carries the cursor on to
        // the next row, and those words were not written for that row's line.
        let line = self.cursor_line();
        self.mode = Mode::Input(Input::new(kind, buffer).on(line));
        self.recenter = None;
    }

    /// Hold a refused sentence -- as a task of its own, if the row has settled.
    ///
    /// A row that finishes while the words are being typed is the one refusal
    /// with no useful second try: the aim cannot come back, and typing the
    /// sentence again is the human paying for a race they did not run. The
    /// words were worth saying, so they become a task two `Enter` presses
    /// away, and the notice says so -- a kept sentence with no way home is a
    /// lost one.
    pub(super) fn keep_aimed_draft(
        &mut self,
        kind: InputKind,
        aim: NodeId,
        text: String,
        pictures: Vec<StagedImage>,
    ) {
        let settled = self
            .queue
            .with_task(aim, |node| node.map(|n| n.is_settled()).unwrap_or(true));
        let line = self.queue.line_of(aim);
        if !settled {
            self.keep_draft_at(kind, line, text, pictures);
            return;
        }
        let said = match (text.trim().is_empty(), pictures.is_empty()) {
            (true, false) => "the pictures are kept as a new task: ⏎ back, ⏎ adds it",
            (false, true) => "the words are kept as a new task: ⏎ back, ⏎ adds it",
            (false, false) => "the words and pictures are kept as a new task: ⏎ back, ⏎ adds it",
            (true, true) => "the draft is kept as a new task: ⏎ back, ⏎ adds it",
        };
        self.keep_draft_at(InputKind::Append, line, text, pictures);
        self.note_after(said);
    }

    /// Put words back on the line, put down, after the queue refused them.
    ///
    /// A refusal that eats the sentence makes the human type it twice to learn
    /// something once; kept, the words are there for a retry or a different
    /// task, and `Esc` still lets them go.
    pub(super) fn keep_draft(&mut self, kind: InputKind, text: String, pictures: Vec<StagedImage>) {
        let said = match (text.trim().is_empty(), pictures.is_empty()) {
            (true, _) => "the pictures are kept: ⏎ back to them",
            (false, true) => "the words are kept: ⏎ back to them",
            (false, false) => "the words and pictures are kept: ⏎ back to them",
        };
        self.keep_draft_saying(kind, None, text, pictures, said);
    }

    /// The same, keeping the line the draft was opened on: a kept draft is the
    /// same draft, and it must still answer to the line the human chose for it.
    fn keep_draft_at(
        &mut self,
        kind: InputKind,
        line: Option<NodeId>,
        text: String,
        pictures: Vec<StagedImage>,
    ) {
        let said = match (text.trim().is_empty(), pictures.is_empty()) {
            (true, _) => "the pictures are kept: ⏎ back to them",
            (false, true) => "the words are kept: ⏎ back to them",
            (false, false) => "the words and pictures are kept: ⏎ back to them",
        };
        self.keep_draft_saying(kind, line, text, pictures, said);
    }

    pub(super) fn keep_draft_saying(
        &mut self,
        kind: InputKind,
        line: Option<NodeId>,
        text: String,
        pictures: Vec<StagedImage>,
        said: &str,
    ) {
        if text.trim().is_empty() && pictures.is_empty() {
            return;
        }
        let mut input = Input::new(kind, text).on(line);
        input.pictures = pictures;
        input.focused = false;
        self.mode = Mode::Input(input);
        self.recenter = None;
        self.notice = Some(match self.notice.take() {
            Some(notice) if !notice.contains(said) => format!("{notice} -- {said}"),
            Some(notice) => notice,
            None => said.to_string(),
        });
    }

    /// Say something new without hiding what the notice already carries.
    fn note_after(&mut self, said: &str) {
        self.notice = Some(match self.notice.take() {
            Some(note) if !note.is_empty() && !note.contains(said) => format!("{note} · {said}"),
            Some(note) if !note.is_empty() => note,
            _ => said.to_string(),
        });
    }

    /// Copy staged pictures into the row's scratch and attach them.
    ///
    /// Each picture gets a fresh scratch path and a label no picture already on
    /// the row uses: a second draft for the same row must neither overwrite the
    /// first picture's file nor leave two `图1`s on one row. A failed write or
    /// a refused attach removes every file this call wrote, so no scratch is
    /// left behind and the draft can still keep the pictures for a retry.
    pub(super) fn attach_staged(
        &mut self,
        id: NodeId,
        pictures: &[StagedImage],
    ) -> Result<Vec<pearl_image::ImageRef>, String> {
        if pictures.is_empty() {
            return Ok(Vec::new());
        }
        let existing = self.queue.images(id);
        let labels = unique_picture_labels(&existing, pictures);
        let mut attached = Vec::with_capacity(pictures.len());
        let mut written = Vec::with_capacity(pictures.len());
        for (staged, label) in pictures.iter().zip(labels) {
            let serial = SCRATCH_SERIAL.fetch_add(1, Ordering::Relaxed);
            let extension = staged
                .reference
                .mime
                .as_str()
                .rsplit('/')
                .next()
                .unwrap_or("img");
            let path = std::env::temp_dir().join(format!(
                "pearl-image-{}-{}-{serial}-{:032x}.{extension}",
                std::process::id(),
                id,
                staged.reference.fingerprint
            ));
            if let Err(why) = std::fs::write(&path, &staged.bytes) {
                for path in &written {
                    let _ = std::fs::remove_file(path);
                }
                return Err(format!("could not write {}: {why}", staged.reference.name));
            }
            written.push(path.clone());
            let mut reference = staged.reference.clone();
            reference.label = label;
            reference.path = path;
            attached.push(reference);
        }
        match self.queue.attach_images(id, attached.clone()) {
            Ok(()) => Ok(attached),
            Err(why) => {
                for path in &written {
                    let _ = std::fs::remove_file(path);
                }
                Err(format!("attach: {}", self.reason(&why)))
            }
        }
    }

    /// One-key `L`: fork a numbered sibling from the line under the cursor
    /// and open the add draft on it. Naming, branch and lazy worktree are all
    /// rule-generated.
    pub(super) fn create_line(&mut self) {
        self.create_line_from(None);
    }

    /// The same fork with the line named by the caller, so a line picked in
    /// the list is the one forked. `None` falls back to the queue's target.
    fn create_line_from(&mut self, base: Option<NodeId>) {
        // A line picked in the list has no row under the cursor: it forks at
        // the line's last finished row. In the queue the cursor reads as the
        // place it rests: a row forks up to that row, the line's header forks
        // from the line's own start.
        let at = if base.is_some() {
            ForkAt::Last
        } else if let Some(id) = self.focused() {
            ForkAt::Row(id)
        } else if self.queue.focus_line().is_some() {
            ForkAt::Start
        } else {
            ForkAt::Last
        };
        let base = base.or_else(|| self.target_line_if_any());
        let Some(target) = base.and_then(|id| self.queue.line(id)) else {
            self.notice = Some(String::from("line: nothing to fork yet"));
            return;
        };
        let (id, name, branch, base) = self.fork_line(&target, at);
        let from = fork_base_note(&base);
        // Put the cursor on the new line's header: the next `a` belongs to the
        // line the human just asked for.
        let _ = self.queue.focus_line_on(id);
        // Aiming at a line that has no rows yet needs every line visible until
        // the first task lands in the fork. The empty target is the thing the
        // human already sees when `a` fires.
        self.line_view = LineView::All;
        self.flash.flash(format!("line:{id}"));
        self.notice = Some(format!(
            "created line:{name} · branch ⎇ {branch}{from} · wt pending (first run) · write the task, ⏎ adds it"
        ));
        // A line with no rows is a line nothing can be done with yet, so the
        // caret goes where the task is written: `L`, the words, `⏎`. A draft
        // already open owns the keys -- the line is still made and said, and
        // the caret stays where the human left it.
        if matches!(self.mode, Mode::Input(_)) {
            self.note_after("a draft is open: ⏎ back to it, or ␛ to drop it");
        } else {
            self.prompt(InputKind::Append);
        }
    }

    /// The base is returned with the line so the notice can say which commit
    /// the fork stands on: a human pressing `L` wants to know where the new
    /// tree starts.
    fn fork_line(
        &mut self,
        target: &pearl_core::Line,
        at: ForkAt,
    ) -> (NodeId, String, String, String) {
        let lines = self.queue.lines();
        // Forking a numbered sibling keeps the family together: `rust-2`
        // forks `rust-3`, never the nested `rust-2-2`. Only a real numbered
        // line whose root exists is read that way.
        let root = match target.name.rsplit_once('-') {
            Some((head, tail))
                if !head.is_empty()
                    && tail.parse::<u32>().is_ok_and(|n| n >= 2)
                    && lines.iter().any(|l| l.name == head) =>
            {
                head
            }
            _ => target.name.as_str(),
        };
        let mut n = 2;
        let mut name = format!("{root}-{n}");
        while lines.iter().any(|l| l.name == name) {
            n += 1;
            name = format!("{root}-{n}");
        }
        let slug = self.auto_slug(&name);
        let branch = self.unique_branch(&format!("pearl/{slug}"), &lines);
        let repo = if target.repo.is_empty() {
            self.line_repos
                .first()
                .map(|(_, p)| p.to_string_lossy().to_string())
                .unwrap_or_default()
        } else {
            target.repo.clone()
        };
        // A workline has both metadata that make it one: the repository root
        // and a branch, plus the planned worktree path the runner creates on
        // first use. It starts where the source line stands: the commit its
        // branch names right now, so the rows the fork reads and the tree its
        // rows run in describe the same work. A source line whose branch does
        // not exist yet (it has never run) falls back to the baseline branch,
        // which is the one commit the repository is known to have.
        // A fork at a row stands where that row left the branch: the last
        // commit made at or above the fork point. Only a line with no such
        // commit (nothing has run, or nothing committed) falls back to the
        // source branch's head, and then to the baseline branch. A fork made
        // on the line's header is the line's own start: it carries nothing and
        // stands on the line's own base, never on the source branch's head.
        let source_head = if at == ForkAt::Start {
            None
        } else {
            self.queue.fork_commit_of(target.id, at).or_else(|| {
                if target.branch.is_empty() {
                    None
                } else {
                    pearl_git::worktree::branch_head_sha(
                        std::path::Path::new(&repo),
                        &target.branch,
                    )
                }
            })
        };
        let baseline_branch = self
            .queue
            .baseline_for_repo(&repo)
            .map(|line| line.branch)
            .filter(|branch| !branch.is_empty());
        // The line's header is where the line itself started: the base is the
        // line's own, never the commit its branch has reached since.
        let base = if at == ForkAt::Start {
            Some(target.base.clone())
                .filter(|base| !base.is_empty())
                .or(baseline_branch)
                .unwrap_or_default()
        } else {
            source_head.unwrap_or_else(|| {
                baseline_branch.unwrap_or_else(|| {
                    if target.is_baseline() {
                        target.branch.clone()
                    } else {
                        String::new()
                    }
                })
            })
        };
        let worktree = pearl_core::Line::planned_worktree(&repo, &slug);
        let mut line = pearl_core::Line::workline(&name, repo, worktree, &branch, &base)
            .owned()
            .planned();
        // A fork carries the history it was forked from as it stood: the
        // finished rows up to the fork point are a snapshot of pointers, not a
        // copy. A row still in flight has not happened yet, so it is not
        // carried, and nothing below it is read either.
        let rows = self.queue.fork_rows_of(target.id, at);
        if !rows.is_empty() {
            line = line.forked_rows(rows);
        }
        let launch_root = self.queue.launch_root();
        if !launch_root.is_empty() && line.is_submodule(&launch_root) {
            line.submodule = true;
        }
        let id = self.queue.add_line(line);
        (id, name, branch, base)
    }

    fn auto_slug(&self, name: &str) -> String {
        let slug: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let slug = slug.trim_matches('-').to_string();
        if slug.is_empty() {
            String::from("line")
        } else {
            slug
        }
    }

    fn unique_branch(&self, wanted: &str, lines: &[pearl_core::Line]) -> String {
        if !lines.iter().any(|l| l.branch == wanted) {
            return wanted.to_string();
        }
        let mut n = 2;
        loop {
            let candidate = format!("{wanted}-{n}");
            if !lines.iter().any(|l| l.branch == candidate) {
                return candidate;
            }
            n += 1;
        }
    }

    pub(super) fn commit_input(&mut self) {
        self.completion = None;
        self.picture_picker = false;
        self.recenter = None;
        let repeat_notice = self
            .notice
            .clone()
            .filter(|said| said.contains("earlier row"));
        let Mode::Input(mut input) = std::mem::replace(&mut self.mode, Mode::Normal) else {
            return;
        };
        let kind = input.kind;
        let aim = kind.aim();
        // The line the draft was opened on: the words land on the line the
        // cursor named as `a` was pressed, not on whatever row the cursor
        // walked to while they were being typed.
        let opened_on = input.line;
        // Take the staged bytes instead of cloning them: a draft may hold
        // megabytes of pictures and a commit should move them, not copy them.
        let mut pictures = std::mem::take(&mut input.pictures);
        let mut text = drop_leading_blank_lines(input.draft.into_text());
        let mut early: Vec<pearl_image::ImageRef> = Vec::new();
        let mut landed: Option<NodeId> = None;
        match kind {
            InputKind::Append | InputKind::InsertNow | InputKind::Oneshot => {
                let append = !matches!(kind, InputKind::InsertNow);
                let verb = match kind {
                    InputKind::Append => "append",
                    InputKind::InsertNow => "insert",
                    _ => "oneshot",
                };
                if text.trim().is_empty() && !pictures.is_empty() {
                    self.notice = Some(format!(
                        "{verb}: a new task needs words -- the pictures are kept: ⏎ back to them"
                    ));
                    self.keep_draft_saying(
                        kind,
                        opened_on,
                        text,
                        pictures,
                        "the pictures are kept: ⏎ back to them",
                    );
                    return;
                }
                // The line the draft was opened on is the line the row lands
                // on, running or not: `a` belongs to the cursor, and a cursor
                // resting on a row of a running line named that line on
                // purpose. A superproject row that turns out to touch a
                // submodule is moved by the runner, which knows the rails;
                // the surface never quietly retargets the words. The baseline
                // is no exception: a typed task joins the line under the
                // cursor, and `L` is the way to ask for a new workline.
                let target = opened_on.or_else(|| self.target_line());
                // A sentence that plainly names several commands becomes one
                // row each before any model call. Pictures stay with a single
                // row because they cannot be split between children. A split
                // the splitter *read off the shape* of the draft -- several
                // lines, a list -- is a guess about intent, so the human sees
                // the rows it would make and says yes before a row is placed;
                // a separator they typed themselves is acted on.
                let split = if pictures.is_empty() && !text.trim().is_empty() {
                    pearl_core::split_draft(&text)
                } else {
                    pearl_core::Split {
                        tasks: vec![text.clone()],
                        guessed: false,
                    }
                };
                let readings = matches!(kind, InputKind::Oneshot).then(|| self.oneshot_spec());
                let position = if append {
                    Position::After
                } else {
                    Position::Now
                };
                if split.guessed && split.tasks.len() > 1 {
                    self.pending_split = Some(PendingSplit {
                        kind,
                        line: target,
                        whole: text,
                        tasks: split.tasks,
                        readings,
                        position,
                        repeat: repeat_notice,
                    });
                    self.pick_kind = Pick::Split;
                    self.picker = Some(0);
                    self.notice = None;
                    return;
                }
                let tasks = split.tasks;
                let requests: Vec<Request> = tasks
                    .into_iter()
                    .map(|title| {
                        let mut request = Request::task(title);
                        request.line = target;
                        request.oneshot = readings.clone();
                        request
                    })
                    .collect();
                if requests.len() == 1 {
                    landed =
                        self.place_in_view(verb, requests.into_iter().next().unwrap(), position);
                } else {
                    landed = self.place_tasks_in_view(verb, requests, position);
                }
            }
            InputKind::Steer(id) => {
                let outcome = self.queue.steer(id, text.clone());
                if self.did("steer", outcome).is_none() {
                    let pictures = std::mem::take(&mut pictures);
                    self.keep_aimed_draft(InputKind::Steer(id), id, text, pictures);
                }
            }
            InputKind::Answer(id) => {
                let answerable = self.queue.with_task(id, |node| {
                    node.is_some_and(|n| n.state == NodeState::AwaitingInput)
                });
                if answerable && !pictures.is_empty() {
                    match self.attach_staged(id, &pictures) {
                        Ok(attached) => {
                            if text.trim().is_empty() {
                                text = picture_answer(&attached);
                            }
                            early = attached;
                        }
                        Err(why) => {
                            let pictures = std::mem::take(&mut pictures);
                            let said = "the answer is kept: ⏎ back to it";
                            self.notice = Some(format!("{why} -- {said}"));
                            self.keep_draft_saying(
                                InputKind::Answer(id),
                                opened_on,
                                text,
                                pictures,
                                said,
                            );
                            return;
                        }
                    }
                }
                let outcome = self.queue.answer(id, text.clone());
                if self.did("answer", outcome).is_none() {
                    for image in &early {
                        let _ = self.queue.detach_image(id, &image.label);
                        let _ = std::fs::remove_file(&image.path);
                    }
                    early.clear();
                    let pictures = std::mem::take(&mut pictures);
                    self.keep_aimed_draft(InputKind::Answer(id), id, text, pictures);
                } else {
                    // Only an answer that reached the row consumes the refusal
                    // to ask again about the same question.
                    self.declined.retain(|held| *held != id);
                }
            }
            InputKind::Redirect(id) => {
                let outcome = self.queue.redirect(id, text.clone());
                if self.did("rewrite", outcome).is_none() {
                    let pictures = std::mem::take(&mut pictures);
                    self.keep_aimed_draft(InputKind::Redirect(id), id, text, pictures);
                }
            }
            InputKind::Config => match self.settings.apply(&text) {
                Ok(said) => self.notice = Some(said),
                Err(why) => {
                    self.notice = Some(why);
                    let pictures = std::mem::take(&mut pictures);
                    self.keep_draft(InputKind::Config, text, pictures);
                }
            },
            InputKind::Scope => {
                let word = text.trim();
                if word.is_empty() {
                    self.notice = Some(String::from("scope needs a path"));
                } else {
                    // A path puts it back into discovery; a leading `-` takes
                    // it back out, so the widening has a reverse at the same
                    // keyboard.
                    let outcome = match word.strip_prefix('-') {
                        Some(rest) if rest.trim().is_empty() => {
                            Err(String::from("scope needs a path after -"))
                        }
                        Some(rest) => self.scope.exclude(rest.trim()),
                        None => self.scope.include(word),
                    };
                    match outcome {
                        Ok(said) => self.notice = Some(said),
                        Err(why) => {
                            self.notice = Some(why);
                            let pictures = std::mem::take(&mut pictures);
                            self.keep_draft(InputKind::Scope, text, pictures);
                        }
                    }
                }
            }
            InputKind::Endpoint(row) if text.trim().is_empty() || text.trim() == "-" => {
                self.open_model_stage(row, String::new());
            }
            InputKind::Endpoint(row) => {
                match pearl_settings::catalog::complete_endpoint(text.trim()) {
                    Err(why) => {
                        self.open_picker(Pick::Endpoint(row));
                        self.notice = Some(why);
                    }
                    Ok(done) => match pearl_settings::catalog::protocol_complaint(&done.endpoint) {
                        Some(why) => {
                            self.open_picker(Pick::Endpoint(row));
                            self.notice = Some(why);
                        }
                        None => {
                            let note = done.note;
                            self.open_model_stage(row, done.endpoint);
                            if let Some(note) = note {
                                let asked = self.notice.take().unwrap_or_default();
                                self.notice = Some(format!("{note}; {asked}"));
                            }
                        }
                    },
                }
            }
            InputKind::ModelOf { row, endpoint } => {
                if text.trim().is_empty() {
                    self.notice = Some(String::from("a candidate needs a model id"));
                    return;
                }
                let line = match row {
                    Some(n) => format!("edit {} {} {}", n + 1, dash(&endpoint), text.trim()),
                    None => format!("add {} {}", dash(&endpoint), text.trim()),
                };
                match self.settings.apply(&line) {
                    Ok(said) => {
                        self.notice = Some(match row {
                            None => {
                                let added = self.settings.candidates().len();
                                match self.settings.choose(added) {
                                    Ok(_) => format!("{said}, now in use"),
                                    Err(_) => said,
                                }
                            }
                            Some(_) => said,
                        });
                    }
                    Err(why) => {
                        self.notice = Some(why);
                        let pictures = std::mem::take(&mut pictures);
                        self.keep_draft(InputKind::ModelOf { row, endpoint }, text, pictures);
                    }
                }
            }
        }
        let mut attached = early.len();
        let target = if attached == 0 && !pictures.is_empty() && matches!(self.mode, Mode::Normal) {
            aim.or(landed)
        } else {
            None
        };
        if let Some(id) = target {
            match self.attach_staged(id, &pictures) {
                Ok(images) => attached = images.len(),
                Err(why) => self.note_after(&why),
            }
        }
        if attached > 0 {
            self.note_after(&format!("attached {attached} picture(s) to this row"));
        }
        if let Some(said) = repeat_notice {
            self.note_after(&said);
        }
    }

    /// Put a task where the act says, and look at it. The human named this
    /// task, so it is the one in front of them: the list puts it where the act
    /// says and the cursor goes with it. Leaving the cursor behind meant the
    /// report beside the list described the task before the one just typed.
    pub(super) fn place_in_view(
        &mut self,
        verb: &str,
        request: Request,
        position: Position,
    ) -> Option<NodeId> {
        let outcome = self.queue.place_held(request, position);
        let landed = outcome.as_ref().ok().map(|(id, _)| *id);
        if let Some(id) = landed {
            // The landed row's line becomes the cursor's line and is pinned
            // in every view, so it stays visible without changing the view.
            let _ = self.queue.focus_on(id);
        }
        let waits = landed.is_some_and(|id| {
            self.queue.with_task(id, |node| {
                node.is_some_and(|n| {
                    n.state == NodeState::Paused
                        || (n.state == NodeState::Queued && n.held)
                        || n.state == NodeState::AwaitingInput
                })
            })
        });
        let said = match verb {
            "append" => "added",
            "insert" => "inserted",
            other => other,
        };
        if self.did(verb, outcome).is_some() {
            self.notice = Some(self.landed(said, None, waits));
        }
        landed
    }

    /// Place a typed draft that split into several rows, in the order the
    /// human wrote them. Only the first row carries the act's position; the
    /// rest follow it, so an `append` keeps its order and a `insert` does not
    /// reverse the list. The cursor rests on the first child.
    fn place_tasks_in_view(
        &mut self,
        verb: &str,
        requests: Vec<Request>,
        position: Position,
    ) -> Option<NodeId> {
        let total = requests.len();
        let mut landed = None;
        let mut previous = None;
        let mut failure = None;
        for request in requests {
            let at = previous.map(Position::AfterRow).unwrap_or(position);
            match self.queue.place_held(request, at) {
                Ok((id, _)) => {
                    landed.get_or_insert(id);
                    previous = Some(id);
                }
                Err(why) => {
                    failure = Some(why);
                    break;
                }
            }
        }
        if let Some(id) = landed {
            let _ = self.queue.focus_on(id);
        }
        if let Some(why) = failure {
            let _: Option<()> = self.did(verb, Err(why));
            return landed;
        }
        let waits = landed.is_some_and(|id| {
            self.queue.with_task(id, |node| {
                node.is_some_and(|n| {
                    n.state == NodeState::Paused
                        || (n.state == NodeState::Queued && n.held)
                        || n.state == NodeState::AwaitingInput
                })
            })
        });
        let said = match verb {
            "append" => "added",
            "insert" => "inserted",
            other => other,
        };
        if self.did(verb, Ok(())).is_some() {
            self.notice = Some(if total > 1 {
                format!(
                    "{said} {total} rows{}",
                    if waits { "; ⇥ runs them" } else { "" }
                )
            } else {
                self.landed(said, None, waits)
            });
        }
        landed
    }

    /// How many rows a runner is working in this instant: a row in flight,
    /// and nothing else. A row that stopped on a question, was paused by the
    /// human, or settled is a row no runner is holding: quitting leaves
    /// the queue as it stands, and a row that is not moving is still there to
    /// be started or resumed next time. Only a call in flight would be walked
    /// out on, and that is what the refusal is for.
    /// `q` and `C-c` read this so neither can walk out on a runner that is
    /// working.
    pub(super) fn running_tasks(&self) -> usize {
        self.queue.running_tasks()
    }

    /// Leave now when nothing is in flight; otherwise the first press starts
    /// a graceful stop and the second forces the exit. Nothing else holds the
    /// terminal: the queue lives in its own journal and a fresh launch reads
    /// it back.
    pub(super) fn request_quit(&mut self) {
        if self.stopping {
            self.quit = true;
            return;
        }
        let live = self.queue.running_tasks();
        if live > 0 {
            self.stopping = true;
            self.notice = Some(format!(
                "stopping: {live} {} still running; letting the row settle, press q again to quit now",
                if live == 1 { "task is" } else { "tasks are" }
            ));
            return;
        }
        self.quit = true;
    }
}

/// Drop the blank lines a draft opens with.
///
/// A paste or a stray newline leaves the words a few rows down; the row's
/// folded subject is read from the first line, and a blank first line folds to
/// a bare `…`. Leading blanks are never the request, so they go on commit;
/// the blank lines inside and after the words are the human's own layout and
/// stay. A draft of nothing but blanks stays nothing, the way the queue reads
/// it.
fn drop_leading_blank_lines(text: String) -> String {
    let mut cut = 0;
    for line in text.split_inclusive('\n') {
        if !line.trim().is_empty() {
            break;
        }
        cut += line.len();
    }
    text[cut..].to_string()
}

/// The one-line subject a line row prints: the first line of the first row
/// on the line, trimmed and cut to the same width the picker always used.
fn line_topic(title: &str) -> Option<String> {
    let first = title.lines().next()?.trim();
    if first.is_empty() {
        return None;
    }
    let room = 32;
    let short: String = first.chars().take(room).collect();
    Some(if first.chars().count() > room {
        format!("{short}...")
    } else {
        short
    })
}

/// A process-wide serial for picture scratch names. The row id alone is not
/// enough: the same draft label can be attached to the same row more than
/// once, and the second write must not replace the first picture's file.
static SCRATCH_SERIAL: AtomicU64 = AtomicU64::new(0);

/// The sentence an answer without words sends when it carries pictures. It
/// names the labels the row actually received, not the draft's staged ones.
fn picture_answer(images: &[pearl_image::ImageRef]) -> String {
    let names = images
        .iter()
        .map(|picture| format!("图{} {}", picture.label, picture.name))
        .collect::<Vec<_>>()
        .join(", ");
    format!("here is the picture: {names}")
}

/// Allocate a unique label on the row for each staged picture. The draft's own
/// labels are kept when they are free; a collision moves to the next free
/// number, so a row never carries two `图1`s.
fn unique_picture_labels(
    existing: &[pearl_image::ImageRef],
    staged: &[StagedImage],
) -> Vec<String> {
    let mut used: std::collections::BTreeSet<String> =
        existing.iter().map(|image| image.label.clone()).collect();
    let mut next = used
        .iter()
        .filter_map(|label| label.parse::<u32>().ok())
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let mut labels = Vec::with_capacity(staged.len());
    for picture in staged {
        let desired = picture.reference.label.clone();
        let label = if !used.contains(&desired) {
            desired
        } else {
            while used.contains(&next.to_string()) {
                next = next.saturating_add(1);
            }
            next.to_string()
        };
        if let Ok(number) = label.parse::<u32>() {
            next = next.max(number.saturating_add(1));
        }
        used.insert(label.clone());
        labels.push(label);
    }
    labels
}

/// The words a carried row is opened with: the gap the source answer named,
/// else the source row's own title. It is the free summary -- no round is
/// spent on it, and the human can edit it before `␠`.
fn carried_title(app: &App, id: NodeId) -> String {
    const ROOM: usize = 160;
    let title = app
        .queue
        .with_task(id, |node| node.map(|n| n.title.clone()).unwrap_or_default());
    let said = title;
    let short: String = said.chars().take(ROOM).collect();
    if short.trim().is_empty() {
        String::from("carried by hand")
    } else {
        short
    }
}

/// The fork's starting point as the notice says it: a full commit id becomes
/// its short form after `from`, so pressing `L` answers "where does the new
/// tree start" without opening a log. A base that is a branch name (the
/// baseline fallback) is left as the branch line already said.
fn fork_base_note(base: &str) -> String {
    let is_sha =
        (base.len() == 40 || base.len() == 64) && base.bytes().all(|b| b.is_ascii_hexdigit());
    if is_sha {
        format!(" · from {}", &base[..7])
    } else {
        String::new()
    }
}
