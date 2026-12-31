//! keys --- how a key, a paste or a click moves the surface.
//!
//! Every path from an input event to a queue edit, a mode change or a draft
//! edit is here. The handlers are pure: they mutate the queue and the mode
//! and need no terminal, so the stories drive them with synthetic keys.

use super::*;

impl App {
    /// Handle one key. Pure: mutates state, returns nothing, needs no terminal.
    /// What this run pressed, as one line of JSON.
    pub fn usage_json(&self) -> String {
        serde_json::to_string(&self.usage).unwrap_or_else(|_| String::from("{}"))
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        self.answer_key(key);
        self.settle_page();
    }

    /// The key itself. Every path out of it -- a motion, a take, a quit --
    /// ends at `handle_key`, which is where the page learns whether the
    /// task under it is still the same task.
    pub(super) fn answer_key(&mut self, key: KeyEvent) {
        // A placement belongs to the key that asked for it. Taking it here,
        // before any branch can consume the key, is what makes "any other key
        // returns the view to following the caret" true for the host verbs
        // and the early paths too -- a draft that ends or is put down cannot
        // hand its placement to the next one.
        let recenter = self.recenter.take();
        let mut key = spelled(key);
        let typing = matches!(&self.mode, Mode::Input(input) if input.focused);
        if !typing {
            key = super::ime(key);
        }
        // A fast wheel or a drag can split a mouse escape mid-sequence and
        // leave its tail (`M`, `m`, `d`, `?`, `;`) to be read as a key. Within
        // one breath of a mouse event, a bare letter is that tail and not a
        // keypress, so it changes nothing and is not counted -- and that holds
        // in a focused draft, where a release's own `m` would otherwise be
        // typed into the words being selected.
        if self.mouse_leftover(&key) {
            self.abandon_chord();
            return;
        }
        if !typing {
            let counted = named(key);
            *self.usage.entry(counted).or_insert(0) += 1;
        }
        let plain_copy = matches!(&self.mode, Mode::Input(input) if input.focused)
            && self.settings.keys() == Keys::Plain;
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && !meta(key.modifiers)
            && key.code == KeyCode::Char('c')
            && !plain_copy
        {
            self.abandon_chord();
            self.back_out();
            return;
        }
        if self.picker.is_some() && !matches!(&self.mode, Mode::Input(input) if input.focused) {
            self.abandon_chord();
            self.handle_picker_key(key);
            return;
        }
        if self.help {
            self.abandon_chord();
            if !self.scroll_help(key) {
                self.help = false;
                self.help_at = 0;
                self.help_total.set(0);
            }
            return;
        }
        if self.telemetry {
            self.abandon_chord();
            if !self.scroll_telemetry(key) {
                self.telemetry = false;
                self.telemetry_at = 0;
            }
            return;
        }
        if self.files_open.is_some() {
            self.abandon_chord();
            if key.code == KeyCode::Char('y') && key.modifiers.is_empty() {
                if let Some(id) = self.files_open {
                    let text = self.files_copy_text(id);
                    self.pending_copy = Some(text);
                }
                return;
            }
            if !self.scroll_files(key) {
                self.close_files();
            }
            return;
        }
        if self.read {
            self.abandon_chord();
            if key.code == KeyCode::Char('y') && key.modifiers.is_empty() {
                let doc = match &self.read_text {
                    Some(text) => text.clone(),
                    None => self.request_text(),
                };
                self.pending_copy = Some(doc);
                return;
            }
            if !self.scroll_read(key) {
                self.read = false;
                self.read_at = 0;
                self.read_total.set(0);
                self.read_text = None;
                self.read_title = None;
            }
            return;
        }
        // A put-down draft leaves the keys on the queue, so help and
        // telemetry open over it just as they do with no draft at all.
        let queue_keys = !matches!(&self.mode, Mode::Input(input) if input.focused);
        if key.code == KeyCode::Char('?')
            && !key.modifiers.contains(KeyModifiers::CONTROL)
            && !meta(key.modifiers)
            && queue_keys
        {
            self.abandon_chord();
            self.help = true;
            self.help_at = 0;
            self.help_total.set(0);
            return;
        }
        if key.code == KeyCode::Char('d')
            && !key.modifiers.contains(KeyModifiers::CONTROL)
            && !meta(key.modifiers)
            && queue_keys
        {
            self.abandon_chord();
            self.telemetry = true;
            self.telemetry_at = 0;
            return;
        }
        if self.picture_picker {
            if key.code == KeyCode::Esc && key.modifiers.is_empty() {
                self.abandon_chord();
                self.picture_picker = false;
                self.notice = Some(String::from("kept every picture on this draft"));
                return;
            }
            if let KeyCode::Char(digit) = key.code
                && key.modifiers.is_empty()
                && digit.is_ascii_digit()
            {
                self.abandon_chord();
                self.take_numbered_picture(digit.to_digit(10).unwrap_or(0) as usize);
                return;
            }
            // Any other key closes the choose-one list before it acts, so a
            // move chord or a paste cannot leave the list armed to eat a later
            // digit the human meant for the draft.
            self.close_picture_picker();
            self.abandon_chord();
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && key.modifiers.contains(KeyModifiers::ALT)
            && key.code == KeyCode::Char('i')
        {
            self.abandon_chord();
            self.paste_picture();
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && key.modifiers.contains(KeyModifiers::ALT)
            && key.code == KeyCode::Char('k')
        {
            self.abandon_chord();
            let count = match &self.mode {
                Mode::Input(input) if input.focused => input.pictures.len(),
                _ => 0,
            };
            if count > 2 {
                self.picture_picker = true;
                self.notice = Some(format!("which picture should go? choose 1..{count}"));
            } else {
                self.picture_picker = false;
                self.drop_picture();
            }
            return;
        }
        match &mut self.mode {
            Mode::Input(input) if input.focused => {
                self.abandon_chord();
                self.handle_input_key(key, recenter);
            }
            _ => self.handle_normal_key(key),
        }
    }

    /// Remember when the last mouse event arrived, so a bare letter arriving
    /// in the same breath can be told apart from a key the human pressed.
    fn note_mouse(&self) {
        self.last_mouse.set(Some(std::time::Instant::now()));
    }

    /// How long after a mouse event a bare letter still counts as a piece of
    /// the mouse sequence that carried it. One wheel notch and the escape it
    /// is written as arrive far closer to each other than two taps of a hand.
    const MOUSE_TAIL_MS: u128 = 150;

    /// Whether `key` is the leftover tail of a mouse escape sequence: a bare
    /// character from the letters the sequence ends in or the actions that
    /// would open a view or change a setting, arriving right after a mouse
    /// event. A key with Control or Alt, or one the human typed at an ordinary
    /// pace, is never one.
    fn mouse_leftover(&self, key: &KeyEvent) -> bool {
        if key.modifiers.contains(KeyModifiers::CONTROL) || meta(key.modifiers) {
            return false;
        }
        let Some(at) = self.last_mouse.get() else {
            return false;
        };
        if at.elapsed().as_millis() > Self::MOUSE_TAIL_MS {
            return false;
        }
        matches!(key.code, KeyCode::Char('M' | 'm' | 'd' | '?' | ';'))
    }

    /// A half-typed chord belongs to the key that completes it, and to no
    /// other. Every early key path -- an overlay, a picker, a paste, a picture
    /// action, a prompt -- consumes the key without reaching `handle_motion`,
    /// so it must take the chord down with it or the next `g` or `2` would
    /// finish a chord the human already moved on from.
    fn abandon_chord(&mut self) {
        self.pending_g = None;
        self.chord_x = false;
    }

    /// Motion, in the keyboard the human chose. Returns true when the key was
    /// a motion, so the product's own letters are only reached afterwards.
    pub(super) fn handle_motion(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        let style = self.settings.keys();
        let plain = matches!(style, Keys::Plain);
        let bare = !ctrl && !alt;
        let alt_only = alt && !ctrl;
        let ctrl_only = ctrl && !alt;
        let ctrl_alt = ctrl && alt;
        let chords = self.support == pearl_terminal::Support::Full && self.keys_capable;

        // A half-typed chord owns only the key that completes it. Any other
        // key cancels it before the ordinary motion and action matching, so a
        // stray press cannot leave `g` or `C-x` armed for a later key.
        if style != Keys::Vim {
            self.pending_g = None;
        } else if self.pending_g.is_some() {
            let wanted = self.pending_g.take();
            if key.code == KeyCode::Char('g') && !ctrl && wanted == Some(alt) {
                self.pending_g = None;
                if alt {
                    self.report_oldest();
                } else {
                    self.queue_line(isize::MIN / 2);
                }
                return true;
            }
        }
        if style != Keys::Emacs {
            self.chord_x = false;
        } else if self.chord_x {
            self.chord_x = false;
            match key.code {
                KeyCode::Char('1') if bare => return self.take_layout(Panes::Queue),
                KeyCode::Char('2') if bare => return self.take_layout(Panes::Report),
                KeyCode::Char('3') if bare => return self.take_layout(Panes::Split),
                // `C-g` cancels a pending chord instead of running its own
                // action, the way Emacs's keyboard-quit does.
                KeyCode::Char('g') if ctrl_only => return true,
                // A prefix owns its completion: an unbound `C-x` sequence is
                // swallowed rather than falling through to the product key.
                _ => return true,
            }
        }

        // A letter wearing Ctrl or Alt is the chord the enhanced encoding
        // makes distinct; on a plain terminal it folds into another key.
        if !chords
            && (ctrl || alt)
            && matches!(key.code, KeyCode::Char(c) if c.is_ascii_alphabetic())
        {
            return false;
        }
        let qpage = self.queue_page.get() as isize;
        let rpage = self.report_page.get() as isize;
        match key.code {
            KeyCode::Char('1') if bare => return self.take_layout(Panes::Queue),
            KeyCode::Char('2') if bare => return self.take_layout(Panes::Report),
            KeyCode::Char('3') if bare => return self.take_layout(Panes::Split),
            KeyCode::Down if bare => return self.queue_line(1),
            KeyCode::Up if bare => return self.queue_line(-1),
            KeyCode::Down if alt_only => return self.report_line(1),
            KeyCode::Up if alt_only => return self.report_line(-1),
            KeyCode::PageDown if bare && plain => return self.queue_line(qpage),
            KeyCode::PageUp if bare && plain => return self.queue_line(-qpage),
            KeyCode::PageDown if alt_only && plain => return self.report_line(rpage),
            KeyCode::PageUp if alt_only && plain => return self.report_line(-rpage),
            KeyCode::End if alt_only && plain => {
                self.report_end();
                return true;
            }
            KeyCode::Home if alt_only && plain => {
                self.report_oldest();
                return true;
            }
            KeyCode::Home if bare && plain => return self.queue_line(isize::MIN / 2),
            KeyCode::End if bare && plain => return self.queue_line(isize::MAX / 2),
            _ => {}
        }
        match style {
            Keys::Plain => match key.code {
                KeyCode::Char(']') if bare => return self.jump_running(true),
                KeyCode::Char('[') if bare => return self.jump_running(false),
                _ => false,
            },
            Keys::Vim => match key.code {
                KeyCode::Char('j') if bare => return self.queue_line(1),
                KeyCode::Char('k') if bare => return self.queue_line(-1),
                KeyCode::Char(']') if bare => return self.jump_running(true),
                KeyCode::Char('[') if bare => return self.jump_running(false),
                KeyCode::Char('J') if bare => return self.queue_line(qpage),
                KeyCode::Char('K') if bare => return self.queue_line(-qpage),
                KeyCode::Char('j') if alt_only => return self.report_line(1),
                KeyCode::Char('k') if alt_only => return self.report_line(-1),
                KeyCode::Char('J') if alt_only => return self.report_line(rpage),
                KeyCode::Char('K') if alt_only => return self.report_line(-rpage),
                KeyCode::Char('G') if alt_only => {
                    self.report_end();
                    return true;
                }
                KeyCode::Char('d') if ctrl_only => return self.queue_line(qpage / 2),
                KeyCode::Char('u') if ctrl_only => return self.queue_line(-qpage / 2),
                KeyCode::Char('f') if bare => return self.queue_line(qpage),
                KeyCode::Char('b') if bare => return self.queue_line(-qpage),
                KeyCode::Char('d') if ctrl_alt => return self.report_line(rpage / 2),
                KeyCode::Char('u') if ctrl_alt => return self.report_line(-rpage / 2),
                KeyCode::Char('f') if alt_only => return self.report_line(rpage),
                KeyCode::Char('b') if alt_only => return self.report_line(-rpage),
                KeyCode::Char('G') if bare => return self.queue_line(isize::MAX / 2),
                KeyCode::Char('g') if !ctrl => {
                    self.pending_g = Some(alt);
                    return true;
                }
                _ => false,
            },
            Keys::Emacs => match key.code {
                KeyCode::Char('n') if ctrl_only => return self.queue_line(1),
                KeyCode::Char('p') if ctrl_only => return self.queue_line(-1),
                KeyCode::Char('v') if ctrl_only => return self.queue_line(qpage),
                KeyCode::Char('v') if alt_only => return self.queue_line(-qpage),
                KeyCode::Char('v') if ctrl_alt => return self.report_line(rpage),
                KeyCode::Char('V') if ctrl_alt => return self.report_line(-rpage),
                KeyCode::Char('P') if alt_only && !self.keys_capable => {
                    return self.report_line(-rpage);
                }
                KeyCode::Char('n') if alt_only => return self.report_line(1),
                KeyCode::Char('p') if alt_only => return self.report_line(-1),
                KeyCode::Char('/') if alt_only => return self.queue_line(isize::MIN / 2),
                KeyCode::Char('\\') if alt_only => return self.queue_line(isize::MAX / 2),
                // Emacs's own paragraph motion, beside `M-/` and `M-\` that
                // already reach the list's ends.
                KeyCode::Char('}') if alt_only => return self.jump_running(true),
                KeyCode::Char('{') if alt_only => return self.jump_running(false),
                KeyCode::Char('<') if ctrl_alt => {
                    self.report_oldest();
                    return true;
                }
                KeyCode::Char('>') if ctrl_alt => {
                    self.report_end();
                    return true;
                }
                KeyCode::Char('<') if alt_only => {
                    self.report_oldest();
                    return true;
                }
                KeyCode::Char('>') if alt_only => {
                    self.report_end();
                    return true;
                }
                KeyCode::Char('l') if ctrl_only => {
                    self.report_end();
                    return true;
                }
                KeyCode::Char('g') if ctrl_only => {
                    self.notice = None;
                    return true;
                }
                KeyCode::Char('x') if ctrl_only => {
                    self.chord_x = true;
                    return true;
                }
                _ => false,
            },
        }
    }

    pub(super) fn take_layout(&mut self, panes: Panes) -> bool {
        self.set_panes(panes);
        true
    }

    /// Move the queue's cursor. The window follows the cursor, so a page
    /// carries it along and it can never end up outside what is on screen.
    ///
    /// The report resumes following the newest line of whatever the cursor
    /// lands on (M23), and `settle_page` is what decides whether it landed
    /// anywhere: a key that had nowhere to go is not a request for another
    /// task's report.
    pub(super) fn queue_line(&mut self, lines: isize) -> bool {
        self.move_focus(lines);
        true
    }

    /// Move the report. Negative goes back in history, positive comes forward
    /// toward the newest line; at the newest there is nothing further forward.
    pub(super) fn report_line(&mut self, lines: isize) -> bool {
        self.scroll_report(lines);
        true
    }

    /// Route a wheel event to the window under the pointer.
    ///
    /// A cell means nothing without a layout to read it against: the view
    /// leaves both pane rectangles where it drew them, and a wheel is sent to
    /// the one holding the pointer. In a single-pane surface there is no
    /// choice to make -- the whole body is that pane, whatever row the pointer
    /// is on. Buttons other than the wheel are not actions on the surface: a
    /// click is never a stand-in for a key (there is no click-to-focus).
    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> bool {
        self.note_mouse();
        let lines = match mouse.kind {
            MouseEventKind::ScrollDown => 1,
            MouseEventKind::ScrollUp => -1,
            _ => return false,
        };
        if self.help || self.read || self.telemetry || self.picker.is_some() {
            return false;
        }
        if self.picture_picker {
            self.close_picture_picker();
        }
        // A wheel moves the list out from under a half-typed chord. Leaving
        // `g` armed would let the next `g` complete a jump the human never
        // asked for, just as an unrelated key would.
        self.abandon_chord();
        let contains = |rect: Rect| {
            mouse.column >= rect.x
                && mouse.column < rect.x.saturating_add(rect.width)
                && mouse.row >= rect.y
                && mouse.row < rect.y.saturating_add(rect.height)
        };
        match self.panes {
            Panes::Queue => self.queue_line(lines),
            Panes::Report => self.report_line(lines),
            Panes::Split => {
                if contains(self.queue_rect.get()) {
                    self.queue_line(lines)
                } else if contains(self.report_rect.get()) {
                    self.report_line(lines)
                } else {
                    false
                }
            }
        }
    }

    /// `c` on a finished row: take it off the list. The work is in git.
    pub(super) fn drop_settled(&mut self, id: NodeId) {
        let title = self.title_of(id);
        let outcome = self.queue.withdraw(id);
        if self.did("drop", outcome).is_some() {
            self.notice = Some(format!("dropped \"{title}\""));
        }
    }

    /// Close the choose-one picture list when another action takes over, and
    /// take its prompt down with it: a notice still asking which picture to
    /// remove would otherwise sit over a draft the human has gone back to
    /// typing in.
    fn close_picture_picker(&mut self) {
        let open = self.picture_picker;
        self.picture_picker = false;
        if open
            && self.notice.as_deref().is_some_and(|notice| {
                notice.starts_with("which picture should go?")
                    || (notice.starts_with("no picture ") && notice.contains("choose 1.."))
            })
        {
            self.notice = None;
        }
    }

    pub(super) fn handle_normal_key(&mut self, key: KeyEvent) {
        self.notice = None;
        if self.handle_motion(key) {
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        if ctrl || alt {
            return;
        }
        match key.code {
            KeyCode::Char('q') => {
                self.request_quit();
            }
            KeyCode::Char('X') => {
                self.notice = Some(String::from(
                    "scope: name a path to put into discovery, or -path to take it back",
                ));
                self.prompt(InputKind::Scope);
            }
            KeyCode::Char('S') => self.save_requested = true,
            KeyCode::Char('B') => {
                let house = self
                    .balance_house
                    .clone()
                    .unwrap_or_else(|| self.settings.endpoint());
                let house = pearl_settings::catalog::house_of(&house).unwrap_or(house);
                if pearl_balance::supports(&house) {
                    if self.balance_signal.is_some() {
                        self.request_balance(now_millis());
                        self.notice = Some(String::from("balance: asking again"));
                    }
                } else {
                    self.notice = Some(String::from("balance: this house publishes none"));
                }
            }
            KeyCode::Char('m') => {
                self.settings.cycle_model();
                self.flash.flash("model");
            }
            KeyCode::Char('M') => self.open_picker(Pick::Model),
            KeyCode::Char('T') => self.toggle_thinking(),
            KeyCode::Char('N') => {
                self.flash.flash("lanes");
                self.settings.cycle_lanes();
                self.notice = Some(format!(
                    "lanes {}: at most {} line(s) in flight; `: lanes <n>` takes 1 to {}",
                    self.settings.lanes(),
                    self.settings.lanes(),
                    pearl_settings::MAX_LANES
                ));
            }
            KeyCode::Char('\\') => {
                self.flash.flash("keys");
                self.settings.cycle_keys();
                self.pending_g = None;
                self.chord_x = false;
            }
            KeyCode::Char(':') => self.prompt(InputKind::Config),
            KeyCode::Tab => self.cycle_line_view(),
            KeyCode::Enter => {
                if let Mode::Input(input) = &mut self.mode {
                    input.focused = true;
                    self.notice = None;
                }
            }
            KeyCode::Char('y') => self.yank_document("copy"),
            KeyCode::Esc => {
                if matches!(self.mode, Mode::Input(_)) {
                    self.mode = Mode::Normal;
                    self.completion = None;
                    self.picture_picker = false;
                    self.notice = Some(String::from("the draft was dropped"));
                } else if self.asked_on_line.is_some() {
                    // `Esc` on a question the surface put on the line puts it
                    // down for good: the row keeps its question, and the line
                    // stops being taken back by a question the human read.
                    self.put_question_down();
                } else {
                    self.notice = None;
                }
            }
            KeyCode::Char('a') => self.prompt(InputKind::Append),
            KeyCode::Char('i') => self.prompt(InputKind::InsertNow),
            KeyCode::Char('o') => self.open_picker(Pick::Oneshot),
            KeyCode::Char('L') => self.create_line(),
            KeyCode::Char('l') => self.open_picker(Pick::Lines),
            KeyCode::Char('s') => {
                if let Some(id) = self.target("steer") {
                    match self.queue.with_task(id, |node| node.map(|n| n.state)) {
                        Some(NodeState::AwaitingInput) => self.prompt(InputKind::Answer(id)),
                        Some(NodeState::Queued)
                        | Some(NodeState::Running)
                        | Some(NodeState::Paused) => self.prompt(InputKind::Steer(id)),
                        Some(found) => self.refused("steer", pearl_core::Verb::Steer, id, found),
                        None => {}
                    }
                }
            }
            KeyCode::Char('f') | KeyCode::Char('F') => {
                if let Some(id) = self.target("files") {
                    self.open_files(id);
                }
            }
            KeyCode::Char('v') => {
                if self.target("read").is_some() {
                    self.read = true;
                    self.read_at = 0;
                    self.read_total.set(0);
                    self.read_text = None;
                    self.read_title = None;
                }
            }
            KeyCode::Char('r') => {
                if let Some(id) = self.target("rewrite") {
                    match self.queue.with_task(id, |node| node.map(|n| n.state)) {
                        Some(NodeState::Queued)
                        | Some(NodeState::Running)
                        | Some(NodeState::Paused)
                        | Some(NodeState::AwaitingInput) => self.prompt(InputKind::Redirect(id)),
                        Some(found) => {
                            self.refused("rewrite", pearl_core::Verb::Rewrite, id, found)
                        }
                        None => {}
                    }
                }
            }
            KeyCode::Char('e') => {
                self.flash.flash("effort");
                let was = self.settings.effort();
                self.settings.cycle_effort();
                if self.settings.effort() == was {
                    let dialect = self.settings.dialect();
                    let why = if dialect.rungs().is_empty() {
                        dialect.describe()
                    } else {
                        String::from(
                            "every rung this endpoint takes was refused; `refused clear` forgets them",
                        )
                    };
                    self.notice = Some(format!("effort: nothing to step to -- {why}"));
                }
            }
            KeyCode::Char(' ') => {
                if let Some(id) = self.target("pause") {
                    let stopped = self.queue.with_task(id, |node| {
                        node.is_some_and(|n| {
                            n.state == NodeState::Paused || (n.state == NodeState::Queued && n.held)
                        })
                    });
                    let outcome = if stopped {
                        self.queue.run(id)
                    } else {
                        self.queue.hold(id, "")
                    };
                    self.did("pause", outcome);
                }
            }
            KeyCode::Char('C') => self.jump_to_latest_carrier(),
            KeyCode::Char('c') => {
                if let Some(id) = self.target("cancel") {
                    match self.c_verb(id) {
                        Some(pearl_core::Verb::Drop) => self.drop_settled(id),
                        Some(_) => {
                            let outcome = self.queue.cancel(id);
                            self.did("cancel", outcome);
                        }
                        None => {}
                    }
                }
            }
            KeyCode::Char('R') => {
                if let Some(id) = self.target("retry") {
                    let outcome = self.queue.retry(id);
                    self.did("retry", outcome);
                }
            }
            KeyCode::Char('!') => {
                let resumed = self.queue.resume_stopped();
                self.notice = Some(resume_said(&resumed));
            }
            _ => {}
        }
    }

    /// The table the draft reads from: the style's own, with the two keys
    /// the surface insists on bound by the host and not by the editor. `⏎`
    /// hands the task in and `⇧⏎` breaks the line -- that rebinding is the
    /// whole reason the tables belong to the host. Vim's Normal mode gets no
    /// break: a newline is not something a mode that only moves can type.
    pub(super) fn draft_map(&self) -> std::rc::Rc<KeyMap> {
        let style = self.settings.keys();
        let vim = self.vim.mode();
        if let Some((was, mode, support, map)) = self.draft_keys.borrow().as_ref()
            && *was == style
            && *mode == vim
            && *support == self.support
        {
            return std::rc::Rc::clone(map);
        }
        let map = std::rc::Rc::new(self.draft_map_of(style, vim));
        *self.draft_keys.borrow_mut() = Some((style, vim, self.support, std::rc::Rc::clone(&map)));
        map
    }

    /// The table itself: built once per style and vim mode, and kept by
    /// `draft_map` so a key press does not rebuild it.
    fn draft_map_of(&self, style: Keys, vim: pearl_vim::Mode) -> KeyMap {
        let map = match style {
            Keys::Plain => pearl_text::plain(),
            Keys::Emacs => pearl_emacs::map(),
            Keys::Vim => match vim {
                pearl_vim::Mode::Insert => pearl_vim::insert(),
                _ => pearl_vim::normal(),
            },
        };
        let map = map.bind(Key::enter(), Command::Submit);
        let map = if style == Keys::Vim && vim != pearl_vim::Mode::Insert {
            map
        } else {
            map.bind(Key::shift_enter(), Command::Break)
                .bind(Key::enter().ctrl(), Command::Break)
                .bind(Key::ch('j').ctrl(), Command::Break)
        };
        if self.support == pearl_terminal::Support::Full {
            return map;
        }
        let mut trimmed = KeyMap::new();
        for (key, command) in map.entries() {
            let letter = matches!(key.code, Code::Char(c) if c.is_ascii_alphabetic());
            if !(letter && (key.ctrl || key.alt)) {
                trimmed = trimmed.bind(key, command);
            }
        }
        trimmed
    }

    /// A key while the caret is in the draft. The style decides what the keys
    /// mean; the tables that answer that question live in `pearl-text`,
    /// `pearl-emacs` and `pearl-vim`, and this function is the host's half of
    /// the bargain: it hands the key over, and it does the two things an
    /// editor cannot do alone -- hand the form in, put it down when told.
    pub(super) fn handle_input_key(
        &mut self,
        key: KeyEvent,
        recenter: Option<draft::CaretPlacement>,
    ) {
        if key
            .modifiers
            .intersects(KeyModifiers::SUPER | KeyModifiers::HYPER | KeyModifiers::META)
        {
            return;
        }
        if self.try_clipboard_paste(key) {
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        // Windows spells AltGr as CONTROL|ALT, so the character such a chord
        // produces (`@` on a German layout, `~` on a French one) arrives as
        // `Ctrl+Alt+@`. Every editor style refuses a Modified character in its
        // printable fallback, so without this reading it would never be typed.
        // Remembered before the key is folded into the editors' own type, which
        // keeps no modifier bits of its own.
        #[cfg(windows)]
        let altgr = ctrl && alt && matches!(key.code, KeyCode::Char(_));
        let key = as_key(key, ctrl, alt);
        let vim_jump = self.settings.keys() == Keys::Vim
            && matches!(
                self.vim.mode(),
                pearl_vim::Mode::Normal
                    | pearl_vim::Mode::Visual
                    | pearl_vim::Mode::VisualLine
                    | pearl_vim::Mode::VisualBlock
            );
        if key.code == Code::Tab && !vim_jump {
            if !self.complete_path() {
                self.blur_draft();
            }
            return;
        }
        self.completion = None;
        let width = self.draft_width.get();
        self.emacs.set_width(width);
        self.vim.set_width(width);
        let style = self.settings.keys();
        let before = self.register_words(style);
        let vim_yank = style == Keys::Vim
            && (self.vim.pending() == Some('y')
                || (matches!(
                    self.vim.mode(),
                    pearl_vim::Mode::Visual
                        | pearl_vim::Mode::VisualLine
                        | pearl_vim::Mode::VisualBlock
                ) && matches!(key.code, Code::Char('y' | 'Y'))));
        let map = self.draft_map();
        let Mode::Input(input) = &mut self.mode else {
            return;
        };
        let outcome = match style {
            Keys::Plain => self
                .plain
                .handle(key, &mut input.draft, &map, &mut input.killed),
            Keys::Emacs => self.emacs.handle(key, &mut input.draft, &map),
            Keys::Vim => self.vim.handle(key, &mut input.draft, &map),
        };
        // Windows reports AltGr as CONTROL|ALT rather than as its own key, so
        // the character an AltGr combination produces -- `@` on a German
        // keyboard, `~` on a French one -- arrives as `Ctrl+Alt+@`. No editor
        // style binds that chord, and every one's printable-character
        // fallback refuses it for holding a modifier, so the character would
        // never be typed at all. Only after the table has had its say: an
        // editor that does bind `C-M-@` (Emacs does) keeps its binding, and
        // an unbound character carrying both modifiers is the layout's own
        // and goes into the draft as itself. Unix never reports AltGr this
        // way, so its paths are untouched.
        #[cfg(windows)]
        if altgr
            && matches!(outcome, Outcome::Ignored)
            && let Code::Char(c) = key.code
        {
            if let Mode::Input(input) = &mut self.mode {
                input.draft.insert(&c.to_string());
            }
            return;
        }
        match outcome {
            Outcome::Host(Command::Recenter) => {
                self.recenter = Some(match recenter {
                    None | Some(draft::CaretPlacement::Follow | draft::CaretPlacement::Bottom) => {
                        draft::CaretPlacement::Middle
                    }
                    Some(draft::CaretPlacement::Middle) => draft::CaretPlacement::Top,
                    Some(draft::CaretPlacement::Top) => draft::CaretPlacement::Bottom,
                });
                self.notice = Some(String::from("caret row placed"));
            }
            Outcome::Host(Command::Submit) => self.commit_input(),
            Outcome::Host(Command::Cancel) => self.put_down(),
            Outcome::Host(Command::Leave) => self.blur_draft(),
            // A child process and raw mode belong to the loop, not to the
            // surface: the key says the draft wants out, and `settle` runs the
            // editor between two frames and puts back what came home.
            Outcome::Host(Command::ExternalEditor) => {
                self.pending_edit = true;
                self.completion = None;
                self.notice = Some(String::from("opening the draft in your editor..."));
            }
            _ => self.recenter = None,
        }
        self.mirror_yank_to_clipboard(style, before.as_deref(), vim_yank);
    }

    /// `Tab`: the word under the caret, offered as the paths that start with
    /// it. Pressed again on the same word it walks the list; any other edit
    /// closes it, so a stale list cannot outlive the word it was read from.
    pub(super) fn complete_path(&mut self) -> bool {
        let Mode::Input(input) = &mut self.mode else {
            return false;
        };
        let walking = self
            .completion
            .as_ref()
            .is_some_and(|open| open.fits(&input.draft));
        if walking {
            if let Some(open) = &mut self.completion {
                open.cycle(&mut input.draft);
                self.notice = Some(open.said());
            }
            return true;
        }
        let text = input.draft.text();
        let caret = input.draft.caret();
        let Some(mut open) = crate::completion::Completion::offer(text, caret, &self.workspace)
        else {
            return false;
        };
        open.cycle(&mut input.draft);
        self.notice = Some(open.said());
        self.completion = Some(open);
        true
    }

    /// Whether the draft is being written in vim's Normal mode.
    pub(super) fn vim_normal(&self) -> bool {
        self.settings.keys() == Keys::Vim && self.vim.mode() == pearl_vim::Mode::Normal
    }

    /// Whether the line holds anything worth setting aside.
    ///
    /// A draft opened and left, or written and taken back out letter by
    /// letter, holds nothing at all: there is no paragraph to come back to,
    /// and promising `Tab` back to a blank row is a promise the surface
    /// cannot keep. Spaces are nothing as well, the same way the queue reads a
    /// title of spaces as no title. A question waiting for an answer is the
    /// exception -- the line is the whole of the question, so `Tab` back does
    /// find something there even before a word is typed. Nothing being written
    /// is not a draft either: the keys have nothing to set aside.
    /// Why a draft-editing action cannot touch the caret's draft right now, if
    /// it cannot: no draft is open, or the draft was put down and waits behind
    /// `Tab`. A put-down draft keeps its words and pictures, so a stray paste
    /// or picture key must not edit it unseen.
    pub(super) fn draft_refusal(&self) -> Option<&'static str> {
        match &self.mode {
            Mode::Input(input) if input.focused => None,
            Mode::Input(_) => Some("the draft is put down: ⏎ back to it"),
            Mode::Normal => Some("no draft open: press s on the row first"),
        }
    }

    pub(super) fn draft_holds_something(&self) -> bool {
        match &self.mode {
            Mode::Input(input) => {
                !input.draft.text().trim().is_empty()
                    || !input.pictures.is_empty()
                    || matches!(input.kind, InputKind::Answer(_))
            }
            Mode::Normal => false,
        }
    }

    /// Close a line that holds nothing, and say nothing about it: no words
    /// were written, so none were lost and none were kept.
    pub(super) fn close_blank_draft(&mut self) {
        if matches!(self.mode, Mode::Input(_)) {
            self.mode = Mode::Normal;
            self.recenter = None;
            self.notice = None;
            self.completion = None;
            self.picture_picker = false;
        }
    }

    /// Put the draft down without losing it: the keys go back to the queue
    /// and `Tab` brings the caret back to the words. A line holding no words
    /// closes instead, because there is nothing to put down.
    pub(super) fn put_down(&mut self) {
        if matches!(&self.mode, Mode::Input(input) if !input.focused) {
            return;
        }
        if !self.draft_holds_something() {
            return self.close_blank_draft();
        }
        let words = match &self.mode {
            Mode::Input(input) => {
                !input.draft.text().trim().is_empty() || !input.pictures.is_empty()
            }
            Mode::Normal => false,
        };
        self.completion = None;
        self.picture_picker = false;
        self.recenter = None;
        if let Mode::Input(input) = &mut self.mode {
            input.focused = false;
            if let InputKind::Answer(id) = input.kind
                && !self.declined.contains(&id)
            {
                self.declined.push(id);
            }
        }
        self.notice = Some(String::from(if words {
            "the draft is kept: ⏎ back to it, ␛ drops it"
        } else {
            "the question waits: ⏎ back to it, ␛ drops it"
        }));
    }

    /// Open the line for a task that stopped to ask, when nothing holds it.
    ///
    /// A run that stops and says nothing leaves a still screen and no idea
    /// that the answer is the human's to type. The row carries the question,
    /// but a row is read only after the eye goes looking; the line that takes
    /// typing is where the eye already is. A draft being typed, a request in
    /// hand, or a question already refused keeps the line where it is.
    ///
    /// A draft that is answering a question is the one case where the line
    /// already belongs to that question: the draft row says only `answer: `,
    /// so the question it is answering stays written on the line above it for
    /// as long as the words are being typed. Nothing is taken from the draft
    /// to do that -- the question was on the line a moment ago and the human
    /// is still reading it.
    pub fn offer_question(&mut self) {
        // Which row's question the line is answerable to right now. A draft
        // open for some other act -- a new task, a note, a rewrite -- keeps
        // the line where it is, as does a draft put down, where the line
        // belongs to the queue again.
        let answering = match &self.mode {
            Mode::Normal => None,
            Mode::Input(input) => match input.kind {
                // A draft the caret is in carries the question it is
                // answering for as long as the words are being typed. A
                // question put down with `Esc` before `s` was pressed is
                // taken up again here: the human is now answering it, and
                // reading it is the point.
                InputKind::Answer(id) if input.focused => Some(id),
                _ => return,
            },
        };
        // A row that is over asks nothing, so its question comes off the line
        // with it: a notice about a settled row would stand on the screen with
        // no answer that could ever clear it.
        if let Some(id) = self.asked_on_line
            && !self.queue.with_task(id, |node| {
                node.is_some_and(|node| node.state == NodeState::AwaitingInput)
            })
        {
            self.asked_on_line = None;
            self.notice = None;
        }
        // A question the human put down with `Esc` stays down for as long as
        // the row keeps asking it: the line is not a place the same question
        // can take back on every frame.
        if !self.declined.is_empty() {
            let queue = &self.queue;
            self.declined.retain(|id| {
                queue.with_task(*id, |node| {
                    node.is_some_and(|node| node.state == NodeState::AwaitingInput)
                })
            });
        }
        // A draft being typed for an answer names the row whose question the
        // line must carry: the first waiting row is not it when two rows ask
        // at once, and reading the wrong question over the caret is worse than
        // reading none. Every other draft -- a new task, a note, a rewrite --
        // has already left through the `answering` match above.
        let waiting = match answering {
            Some(id) => self.queue.with_task(id, |node| {
                let node = node?;
                (node.state == NodeState::AwaitingInput)
                    .then(|| node.question.clone().unwrap_or_default())
                    .map(|question| (id, question))
            }),
            None => self.queue.awaiting_question(&self.declined),
        };
        let Some((id, question)) = waiting else {
            return;
        };
        // The line already carries this question, so it is not written twice.
        // Anything that took the line down -- another notice, a key that
        // cleared it -- lets the question come back on the next frame: only
        // answering the row or putting the question down with `Esc` ends it.
        if self.asked_on_line == Some(id)
            && self
                .notice
                .as_deref()
                .is_some_and(|notice| notice.contains(question.trim()))
        {
            return;
        }
        if self.notice.is_none() {
            let asked = question.trim();
            // A draft already opened for this answer is the line's own way to
            // answer it, so the question is written without a key to press:
            // `s` has nothing left to open, and a hint naming it would be a
            // promise the screen cannot keep.
            let said = match answering {
                Some(_) => format!("{} asks: {asked}", self.title_of(id)),
                None => {
                    let hint = if self.focused() == Some(id) {
                        "(s answers)"
                    } else {
                        "(s on its row answers)"
                    };
                    format!("{} asks: {asked} {hint}", self.title_of(id))
                }
            };
            self.notice = Some(said);
            self.asked_on_line = Some(id);
        }
    }

    /// `Esc` on a question notice: the question stays on its row and on the
    /// report, and the line goes quiet until that row asks something new.
    fn put_question_down(&mut self) {
        if let Some(id) = self.asked_on_line.take() {
            if !self.declined.contains(&id) {
                self.declined.push(id);
            }
        }
        self.notice = None;
    }

    /// Leaves the caret where it is and lets the work have the keys. The draft
    /// keeps its rows and its words; `Tab` brings the caret back. A line with
    /// nothing in it has nothing to wait behind the queue, so it closes.
    pub fn blur_draft(&mut self) {
        if !self.draft_holds_something() {
            return self.close_blank_draft();
        }
        if let Mode::Input(input) = &mut self.mode {
            input.focused = false;
            self.recenter = None;
            self.notice = None;
            self.completion = None;
            self.picture_picker = false;
        }
    }

    /// Copy the focused task as the document a human would paste: its words,
    /// what the environment noted about it, and the answer -- without the round
    /// bills, which measure the work instead of being it, and without any of
    /// the glass the pane draws it in.
    pub(super) fn yank_document(&mut self, verb: &str) {
        let Some(id) = self.target(verb) else {
            return;
        };
        let Some(doc) = self.queue.with_task(id, |node| {
            let node = node?;
            let mut doc = String::new();
            doc.push_str(&node.title);
            doc.push('\n');
            for notice in &node.notices {
                doc.push_str("note: ");
                doc.push_str(notice);
                doc.push('\n');
            }
            if let Some(result) = &node.result {
                doc.push('\n');
                doc.push_str(result);
                doc.push('\n');
            }
            Some(doc)
        }) else {
            return;
        };
        self.pending_copy = Some(doc);
        self.notice = Some(String::from("copying..."));
    }

    /// The rows the draft is allowed to take: a third of the window, never
    /// fewer than two, never more than eight, and never so many that the two
    /// panes fall below three rows each. The dead without a limit is a window
    /// where a paragraph has eaten the queue.
    pub fn draft_cap(&self, height: usize) -> usize {
        let room = height.saturating_sub(8).max(1);
        (height / 3).clamp(1, 8).min(room)
    }

    /// What the draft needs said beside it, if anything: the way to break the
    /// line, until the line has been broken once. A hint about a key that has
    /// already been used is a hint that will never be read again.
    pub fn draft_hint(&self) -> Option<String> {
        let Mode::Input(input) = &self.mode else {
            return None;
        };
        if !input.focused {
            return Some(String::from("⏎ to return"));
        }
        let query = match self.settings.keys() {
            Keys::Plain => self.plain.query(),
            Keys::Emacs => self.emacs.query(),
            Keys::Vim => self.vim.query(),
        };
        if let Some(query) = query {
            let mut said = match query.replacement() {
                Some(replacement) => {
                    format!("{}{}/{}", query.prompt(), query.text(), replacement)
                }
                None => format!("{}{}", query.prompt(), query.text()),
            };
            if !query.flags().is_empty() {
                said.push('/');
                said.push_str(query.flags());
            }
            let matches = match self.settings.keys() {
                Keys::Vim => self.vim.query_matches(&input.draft),
                Keys::Emacs => self.emacs.query_matches(&input.draft),
                Keys::Plain => Vec::new(),
            };
            if !matches.is_empty() {
                let at = input
                    .draft
                    .selection()
                    .map(|(from, _)| from)
                    .unwrap_or(input.draft.caret());
                let index = matches
                    .iter()
                    .position(|(from, _)| *from == at)
                    .map(|found| found + 1)
                    .unwrap_or(1);
                said.push_str(&format!(" [{index}/{}]", matches.len()));
            }
            let error = match self.settings.keys() {
                Keys::Vim => self.vim.query_error(),
                Keys::Emacs => self.emacs.query_error(),
                Keys::Plain => None,
            };
            if let Some(error) = error {
                said.push_str(&format!("  ({error})"));
            }
            return Some(said);
        }
        if self.settings.keys() == Keys::Vim {
            if let Some(ex) = self.vim.ex_input() {
                return Some(ex);
            }
        }
        if self.settings.keys() == Keys::Emacs {
            if let Some(rect) = self.emacs.rect_input() {
                return Some(rect);
            }
        }
        match self.settings.keys() {
            Keys::Vim => {
                if let Some(register) = self.vim.recording() {
                    return Some(format!("recording @{register}"));
                }
                if let Some(pending) = self.vim.pending() {
                    return Some(format!("{pending}…"));
                }
                if let Some(completion) = self.vim.completion_says() {
                    return Some(completion);
                }
                let mode = match self.vim.mode() {
                    pearl_vim::Mode::Visual => "-- VISUAL --",
                    pearl_vim::Mode::VisualLine => "-- VISUAL LINE --",
                    pearl_vim::Mode::VisualBlock => "-- VISUAL BLOCK --",
                    _ => "i insert",
                };
                if self.vim_normal()
                    || matches!(
                        self.vim.mode(),
                        pearl_vim::Mode::Visual
                            | pearl_vim::Mode::VisualLine
                            | pearl_vim::Mode::VisualBlock
                    )
                {
                    return Some(String::from(mode));
                }
            }
            Keys::Emacs => {
                if let Some(keys) = self.emacs.recording() {
                    return Some(format!("recording macro ({keys} keys)"));
                }
                if let Some(pending) = self.emacs.pending() {
                    let said = match pending {
                        'x' => "C-x…",
                        'r' => "C-x r…",
                        'g' => "M-g…",
                        'z' => "M-z…",
                        _ => "…",
                    };
                    return Some(String::from(said));
                }
                if input.draft.has_mark() {
                    return Some(String::from("Mark set"));
                }
            }
            Keys::Plain => {}
        }
        if self.vim_normal() {
            return Some(String::from("i insert"));
        }
        // A draft whose own punctuation and structure read as several tasks
        // says so as it is typed, before Enter commits it: the number of rows
        // it would become, and whether Enter acts on that reading or asks
        // first. A split nobody saw coming is a split the human only reads
        // about once the rows are already in the queue.
        if matches!(
            input.kind,
            InputKind::Append | InputKind::InsertNow | InputKind::Oneshot
        ) && input.pictures.is_empty()
        {
            let split = pearl_core::split_draft(input.draft.text());
            if split.tasks.len() > 1 {
                let rows = split.tasks.len();
                return Some(if split.guessed {
                    format!("{rows} rows -- ⏎ asks first")
                } else {
                    format!("{rows} rows -- ⏎ splits")
                });
            }
        }
        if input.draft.has_break()
            || !matches!(
                input.kind,
                InputKind::Append
                    | InputKind::InsertNow
                    | InputKind::Oneshot
                    | InputKind::Steer(_)
                    | InputKind::Redirect(_)
            )
        {
            return None;
        }
        let breakout = self.settings.keys() == Keys::Emacs && self.keys_capable;
        Some(String::from(match self.settings.keys() {
            Keys::Emacs if breakout => "C-j newline",
            _ if self.keys_capable => "S-⏎ newline",
            _ => "M-⏎ newline",
        }))
    }

    /// Tell the editors how wide the draft pane is. The pane calls this as it
    /// draws and the loop calls it again on a resize, so a key always folds to
    /// the glass the human can see. One column is margin. This is the only
    /// place the width is converted and stored.
    pub fn set_draft_width(&self, pane_width: usize) {
        self.draft_width.set(pane_width.saturating_sub(1).max(1));
    }

    /// The draft as the glass will draw it.
    pub fn draft_placed(&self, width: usize, rows: usize) -> Option<crate::draft::Placed> {
        let Mode::Input(input) = &self.mode else {
            return None;
        };
        let (label, _) = self.prompt_parts();
        let label = format!(" {label}");
        let hint = self.draft_hint();
        let (shape, found) = match self.settings.keys() {
            Keys::Vim => (
                self.vim.selection_shape(&input.draft),
                self.vim.query_matches(&input.draft),
            ),
            Keys::Emacs => (
                input
                    .draft
                    .selection()
                    .map_or(pearl_vim::SelectionShape::None, |(from, to)| {
                        pearl_vim::SelectionShape::Characters { from, to }
                    }),
                self.emacs.query_matches(&input.draft),
            ),
            Keys::Plain => (
                input
                    .draft
                    .selection()
                    .map_or(pearl_vim::SelectionShape::None, |(from, to)| {
                        pearl_vim::SelectionShape::Characters { from, to }
                    }),
                Vec::new(),
            ),
        };
        Some(draft::place_editor(
            &input.draft,
            &label,
            hint.as_deref(),
            width,
            rows,
            self.recenter.unwrap_or(draft::CaretPlacement::Follow),
            shape,
            &found,
        ))
    }
}

/// What `! resume` says a press did. The count comes from the queue
/// (`pearl_core::Resumed`), never from counting events: a row a launch both
/// held and paused is still one row.
/// The sentence names what was given up, because a pressed question cannot be
/// taken back.
fn resume_said(resumed: &pearl_core::Resumed) -> String {
    let mut said = match resumed.rows {
        0 => String::from("resume: nothing was paused or waiting"),
        1 => String::from("resume: 1 row resumes"),
        n => format!("resume: {n} rows resume"),
    };
    if resumed.dropped_questions > 0 {
        said.push_str(if resumed.dropped_questions == 1 {
            "; 1 question was dropped"
        } else {
            "; questions were dropped"
        });
    }
    said
}
