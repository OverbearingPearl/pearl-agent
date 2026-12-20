//! picker --- the lists, the prompts and the placement of a request.
//!
//! A setting chosen from a list, a draft committed into the queue, and a row
//! put back in a new place: the forms that turn a choice into a queue edit.

use super::*;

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
                // A rung the endpoint refused keeps its row and gains a word.
                // Deleting it would hide the one thing this screen knows that
                // the human does not: why the word they want is not in force.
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
            Pick::Model => self.model_rows(),
            Pick::Endpoint(_) => {
                // The rows are what the eye reads, so the empty address is
                // spelled out here and read back as empty on Enter.
                let rows: Vec<(String, String, Option<&str>)> = self
                    .endpoint_choices()
                    .iter()
                    .map(|e| self.endpoint_row(e))
                    .collect();
                // The house is the first column and every row has one, so the
                // column is as wide as the longest name in this list rather
                // than a guess. Addresses line up under each other for the
                // same reason: the eye reads a column, not a paragraph.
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
                // The last row is not an address at all: it is the act of
                // naming one the list does not have.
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
        // The launch endpoint answers to the first row: offering the address it
        // sends to a second time, under its URL, would be two rows for one
        // place -- and the eye would have no way to know they are the same.
        let launch = pearl_core::catalog::normalize_endpoint(&self.launch);
        // The machines a key already exists for come before the houses the
        // human has not paid: the list is a list of places they can go, and
        // these are the ones they have already been to.
        for address in &self.suggested {
            if address != &launch && !rows.contains(address) {
                rows.push(address.clone());
            }
        }
        for address in pearl_core::catalog::WELL_KNOWN {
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
            let launch = pearl_core::catalog::normalize_endpoint(&self.launch);
            // Which address the launch endpoint is, when this surface was
            // told: a row that says only "the launch" makes the human guess.
            return match launch.is_empty() {
                true => (String::from("-"), String::from("the launch endpoint"), None),
                false => (
                    self.house(&launch),
                    pearl_core::catalog::wire_url(&launch),
                    Some("the launch endpoint"),
                ),
            };
        }
        // The list shows where the request goes, not the half of it the
        // config stores: `/chat/completions` is what the provider appends,
        // and an address the eye cannot see the end of is one it has to
        // trust.
        (
            self.house(endpoint),
            pearl_core::catalog::wire_url(endpoint),
            None,
        )
    }

    /// The house an address belongs to, as one word the human already meets in
    /// the header and in the name of the key: `api.deepseek.com` is `deepseek`.
    pub(super) fn house(&self, endpoint: &str) -> String {
        pearl_core::catalog::house_of(endpoint).unwrap_or_else(|| String::from("local"))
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
            Pick::Effort => {
                let word = self.settings.effort().map(|e| e.as_str()).unwrap_or("auto");
                // The row may carry its reason after the word, so the word is
                // what is compared, not the line.
                self.picker_rows()
                    .iter()
                    .position(|r| r.split_whitespace().next() == Some(word))
                    .unwrap_or(0)
            }
            Pick::Window => {
                let now = self.settings.window();
                Settings::windows()
                    .iter()
                    .position(|w| *w == now)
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
        }
    }

    /// Open the values of one setting, on the value already in force.
    pub(super) fn open_picker(&mut self, kind: Pick) {
        self.pick_kind = kind;
        self.picker = Some(self.picker_start());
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

    /// Keys while the model list is open. The rows are the product's own
    /// letters, so they mean the same thing here as anywhere else.
    pub(super) fn handle_picker_key(&mut self, key: KeyEvent) {
        let rows = self.picker_rows().len();
        let at = self.picker.unwrap_or(0);
        let style = self.settings.keys();
        let up = matches!(key.code, KeyCode::Up)
            || (style == Keys::Vim && key.code == KeyCode::Char('k'))
            || (style == Keys::Emacs
                && key.code == KeyCode::Char('p')
                && key.modifiers.contains(KeyModifiers::CONTROL));
        let down = matches!(key.code, KeyCode::Down)
            || (style == Keys::Vim && key.code == KeyCode::Char('j'))
            || (style == Keys::Emacs
                && key.code == KeyCode::Char('n')
                && key.modifiers.contains(KeyModifiers::CONTROL));
        self.notice = None;
        match key.code {
            // The lists wrap: the address list is as long as the houses a
            // human has heard of, and a cursor that stops at the last row
            // makes the bottom of it the most expensive row to reach.
            _ if up => self.picker = Some(if at == 0 { rows - 1 } else { at - 1 }),
            _ if down => self.picker = Some((at + 1) % rows),
            KeyCode::Enter => {
                let said = match self.pick_kind {
                    Pick::Model => self.settings.choose(at + 1).map(|_| String::new()),
                    Pick::Effort => {
                        let row = self.picker_rows().get(at).cloned().unwrap_or_default();
                        let word = row.split_whitespace().next().unwrap_or("auto");
                        self.settings.apply(&format!("effort {word}"))
                    }
                    Pick::Window => {
                        let size = Settings::windows().get(at).copied().unwrap_or(0);
                        self.settings.apply(&format!("window {size}"))
                    }
                    Pick::Endpoint(row) => {
                        // Choosing an address moves to the id, and the last
                        // row is the one address the list cannot name.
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
            KeyCode::Char('d') if self.pick_kind == Pick::Model => {
                let said = self.settings.apply(&format!("remove {}", at + 1));
                self.notice = Some(match said {
                    Ok(s) | Err(s) => s,
                });
                // The list stays open -- dropping several rows is one sitting
                // -- but its cursor cannot point past what is left.
                let left = self.settings.candidates().len();
                self.picker = Some(at.min(left.saturating_sub(1)));
            }
            KeyCode::Char('a') if self.pick_kind == Pick::Model => {
                // One thing on the screen at a time: a list drawn over the
                // typing line ate every letter the human pressed next, which
                // is what "a does nothing" looked like.
                // A row is chosen in two stages: the address first, from the
                // ones already in use or typed, then the id against it.
                self.open_picker(Pick::Endpoint(None));
            }
            KeyCode::Char('e') if self.pick_kind == Pick::Model => {
                self.open_picker(Pick::Endpoint(Some(at)));
            }
            KeyCode::Esc | KeyCode::Char('q') => self.picker = None,
            KeyCode::Char('M') if self.pick_kind == Pick::Model => self.picker = None,
            KeyCode::Char('E') if self.pick_kind == Pick::Effort => self.picker = None,
            KeyCode::Char('W') if self.pick_kind == Pick::Window => self.picker = None,
            _ => {}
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
            wire = pearl_core::catalog::wire_url(&endpoint);
            wire.as_str()
        };
        self.notice = Some(match row {
            Some(_) => format!("model id for {where_}"),
            None => format!("model id {where_} serves"),
        });
        self.mode = Mode::Input(Input::new(InputKind::ModelOf { row, endpoint }, model));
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
    }

    pub(super) fn prompt(&mut self, kind: InputKind) {
        // One draft at a time: a second one would replace words the human may
        // still want, so the surface says where they are instead.
        if matches!(self.mode, Mode::Input(_)) {
            self.notice = Some(String::from(
                "a draft is open: Tab back to it, or ␛ to drop it",
            ));
            return;
        }
        let buffer = match &kind {
            InputKind::EditHand => self.hand_title().unwrap_or_default(),
            // Rewriting starts from what the task says now: an edit of one
            // clause is not worth an empty line.
            InputKind::Redirect(id) => self
                .queue
                .get(*id)
                .map(|n| n.title.clone())
                .unwrap_or_default(),
            _ => String::new(),
        };
        self.mode = Mode::Input(Input::new(kind, buffer));
    }

    /// Hold a refused sentence -- as a task of its own, if the row has settled.
    ///
    /// A row that finishes while the words are being typed is the one refusal
    /// with no useful second try: the aim cannot come back, and typing the
    /// sentence again is the human paying for a race they did not run. The
    /// words were worth saying, so they become a task a `Tab` and an `Enter`
    /// away, and the notice says so -- a kept sentence with no way home is a
    /// lost one.
    pub(super) fn keep_aimed_draft(&mut self, kind: InputKind, aim: NodeId, text: String) {
        let settled = self.queue.get(aim).map(|n| n.is_settled()).unwrap_or(true);
        if !settled {
            self.keep_draft(kind, text);
            return;
        }
        self.keep_draft_saying(
            InputKind::Append,
            text,
            "the words are kept as a new task: Tab back, Enter adds it",
        );
    }

    /// Put words back on the line, put down, after the queue refused them.
    ///
    /// A refusal that eats the sentence makes the human type it twice to learn
    /// something once; kept, the words are there for a retry or a different
    /// task, and `␛` still lets them go.
    pub(super) fn keep_draft(&mut self, kind: InputKind, text: String) {
        self.keep_draft_saying(kind, text, "the words are kept: Tab back to them");
    }

    pub(super) fn keep_draft_saying(&mut self, kind: InputKind, text: String, said: &str) {
        // A refusal of nothing took nothing: there is no sentence to put back
        // on the line, and the refusal's own words are the whole of the news.
        if text.trim().is_empty() {
            return;
        }
        let pictures = match &self.mode {
            Mode::Input(old) => old.pictures.clone(),
            Mode::Normal => Vec::new(),
        };
        let mut input = Input::new(kind, text);
        input.pictures = pictures;
        input.focused = false;
        self.mode = Mode::Input(input);
        if let Some(notice) = &self.notice {
            self.notice = Some(format!("{notice} -- {said}"));
        }
    }

    /// Copy staged pictures into the row's scratch and attach them. Returns
    /// how many made it: a failed copy must not silently drop a picture the
    /// human can no longer see in the draft.
    pub(super) fn attach_staged(&mut self, id: NodeId, pictures: Vec<StagedImage>) -> usize {
        let mut attached = Vec::new();
        for staged in pictures {
            let path = std::env::temp_dir().join(format!(
                "pearl-image-{}-{}-{}",
                std::process::id(),
                id,
                staged.reference.label
            ));
            if std::fs::write(&path, &staged.bytes).is_ok() {
                let mut reference = staged.reference;
                reference.path = path;
                attached.push(reference);
            }
        }
        if attached.is_empty() {
            return 0;
        }
        let count = attached.len();
        let outcome = self.queue.attach_images(id, attached);
        if self.did("attach", outcome).is_some() {
            count
        } else {
            0
        }
    }

    pub(super) fn commit_input(&mut self) {
        self.completion = None;
        self.picture_picker = false;
        // `did` clears the notice on a successful verb. A repeated picture is
        // a fact about the bytes, not about the last key, so carry it past
        // the commit instead of letting the ordinary attachment line bury it.
        let repeat_notice = self
            .notice
            .clone()
            .filter(|said| said.contains("earlier row"));
        let Mode::Input(input) = std::mem::replace(&mut self.mode, Mode::Normal) else {
            return;
        };
        let aim = input.kind.aim();
        let pictures = input.pictures.clone();
        let answering = matches!(input.kind, InputKind::Answer(_));
        // An answer wakes the runner. Attach before that wake, or the round
        // can ask for the picture in the same breath the human supplied it.
        let early = if answering {
            aim.map(|id| self.attach_staged(id, pictures.clone()))
                .unwrap_or(0)
        } else {
            0
        };
        let mut text = input.draft.into_text();
        if answering && text.trim().is_empty() && !pictures.is_empty() {
            let names = pictures
                .iter()
                .map(|p| format!("图{} {}", p.reference.label, p.reference.name))
                .collect::<Vec<_>>()
                .join(", ");
            text = format!("here is the picture: {names}");
        }
        match input.kind {
            InputKind::Topic => {
                // A line of work starts at the root, whatever level the words
                // beside it would land on: `A` is not another way to add a
                // part, it is the key that starts a new one.
                self.place_in_view("topic", Request::topic(text), Position::Root);
            }
            InputKind::Append => {
                // The row under the cursor is the place: this is the row after
                // that one, standing on the level that row stands on. Inside a
                // topic that is a part after the cursor's part; at the root it
                // is a row after the cursor's row.
                self.place_in_view("append", Request::task(text), Position::After);
            }
            InputKind::InsertNow => {
                // One place with two ends: `i` is the front of the level the
                // cursor's row stands on, `a` the back of that same row -- so
                // inside a topic both land among its parts, one at the front
                // and one just after the part under the cursor.
                self.place_in_view("insert", Request::task(text), Position::Now);
            }
            InputKind::Steer(id) => {
                let outcome = self.queue.steer(id, text.clone());
                if self.did("steer", outcome).is_none() {
                    // The task changed while the words were being typed: the
                    // refusal is the news, not a reason to eat the sentence.
                    self.keep_aimed_draft(InputKind::Steer(id), id, text);
                }
            }
            InputKind::Answer(id) => {
                // Answering ends the refusal: the next question this task
                // asks is a new one, and refusing it too would be silencing
                // a conversation the human just joined.
                self.declined.retain(|held| *held != id);
                let outcome = self.queue.answer(id, text.clone());
                if self.did("answer", outcome).is_none() {
                    // The row moved while the answer was being written. Undo
                    // the early attachment and put the whole draft back: a
                    // human who pasted a picture must not have to find it
                    // again on disk.
                    if early > 0 {
                        for staged in &pictures {
                            let _ = self.queue.detach_image(id, &staged.reference.label);
                        }
                    }
                    if !pictures.is_empty() {
                        let mut input = Input::new(InputKind::Answer(id), text);
                        input.pictures = pictures.clone();
                        input.focused = false;
                        self.mode = Mode::Input(input);
                    }
                }
            }
            InputKind::Nest(id) => {
                let outcome = self
                    .queue
                    .add_child(id, text.clone())
                    .map(|(_, events)| events);
                if self.did("nest", outcome).is_none() {
                    self.keep_draft(InputKind::Nest(id), text);
                }
            }
            InputKind::Redirect(id) => {
                let outcome = self.queue.redirect(id, text.clone());
                if self.did("rewrite", outcome).is_none() {
                    self.keep_aimed_draft(InputKind::Redirect(id), id, text);
                }
            }
            InputKind::EditHand => {
                // The node is in the tree while it is in the hand, so editing
                // its words is renaming it -- which is also what `r` does to a
                // topic: a topic is a label, and naming it is the edit.
                if let Some(id) = self.hand {
                    let outcome = self.queue.retitle(id, text);
                    self.did("edit", outcome);
                }
            }
            InputKind::Aside => {
                // A question with no words is not a question: sending it would
                // spend a provider round on nothing and answer a blank line.
                if text.trim().is_empty() {
                    self.notice = Some(String::from("btw: needs a question first"));
                } else if self.aside.as_ref().is_some_and(|a| a.is_asking()) {
                    // One aside at a time. A second slot for a question still
                    // out would be a queue in disguise, and the aside is the
                    // one move on this surface that promises it is never a
                    // queue. Esc here closes the draft, not the wait, so the
                    // notice names ending the wait the way it is really taken.
                    self.notice = Some(String::from(
                        "still waiting on the last one -- Esc on the empty line ends the wait",
                    ));
                    self.keep_draft(InputKind::Aside, text);
                } else {
                    self.aside = Some(Aside::new(text.trim().to_string()));
                }
            }
            InputKind::Config => match self.settings.apply(&text) {
                Ok(said) => self.notice = Some(said),
                Err(why) => self.notice = Some(why),
            },
            InputKind::Scope => {
                if text.trim().is_empty() {
                    self.notice = Some(String::from("scope needs a path"));
                } else {
                    self.notice = Some(match self.scope.include(text.trim()) {
                        Ok(said) => said,
                        Err(why) => why,
                    });
                }
            }
            InputKind::Endpoint(row) if text.trim().is_empty() || text.trim() == "-" => {
                // Nothing typed is the launch endpoint: the second stage must
                // still be reachable, because a model id alone is the row a
                // human adds most often.
                self.open_model_stage(row, String::new());
            }
            InputKind::Endpoint(row) => {
                // The address is read, not parsed: a whole request URL, a
                // missing scheme, or another API's path all name a base, and
                // the human is told what it became. Only an address pearl
                // cannot speak to at all sends them back to the list.
                match pearl_core::catalog::complete_endpoint(text.trim()) {
                    Err(why) => {
                        self.notice = Some(why);
                        self.open_picker(Pick::Endpoint(row));
                    }
                    Ok(done) => match pearl_core::catalog::protocol_complaint(&done.endpoint) {
                        Some(why) => {
                            self.notice = Some(why);
                            self.open_picker(Pick::Endpoint(row));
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
                    // The notice names the resolved row -- `openai/gpt-4o`
                    // -- so the human sees what the endpoint made of it. A row
                    // just added is the row the human meant to use: it becomes
                    // the choice here, because the alternative is a second
                    // trip through a list whose new row is at the bottom.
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
                    Err(why) => self.notice = Some(why),
                }
            }
        }
        // Staged pictures become row facts only when the words land. A row
        // that refused the steering kept its draft, so its pictures stay in
        // memory with the words rather than being copied to disk somewhere
        // the human cannot see. An answer attached them before the wake and
        // is counted already.
        let attached = if early > 0 {
            early
        } else if !pictures.is_empty()
            && matches!(self.mode, Mode::Normal)
            && let Some(id) = aim
        {
            self.attach_staged(id, pictures)
        } else {
            0
        };
        if attached > 0 {
            self.notice = Some(format!("attached {attached} picture(s) to this row"));
        }
        if let Some(said) = repeat_notice {
            self.notice = Some(said);
        }
    }

    /// Put a task where the act says, and look at it. The human named this
    /// task, so it is the one in front of them: the list puts it where the act
    /// says and the cursor goes with it. Leaving the cursor behind meant the
    /// report beside the list described the task before the one just typed.
    pub(super) fn place_in_view(&mut self, verb: &str, request: Request, position: Position) {
        // Read before the row lands: `place` clears what the level was said
        // for, and the sentence below is about the place it landed in.
        let level = match position {
            Position::Root => None,
            _ => self.queue.level(),
        };
        // Words typed here are the human's to start. A task lands waiting, so a
        // list can be composed before any of it is paid for; a topic is a place
        // and has no round to start, so it lands like a place.
        let outcome = if request.form == Form::Task {
            self.queue.place_held(request, position)
        } else {
            self.queue.place(request, position)
        };
        // Whether the row waits is the tree's answer, not the form's: a task
        // typed anywhere waits for `␠`, and a topic is a place with no round
        // to start.
        let landed = outcome.as_ref().ok().map(|(id, _)| *id);
        if let Some(id) = landed {
            let _ = self.queue.focus_on(id);
        }
        let waits = landed.and_then(|id| self.queue.get(id)).is_some_and(|n| {
            n.state == NodeState::Paused
                || (n.state == NodeState::Queued && n.held)
                || n.state == NodeState::AwaitingInput
        });
        let said = match verb {
            "append" => "added",
            "insert" => "inserted",
            "topic" => "started",
            other => other,
        };
        if self.did(verb, outcome).is_some() {
            self.notice = Some(self.landed(said, level, waits));
        }
    }

    /// `a`/`i` with a task in the hand: put it where the level says.
    ///
    /// The level is the one the row would be typed on -- the row under the
    /// cursor, or the one a step out named -- and the act is the end of it or
    /// its front. A topic in the hand over a topic is not a place but a merge,
    /// and a merge takes a name off the list, so it is asked for twice.
    pub(super) fn place_hand(&mut self, position: Position) {
        let Some(id) = self.hand.take() else {
            self.notice = Some(String::from("place: the hand is empty; take a task first"));
            return;
        };
        let held = self.queue.get(id).map(|n| n.form);
        let empty = self.queue.get(id).is_some_and(|n| n.children.is_empty());
        let host = self.queue.level();
        // A topic is a root: beside the work of another topic it would be a
        // topic inside a topic, which is not a place. Only a topic is a place
        // two topics can be dropped onto as a merge; every other level is a
        // list the hand can land on, and the key that fixes it is the one that
        // says the level, with the hand kept where it is.
        let host_topic = host.filter(|h| self.queue.get(*h).is_some_and(|n| n.form == Form::Topic));
        if let (Some(Form::Topic), Some(host)) = (held, host_topic) {
            if empty {
                self.notice = Some(String::from(
                    "a topic is a root: u steps out of it, then a puts it beside the work",
                ));
                self.hand = Some(id);
                return;
            }
            if self.merge_asked != Some((id, host)) {
                self.merge_asked = Some((id, host));
                self.notice = Some(format!(
                    "a here merges \"{}\" into \"{}\": {} part(s) move in and its name goes; a again",
                    self.title_of(id),
                    self.title_of(host),
                    self.queue.get(id).map(|n| n.children.len()).unwrap_or(0)
                ));
                self.hand = Some(id);
                return;
            }
            let held_title = self.title_of(id);
            let outcome = self.queue.place_node(id, Position::Into(host));
            if self.did("merge", outcome).is_some() {
                self.merge_asked = None;
                self.notice = Some(format!(
                    "merged \"{held_title}\" into \"{}\"",
                    self.title_of(host)
                ));
            } else {
                self.hand = Some(id);
            }
            return;
        }
        // Read before the move: a settled row dropped into a line is an
        // answer the human is filing, and the line says so.
        let settled = self.queue.get(id).is_some_and(|n| n.is_settled());
        let outcome = self.queue.place_node(id, position);
        match self.did("place", outcome) {
            // A refused placement must not swallow the hand: the node stays
            // lifted, and it is still theirs to put somewhere else.
            None => self.hand = Some(id),
            Some(_) => {
                // A move is a place change: the row keeps whatever it was
                // doing, so the line says where it went and nothing about
                // starting or stopping it.
                let mut line = self.landed("placed", host, false);
                if settled {
                    line.push_str("; the row had already finished");
                }
                if self.queue.can_undo_move() {
                    line.push_str("; Z undoes the move");
                }
                self.notice = Some(line);
            }
        }
    }

    /// The words of the thing in the hand, read from the tree: the hand holds
    /// a node, so the footer always shows what the node says now.
    /// The form of the row in the hand, or nothing when the hand is empty.
    pub fn hand_form(&self) -> Option<Form> {
        self.hand.and_then(|id| self.queue.get(id)).map(|n| n.form)
    }

    pub fn hand_title(&self) -> Option<String> {
        self.hand
            .and_then(|id| self.queue.get(id))
            .map(|n| n.title.clone())
    }

    /// How many rows a runner is working in this instant: a row in flight,
    /// and nothing else. A row that stopped on a question, was set aside by
    /// the human, or settled is a row no runner is holding: quitting leaves
    /// the queue as it stands, and a row that is not moving is still there to
    /// be started or resumed next time. Only a call in flight would be walked
    /// out on, and that is what the refusal is for.
    /// `q` and `C-c` read this so neither can walk out on a runner that is
    /// working.
    pub(super) fn running_tasks(&self) -> usize {
        self.queue
            .view()
            .iter()
            .filter(|n| n.state == NodeState::Running)
            .count()
    }

    /// Refuse to leave while a runner is still working: a surface that quits
    /// takes the runner with it, and the rows are the human's to cancel, not
    /// the terminal's to abandon. The way out is one key per row, and then
    /// `q` and `C-c` mean what they say.
    ///
    /// The sentence is written once. `q` and `C-c` are two doors into the same
    /// refusal, and two copies of a sentence about the same state are two
    /// sentences that drift apart. Answers whether it refused.
    pub(super) fn quit_refused(&mut self) -> bool {
        let live = self.running_tasks();
        if live == 0 {
            return false;
        }
        self.notice = Some(format!(
            "quit: {live} {} still running; c cancels the row under the cursor, and q or C-c quits once nothing is running",
            if live == 1 { "task is" } else { "tasks are" }
        ));
        true
    }
}
