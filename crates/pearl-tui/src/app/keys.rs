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
        // Serialised, not spelled: a key that contains a quote would otherwise
        // write a line no reader can parse, and a report that cannot parse a
        // line reports zero presses for that key without saying so.
        serde_json::to_string(&self.usage).unwrap_or_else(|_| String::from("{}"))
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        self.answer_key(key);
        self.settle_page();
    }

    /// The key itself. Every path out of it -- a motion, a level, a take, a
    /// quit -- ends at `handle_key`, which is where the page learns whether the
    /// task under it is still the same task.
    pub(super) fn answer_key(&mut self, key: KeyEvent) {
        let key = spelled(key);
        // A key while the draft has the keyboard is a character in a sentence,
        // not a binding: `pearl-emacs` and `pearl-vim` are the ones reading it,
        // and counting `e` because a word contained one would make the report
        // a census of the alphabet.
        if !matches!(&self.mode, Mode::Input(input) if input.focused) {
            let counted = named(key);
            *self.usage.entry(counted).or_insert(0) += 1;
        }
        // The one chord the surface answers, and it answers it from every
        // screen. It backs out one step before it leaves: a shell kills the
        // line with C-c and so does an editor, and a human half-way through a
        // title did not ask to lose the log. Nothing open means nothing
        // to back out of, and then it quits. A focused plain field is the
        // exception: C-c is its copy, and Esc backs out of the draft instead.
        let plain_copy = matches!(&self.mode, Mode::Input(input) if input.focused)
            && self.settings.keys() == Keys::Plain;
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && !meta(key.modifiers)
            && key.code == KeyCode::Char('c')
            && !plain_copy
        {
            self.back_out();
            return;
        }
        // A list on the screen owns the keys, and a draft put down is not a
        // draft being typed: `Tab` parks the typing line with its words kept,
        // and the mode it leaves behind is still `Input`, only unfocused.
        // Asking for `Mode::Normal` here let the list be drawn and every key
        // after it fall through to the queue, so the cursor went somewhere the
        // human could not see and `␛` closed nothing. The rule is the one the
        // press count above already uses: a focused draft is typing, anything
        // else is the surface.
        if self.picker.is_some() && !matches!(&self.mode, Mode::Input(input) if input.focused) {
            self.handle_picker_key(key);
            return;
        }
        if self.help {
            // The screen is taller than the terminal, so the moving keys move
            // through it; anything else is the human done reading.
            if !self.scroll_help(key) {
                self.help = false;
                self.help_at = 0;
            }
            return;
        }
        if self.telemetry {
            // The dashboard is a page of readings, not a mode: its own motion
            // keys scroll and Tab changes the span; anything else closes it.
            if !self.scroll_telemetry(key) {
                self.telemetry = false;
                self.telemetry_at = 0;
            }
            return;
        }
        if self.read {
            // The document open on this screen is worth taking whole: a copy
            // made from here is the words and not the keys that scrolled
            // them. The screen stays open so the human can read and copy
            // without opening it again.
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
                self.read_text = None;
                self.read_title = None;
            }
            return;
        }
        if key.code == KeyCode::Char('?') && matches!(self.mode, Mode::Normal) {
            self.help = true;
            self.help_at = 0;
            return;
        }
        if key.code == KeyCode::Char('d')
            && !key.modifiers.contains(KeyModifiers::CONTROL)
            && !meta(key.modifiers)
            && matches!(self.mode, Mode::Normal)
        {
            self.telemetry = true;
            self.telemetry_at = 0;
            return;
        }
        // `M-1`..`M-3`: the moves the answer offered, put in the line the human
        // sends from. Answered here rather than in `handle_normal_key` because
        // the offer is the surface's own, like `C-c` and `Tab`: it means the
        // same thing whether the human is reading the queue or half-way through
        // a sentence, and a key that only worked from one of those would be a
        // key nobody learns.
        if let Some(n) = move_key(key) {
            self.take_move(n);
            return;
        }
        // `C-M-i` reads a picture off the clipboard. It is the host's, not an
        // editor's: the clipboard belongs to the surface holding the human's
        // key. Answered here, before the mode split, so a key pressed with no
        // draft open says where to press instead of being swallowed by the
        // queue. Checked with the raw key so a differently-spelled chord still
        // reaches it.
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && key.modifiers.contains(KeyModifiers::ALT)
            && key.code == KeyCode::Char('i')
        {
            self.paste_picture();
            return;
        }
        // A numbered removal is waiting for its label. The digit is not a
        // word: it answers the picture the human just asked to take back, and
        // consuming it here keeps it out of every editor's draft (ADR 113).
        if self.picture_picker {
            if key.code == KeyCode::Esc && key.modifiers.is_empty() {
                self.picture_picker = false;
                self.notice = Some(String::from("kept every picture on this draft"));
                return;
            }
            if let KeyCode::Char(digit) = key.code
                && key.modifiers.is_empty()
                && digit.is_ascii_digit()
            {
                self.take_numbered_picture(digit.to_digit(10).unwrap_or(0) as usize);
                return;
            }
            self.picture_picker = false;
        }
        // `C-M-k` is the undo of `C-M-i`: take the last picture back off the
        // draft. With three or more the last is not necessarily the wrong
        // one, so the key asks for a label first; with two or fewer the old
        // last-in-first-out undo is still the shortest answer (ADR 109, 113).
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && key.modifiers.contains(KeyModifiers::ALT)
            && key.code == KeyCode::Char('k')
        {
            let count = match &self.mode {
                Mode::Input(input) => input.pictures.len(),
                _ => 0,
            };
            if count > 2 && matches!(self.mode, Mode::Input(_)) {
                self.picture_picker = true;
                self.notice = Some(format!("which picture should go? choose 1..{count}"));
            } else {
                self.picture_picker = false;
                self.drop_picture();
            }
            return;
        }
        match &mut self.mode {
            Mode::Input(input) if input.focused => self.handle_input_key(key),
            _ => self.handle_normal_key(key),
        }
    }

    /// Motion, in the keyboard the human chose. Returns true when the key was
    /// a motion, so the product's own letters are only reached afterwards.
    pub(super) fn handle_motion(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        let style = self.settings.keys();
        // One rule across every style: the plain key acts on the queue and Alt
        // acts on the report. The region is an argument of the keypress, not a
        // mode the surface remembers. What is universal here is only what all
        // three editors really share -- arrows and page keys. Letters belong to
        // the style that owns them: j/k in a plain legend is a vim key wearing
        // the wrong clothes.
        let plain = matches!(style, Keys::Plain);
        let qpage = self.queue_page.get() as isize;
        let rpage = self.report_page.get() as isize;
        match key.code {
            // Plain, these are the three panes; under Alt they are the three
            // moves the answer ended with, which is a different question: the
            // layout is where you look, a move is what you say next.
            KeyCode::Char('1') if !alt => return self.take_layout(Panes::Queue),
            KeyCode::Char('2') if !alt => return self.take_layout(Panes::Report),
            KeyCode::Char('3') if !alt => return self.take_layout(Panes::Split),
            KeyCode::Down if !alt => return self.queue_line(1),
            KeyCode::Up if !alt => return self.queue_line(-1),
            KeyCode::Down if alt => return self.report_line(1),
            KeyCode::Up if alt => return self.report_line(-1),
            // The four keys that sit outside the letters belong to the plain
            // keyboard. Vim and emacs reach the same places from the home row
            // -- `gg`/`G`, `M-/`/`M-\` -- and a style that taught both would
            // be teaching a hand that never leaves the letters to leave them.
            KeyCode::PageDown if !alt && plain => return self.queue_line(qpage),
            KeyCode::PageUp if !alt && plain => return self.queue_line(-qpage),
            KeyCode::PageDown if alt && plain => return self.report_line(rpage),
            KeyCode::PageUp if alt && plain => return self.report_line(-rpage),
            KeyCode::End if alt && plain => {
                self.report_end();
                return true;
            }
            KeyCode::Home if alt && plain => {
                self.report_oldest();
                return true;
            }
            KeyCode::Home if plain => return self.queue_line(isize::MIN / 2),
            KeyCode::End if plain => return self.queue_line(isize::MAX / 2),
            _ => {}
        }
        match style {
            Keys::Plain => match key.code {
                KeyCode::Right => self.drill(),
                KeyCode::Left => self.step_out(),
                _ => return false,
            },
            Keys::Vim => match key.code {
                KeyCode::Char('j') if !alt => return self.queue_line(1),
                KeyCode::Char('k') if !alt => return self.queue_line(-1),
                KeyCode::Char('J') if !alt => return self.queue_line(qpage),
                KeyCode::Char('K') if !alt => return self.queue_line(-qpage),
                KeyCode::Char('j') if alt => return self.report_line(1),
                KeyCode::Char('k') if alt => return self.report_line(-1),
                KeyCode::Char('J') if alt => return self.report_line(rpage),
                KeyCode::Char('K') if alt => return self.report_line(-rpage),
                KeyCode::Char('G') if alt => {
                    self.report_end();
                    return true;
                }
                KeyCode::Char('h') => self.step_out(),
                KeyCode::Char('l') => self.drill(),
                // vim scrolls the window that holds the cursor, and the cursor
                // is carried with it -- which is what queue_line does.
                KeyCode::Char('d') if ctrl && !alt => return self.queue_line(qpage / 2),
                KeyCode::Char('u') if ctrl && !alt => return self.queue_line(-qpage / 2),
                // Bare, not under Ctrl: the row has to name the key a hand
                // presses, and C-f/C-b would have been a second name for the
                // same motion that the legend had no room for.
                KeyCode::Char('f') if !alt && !ctrl => return self.queue_line(qpage),
                KeyCode::Char('b') if !alt && !ctrl => return self.queue_line(-qpage),
                KeyCode::Char('d') if ctrl && alt => return self.report_line(rpage / 2),
                KeyCode::Char('u') if ctrl && alt => return self.report_line(-rpage / 2),
                KeyCode::Char('f') if alt => return self.report_line(rpage),
                KeyCode::Char('b') if alt => return self.report_line(-rpage),
                KeyCode::Char('G') => return self.queue_line(isize::MAX / 2),
                KeyCode::Char('g') => {
                    if self.pending_g == Some(alt) {
                        self.pending_g = None;
                        if alt {
                            self.report_oldest();
                            return true;
                        }
                        return self.queue_line(isize::MIN / 2);
                    }
                    self.pending_g = Some(alt);
                    return true;
                }
                _ => return false,
            },
            Keys::Emacs => match key.code {
                KeyCode::Char('n') if ctrl => return self.queue_line(1),
                KeyCode::Char('p') if ctrl => return self.queue_line(-1),
                KeyCode::Char('v') if ctrl && !alt => return self.queue_line(qpage),
                KeyCode::Char('v') if alt && !ctrl => return self.queue_line(-qpage),
                // scroll-other-window: emacs already has the report's page as
                // a command of its own rather than a focus to switch first.
                // Down is one control byte, so this chord arrives everywhere.
                KeyCode::Char('v') if ctrl && alt => return self.report_line(rpage),
                // Up needs Shift beside Ctrl, which a terminal without the
                // encoding drops. There the letter carries the shift instead,
                // the spelling vim's report page already uses.
                KeyCode::Char('V') if ctrl && alt => return self.report_line(-rpage),
                KeyCode::Char('P') if alt && !self.keys_capable => return self.report_line(-rpage),
                KeyCode::Char('n') if alt => return self.report_line(1),
                KeyCode::Char('p') if alt => return self.report_line(-1),
                // The queue's ends, the way nano spells them: two letters a
                // hand already rests on, one for each end. Home and End are
                // the plain keyboard's keys, and emacs reaches them here.
                KeyCode::Char('/') if alt => return self.queue_line(isize::MIN / 2),
                KeyCode::Char('\\') if alt => return self.queue_line(isize::MAX / 2),
                // The report's ends. `C-M-<` is one keystroke only where the
                // encoding says so; elsewhere Alt and the bracket is the same
                // motion.
                KeyCode::Char('<') if alt && ctrl => self.report_oldest(),
                KeyCode::Char('>') if alt && ctrl => self.report_end(),
                KeyCode::Char('<') if alt => self.report_oldest(),
                KeyCode::Char('>') if alt => self.report_end(),
                KeyCode::Char('l') if ctrl => {
                    self.report_end();
                }
                KeyCode::Char('g') if ctrl => {
                    let was_asking = self.aside.as_ref().is_some_and(|a| a.is_asking());
                    self.aside = None;
                    self.notice = was_asking.then(|| String::from("not waiting any more"));
                }
                KeyCode::Char('^') => self.step_out(),
                KeyCode::Char('x') if ctrl => {
                    self.chord_x = true;
                    return true;
                }
                KeyCode::Char('1') if self.chord_x => {
                    self.chord_x = false;
                    self.set_panes(Panes::Queue);
                }
                KeyCode::Char('2') if self.chord_x => {
                    self.chord_x = false;
                    self.set_panes(Panes::Report);
                }
                KeyCode::Char('3') if self.chord_x => {
                    self.chord_x = false;
                    self.set_panes(Panes::Split);
                }
                _ => return false,
            },
        }
        self.pending_g = None;
        self.chord_x = false;
        true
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
        let lines = match mouse.kind {
            MouseEventKind::ScrollDown => 1,
            MouseEventKind::ScrollUp => -1,
            _ => return false,
        };
        // A screen that replaced the panes owns the wheel. Routing by a rect
        // left behind by the last normal frame would scroll a window nobody
        // can see.
        if self.help || self.read || self.telemetry || self.picker.is_some() {
            return false;
        }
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

    /// Enter the focused task's level, saying so when it has none.
    ///
    /// The view narrows to the row and the words follow it there: one key, one
    /// meaning, and the rule above the list repeats which level is in force.
    pub(super) fn drill(&mut self) {
        if let Some(id) = self.target("drill in") {
            let outcome = self.queue.narrow(id);
            if self.did("drill in", outcome).is_some() {
                self.notice = Some(format!("level: {}", self.level_said()));
            }
        }
    }

    pub(super) fn handle_normal_key(&mut self, key: KeyEvent) {
        // A remark is the answer to the last act, so the next key ends it. A
        // line that waits for a particular key to clear it says the wrong
        // thing about everything that happened in between.
        // A task in the hand is a mode, but the cursor still moves: a place is
        // chosen on screen, so refusing motion would leave the task with
        // exactly one destination -- wherever it already stood. Motion answers
        // first; every other key is refused with the four roads that finish or
        // undo the move.
        // A merge is a question the last `a` asked, and any key that is not the
        // answer ends it -- in the hand as well as out of it, because the
        // question is drawn on the same line either way. A question whose words
        // have been wiped by another key but whose answer still counts is a
        // merge nobody confirmed.
        let answers_merge = match key.code {
            KeyCode::Char('a') => true,
            KeyCode::Char('i') => self.hand.is_some(),
            _ => false,
        };
        if !answers_merge {
            self.merge_asked = None;
        }
        let finishing = matches!(
            key.code,
            KeyCode::Char('a')
                | KeyCode::Char('i')
                | KeyCode::Char('r')
                | KeyCode::Char('A')
                | KeyCode::Esc
                | KeyCode::Char('?')
                | KeyCode::Char('q')
        );
        if self.hand.is_some() && !finishing {
            if self.handle_motion(key) {
                return;
            }
            // A lift is a move, and a move may have to go inside a topic
            // before it lands. `⏎` and the way out are the level keys, so they
            // keep the meaning they have everywhere else.
            match key.code {
                KeyCode::Enter => {
                    self.drill();
                    return;
                }
                KeyCode::Char('u') | KeyCode::Backspace => {
                    self.step_out();
                    return;
                }
                _ => {}
            }
            self.notice = Some(String::from(
                "in hand: ⏎ goes in, u comes out, a places it, i puts it first, A makes it a topic, ␛ puts it back",
            ));
            return;
        }
        self.notice = None;
        if self.handle_motion(key) {
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        // Every arm below is a bare key. A chord that arrives wearing a letter
        // is not one: a terminal speaking the kitty encoding sends C-M-v as a
        // single `Char('v')`, and read as a letter it opened the request
        // screen; through `\\` it changed the keyboard itself, and every letter
        // after that was typed into a prompt nobody asked for. C-c is answered
        // before any mode is consulted, so it never reaches this point.
        if ctrl || alt {
            return;
        }
        match key.code {
            KeyCode::Char('q') => {
                if self.hand.is_some() {
                    self.notice = Some(String::from(
                        "quit: a row is in your hand; a places it, ␛ puts it back where it was",
                    ));
                    return;
                }
                self.request_quit();
            }
            KeyCode::Char('/') => self.prompt(InputKind::Aside),
            // The one-line aside is a shortening of a whole answer: this is
            // where the rest of it lives, wrapped and scrollable, and `y`
            // there copies it.
            KeyCode::Char('o') => {
                let state = self.aside.as_ref().map(|aside| aside.state);
                match (state, self.aside.as_ref()) {
                    (Some(AsideState::Asking), _) => {
                        self.notice = Some(String::from("btw: still asking -- Esc ends the wait"));
                    }
                    (Some(_), Some(aside)) => {
                        self.read_text = Some(aside.document());
                        self.read_title = Some(String::from("btw"));
                        self.read_at = 0;
                        self.read = true;
                    }
                    _ => {}
                }
            }
            KeyCode::Char('X') => {
                self.notice = Some(String::from(
                    "scope: name a path to take back from git's ignore rules",
                ));
                self.prompt(InputKind::Scope);
            }
            KeyCode::Char('z') => self.undo_requested = self.focused(),
            // `z` takes back what a row wrote; `Z` takes back where a row went.
            // Two undoings, two keys, and the row says which is which.
            KeyCode::Char('Z') => {
                if self.hand.is_some() {
                    self.notice = Some(String::from(
                        "put back: a row is in your hand; ␛ gives it back where it was",
                    ));
                    return;
                }
                if self.did("put back", self.queue.undo_move()).is_some() {
                    self.notice = Some(String::from("the row is back where it was"));
                }
            }
            KeyCode::Char('S') => self.save_requested = true,
            // `B` asks the house of the selected row for its balance again,
            // ignoring the TTL. The fetcher hears it on its next tick; no key
            // is read or held on this side of the wire.
            KeyCode::Char('B') => {
                let house = self
                    .balance_house
                    .clone()
                    .unwrap_or_else(|| self.settings.endpoint());
                let house = pearl_core::catalog::house_of(&house).unwrap_or(house);
                if pearl_balance::supports(&house) {
                    if let Some(signal) = &self.balance_signal {
                        signal.request();
                        self.notice = Some(String::from("balance: asking again"));
                    }
                } else {
                    self.notice = Some(String::from("balance: this house publishes none"));
                }
            }
            KeyCode::Char('m') => self.settings.cycle_model(),
            KeyCode::Char('M') => self.open_picker(Pick::Model),
            KeyCode::Char('E') => self.open_picker(Pick::Effort),
            // The same gesture as `e`, on the other knob: a key that stays
            // put says why, or the human presses it eight more times. The
            // ladder has eight distinct sizes and a size set by hand joins
            // at the front, so a ladder of one is the only way this key can
            // stand still -- said here so a shorter ladder can never become
            // a silent key rather than a wrongly silent one.
            KeyCode::Char('w') => {
                let was = self.settings.window();
                self.settings.cycle_window();
                if self.settings.window() == was {
                    self.notice = Some(format!(
                        "window: nothing to step to -- the ladder is one size ({}); `window <n>` takes any size from 1000 tokens",
                        self.settings.window()
                    ));
                }
            }
            KeyCode::Char('W') => self.open_picker(Pick::Window),
            KeyCode::Char('T') => self.toggle_thinking(),
            KeyCode::Char('\\') => self.settings.cycle_keys(),
            KeyCode::Char(':') => self.prompt(InputKind::Config),
            // A draft that has lost the caret is still there, and this is the
            // key that says so. With nothing written there is nothing to go
            // back to, and a key that pretends otherwise leaves the human
            // pressing it.
            KeyCode::Tab => {
                if matches!(self.mode, Mode::Input(_)) {
                    if let Mode::Input(input) = &mut self.mode {
                        input.focused = true;
                    }
                    self.notice = None;
                } else {
                    self.notice = Some(String::from("tab: nothing is being written"));
                }
            }
            KeyCode::Char('y') => self.yank_document("copy"),
            KeyCode::Esc => {
                // A question still out is a wait, and a wait is the one thing
                // here the human can end without losing anything: nothing was
                // queued, so nothing is thrown away. It comes before the
                // draft's meaning, but not while words are being typed, where
                // Escape is already the key that lets a sentence go.
                if matches!(self.mode, Mode::Normal)
                    && self.aside.as_ref().is_some_and(|a| a.is_asking())
                {
                    self.aside = None;
                    self.notice = Some(String::from("not waiting any more"));
                } else if matches!(self.mode, Mode::Input(_)) {
                    // A draft that lost the caret is still the human's words,
                    // so Escape is how they are let go; nothing else on the
                    // surface throws them away. A side question is not a
                    // draft: dropping a sentence must not silently recall a
                    // question the human is still waiting on.
                    self.mode = Mode::Normal;
                    self.notice = Some(String::from("the draft was dropped"));
                } else if self.hand.is_some() {
                    // A lift is a move half made, and a mis-pressed `t` must
                    // not cost a row: Escape gives it back where it came from.
                    // Taking a row out of the list is `c` on it, once it is
                    // back -- one key for one act, and no key that costs work
                    // by being the neighbour of one that does not.
                    if let Some(id) = self.hand.take() {
                        let outcome = self.queue.put_back(id);
                        if self.did("put back", outcome).is_some() {
                            self.notice = Some(String::from("the row is back where it was"));
                        }
                    }
                } else {
                    self.aside = None;
                    self.notice = None;
                }
            }
            // One pair of keys for one act: putting words in a place. With a
            // task in the hand the words are the task; without one they are a
            // line typed now.
            KeyCode::Char('a') => match self.hand {
                Some(_) => self.place_hand(Position::After),
                None => self.prompt(InputKind::Append),
            },
            KeyCode::Char('A') => {
                // Two ways in, told apart by what is in the hand rather than by
                // what the cursor happens to be on: `A` alone names a new line
                // of work, and `t` then `A` makes a row into one. The second
                // step is deliberate, because a topic changes what the row
                // means, and the first step is the one every list has.
                match self.hand {
                    Some(id) => {
                        let title = self.hand_title().unwrap_or_default();
                        let outcome = self.queue.promote(id);
                        if self.did("topic", outcome).is_some() {
                            self.notice = Some(format!(
                                "topic: \"{title}\" is a topic now; a places it, i puts it first, ␛ puts it back where it was"
                            ));
                        }
                    }
                    None => {
                        // A topic is a root by nature, and the key never had a
                        // reason to refuse: the new topic lands at the end of
                        // the roots wherever the cursor stands, so a human
                        // reading inside a topic (or narrowed into one) who
                        // wants a line of work of their own gets one without
                        // stepping out first. `A` starts a new root; `t` then
                        // `A` is what turns the row under the cursor into a
                        // topic, and the two are told apart by the hand, not
                        // by the level on screen.
                        self.prompt(InputKind::Topic);
                    }
                }
            }
            // With a task in the hand `i` puts it in front of the row under
            // the cursor -- the whole level, not inside a topic, because a
            // topic is a row the human is pointing at like any other.
            KeyCode::Char('i') => match self.hand {
                Some(_) => self.place_hand(Position::Now),
                None => self.prompt(InputKind::InsertNow),
            },
            KeyCode::Char('s') => {
                // A task waiting on a question gets an answer, not steering:
                // the same key, because the human's move is the same -- say
                // something to this row from the keyboard.
                if let Some(id) = self.target("steer") {
                    // The line opens only for a task that can take words: a
                    // line that accepted typing and refused it on Enter spent
                    // the human's sentence to learn what the key already knew.
                    if self.focused_form().map(|(_, form)| form) == Some(Form::Topic) {
                        self.notice = Some(String::from(
                            "nest: a topic does not run, so it cannot own a step; press a on it to add work",
                        ));
                    } else {
                        match self.queue.get(id).map(|n| n.state) {
                            Some(NodeState::AwaitingInput) => self.prompt(InputKind::Answer(id)),
                            Some(NodeState::Queued) | Some(NodeState::Running) => {
                                self.prompt(InputKind::Steer(id))
                            }
                            Some(found) => {
                                self.refused("steer", pearl_core::Verb::Steer, id, found)
                            }
                            None => {}
                        }
                    }
                }
            }
            KeyCode::Char('n') => {
                if let Some(id) = self.target("nest") {
                    // A topic does not run, so it has no step to own. Both
                    // ways of adding work open it -- `a` at the end, `i` at the
                    // front -- and `a` is named because appending is the one
                    // that leaves the topic's own order alone. Saying this at
                    // the key is cheaper than a line that refuses on Return.
                    if self.focused_form().map(|(_, form)| form) == Some(Form::Topic) {
                        self.notice = Some(String::from(
                            "nest: a topic does not run; press a on it to add work",
                        ));
                        return;
                    }
                    // A settled task cannot grow work, and the words would be
                    // typed for nothing: the refusal belongs at the key.
                    match self.queue.get(id).map(|n| n.state) {
                        Some(NodeState::Queued)
                        | Some(NodeState::Running)
                        | Some(NodeState::Paused) => self.prompt(InputKind::Nest(id)),
                        Some(found) => self.refused("nest", pearl_core::Verb::Nest, id, found),
                        None => {}
                    }
                }
            }
            // The row cuts a long request where the glass ends; the whole of
            // it is one key away rather than nowhere.
            // Vim's `f` pages the queue, so the same verb is also reachable
            // with `F` there. The help and the row name whichever key the
            // style can actually press.
            KeyCode::Char('f') | KeyCode::Char('F') => {
                if let Some(id) = self.target("files") {
                    self.files_requested = Some(id);
                }
            }
            KeyCode::Char('v') => {
                self.read = true;
                self.read_at = 0;
                self.read_text = None;
                self.read_title = None;
            }
            // Rewrite the focused task where it stands. Moving it through the
            // hand would lose the two things this keeps: its place on the list
            // and the work already done on it.
            // With a task in hand `r` renames it. The rename used to sit on
            // `⏎`, which the queue's own level group already means "go inside
            // this task" -- one key cannot be two promises.
            KeyCode::Char('r') if self.hand.is_some() => {
                if self.hand_renameable() {
                    self.prompt(InputKind::EditHand);
                } else {
                    self.notice = Some(String::from(
                        "rename: a task in flight keeps its words until it stops",
                    ));
                }
            }
            KeyCode::Char('r') => {
                if let Some(id) = self.target("rewrite") {
                    // A settled task has nothing to rewrite: the line would
                    // take words the queue then hands back.
                    match self.queue.get(id).map(|n| n.state) {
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
            KeyCode::Char('t') => {
                // A second take would overwrite the first, and the first has
                // already left the queue: the words would be gone from both.
                if self.hand.is_some() {
                    self.notice = Some(String::from(
                        "take: a row is already in your hand; a places it, ␛ puts it back",
                    ));
                    return;
                }
                if let Some(id) = self.target("take") {
                    // A lift changes where a row stands and nothing else: a
                    // row at work goes on working in the hand, and one that
                    // was stopped lands stopped. Both `␠` and the row's work
                    // are the same before and after the move.
                    let outcome = self.queue.take(id);
                    if let Some((lifted, _)) = self.did("take", outcome) {
                        self.hand = Some(lifted);
                    }
                }
            }
            // One job: the effort key steps the effort whether or not a task
            // is in the hand. Enter opens the hand, where the footer says so.
            KeyCode::Char('e') => {
                // A key that stays put without a word is a key the human
                // presses four more times. It can stay put for two reasons:
                // the endpoint has no thinking setting at all (DeepSeek's
                // dialect is `Silent`), or every rung this one takes was
                // refused. Either way the notice says which, in the words
                // the list marks its own rows with, so the stepping key
                // and the list never tell different stories.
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
            // One key for one state: a task that is running or waiting stops,
            // and a task that is stopped goes on. Two keys said the same thing
            // and made the human read the row to know which one applied.
            KeyCode::Char(' ') => {
                if let Some(id) = self.target("pause") {
                    // A place has no state of its own: the key asks the work
                    // inside it, and says one word for all of it. Work in
                    // flight is not in that word -- a running part is stopped
                    // on the part itself.
                    if self.queue.get(id).is_some_and(|n| n.form == Form::Topic) {
                        let run = self.queue.parts_can_run(id);
                        let pause = self.queue.parts_can_pause(id);
                        if !run && !pause {
                            self.notice = Some(format!(
                                "pause: nothing in \"{}\" is waiting for this key; ␠ on a running part stops it",
                                self.title_of(id)
                            ));
                        } else if self.did("pause", self.queue.toggle_parts(id)).is_some() {
                            self.notice = Some(if run {
                                format!("\"{}\" runs its parts", self.title_of(id))
                            } else {
                                format!("\"{}\" stops its parts where they are", self.title_of(id))
                            });
                        }
                        return;
                    }
                    let stopped = matches!(
                        self.queue.get(id).map(|n| (n.state, n.held)),
                        Some((NodeState::Paused, _)) | Some((NodeState::Queued, true))
                    );
                    let outcome = if stopped {
                        self.queue.run(id)
                    } else {
                        self.queue.hold(id, "")
                    };
                    self.did("pause", outcome);
                }
            }
            // One key for the row in front of the cursor, and the row says
            // which reading it is. A finished row is reading material, not
            // work: stopping it takes the row away instead of refusing, so the
            // list can be cleared without another key. The reading comes from
            // `c_verb`, the same question the row's own word is drawn from --
            // this key used to go by the form alone, so on a finished topic it
            // took the row apart while the row said `cancel`.
            KeyCode::Char('c') => {
                if let Some(id) = self.target("cancel") {
                    if self.queue.get(id).is_some_and(|n| n.dropping) {
                        self.notice = Some(String::from(
                            "drop: this topic waits for its final merge before it leaves the list",
                        ));
                        return;
                    }
                    match self.c_verb(id) {
                        Some(pearl_core::Verb::Dissolve) => {
                            let outcome = self.queue.dissolve(id);
                            self.did("dissolve", outcome);
                        }
                        Some(pearl_core::Verb::Drop) => {
                            let title = self.title_of(id);
                            let worktree = self.queue.get(id).and_then(|n| n.worktree);
                            if let Some(wt) = worktree {
                                let path = std::path::PathBuf::from(&wt.path);
                                match pearl_tools::worktree::require(std::path::Path::new(&wt.repo))
                                {
                                    Ok(repo) => match pearl_tools::worktree::check_drop(
                                        &repo, &path, &wt.branch,
                                    ) {
                                        pearl_tools::worktree::DropCheck::Dirty => {
                                            self.notice = Some(format!(
                                                "drop: \"{title}\" has uncommitted changes in its worktree; commit or undo them first"
                                            ));
                                            return;
                                        }
                                        pearl_tools::worktree::DropCheck::Ready => {
                                            pearl_tools::worktree::remove_worktree(
                                                &repo, &path, &wt.branch,
                                            );
                                            let outcome = self.queue.finish_drop(id);
                                            if self.did("drop", outcome).is_some() {
                                                self.notice = Some(format!("dropped \"{title}\""));
                                            }
                                            return;
                                        }
                                        pearl_tools::worktree::DropCheck::Unmerged => {}
                                    },
                                    Err(_) => {}
                                }
                            }
                            let outcome = self.queue.withdraw(id);
                            if self.did("drop", outcome).is_some()
                                && self.queue.get(id).is_some_and(|n| n.dropping)
                            {
                                self.notice = Some(format!(
                                    "drop: \"{title}\" is merging its work before leaving the list"
                                ));
                            }
                        }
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
                // No row is chosen: the key is about every line, resuming the
                // paused work and waiting questions in all of them while the
                // held `⋄` rows that have not begun stay where they are.
                if self.hand.is_none() {
                    let resumed = self.queue.resume_stopped();
                    self.notice = Some(resume_said(&resumed));
                }
            }
            KeyCode::Enter => {
                // `⏎` belongs to the queue's level group -- "go inside this
                // task" -- and a lift does not borrow it: the hand renames
                // with `r` so that one key means one thing in both windows.
                if let Some(id) = self.target("drill in") {
                    let outcome = self.queue.narrow(id);
                    self.did("drill in", outcome);
                }
            }
            KeyCode::Char('u') | KeyCode::Backspace => self.step_out(),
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
        if let Some((was, mode, map)) = self.draft_keys.borrow().as_ref()
            && *was == style
            && *mode == vim
        {
            return std::rc::Rc::clone(map);
        }
        let map = std::rc::Rc::new(self.draft_map_of(style, vim));
        *self.draft_keys.borrow_mut() = Some((style, vim, std::rc::Rc::clone(&map)));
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
        if style == Keys::Vim && vim != pearl_vim::Mode::Insert {
            return map;
        }
        // `C-j` is a line feed on the wire; a terminal that cannot tell the
        // two apart sends it as `⏎` with Control, and one that can sends `j`.
        map.bind(Key::shift_enter(), Command::Break)
            .bind(Key::enter().ctrl(), Command::Break)
            .bind(Key::ch('j').ctrl(), Command::Break)
    }

    /// A key while the caret is in the draft. The style decides what the keys
    /// mean; the tables that answer that question live in `pearl-text`,
    /// `pearl-emacs` and `pearl-vim`, and this function is the host's half of
    /// the bargain: it hands the key over, and it does the two things an
    /// editor cannot do alone -- hand the form in, put it down when told.
    pub(super) fn handle_input_key(&mut self, key: KeyEvent) {
        // A Command/Windows/Super chord belongs to the terminal or the window
        // manager: it is never text, and typing it would put a letter in the
        // draft that the human never saw themselves press.
        if key
            .modifiers
            .intersects(KeyModifiers::SUPER | KeyModifiers::HYPER | KeyModifiers::META)
        {
            return;
        }
        // The shared clipboard is asked before any editor: the style's native
        // paste key (vim's `p`/`P`, emacs's `C-y`) carries OS words or pixels
        // into the draft, and an editor that keeps its own register still owns
        // every other key (ADR 110).
        if self.try_clipboard_paste(key) {
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let key = as_key(key, ctrl, alt);
        // `Tab` is the surface's own in every style except vim's Normal and
        // Visual modes, where it is vim's `C-i` jump forward. A word that
        // names paths is completed; a word that does not is the draft saying
        // nothing, and then `Tab` keeps its older meaning -- the keys go to
        // the work without touching the words.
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
        // The pane was drawn before this key arrived, so its last width is the
        // glass the editors should reflow to.
        let width = self.draft_width.get();
        self.emacs.set_width(width);
        self.vim.set_width(width);
        let style = self.settings.keys();
        // What the editor's register held before this key, and whether the
        // key completes a Vim yank. A key that does neither must leave the
        // system clipboard alone: comparing the register with the clipboard
        // afterwards cannot tell an old register apart from a fresh copy made
        // outside PEARL, and rewriting it would clobber that copy (ADR 110).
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
        match outcome {
            Outcome::Host(Command::Recenter) => {
                // One key cycles the same row through the three places emacs
                // names. Any other key starts over with the view following
                // the caret, which is how the draft behaved before C-l.
                self.recenter = Some(match self.recenter {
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
            _ => self.recenter = None,
        }
        // A yank this key made becomes the shared clipboard's words, so the
        // next paste from any style -- or outside PEARL -- gets the same text.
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
            self.notice = None;
        }
    }

    /// Put the draft down without losing it: the keys go back to the queue
    /// and `Tab` brings the caret back to the words. A line holding no words
    /// closes instead, because there is nothing to put down.
    pub(super) fn put_down(&mut self) {
        if !self.draft_holds_something() {
            return self.close_blank_draft();
        }
        let words = match &self.mode {
            Mode::Input(input) => {
                !input.draft.text().trim().is_empty() || !input.pictures.is_empty()
            }
            Mode::Normal => false,
        };
        if let Mode::Input(input) = &mut self.mode {
            input.focused = false;
            // A question put down is a question the human chose to leave for
            // later: the next frame must not hand it back to them.
            if let InputKind::Answer(id) = input.kind {
                self.declined.push(id);
            }
        }
        // An answer line may hold the question and no words yet. Saying the
        // words were kept would be a sentence about something that is not
        // there; what is there is the question, and it waits.
        self.notice = Some(String::from(if words {
            "the draft is kept: Tab back to it, ␛ drops it"
        } else {
            "the question waits: Tab back to it, ␛ drops it"
        }));
    }

    /// Open the line for a task that stopped to ask, when nothing holds it.
    ///
    /// A run that stops and says nothing leaves a still screen and no idea
    /// that the answer is the human's to type. The row carries the question,
    /// but a row is read only after the eye goes looking; the line that takes
    /// typing is where the eye already is. A draft being typed, a request in
    /// hand, or a question already refused keeps the line where it is.
    pub fn offer_question(&mut self) {
        if !matches!(self.mode, Mode::Normal) {
            return;
        }
        // A request in hand is a move half made: the line that carries it is
        // the one the human is looking at, and taking it away would undo a
        // placement they were in the middle of.
        if self.hand.is_some() {
            return;
        }
        let waiting = self.queue.awaiting_question(&self.declined);
        let Some((id, question)) = waiting else {
            return;
        };
        let _ = self.queue.focus_on(id);
        self.mode = Mode::Input(Input::new(InputKind::Answer(id), String::new()));
        self.notice = Some(question);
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
            self.notice = None;
            self.completion = None;
        }
    }

    /// The moves the focused task's answer ends with, in the order it named
    /// them: what the report draws on `M-1`..`M-3`.
    ///
    /// Read from the answer each time rather than kept in a field beside it: a
    /// second copy of the same three sentences would go stale the moment the
    /// task it belongs to changed, and `pearl_core::next::split` is the one
    /// reading of the block, for the drawing and for the key.
    /// Whether the focused task has an answer of its own: what a move has to be
    /// taken from, and what a refusal is worth saying about.
    pub(super) fn has_answer(&self) -> bool {
        match self.queue.focus() {
            Some(id) => self
                .queue
                .with_task(id, |node| node.and_then(|n| n.result.as_ref()).is_some()),
            None => false,
        }
    }

    pub fn next_moves(&self) -> Vec<String> {
        let answer = self.queue.focus().and_then(|id| {
            self.queue
                .with_task(id, |node| node.and_then(|n| n.result.clone()))
        });
        match answer {
            Some(answer) => pearl_core::next::split(&answer)
                .1
                .moves
                .into_iter()
                .map(|mv| mv.said)
                .collect(),
            None => Vec::new(),
        }
    }

    /// `M-<number>`: take the move the answer offered on that key into the line
    /// the human sends from.
    ///
    /// It is appended rather than sent, because the human decides what to do
    /// with it: `⏎` sends it as it stands, the keys of the editor edit it, and
    /// `␛` drops the whole line. Taking a move is the offer accepted, not the
    /// request made -- a key that sent would take the one decision the human
    /// asked to keep.
    pub(super) fn take_move(&mut self, number: usize) {
        // Spelled the way the human's own keyboard spells it: `M-3` under an
        // editor, `Alt-3` on a plain keyboard, one key either way.
        let key = format!("{}{number}", crate::view::key_name(self.settings.keys()));
        let moves = self.next_moves();
        let Some(said) = moves.get(number - 1).cloned() else {
            self.notice = Some(match (moves.is_empty(), self.has_answer()) {
                // A row with no answer yet is the ordinary case: the work has
                // not finished, so there is nothing it could have offered.
                (true, false) => {
                    format!("nothing to take on {key}: the focused task has no answer yet")
                }
                (true, true) => {
                    format!("nothing to take on {key}: this answer ended without naming any moves")
                }
                (false, _) => format!(
                    "nothing on {key}: this answer named {} move{} ({})",
                    moves.len(),
                    if moves.len() == 1 { "" } else { "s" },
                    (1..=moves.len())
                        .map(|n| format!("{}{n}", crate::view::key_name(self.settings.keys())))
                        .collect::<Vec<String>>()
                        .join(" "),
                ),
            });
            return;
        };
        match &mut self.mode {
            // A line the human is already writing takes the move at its end,
            // on a line of its own: two sentences joined by a space become one
            // request, and the human would be sending them both.
            Mode::Input(input) if takes_a_move(&input.kind) => {
                let end = input.draft.len_chars();
                input.draft.set_caret(end);
                if !input.draft.text().trim().is_empty() {
                    input.draft.break_line();
                }
                input.draft.insert(&said);
                self.completion = None;
                // Focus is left as it was. A human who pressed Tab gave the
                // keys back to the work on purpose, and a move taken while
                // reading is not the surface's cue to take them again.
                self.notice = Some(match input.focused {
                    true => String::from(
                        "the move is in the line after your words: ⏎ sends it, ␛ drops the line",
                    ),
                    false => String::from("the move is in the draft: Tab back to it, ␛ drops it"),
                });
            }
            // A draft open for something else -- a knob, an address, a title --
            // is not a place a request can go, and appending to it would be the
            // surface answering a question nobody asked.
            Mode::Input(_) => {
                self.notice = Some(format!(
                    "this line answers the surface, not the model: ␛ drops it, then {key} takes the move"
                ));
            }
            Mode::Normal => {
                // A move is the next thing to ask for, so it opens the line a
                // task is written on: appending it after the row under the
                // cursor, where the human was pointing when they asked.
                let mut input = Input::new(InputKind::Append, said);
                // The caret goes after the sentence rather than in front of
                // it: a move taken is a move about to be sent, and a hand that
                // changes a word should not first walk past the words it is
                // keeping.
                let end = input.draft.len_chars();
                input.draft.set_caret(end);
                self.mode = Mode::Input(input);
                self.notice = Some(String::from(
                    "the move is in the line: ⏎ sends it, Tab takes the keys to the work",
                ));
            }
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
        let Some(node) = self.queue.get(id) else {
            return;
        };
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
            // The moves' block is the surface's, not the answer's: the human
            // pastes this document somewhere that has no keys to press, where
            // three lines in a fence would be read as the model's words.
            doc.push_str(pearl_core::next::split(result).0);
            doc.push('\n');
        }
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
            return Some(String::from("Tab to return"));
        }
        // A query is where the hand is looking: its prompt and the letters
        // typed so far take the hint line over everything else, and disappear
        // the moment the query is confirmed or cancelled. The editor owns the
        // query; this side only draws it.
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
        // A half-typed Ex line, rectangle string and pending chord belong to
        // the editor, but the hand has to see them: the prompt is the only row
        // that says what the next key will complete.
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
        // A held task is a move half made: the ways to finish or undo it sit
        // on the line, because the row is behind the draft while it is open.
        if matches!(input.kind, InputKind::EditHand) && self.hand.is_some() {
            return Some(String::from("⏎ keep⋮ a place here⋮ i place first⋮ ␛ drop"));
        }
        // vim's Normal mode has no caret sign of its own, so the words being
        // readable would be the only way to tell it from Insert: the hint says
        // which one the keys are in.
        if self.vim_normal() {
            return Some(String::from("i insert"));
        }
        if input.draft.has_break()
            || !matches!(
                input.kind,
                InputKind::Append
                    | InputKind::InsertNow
                    | InputKind::Topic
                    | InputKind::Steer(_)
                    | InputKind::Nest(_)
                    | InputKind::Redirect(_)
                    | InputKind::EditHand
                    | InputKind::Aside
            )
        {
            return None;
        }
        // `C-j` is a break only where the terminal tells it apart from `C-m`;
        // elsewhere it arrives as Return and would hand the words in.
        let breakout = self.settings.keys() == Keys::Emacs && self.keys_capable;
        Some(String::from(match self.settings.keys() {
            Keys::Emacs if breakout => "C-j newline",
            _ if self.keys_capable => "S-⏎ newline",
            _ => "M-⏎ newline",
        }))
    }

    /// What the terminal can tell apart, as the surface last heard it.
    pub(super) fn draft_encoding(&self) -> Encoding {
        if self.keys_capable {
            Encoding::Enhanced
        } else {
            Encoding::Plain
        }
    }

    /// The editor keys this terminal cannot deliver, in words: empty when every
    /// key the style binds arrives as written.
    pub fn draft_note(&self) -> String {
        if self.settings.keys() == Keys::Plain {
            return String::new();
        }
        // The table the keys will actually meet, not the editor's default one:
        // what the host binds on top is the host's to declare.
        let missing = self.draft_map().unreachable(self.draft_encoding());
        if missing.is_empty() {
            return String::new();
        }
        let said: Vec<String> = missing
            .iter()
            .take(3)
            .map(|entry| format!("{} {}", speak(&entry.key), entry.why))
            .collect();
        format!("this terminal cannot send {}", said.join("; "))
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
        // The furniture keeps one column of margin; the draft is furniture
        // while it is being written, so it keeps the same column.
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
/// (`pearl_core::Resumed`), never from counting events: a topic opens for its
/// parts and runs nothing, and a row a launch both held and paused is one row.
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
