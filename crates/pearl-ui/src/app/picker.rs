//! picker --- the lists, the prompts and the placement of a request.
//!
//! A setting chosen from a list, a draft committed into the queue, and a row
//! put back in a new place: the forms that turn a choice into a queue edit.

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

impl App {
    /// The rows of the model list, each saying whether a key was found. A row
    /// that cannot be paid for is still choosable -- a local endpoint needs no
    /// key -- but it must not look like one that can.
    /// The values the open list offers, in the order the stepping key walks
    /// them. A list that offered a different set from the cycle would make the
    /// two keys disagree about what the setting can be.
    pub fn picker_rows(&self) -> Vec<String> {
        match self.pick_kind {
            Pick::Effort => {
                let refused = self.settings.refused();
                let dialect = self.settings.dialect();
                let mut rows = vec![String::from("auto")];
                for rung in Effort::ladder() {
                    let mut row = rung.as_str().to_string();
                    if refused.contains(rung) {
                        row.push_str("   (this endpoint refused it)");
                    } else if !dialect.says(*rung) {
                        row.push_str("   (this endpoint has no setting for this strength)");
                    }
                    rows.push(row);
                }
                rows
            }
            Pick::Window => Settings::windows()
                .iter()
                .map(|w| format!("{}k", w / 1000))
                .collect(),
            Pick::Lines => {
                let lines = self.queue.lines();
                let target = self.target_line_if_any();
                let (stats, default_line) = self.queue.with_view_rows(|view| {
                    let default = view.default_line();
                    let mut stats: std::collections::HashMap<
                        NodeId,
                        (usize, usize, Option<String>),
                    > = std::collections::HashMap::with_capacity(lines.len());
                    for n in view.nodes() {
                        let Some(owner) = n.line.or(default) else {
                            continue;
                        };
                        let entry = stats.entry(owner).or_insert((0, 0, None));
                        entry.0 += 1;
                        if n.is_settled() {
                            entry.1 += 1;
                        }
                        if entry.2.is_none() {
                            entry.2 = line_topic(&n.title);
                        }
                    }
                    (stats, default)
                });
                // `*` means one thing only in this list: the line new tasks
                // land on. The two view rows, which sit above the line rows
                // in the same card, take `●` for the view in hand so a star
                // never appears twice on one screen for two different facts.
                let mut rows = vec![
                    format!(
                        "{} view: all lines (parallel queues)",
                        if self.line_view == LineView::All {
                            "●"
                        } else {
                            " "
                        }
                    ),
                    format!(
                        "{} view: running lines only",
                        if self.line_view == LineView::Running {
                            "●"
                        } else {
                            " "
                        }
                    ),
                ];
                rows.extend(lines.into_iter().map(|line| {
                    let default = Some(line.id) == default_line;
                    let active = target == Some(line.id);
                    let (rows, settled, topic) = stats
                        .get(&line.id)
                        .map(|(rows, settled, topic)| (*rows, *settled, topic.as_deref()))
                        .unwrap_or((0, 0, None));
                    let topic = topic.unwrap_or("(no rows yet)");
                    let merge = !default && !line.branch.is_empty();
                    // Who owns the workspace, in one word of the same
                    // width: `default` for the launch line, `yours` for a
                    // human-made line, `pearl` for one Pearl cut for
                    // transient work (a fork, an auto line). The human owns
                    // the first two; only those need a hand's mark.
                    let owner = if default {
                        "default"
                    } else if line.owned {
                        "pearl  "
                    } else {
                        "yours  "
                    };
                    format!(
                        "{}{} line:{} · first question: {} · {}/{} row(s){}{}",
                        if active { "* " } else { "  " },
                        owner,
                        line.name,
                        topic,
                        settled,
                        rows,
                        if merge { " · merge: git merge " } else { "" },
                        if merge { line.branch.as_str() } else { "" },
                    )
                }));
                rows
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
        }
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
            Pick::Effort => match self.settings.effort() {
                None => 0,
                Some(now) => Effort::ladder()
                    .iter()
                    .position(|rung| *rung == now)
                    .map(|at| at + 1)
                    .unwrap_or(0),
            },
            Pick::Window => {
                let now = self.settings.window();
                Settings::windows()
                    .iter()
                    .position(|w| *w == now)
                    .unwrap_or(0)
            }
            // The cursor starts on the line new tasks go to whatever the queue
            // view is: `L` leaves the all-lines view behind, and `l` must still
            // open on the line that was just created rather than on the view
            // toggles above it. Which line that is, is target_line()'s --
            // asking it here is what keeps the mark and the cursor agreeing.
            Pick::Lines => {
                let lines = self.queue.lines();
                if lines.is_empty() {
                    return 0;
                }
                let chosen = self.target_line_if_any();
                chosen
                    .and_then(|id| lines.iter().position(|l| l.id == id))
                    .unwrap_or(0)
                    + 2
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
        }
    }

    /// Open the values of one setting, on the value already in force.
    pub(super) fn open_picker(&mut self, kind: Pick) {
        self.pick_kind = kind;
        self.picker = Some(self.picker_start());
        self.notice = None;
    }

    /// Whether the line list's row `row` names a line the human owns -- the
    /// launch line or a branch they brought themselves -- rather than one
    /// Pearl cut for transient work. Such a row is drawn in the surface's
    /// human-line style so the two are told apart at a glance.
    pub fn picker_row_is_human_line(&self, row: usize) -> bool {
        if self.pick_kind != Pick::Lines {
            return false;
        }
        let lines = self.queue.lines();
        lines
            .get(row.saturating_sub(2))
            .is_some_and(|line| !line.owned)
            && row >= 2
    }

    /// How many rows the open list carries, without formatting any of them.
    fn picker_row_count(&self) -> usize {
        match self.pick_kind {
            Pick::Model => self.settings.candidates().len(),
            Pick::Effort => 1 + Effort::ladder().len(),
            Pick::Window => Settings::windows().len(),
            Pick::Lines => 2 + self.queue.line_count(),
            Pick::Endpoint(_) => self.endpoint_choices().len() + 1,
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
        let rows = self.picker_row_count();
        let at = self.picker.unwrap_or(0).min(rows.saturating_sub(1));
        self.picker = Some(at);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        let bare = !ctrl && !alt;
        let ctrl_only = ctrl && !alt;
        let style = self.settings.keys();
        if style == Keys::Emacs && ctrl_only && key.code == KeyCode::Char('g') {
            self.picker = None;
            return;
        }
        let up = (key.code == KeyCode::Up && bare)
            || (style == Keys::Vim && key.code == KeyCode::Char('k') && bare)
            || (style == Keys::Emacs && key.code == KeyCode::Char('p') && ctrl_only);
        let down = (key.code == KeyCode::Down && bare)
            || (style == Keys::Vim && key.code == KeyCode::Char('j') && bare)
            || (style == Keys::Emacs && key.code == KeyCode::Char('n') && ctrl_only);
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
                self.picker = None;
                // The cursor names the line to fork, the way `m` already does:
                // pointing at `tokenizer` and pressing `L` must not silently
                // fork whatever line the queue was aimed at. The two view
                // toggles above the lines carry no line, so there the queue's
                // own target answers.
                let pointed = at
                    .checked_sub(2)
                    .and_then(|index| self.queue.lines().into_iter().nth(index))
                    .map(|line| line.id);
                self.create_line_from(pointed);
            }
            KeyCode::Char('a') if bare && self.pick_kind == Pick::Lines => {
                self.switch_line_view(LineView::All);
                self.picker = None;
                self.notice = Some(String::from("queue view: all lines"));
            }
            KeyCode::Char('r') if bare && self.pick_kind == Pick::Lines => {
                self.switch_line_view(LineView::Running);
                self.picker = None;
                self.notice = Some(String::from("queue view: running lines"));
            }
            KeyCode::Esc | KeyCode::Char('q') if bare => self.picker = None,
            KeyCode::Char('M') if bare && self.pick_kind == Pick::Model => self.picker = None,
            KeyCode::Char('E') if bare && self.pick_kind == Pick::Effort => self.picker = None,
            KeyCode::Char('W') if bare && self.pick_kind == Pick::Window => self.picker = None,
            _ => {}
        }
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
            Pick::Effort => {
                let word = match at {
                    0 => "auto",
                    n => Effort::ladder()
                        .get(n - 1)
                        .map(|rung| rung.as_str())
                        .unwrap_or("auto"),
                };
                self.settings.apply(&format!("effort {word}"))
            }
            Pick::Window => {
                let size = Settings::windows().get(at).copied().unwrap_or(0);
                self.settings.apply(&format!("window {size}"))
            }
            Pick::Lines => {
                if at < 2 {
                    self.switch_line_view(if at == 0 {
                        LineView::All
                    } else {
                        LineView::Running
                    });
                    self.notice = Some(format!("queue view: {}", self.line_view.as_str()));
                } else if let Some(line) = self.queue.lines().into_iter().nth(at - 2) {
                    let first = self.queue.first_shown_in(RowsShown::Line(line.id));
                    self.active_line = Some(line.id);
                    self.explicit_line = Some(line.id);
                    if let Some(first) = first {
                        self.line_view = LineView::Auto;
                        self.auto_placed = None;
                        let _ = self.queue.focus_on(first);
                    } else {
                        // The chosen line is empty, so the old row stays
                        // under the cursor. Auto would keep expanding that
                        // row's line and the newly chosen line would vanish
                        // from the grouped list; show every line so the
                        // target is on screen. Suppress the old row's line
                        // so target_line() falls to the chosen one.
                        self.line_view = LineView::All;
                        self.auto_placed = self.queue.focus();
                    }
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
        };
        if let Err(why) = said {
            self.notice = Some(why);
        }
        self.picker = None;
    }

    /// `C`: put the cursor on the newest carried row, and expand its line so it
    /// is on screen at all. Auto expands the focused row's line, so focusing
    /// the carrier is what brings its line into view; the line view falls back
    /// to Auto when a running-only view would hide it.
    pub(super) fn jump_to_latest_carrier(&mut self) {
        self.notice = None;
        let Some(id) = self.queue.latest_carrier() else {
            self.notice = Some(String::from("carry: no carried row waits"));
            return;
        };
        let line = self.queue.line_of(id);
        let name = self
            .queue
            .line_of(id)
            .and_then(|line| self.queue.line(line))
            .map(|line| line.name)
            .unwrap_or_default();
        if self.line_view == LineView::Running {
            self.line_view = LineView::Auto;
        }
        self.active_line = line.or(self.active_line);
        self.auto_placed = None;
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
        let Some(line) = at
            .checked_sub(2)
            .and_then(|index| self.queue.lines().into_iter().nth(index))
        else {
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
            Ok(_) => {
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
        let Some(line) = at
            .checked_sub(2)
            .and_then(|index| self.queue.lines().into_iter().nth(index))
        else {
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
            // The human pointed at the line the row is already on; that is an
            // explicit choice too, so do not let an earlier automatic placement
            // keep hiding the row's line from `target_line`.
            self.auto_placed = None;
            self.notice = Some(format!(
                "line: focused row is already on line {}",
                line.name
            ));
            return;
        }
        match self.queue.assign_line(id, line.id) {
            Ok(()) => {
                // Membership was chosen by hand, so the focused row's line now
                // answers for new tasks instead of an earlier automatic target.
                self.auto_placed = None;
                self.notice = Some(format!(
                    "moved focused row to line {} (queue only; git commits stay on the old branch)",
                    line.name
                ));
                self.picker = None;
                if self.line_view == LineView::Running
                    && self.queue.focus_in(RowsShown::Running).is_none()
                {
                    self.line_view = LineView::Auto;
                }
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

    pub(super) fn prompt(&mut self, kind: InputKind) {
        if matches!(self.mode, Mode::Input(_)) {
            self.notice = Some(String::from(
                "a draft is open: Tab back to it, or ␛ to drop it",
            ));
            return;
        }
        let buffer = match &kind {
            InputKind::Redirect(id) => self.queue.with_task(*id, |node| {
                node.map(|n| n.title.clone()).unwrap_or_default()
            }),
            _ => String::new(),
        };
        self.mode = Mode::Input(Input::new(kind, buffer));
        self.recenter = None;
    }

    /// Hold a refused sentence -- as a task of its own, if the row has settled.
    ///
    /// A row that finishes while the words are being typed is the one refusal
    /// with no useful second try: the aim cannot come back, and typing the
    /// sentence again is the human paying for a race they did not run. The
    /// words were worth saying, so they become a task a `Tab` and an `Enter`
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
        if !settled {
            self.keep_draft(kind, text, pictures);
            return;
        }
        let said = match (text.trim().is_empty(), pictures.is_empty()) {
            (true, false) => "the pictures are kept as a new task: Tab back, Enter adds it",
            (false, true) => "the words are kept as a new task: Tab back, Enter adds it",
            (false, false) => {
                "the words and pictures are kept as a new task: Tab back, Enter adds it"
            }
            (true, true) => "the draft is kept as a new task: Tab back, Enter adds it",
        };
        self.keep_draft_saying(InputKind::Append, text, pictures, said);
    }

    /// Put words back on the line, put down, after the queue refused them.
    ///
    /// A refusal that eats the sentence makes the human type it twice to learn
    /// something once; kept, the words are there for a retry or a different
    /// task, and `Esc` still lets them go.
    pub(super) fn keep_draft(&mut self, kind: InputKind, text: String, pictures: Vec<StagedImage>) {
        let said = match (text.trim().is_empty(), pictures.is_empty()) {
            (true, _) => "the pictures are kept: Tab back to them",
            (false, true) => "the words are kept: Tab back to them",
            (false, false) => "the words and pictures are kept: Tab back to them",
        };
        self.keep_draft_saying(kind, text, pictures, said);
    }

    pub(super) fn keep_draft_saying(
        &mut self,
        kind: InputKind,
        text: String,
        pictures: Vec<StagedImage>,
        said: &str,
    ) {
        if text.trim().is_empty() && pictures.is_empty() {
            return;
        }
        let mut input = Input::new(kind, text);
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

    /// Switch the queue's line view while keeping the cursor on the line it
    /// was on. Only when that line has no row in the new view (a running-only
    /// view when its line is idle) does the cursor move, to the first row the
    /// new view shows. A view with no shown rows leaves the cursor where it
    /// was, so switching back restores it.
    fn switch_line_view(&mut self, view: LineView) {
        self.line_view = view;
        let scope = self.focus_scope();
        if self.queue.focus_in(scope).is_some() {
            return;
        }
        if let Some(first) = self.queue.first_shown_in(scope) {
            let _ = self.queue.focus_on(first);
            self.auto_placed = None;
        }
    }

    /// One-key `L`: fork a numbered sibling from the active/focused line and
    /// open the add draft on it. Naming, branch and lazy worktree are all
    /// rule-generated.
    pub(super) fn create_line(&mut self) {
        self.create_line_from(None);
    }

    /// The same fork with the line named by the caller, so a line picked in
    /// the list is the one forked. `None` falls back to the queue's target.
    fn create_line_from(&mut self, base: Option<NodeId>) {
        let base = base.or_else(|| self.target_line_if_any());
        let Some(target) = base.and_then(|id| self.queue.line(id)) else {
            self.notice = Some(String::from("line: nothing to fork yet"));
            return;
        };
        let (id, name, branch) = self.fork_line(&target);
        self.active_line = Some(id);
        self.explicit_line = Some(id);
        // The cursor is still on the row the fork came from, and that row's
        // line would otherwise hand itself down as the target of the next `a`
        // -- the human just asked for a new line, so the new line answers.
        self.auto_placed = self.focused();
        // Aiming at a line that has no rows yet: Auto would keep expanding the
        // focused row's line and the new line would exist nowhere on screen
        // until the first task landed in it. Show every line instead, so the
        // empty target is the thing the human already sees when `a` fires.
        self.line_view = LineView::All;
        self.flash.flash(format!("line:{id}"));
        self.notice = Some(format!(
            "created line:{name} · branch ⎇ {branch} · wt pending (first run) · write the task, ⏎ adds it"
        ));
        // A line with no rows is a line nothing can be done with yet, so the
        // caret goes where the task is written: `L`, the words, `⏎`. A draft
        // already open owns the keys -- the line is still made and said, and
        // the caret stays where the human left it.
        if matches!(self.mode, Mode::Input(_)) {
            self.note_after("a draft is open: Tab back to it, or ␛ to drop it");
        } else {
            self.prompt(InputKind::Append);
        }
    }

    fn fork_line(&mut self, target: &pearl_core::Line) -> (NodeId, String, String) {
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
        let branch = self.unique_branch(&format!("pearl/{}", self.auto_slug(&name)), &lines);
        let repo = if target.repo.is_empty() {
            self.line_repos
                .first()
                .map(|(_, p)| p.to_string_lossy().to_string())
                .unwrap_or_default()
        } else {
            target.repo.clone()
        };
        let mut line = pearl_core::Line::new(&name, repo, "", &branch, &target.base, false).owned();
        // A sibling of a submodule line works in the same submodule repository,
        // so it is a submodule line too and is never reclaimed.
        line.submodule = target.submodule;
        let id = self.queue.add_line(line);
        (id, name, branch)
    }

    /// Submodules the task text names, by declared name or path under the
    /// superproject. The superproject itself is never returned.
    fn submodule_hits(&self, text: &str) -> Vec<(String, String)> {
        pearl_git::worktree::named_submodules(&self.line_repos, text)
            .into_iter()
            .filter_map(|at| self.line_repos.get(at))
            .map(|(name, path)| (name.clone(), path.to_string_lossy().to_string()))
            .collect()
    }

    /// Put one submodule-targeted task on that submodule's own line, unless
    /// the target line already is that repository.
    fn route_submodule(&mut self, hit: &(String, String)) -> Option<(NodeId, String)> {
        let (name, repo) = hit;
        let target_repo = self
            .target_line_if_any()
            .and_then(|id| self.queue.line(id))
            .map(|line| line.repo)
            .unwrap_or_default();
        if pearl_core::same_repo(&target_repo, repo) {
            return None;
        }
        let (id, branch, created) = self.queue.ensure_pending_line(name, repo);
        if created {
            Some((id, format!("auto line:{name} · branch ⎇ {branch}")))
        } else {
            Some((id, format!("auto line:{name}")))
        }
    }

    /// A busy inherited line forks a numbered sibling; the line the human
    /// chose by hand is respected (its tasks join it running or not) and a
    /// task naming a submodule is routed by `route_submodule` instead.
    fn auto_line_for(&mut self, text: &str) -> Option<(NodeId, String)> {
        // A task with no words is refused by the queue; do not leave a
        // freshly forked line behind for a row that never lands.
        if text.trim().is_empty() || self.settings.flow() == pearl_settings::Flow::Cautious {
            return None;
        }
        let target = self
            .target_line_if_any()
            .and_then(|id| self.queue.line(id))?;
        let busy = self.queue.line_has_running(target.id);
        // Only the hand-chosen line is spared: walking the cursor onto any
        // other running line forks again, so choosing one line with `L` or `l`
        // cannot turn the busy-line rule off for every line in the session.
        if !busy || self.explicit_line == Some(target.id) {
            return None;
        }
        let (id, name, _) = self.fork_line(&target);
        Some((
            id,
            format!("line:{} is running: forked line:{name}", target.name),
        ))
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
        // Take the staged bytes instead of cloning them: a draft may hold
        // megabytes of pictures and a commit should move them, not copy them.
        let mut pictures = std::mem::take(&mut input.pictures);
        let mut text = input.draft.into_text();
        let mut early: Vec<pearl_image::ImageRef> = Vec::new();
        let mut landed: Option<NodeId> = None;
        match kind {
            InputKind::Append | InputKind::InsertNow => {
                let append = matches!(kind, InputKind::Append);
                if text.trim().is_empty() && !pictures.is_empty() {
                    let verb = if append { "append" } else { "insert" };
                    self.notice = Some(format!(
                        "{verb}: a new task needs words -- the pictures are kept: Tab back to them"
                    ));
                    self.keep_draft_saying(
                        kind,
                        text,
                        pictures,
                        "the pictures are kept: Tab back to them",
                    );
                    return;
                }
                let hits = self.submodule_hits(&text);
                if hits.len() >= 2 {
                    let names: Vec<String> = hits.iter().map(|(name, _)| name.clone()).collect();
                    let lines: Vec<String> = hits
                        .iter()
                        .map(|(name, repo)| {
                            let (_, branch, _) = self.queue.ensure_pending_line(name, repo);
                            format!("line:{name} ⎇ {branch}")
                        })
                        .collect();
                    let kind = if append {
                        InputKind::Append
                    } else {
                        InputKind::InsertNow
                    };
                    let mut kept = Input::new(kind, text);
                    kept.pictures = pictures;
                    self.mode = Mode::Input(kept);
                    self.notice = Some(format!(
                        "task names submodules {}: one row runs on one line; split it into one row per submodule ({})",
                        names.join(", "),
                        lines.join(", ")
                    ));
                    return;
                }
                let auto = if hits.len() == 1 {
                    self.route_submodule(&hits[0])
                } else {
                    self.auto_line_for(&text)
                };
                let mut request = Request::task(text);
                request.line = auto
                    .as_ref()
                    .map(|(id, _)| *id)
                    .or_else(|| self.target_line());
                let was_auto = auto.is_some();
                landed = self.place_in_view(
                    if append { "append" } else { "insert" },
                    request,
                    if append {
                        Position::After
                    } else {
                        Position::Now
                    },
                );
                self.auto_placed = if was_auto { self.focused() } else { None };
                if let Some((_, said)) = auto
                    && let Some(note) = self.notice.take()
                {
                    self.notice = Some(format!("{note} · {said}"));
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
                            let said = "the answer is kept: Tab back to it";
                            self.notice = Some(format!("{why} -- {said}"));
                            self.keep_draft_saying(InputKind::Answer(id), text, pictures, said);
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
                if text.trim().is_empty() {
                    self.notice = Some(String::from("scope needs a path"));
                } else {
                    match self.scope.include(text.trim()) {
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
            let _ = self.queue.focus_on(id);
            if self.line_view == LineView::Running
                && self.queue.focus_in(RowsShown::Running).is_none()
            {
                // The row landed on an idle line. Keeping the running-only
                // view would make the task the human just typed vanish, so
                // fall back to Auto, which expands the line it landed on.
                self.line_view = LineView::Auto;
            }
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
    let (title, answer) = app.queue.with_task(id, |node| {
        node.map(|n| (n.title.clone(), n.result.clone()))
            .unwrap_or_default()
    });
    let gap = answer
        .as_deref()
        .map(|text| pearl_core::next::split(text).1.left)
        .map(|left| pearl_core::one_line(&left))
        .unwrap_or_default();
    let said = if gap.is_empty() { title } else { gap };
    let short: String = said.chars().take(ROOM).collect();
    if short.trim().is_empty() {
        String::from("carried by hand")
    } else {
        short
    }
}
