//! status --- the rows, the legend, the pictures and the prompt line.
//!
//! What the screen reads out of the state to draw: header and footer items,
//! the key groups, the report and help pages, and the clipboard's pictures.

use super::*;

use crate::fit;

impl App {
    /// What is in force, in one line. A knob nobody can read is a knob nobody
    /// trusts: the human has to see the model and the window they are on.
    /// The status row as whole items, most important first, so a narrow
    /// window drops readings rather than cutting them in half.
    /// The one header line: the name, what it is talking to, where it stands,
    /// and what it has cost. Most important first, so a narrow window drops
    /// readings rather than cutting them.
    pub fn header_items(&self) -> Vec<String> {
        let mut items = vec![wordmark().to_string()];
        let s = self.settings_items();
        // model, ctx, think and the keyboard lead; the ground follows the
        // settings, because the keys a person reaches for while the window is
        // on their mind matter more than the directory they read once a day.
        items.extend(s.iter().take(4).cloned());
        items.extend(self.place_items());
        items.extend(s.iter().skip(4).cloned());
        items
    }

    /// What `c` does to the row at hand, chosen by the queue's own table.
    ///
    /// One key, three readings, and the row names the one this row takes: a
    /// place nobody has touched is taken apart and its parts stand where it
    /// stood, a line under way is stopped whole, and a settled row leaves the
    /// list. Dissolve comes first because it is the reading that keeps the
    /// work: where two would be taken -- a topic with nothing in it is both
    /// dissolvable and cancellable -- the one that leaves the parts on the
    /// list is the one a hand can still take back, and the other is one
    /// keystroke away when the parts have started.
    ///
    /// The row and the key both ask this, so a row that says `c dissolve` is a
    /// key that dissolves: written twice, the two answers drifted into a line
    /// that promised to stop a topic it went on to take apart.
    pub(super) fn c_verb(&self, id: NodeId) -> Option<pearl_core::Verb> {
        if self.queue.get(id).is_some_and(|n| n.dropping) {
            return None;
        }
        [
            pearl_core::Verb::Dissolve,
            pearl_core::Verb::Cancel,
            pearl_core::Verb::Drop,
        ]
        .into_iter()
        .find(|verb| self.queue.can(id, *verb))
    }

    /// What the row calls this key, given the task the cursor is on.
    ///
    /// The row is the keyboard of one task: a key that the queue would refuse
    /// is not offered, and a key whose work depends on the state is called what
    /// it does to this one. The table in `pearl-core` decides whether a verb
    /// would be taken, so the row cannot promise what the queue would refuse;
    /// the words are the surface's own, because "steer" and "answer" are two
    /// readings of one key and only the screen knows which reading applies.
    ///
    /// With nothing focused there is no task to describe, so the row falls back
    /// to what a queued task offers -- the shape the human meets first.
    pub(super) fn row_label(&self, verb: &Verb) -> Option<String> {
        use pearl_core::{NodeState, Verb as Act};
        let Some(row) = verb.row else { return None };
        let key = styled_key(verb, self.settings.keys());
        let spell = |said: &str| -> String {
            if key == verb.keys {
                String::from(said)
            } else {
                said.replacen(verb.keys, key, 1)
            }
        };
        // A row in the hand is a different keyboard. Every key below is
        // refused while the move is half made, so the row offers the ones that
        // finish it -- and calls them what they do to the held row, because `r`
        // retypes the row in the hand and not the row under the cursor.
        if self.hand.is_some() {
            let held_topic = self.hand_form() == Some(Form::Topic);
            let over_topic = self
                .queue
                .level()
                .is_some_and(|id| self.queue.get(id).is_some_and(|n| n.form == Form::Topic));
            return match verb.keys {
                // A topic over a topic is a merge only when it has parts to
                // merge; an empty one has no place here and the row says so
                // with the words it prints for `a`.
                "a" if held_topic && over_topic => None,
                "a" => Some(String::from("a place")),
                // A topic cannot stand inside a topic, so a first part is not
                // an answer over one either.
                "i" if held_topic && over_topic => None,
                "i" => Some(String::from("i first")),
                // `A` turns the held row into a topic. The queue says whether
                // that row can take it: a topic already is one, and work in
                // flight has to settle first. Both the key and this row ask
                // the same question, so the row cannot promise a refusal.
                "A" => self.hand.and_then(|id| {
                    self.queue
                        .can_promote(id)
                        .then_some(String::from("A topic"))
                }),
                "r" if self.hand_renameable() => Some(String::from("r rename")),
                "r" => None,
                "␛" => Some(String::from("␛ put back")),
                // Over a topic there is nothing to step into: the key that
                // answers is the step out.
                "⏎|u" if held_topic && over_topic => Some(String::from("u steps out")),
                "⏎|u" => Some(String::from(row)),
                _ => None,
            };
        }
        let Some(id) = self.focused() else {
            // Nothing is under the cursor, so the row is the keys that need no
            // row: the two that make one, the one that puts it first, the way
            // out of a level, and the ones that change the screen or the
            // settings. Every other word would answer "nothing is focused",
            // and a row is a keyboard, not a preview of one.
            return match verb.keys {
                "a" | "i" | "d" | "/" | "T" | "S" | ":" | "1|2|3" => Some(spell(row)),
                // `A` makes a new root wherever the cursor stands, so with
                // nothing focused it is still a key the human can press.
                "A" => Some(spell(row)),
                // `!` is about the whole list, so it does not need a row under
                // the cursor: an empty cursor over a resumed list is the most
                // likely place to want every line let go.
                "!" => self.queue.can_resume_stopped().then(|| spell(row)),
                "Z" => self.queue.can_undo_move().then(|| spell(row)),
                // `u` leaves a level and `⏎` needs a row to go into; the pair
                // is one label, so it is shown only while the step out is a
                // real move.
                "⏎|u" if self.queue.scope().is_some() => Some(String::from("u out")),
                _ => None,
            };
        };
        let found = self.queue.get(id);
        let is_topic = found.as_ref().is_some_and(|n| n.form == Form::Topic);
        let label = match verb.keys {
            // The hand's own key: with nothing in it, `␛` closes something and
            // is not one of the row's words.
            "␛" => None,
            // `A` on a row (no hand) makes a new root topic, and it does so
            // from inside a topic too: the landing place is the root's end,
            // not the row under the cursor, so the key is always offered.
            "A" => Some(row),
            "t" => self.queue.can(id, Act::Take).then_some(row),
            "s" => match found.map(|n| n.state) {
                Some(NodeState::AwaitingInput) => Some("s answer"),
                _ if self.queue.can(id, Act::Steer) => Some("s steer"),
                _ => None,
            },
            "r" => self.queue.can(id, Act::Rewrite).then_some("r rewrite"),
            "c" => match self.c_verb(id) {
                Some(Act::Dissolve) => Some("c dissolve"),
                Some(Act::Drop) => Some("c drop"),
                Some(_) => Some("c cancel"),
                None => None,
            },
            "␠" if is_topic => {
                // A place has no state of its own: the word is about its
                // parts, and the same key says it for all of them.
                if self.queue.parts_can_run(id) {
                    Some("␠ run")
                } else if self.queue.parts_can_pause(id) {
                    Some("␠ pause")
                } else {
                    None
                }
            }
            "␠" => {
                // Run first: a stopped task is one key from going on, and a
                // held queued task is stopped too -- hold would be a no-op.
                if self.queue.can(id, Act::Run) {
                    Some("␠ run")
                } else if self.queue.can(id, Act::Hold) {
                    Some("␠ pause")
                } else {
                    None
                }
            }
            "R" => self.queue.can(id, Act::Retry).then_some(row),
            // `!` is about the whole list, not the row under the cursor: it is
            // offered whenever any row anywhere is held, paused or waiting.
            "!" => self.queue.can_resume_stopped().then_some(row),
            // A row is only offered the key that takes a move back when there
            // is a move to take back: the row is a keyboard, and a key it
            // would refuse is not on it.
            "Z" => self.queue.can_undo_move().then_some(row),
            // The level keys are the row's only while a move is half made:
            // the rest of the time the prompt says where the words land, and
            // two more words on the row would be furniture.
            "⏎|u" => None,
            _ => Some(row),
        };
        label.map(spell)
    }

    /// The keys in the order a hand reaches for them, grouped by what the hand
    /// is doing. The order is the row's own (`ROW_GROUPS`), not the table's:
    /// the row is fitted from its end, so the group that rides last is the
    /// group a narrow window yields first.
    ///
    /// The knobs M, E and W are not here. The header already prints each with
    /// its key beside the reading it changes, which is a better place to learn
    /// it than a list of letters.
    pub fn key_groups(&self) -> Vec<(&'static str, Vec<String>)> {
        let mut groups: Vec<(&'static str, Vec<String>)> = Vec::new();
        for group in ROW_GROUPS {
            // The row carries what acts on the queue; what moves a window is
            // written on that window's own rule, so the look seat here is only
            // whatever verbs the row has room for (today, the panes key).
            let items: Vec<String> = VERBS
                .iter()
                .filter(|verb| !verb.tail && verb.group == group)
                .filter_map(|verb| self.row_label(verb))
                .collect();
            if !items.is_empty() {
                groups.push((group, items));
            }
        }
        groups
    }

    /// The two keys the row keeps at its end: the way to the whole table and
    /// the way out. They are words the row is not allowed to drop, so a narrow
    /// window loses readings before it loses the exit.
    pub fn tail_items(&self) -> Vec<String> {
        // The way in is the one key the table cannot teach, because the table
        // is what it opens; the way out is a row like any other.
        let mut items = vec![String::from("? keys")];
        // Quitting with a task in the hand is refused -- the words would be
        // lost -- and quitting over a runner that is still working is refused
        // too, so the row offers `q` only when the key would be taken: a row
        // that shows a quit it will turn down is a row that lies.
        if self.hand.is_none() && self.running_tasks() == 0 {
            items.extend(
                VERBS
                    .iter()
                    .filter(|v| v.tail)
                    .filter_map(|v| v.row.map(String::from)),
            );
        }
        items
    }

    /// The same groups as the row, in the table's order, each key given the
    /// sentence that says what it does -- in both languages, because the
    /// screen can be read in either and a translation invented at draw time
    /// is a translation that drifts. The order is the table's and not the
    /// row's (`ROW_GROUPS`) because here a group is a page, and a page is
    /// found by scrolling rather than by being early.
    ///
    /// The English is written for someone who has never read this repository,
    /// and the Chinese is written for someone who has never read it in
    /// English: neither is the other's shadow. A word this project invented --
    /// the hand, level, steer, nest -- is explained where it is used, because
    /// a glossary the reader has to open first is a key they never press.
    /// The report's page, as this terminal can send it.
    pub(super) fn emacs_page(&self) -> (&'static str, &'static str) {
        emacs_page(self.keys_capable)
    }

    /// The report's ends, as this terminal can send them.
    pub(super) fn emacs_ends(&self) -> (&'static str, &'static str) {
        emacs_ends(self.keys_capable)
    }

    pub fn help_groups(&self) -> Vec<(&'static str, &'static str, Vec<HelpRow>)> {
        let row = |k: &str, en: &str, zh: &str| HelpRow {
            keys: String::from(k),
            en: String::from(en),
            zh: String::from(zh),
        };
        // One line per window, in the order a hand uses them: a line, a page,
        // the ends. The style's own list, not a second copy of it -- the same
        // rules `offered_keys` reads, so a key the screen prints and a key the
        // usage report knows cannot part company.
        let rules = motions(self.settings.keys(), self.keys_capable);
        let mut look: Vec<HelpRow> = Vec::new();
        for window in ["queue", "report", "level"] {
            let line = |said: fn(&Motion) -> &'static str| -> String {
                rules
                    .iter()
                    .filter(|rule| rule.window == window)
                    .map(|rule| format!("{} {}", rule.keys, said(rule)))
                    .collect::<Vec<_>>()
                    .join(pearl_core::FIELD_SEP)
            };
            look.push(HelpRow {
                keys: String::from(window),
                en: line(|rule| rule.en),
                zh: format!("{}  {}", window_names(window), line(|rule| rule.zh)),
            });
        }
        // The editor's keys are the editor's: `pearl-text`, `pearl-emacs` and
        // `pearl-vim` each carry a help of their own, and this screen names the
        // keys this surface answers. A row repeating them was a second copy
        // that went stale the moment a table changed.
        let mut groups: Vec<(&'static str, &'static str, Vec<HelpRow>)> = Vec::new();
        for verb in VERBS {
            let (en, zh) = group_names(verb.group);
            let keys = verb_keys(verb, self.settings.keys());
            match groups.iter_mut().find(|(name, _, _)| *name == en) {
                Some((_, _, rows)) => rows.push(row(&keys, verb.en, verb.zh)),
                None => {
                    let mut rows = if en == "look" {
                        look.clone()
                    } else {
                        Vec::new()
                    };
                    rows.push(row(&keys, verb.en, verb.zh));
                    groups.push((en, zh, rows));
                }
            }
        }
        // Three words the screen uses everywhere and explains nowhere. On the
        // card they are one line each: what it is, and whether it runs. The
        // keys stay in the groups below, where the table owns them.
        let editor_rows: Vec<HelpRow> = match self.settings.keys() {
            Keys::Plain => pearl_text::plain_help()
                .into_iter()
                .map(|(keys, meaning)| HelpRow {
                    keys: String::from(keys),
                    en: String::from(meaning),
                    zh: format!("{meaning}（编辑器原表）"),
                })
                .collect(),
            Keys::Vim => pearl_vim::help()
                .into_iter()
                .zip(pearl_vim::help_zh())
                .map(|((keys, meaning), (_, zh))| HelpRow {
                    keys: String::from(keys),
                    en: String::from(meaning),
                    zh: String::from(zh),
                })
                .collect(),
            Keys::Emacs => pearl_emacs::help()
                .into_iter()
                .zip(pearl_emacs::help_zh())
                .map(|((keys, meaning), (_, zh))| HelpRow {
                    keys: String::from(keys),
                    en: String::from(meaning),
                    zh: String::from(zh),
                })
                .collect(),
        };
        if !editor_rows.is_empty() {
            groups.push(("editor", "编辑器键位", editor_rows));
        }
        groups.push((
            "model",
            "模型",
            vec![
                row(
                    "task",
                    "one thing, run once; `a` adds one where the cursor is",
                    "task：一件事，跑一次；`a` 在光标处新增",
                ),
                row(
                    "topic",
                    "a line of work that holds tasks and never runs; `A` makes one",
                    "topic：一条工作线，只收 task、自己从不运行；`A` 新建",
                ),
                row(
                    "at a topic",
                    "`⏎` steps into it: `a` adds after the part under the cursor, `i` at the front of its parts, and `A` starts a topic of its own",
                    "在标题上：`⏎` 先进去；进去后 `a` 加在光标那一项后面，`i` 加到最前面；`A` 另起一条工作线",
                ),
                row(
                    "hand",
                    "the row being moved: `a` places it after this row, `i` first on this level, `⏎` goes into a topic, `␛` puts it back",
                    "hand：正在搬动的那一行；`a` 放在这一行之后，`i` 放到本层最前，`⏎` 进入 topic，`␛` 丢弃",
                ),
            ],
        ));
        groups
    }

    /// How many body lines the key screen has, so scrolling knows where it
    /// ends. The about card opens the body, then one blank line and a bordered
    /// card (top, rows, bottom) per group; a notice, when there is one,
    /// closes the body.
    pub fn help_len(&self) -> usize {
        let groups = self.help_groups();
        let cards: usize = groups.iter().map(|(_, _, entries)| 2 + entries.len()).sum();
        // The about card, then the blank line before every group's card --
        // including the first, which sits under the about card.
        crate::surface::ABOUT_CARD_LINES + groups.len() + cards + usize::from(self.notice.is_some())
    }

    /// Move through the key screen. True when the key was a movement, so the
    /// caller knows the human is still reading rather than leaving.
    /// The request in front of the cursor, which is what the queue row cuts.
    pub fn request_text(&self) -> String {
        self.queue
            .focus()
            .and_then(|id| self.queue.get(id))
            .map(|node| node.title)
            .unwrap_or_default()
    }

    /// How far the request screen may move. The wrapped height is only known
    /// where the width is, so this counts whole characters as a floor: the
    /// screen clamps to its own lines when it draws.
    pub fn scroll_read(&mut self, key: KeyEvent) -> bool {
        let style = self.settings.keys();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        let line = match key.code {
            KeyCode::Down => 1,
            KeyCode::Up => -1,
            KeyCode::PageDown => 10,
            KeyCode::PageUp => -10,
            KeyCode::Home => isize::MIN / 2,
            KeyCode::End => isize::MAX / 2,
            KeyCode::Char('j') if style == Keys::Vim && !alt => 1,
            KeyCode::Char('k') if style == Keys::Vim && !alt => -1,
            KeyCode::Char('n') if style == Keys::Emacs && ctrl => 1,
            KeyCode::Char('p') if style == Keys::Emacs && ctrl => -1,
            KeyCode::Char('v') if style == Keys::Emacs && ctrl => 10,
            KeyCode::Char('v') if style == Keys::Emacs && alt => -10,
            // The screen `f` opens is a document, so it pages the way the
            // style pages one: a vim hand's `f`|`b` here rather than the
            // screen closing under the key it expected to move it.
            KeyCode::Char('f') if style == Keys::Vim && !alt && !ctrl => 10,
            KeyCode::Char('b') if style == Keys::Vim && !alt && !ctrl => -10,
            _ => return false,
        };
        let at = self.read_at as isize + line;
        self.read_at = at.max(0) as usize;
        true
    }

    pub(super) fn scroll_help(&mut self, key: KeyEvent) -> bool {
        let style = self.settings.keys();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        let line = match key.code {
            KeyCode::Tab => {
                self.help_lang = match self.help_lang {
                    Lang::En => Lang::Zh,
                    Lang::Zh => Lang::En,
                };
                return true;
            }
            KeyCode::Down => 1,
            KeyCode::Up => -1,
            KeyCode::PageDown => 10,
            KeyCode::PageUp => -10,
            KeyCode::Home => isize::MIN / 2,
            KeyCode::End => isize::MAX / 2,
            KeyCode::Char('j') if style == Keys::Vim && !alt => 1,
            KeyCode::Char('k') if style == Keys::Vim && !alt => -1,
            KeyCode::Char('n') if style == Keys::Emacs && ctrl => 1,
            KeyCode::Char('p') if style == Keys::Emacs && ctrl => -1,
            KeyCode::Char('v') if style == Keys::Emacs && ctrl => 10,
            KeyCode::Char('v') if style == Keys::Emacs && alt => -10,
            _ => return false,
        };
        // Clamped to the screen's own length: an offset that runs past the
        // end is a scroll that has to be walked back before anything moves.
        let last = self.help_len().saturating_sub(1);
        self.help_at = ((self.help_at as isize + line).max(0) as usize).min(last);
        true
    }

    /// Whether the bottom row belongs to the human's typing rather than to
    /// the legend: an open prompt, or a request held in the hand.
    pub fn is_prompting(&self) -> bool {
        matches!(self.mode, Mode::Input(_))
    }

    /// The shape the terminal's caret wears while a prompt is open. Only vim
    /// has modes to read a shape from; plain and emacs are always writing, so
    /// they keep a bar. A draft that is not open has no shape to name -- the
    /// surface hides the cursor and parks it instead.
    pub fn caret_shape(&self) -> pearl_vim::CursorShape {
        if self.settings.keys() == pearl_core::Keys::Vim {
            self.vim.cursor_shape()
        } else {
            pearl_vim::CursorShape::Bar
        }
    }

    /// Put one picture into the aimed draft, under its next label. Every
    /// route in -- a pasted path and the system clipboard -- meets here, so
    /// the byte guard, the row's budget and the two repetition questions are
    /// asked once. The same bytes on the same draft are one picture; bytes
    /// already sent on a row get staged but are named as a repeat, because
    /// sending them again is billable and the human should know (ADR 113).
    pub(super) fn stage_picture_bytes(
        &mut self,
        bytes: Vec<u8>,
        path: std::path::PathBuf,
        scaled: bool,
    ) -> String {
        let Mode::Input(input) = &self.mode else {
            return String::from("no draft open: press s on the row first");
        };
        if input.pictures.len() >= pearl_image::MAX_PER_ROW {
            return String::from("a row carries at most four pictures");
        }
        let used = input.pictures.iter().fold(0usize, |sum, picture| {
            sum.saturating_add(picture.bytes.len())
        });
        if used.saturating_add(bytes.len()) > pearl_image::MAX_BYTES_PER_ROW {
            return String::from("a row carries at most ten megabytes of pictures");
        }
        let label = (input.pictures.len() + 1).to_string();
        let Some(reference) = pearl_image::ImageRef::new(&label, &path, &bytes) else {
            return String::from("that is not a picture PEARL can read");
        };
        let repeated = self
            .queue
            .image_origin(reference.fingerprint, reference.size)
            .is_some();
        let name = reference.name.clone();
        let Mode::Input(input) = &mut self.mode else {
            unreachable!()
        };
        if input.pictures.iter().any(|p| p.reference.matches(&bytes)) {
            return String::from("that picture is already on this draft");
        }
        input.pictures.push(StagedImage { reference, bytes });
        let base = if scaled {
            format!("scaled {name} to fit the row's guard")
        } else {
            format!("attached {name} to this draft")
        };
        if repeated {
            format!("{base}; this picture was already attached to an earlier row")
        } else {
            base
        }
    }

    /// Take pasted text as text. One break is one break: `\r\n` is how
    /// Windows writes it, and turning a break into a Return would commit the
    /// prompt and leave the rest of the paste to be read as keys. With no
    /// prompt open there is nothing a paste is an answer to, so it places
    /// nothing.
    pub fn paste(&mut self, text: &str) {
        if !matches!(self.mode, Mode::Input(_)) {
            self.notice = Some(String::from("no draft open: press s on the row first"));
            return;
        }
        // The breaks are the text's own now -- a draft may hold a paragraph.
        // A tab has no column to mean anything in, so it becomes one space.
        let text = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\t', " ");
        let path = text.trim().to_string();
        let is_file = !path.is_empty() && std::path::Path::new(&path).is_file();
        let house = self.house_for_selection();
        let model = self.settings.model();
        let vision = self
            .card_for(&house, &model)
            .is_some_and(|card| card.vision);
        let mut notice = None;
        let mut staged = None;
        {
            let Mode::Input(input) = &mut self.mode else {
                unreachable!()
            };
            if !is_file {
                input.draft.insert(&text);
            } else if input.kind.aim().is_none() {
                notice = Some(String::from("pictures need a row: press s on it first"));
            } else if !vision {
                notice = Some(format!(
                    "{model} cannot read pictures; choose a model with image input"
                ));
            } else if input.pictures.len() >= pearl_image::MAX_PER_ROW {
                notice = Some(String::from("a row carries at most four pictures"));
            } else {
                let used = input.pictures.iter().fold(0usize, |sum, picture| {
                    sum.saturating_add(picture.bytes.len())
                });
                let room = pearl_image::MAX_BYTES_PER_ROW.saturating_sub(used).max(1);
                match std::fs::read(&path) {
                    Ok(bytes) if bytes.len() <= room => {
                        staged = Some((bytes, std::path::PathBuf::from(&path), false));
                    }
                    Ok(bytes) => match pearl_image::shrink_to_fit(&bytes, room) {
                        Some(fit) => {
                            let png = std::path::Path::new(&path).with_extension("png");
                            staged = Some((fit.bytes, png, true));
                        }
                        None => {
                            notice = Some(String::from(
                                "that file is not a picture PEARL can read or fit",
                            ));
                        }
                    },
                    Err(why) => {
                        notice = Some(format!("could not read that picture: {why}"));
                    }
                }
            }
        }
        if let Some((bytes, path, scaled)) = staged {
            self.notice = Some(self.stage_picture_bytes(bytes, path, scaled));
        }
        if notice.is_some() {
            self.notice = notice;
        }
    }

    /// Read a picture off the system clipboard on the human's key and stage
    /// it in the aimed draft. The checks are the ones a pasted path gets: a
    /// draft must be open and aimed, the model must take images, and the row's
    /// picture budget must have room. The bytes have no path of their own, so
    /// a stable synthetic name carries the MIME to `ImageRef`; the bytes land
    /// in scratch only on `Enter` (ADR 108).
    pub fn paste_picture(&mut self) {
        if !matches!(self.mode, Mode::Input(_)) {
            self.notice = Some(String::from("no draft open: press s on the row first"));
            return;
        }
        let house = self.house_for_selection();
        let model = self.settings.model();
        let vision = self
            .card_for(&house, &model)
            .is_some_and(|card| card.vision);
        // Read only after the cheap refusals: a text-only model or a draft
        // with no row must not fork a platform command for a picture it will
        // throw away.
        let aim = match &self.mode {
            Mode::Input(input) => input.kind.aim(),
            _ => None,
        };
        let notice = if aim.is_none() {
            Some(String::from("pictures need a row: press s on it first"))
        } else if !vision {
            Some(format!(
                "{model} cannot read pictures; choose a model with image input"
            ))
        } else {
            let clipboard = self.clipboard.clone();
            match clipboard.and_then(|handle| (handle.0).read_picture()) {
                None => Some(String::from("no picture on the clipboard")),
                Some(clip) => Some(self.stage_clipboard_picture(clip)),
            }
        };
        if let Some(said) = notice {
            self.notice = Some(said);
        }
    }

    /// Stage a picture the shared clipboard just offered, under the aimed
    /// draft's next label. The checks are the ones a pasted path gets; the
    /// caller has already refused a closed or unaimed draft and a text-only
    /// model, so this only decides whether the bytes fit (ADR 108, ADR 110).
    pub(super) fn stage_clipboard_picture(
        &mut self,
        clip: pearl_clipboard::ClipboardPicture,
    ) -> String {
        let name = clip.name().to_string();
        if clip.bytes.len() > pearl_clipboard::MAX_CLIPBOARD_BYTES {
            let room = match &self.mode {
                Mode::Input(input) => pearl_image::MAX_BYTES_PER_ROW.saturating_sub(
                    input.pictures.iter().fold(0usize, |sum, picture| {
                        sum.saturating_add(picture.bytes.len())
                    }),
                ),
                _ => pearl_image::MAX_BYTES_PER_ROW,
            }
            .max(1);
            return match pearl_image::shrink_to_fit(&clip.bytes, room) {
                Some(fit) => self.stage_picture_bytes(
                    fit.bytes,
                    std::path::PathBuf::from("clipboard.png"),
                    true,
                ),
                None => String::from("that picture is over ten megabytes and cannot be fitted"),
            };
        }
        self.stage_picture_bytes(clip.bytes, std::path::PathBuf::from(name), false)
    }

    /// Before the editors see a paste key, ask the shared clipboard. A picture
    /// is staged and the key consumed; words are fed into the style's own
    /// register so its native paste key still puts them where that editor
    /// would. Vim's `p` and `P` both read that register, as emacs's `C-y`
    /// reads its ring. Returns true only when the key was consumed. A
    /// clipboard with neither, or no clipboard installed, leaves the key to
    /// the editor as before (ADR 110).
    pub(super) fn try_clipboard_paste(&mut self, key: KeyEvent) -> bool {
        let style = self.settings.keys();
        let vim_mode = self.vim.mode();
        let is_vim_paste = style == Keys::Vim
            && matches!(&self.mode, Mode::Input(_))
            && matches!(
                vim_mode,
                pearl_vim::Mode::Normal
                    | pearl_vim::Mode::Visual
                    | pearl_vim::Mode::VisualLine
                    | pearl_vim::Mode::VisualBlock
            )
            && self.vim.named_register().is_none()
            && matches!(key.code, KeyCode::Char('p' | 'P'))
            && !key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT);
        let is_emacs_y = style == Keys::Emacs
            && key.code == KeyCode::Char('y')
            && key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT);
        let is_plain_v = style == Keys::Plain
            && matches!(&self.mode, Mode::Input(_))
            && key.code == KeyCode::Char('v')
            && key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT);
        if !is_vim_paste && !is_emacs_y && !is_plain_v {
            return false;
        }
        let Some(handle) = self.clipboard.clone() else {
            return false;
        };
        // A picture beats words: a screenshot copy puts pixels on the
        // clipboard, and there is no text paste to fall back to for it.
        if let Some(clip) = (handle.0).read_picture() {
            let aim = match &self.mode {
                Mode::Input(input) => input.kind.aim(),
                _ => None,
            };
            let house = self.house_for_selection();
            let model = self.settings.model();
            let vision = self
                .card_for(&house, &model)
                .is_some_and(|card| card.vision);
            if aim.is_none() {
                self.notice = Some(String::from("pictures need a row: press s on it first"));
            } else if !vision {
                self.notice = Some(format!(
                    "{model} cannot read pictures; choose a model with image input"
                ));
            } else {
                self.notice = Some(self.stage_clipboard_picture(clip));
            }
            return true;
        }
        if let Some(words) = (handle.0).read_text() {
            if is_vim_paste {
                self.vim.feed_words(&words, words.ends_with('\n'));
            } else if is_emacs_y {
                self.emacs.feed_words(&words);
            } else if let Mode::Input(input) = &mut self.mode {
                // `C-v` is the plain field's yank. Filling its kill string
                // here makes one key paste words copied outside PEARL, the
                // same bargain vim's `p` and emacs's `C-y` already have.
                input.killed = words;
            }
        }
        false
    }

    /// The words the style's register currently holds, or `None` when it is
    /// empty or no draft is open. The editor owns the register; this only
    /// reads it to compare one key's state with the next.
    pub(super) fn register_words(&self, style: Keys) -> Option<String> {
        let current = match style {
            Keys::Plain => match &self.mode {
                Mode::Input(input) => Some(input.killed.clone()),
                _ => None,
            },
            Keys::Emacs => {
                let killed = self.emacs.killed();
                (!killed.is_empty()).then(|| killed.to_string())
            }
            Keys::Vim => self
                .vim
                .registers()
                .get(&'"')
                .and_then(pearl_vim::Register::text)
                .map(str::to_string),
        };
        current.filter(|w| !w.is_empty())
    }

    /// Mirror a yank the editor just made out to the shared clipboard, so an
    /// internal `yy`/`C-w` and an external copy land in one pool. Only a yank
    /// this key actually produced is written: most keys leave the register
    /// alone, and rewriting it would overwrite whatever the human copied
    /// outside PEARL. A repeated yank of the same words still writes, because
    /// `before` alone cannot tell a second `yy` from a motion over an old
    /// register -- `vim_yank` carries that signal in.
    pub(super) fn mirror_yank_to_clipboard(
        &mut self,
        style: Keys,
        before: Option<&str>,
        vim_yank: bool,
    ) {
        let Some(handle) = self.clipboard.clone() else {
            return;
        };
        let Some(words) = self.register_words(style) else {
            return;
        };
        let changed = before != Some(words.as_str());
        if !changed && !vim_yank {
            return;
        }
        // Remembering the value alone is not enough: someone outside PEARL
        // may have replaced it since. Check the clipboard still holds these
        // words before treating a repeated yank as already mirrored.
        let still_shared = (handle.0).read_text().is_some_and(|on| {
            on.trim_end_matches(['\n', '\r']) == words.trim_end_matches(['\n', '\r'])
        });
        if self.last_mirrored_yank.as_deref() == Some(words.as_str()) && still_shared {
            return;
        }
        if (handle.0).write_text(&words) {
            self.last_mirrored_yank = Some(words);
        }
    }

    /// Take the last picture back off a focused draft on the human's key.
    /// The last is the one just attached, so a mistaken attach is undone
    /// without a picture picker; repeated keys peel the rest in reverse. Only
    /// the picture goes -- the words stay, and nothing has reached the row,
    /// so no scratch file has been written to clean up (ADR 109).
    pub fn drop_picture(&mut self) {
        if !matches!(self.mode, Mode::Input(_)) {
            self.notice = Some(String::from("no draft open: press s on the row first"));
            return;
        }
        let Mode::Input(input) = &mut self.mode else {
            unreachable!()
        };
        let said = match input.pictures.pop() {
            Some(_) => {
                let left = input.pictures.len();
                if left == 0 {
                    format!("removed 1 picture from this draft")
                } else {
                    format!("removed 1 picture from this draft ({left} left)")
                }
            }
            None => String::from("no picture on this draft to remove"),
        };
        self.notice = Some(said);
    }

    /// Take the picture whose label the human just chose. The labels are the
    /// order the pictures were staged in; after one goes, the rest close the
    /// gap so the number on the screen is always the number the next key
    /// means (ADR 113).
    pub(super) fn take_numbered_picture(&mut self, number: usize) {
        self.picture_picker = false;
        let said = match &mut self.mode {
            Mode::Input(input) if number > 0 && number <= input.pictures.len() => {
                input.pictures.remove(number - 1);
                for (index, picture) in input.pictures.iter_mut().enumerate() {
                    picture.reference.label = (index + 1).to_string();
                }
                let left = input.pictures.len();
                format!("removed picture {number} from this draft ({left} left)")
            }
            Mode::Input(_) => format!("no picture {number} on this draft"),
            _ => String::from("no draft open: press s on the row first"),
        };
        self.notice = Some(said);
    }

    /// The single line of keys: the groups flattened in their own order.
    pub fn key_items(&self) -> Vec<String> {
        // A request in hand is a move half made: the row stops being the
        // queue's keyboard and becomes the hand's, because the one thing the
        // human needs to know is how to put it down again. It keeps the same
        // order as every other row -- the groups, then the table's order
        // within them -- so the hand's keys are read where the plain row
        // taught them, and the held row's name and aim stand in front.
        if let Some(title) = self.hand_title() {
            // A topic in the hand says so with the mark the list uses for
            // one, because `A` changed what the row means and a screen that
            // looked the same is a key with no answer.
            let mark = match self.hand_form() {
                Some(Form::Topic) => "◈ ",
                _ => "",
            };
            // The held row's words are the human's, and can be a paragraph:
            // the row names them in a fixed span so the keys that finish the
            // move are never pushed off the screen.
            // The held row and where it would land are one sentence, so they
            // are one field. `⋮` marks the start of another key; putting one
            // before the arrow made `→` read as something the human could
            // press.
            let held = format!("in hand: {mark}{}", short(&title, 20));
            let level = self.queue.level();
            // A topic with nothing in it has nothing to merge, and a topic
            // cannot stand inside a topic: the only level that is left is the
            // root, and the aim says so instead of naming a place `a` refuses.
            let empty_topic = self.hand.is_some_and(|id| {
                self.queue
                    .get(id)
                    .is_some_and(|n| n.form == Form::Topic && n.children.is_empty())
            });
            let host_topic =
                level.filter(|id| self.queue.get(*id).is_some_and(|n| n.form == Form::Topic));
            let aim = if host_topic.is_some() && empty_topic {
                format!("{held}, a topic is a root")
            } else {
                // Where it is going, in the words the prompt uses, because a
                // lift is a move half made and the half that is missing is the
                // place. A topic dropped on a topic is a merge rather than a
                // level, and the row says which of the two `a` will be.
                let where_to = match level {
                    Some(id) => {
                        let arrow = if self.hand_form() == Some(Form::Topic) {
                            "→ into"
                        } else {
                            "→ in"
                        };
                        format!("{arrow} \"{}\"", short(&self.title_of(id), 16))
                    }
                    None => String::from("→ at the root"),
                };
                format!("{held} {where_to}")
            };
            let mut items = vec![aim];
            items.extend(self.key_groups().into_iter().flat_map(|(_, items)| items));
            return items;
        }
        self.key_groups()
            .into_iter()
            .flat_map(|(_, items)| items)
            .collect()
    }

    /// Whether the held row can still be renamed: a task that is running or
    /// waiting for an answer is being written to, so its words are not the
    /// human's to change.
    pub(super) fn hand_renameable(&self) -> bool {
        self.hand
            .and_then(|id| self.queue.get(id))
            .map(|n| {
                !matches!(
                    n.state,
                    pearl_core::NodeState::Running | pearl_core::NodeState::AwaitingInput
                )
            })
            .unwrap_or(false)
    }

    /// The model as the header names it. A candidate that names its own
    /// endpoint names its own house: the launch credential is not the house
    /// the request went to once the human has chosen somewhere else.
    pub(super) fn model_label(&self) -> String {
        let c = self.settings.chosen();
        if !c.endpoint.is_empty() {
            return c.label();
        }
        match &self.provider {
            Some(house) => format!("{house}/{}", c.model),
            None => c.model,
        }
    }

    /// What the header says about discovery: the default rule and the paths
    /// the human put back into it. An exception nobody can see is an
    /// invisible widening of what the agent may read.
    pub fn scope_items(&self) -> Vec<String> {
        // The default needs no furniture: it is the exceptions that change
        // what the agent may find, and those are what a reader has to see.
        let n = self.scope.exceptions().len();
        if n == 0 {
            Vec::new()
        } else {
            vec![format!("scope+{n}")]
        }
    }

    pub fn settings_items(&self) -> Vec<String> {
        let effort = self.settings.effort().map(|e| e.as_str()).unwrap_or("auto");
        let model = self.model_label();
        // One spelling for every key on every row: alternate keys are joined
        // by `|`, inside the parentheses that mark a key hint. `/` stays a
        // path and a window name, `⋮` stays a field separator, so neither is
        // asked to say "press one of these".
        let mut items = vec![
            format!("{model} (m|M)"),
            match self.settings.stated_dialect() {
                // A dialect that was stated or learned is worth the width: it
                // is why the ladder is the length it is. It is a second word
                // in the same reading, not another key, so it takes a space.
                Some(d) => format!("{effort} {} (e|E)", d.as_str()),
                None => format!("{effort} (e|E)"),
            },
            // The climb, the ceiling it is measured against and the share it
            // folds at are one reading: `22k/128k` alone answers "how full"
            // and quietly says "plenty of room" when the page folds at three
            // eighths of that. The share rides on the ceiling rather than on
            // the fill, so a person who presses `w` sees which of the two
            // numbers moved.
            format!(
                "{} (w|W)",
                self.gauge
                    .fill_and_fold(self.settings.window(), self.settings.fold_at())
            ),
            format!("{}(\\)", self.settings.keys().as_str()),
        ];
        // The window's other readings come after the keys: `w` and `W` change
        // the window, and a hint beside a number it does not change is a lie
        // once that number moves.
        items.extend(self.gauge.beside(self.focused()));
        if let Some(mem) = &self.footprint {
            items.push(format!("mem {mem}"));
        }
        if let Some(balance) = self.balance_item_at(now_millis()) {
            items.push(balance);
        }
        if let Some(money) = self.money() {
            items.push(money);
        }
        items
    }

    /// The second status row: the last few minutes of spend, as money. A
    /// balance is a single state of the selected house and stays on the first
    /// row beside the other always-on readings; three windows are a table and
    /// get a row of their own only when at least one can be priced. Tokens
    /// belong to the total on the first row and are not said twice here.
    pub fn meter_items(&self) -> Vec<String> {
        self.spend_items_at(now_millis())
    }

    pub fn meter_line(&self) -> Option<String> {
        let items = self.meter_items();
        (!items.is_empty()).then(|| items.join(pearl_core::FIELD_SEP))
    }

    /// The session's average first-token wait and per-output-token time,
    /// from the charges that measured them. Absent until a streamed round
    /// exists: a fresh session says nothing it has not seen.
    pub fn timing_items(&self) -> Vec<String> {
        let summary = super::telemetry::timing_summary(&self.gauge.charges());
        let mut items = Vec::new();
        if let Some(ttft) = summary.ttft_ms {
            items.push(format!("ttft {}", super::telemetry::duration_label(ttft)));
        }
        if let Some(tpot) = summary.tpot_ms {
            items.push(format!("tpot {tpot:.0}ms"));
        }
        items
    }

    /// What this launch has cost so far, in the same spelling a task's row
    /// uses. `None` until something has been billed.
    pub fn money(&self) -> Option<String> {
        let total = self.gauge.cost();
        (!total.is_empty()).then(|| total.describe())
    }

    /// The action legend without the motions: what the hands do to the work.
    pub fn action_items(&self) -> Vec<String> {
        self.key_groups()
            .into_iter()
            .filter(|(name, _)| *name != "look")
            .flat_map(|(_, items)| items)
            .collect()
    }

    /// The ground row as whole items: where, under what, on which branch.
    pub fn place_items(&self) -> Vec<String> {
        self.place
            .as_deref()
            .unwrap_or("")
            .split("  ")
            .map(String::from)
            .filter(|s| !s.is_empty())
            .collect()
    }

    /// The one-line spelling, used where there is no column budget to fit
    /// whole items. It follows the same grammar as the drawn rows: fields
    /// separated by `⋮ `, alternate keys inside parentheses joined by `|`.
    pub fn settings_line(&self) -> String {
        let sep = pearl_core::FIELD_SEP;
        let effort = self.settings.effort().map(|e| e.as_str()).unwrap_or("auto");
        let model = self.model_label();
        let mem = self.footprint.as_deref().unwrap_or("-");
        let balance = match self.balance_item_at(now_millis()) {
            Some(balance) => format!("{sep}{balance}"),
            None => String::new(),
        };
        let total = match self.money() {
            Some(money) => format!("{sep}{money}"),
            None => String::new(),
        };
        let mut beside = String::new();
        for part in self.gauge.beside(self.focused()) {
            beside = format!("{beside}{sep}{part}");
        }
        // The carry is written by the model the row is talking to, so the
        // window names one model and one price.
        format!(
            "{model} (m|M){sep}{effort} (e|E){sep}{} (w|W){sep}{}(\\){beside}{sep}mem {mem}{balance}{total}",
            self.gauge
                .fill_and_fold(self.settings.window(), self.settings.fold_at()),
            self.settings.keys().as_str()
        )
    }

    /// What moves each window, in the style the human chose. The queue's rule
    /// names the keys that move the cursor through the tree; the report's rule
    /// names the keys that move the window down the answer. The row stopped
    /// naming them for the same reason it stopped naming the knobs: a key
    /// printed on the window it moves is learned where the eye already is, and
    /// the row's width goes back to the operations that need it.
    /// How this style spells "up and down a list", for the first line of a
    /// screen that is a list. The arrows work in every style; a line that
    /// named only them would teach a hand the keys it does not use.
    pub fn list_motion(&self) -> &'static str {
        match self.settings.keys() {
            Keys::Plain => "⇧⇩",
            Keys::Vim => "j|k",
            Keys::Emacs => "C-n|C-p",
        }
    }

    /// How this style moves a screen that is one long document -- the files
    /// `f` lists and the request `v` shows. Both halves are here rather than
    /// in the caller, because the line beside them is one line: a header that
    /// named a key `scroll_read` ignores would send a hand after a key that
    /// closes the screen.
    ///
    /// The arrows and `PgUp`|`PgDn` answer in every style and are named only
    /// by the one that has nothing else, for the same reason the pane rules
    /// leave them out: a key written on the window it moves is learned where
    /// the eye already is, and a rule that lists what every hand can press
    /// buries what this hand presses.
    pub fn read_motion(&self) -> &'static str {
        match self.settings.keys() {
            Keys::Plain => "⇧⇩|PgUp|PgDn",
            Keys::Vim => "j|k|f|b",
            Keys::Emacs => "C-n|C-p|C-v|M-v",
        }
    }

    pub fn motion_hints(&self) -> (String, String) {
        match self.settings.keys() {
            Keys::Plain => (
                String::from("⇧⇩ task⋮ PgUp|PgDn screen⋮ Home|End ends⋮ ⇦⇨ level"),
                String::from("Alt+⇧⇩ line⋮ Alt+PgUp|PgDn screen⋮ Alt+Home|End ends"),
            ),
            Keys::Vim => (
                String::from("j|k task⋮ f|b screen⋮ C-d|C-u half⋮ gg|G ends⋮ h|l level"),
                String::from("M-j|M-k line⋮ M-f|M-b screen⋮ M-C-d|M-C-u half⋮ M-gg|M-G ends"),
            ),
            Keys::Emacs => {
                let (page_down, page_up) = self.emacs_page();
                let (oldest, newest) = self.emacs_ends();
                (
                    String::from("C-n|C-p task⋮ C-v|M-v screen⋮ M-/|M-\\ ends⋮ ^|⏎ level"),
                    // `C-l` is not named here: on a terminal that can send
                    // `C-M-v`, this hint is already the widest thing the rule
                    // has to hold, and one key more pushed the whole of it off
                    // an eighty-column screen. `?` keeps it with its sentence,
                    // and the rule's rule is whole or nothing.
                    format!("M-n|M-p line⋮ {page_down}|{page_up} screen⋮ {oldest}|{newest} ends"),
                )
            }
        }
    }

    /// The aside line: the side question and its answer, or its asking state.
    /// `None` when no aside is held. The caller settles the aside through
    /// `App::aside` once the model answers; the surface only shows it.
    pub fn aside_line(&self) -> Option<String> {
        self.aside_line_within(usize::MAX)
    }

    /// The aside line fitted to `room` columns. A question or an answer may
    /// carry newlines, and a one-row paragraph draws only its first line:
    /// everything is flattened to one line first, or a multi-line question
    /// would hide the answer entirely. When the whole line does not fit, the
    /// question yields first -- the answer is what the human asked to see,
    /// and a long question must not push it off the glass.
    ///
    /// A side question is asked with the same ground as a task, so its answer
    /// may end with the moves' block -- and a side question has no queue
    /// entry, no report and no keys, so there is nothing the keys could take.
    /// The words are the whole of what can be shown; the block would be a
    /// fence the human reads and cannot press.
    ///
    /// The bill is the aside's only ledger entry: it entered no log, so the
    /// line that shows the answer is the one place the money can be read as
    /// money. Without it the total holds a charge with no story.
    pub fn aside_line_within(&self, room: usize) -> Option<String> {
        let aside = self.aside.as_ref()?;
        let question = pearl_core::one_line(&aside.question);
        let room = room.max(1);
        Some(match aside.state {
            AsideState::Asking => {
                // The count is the proof the surface is still turning: a line
                // that only says `asking` looks the same as one that froze.
                let wait = match aside.elapsed() {
                    Some(elapsed) => format!(" (asking...) {}s", elapsed.as_secs()),
                    None => String::from(" (asking...)"),
                };
                let prefix = "btw: ";
                let q_room = room.saturating_sub(fit::width_of(prefix) + fit::width_of(&wait));
                if q_room >= 4 {
                    format!("{prefix}{}{wait}", fit::head(&question, q_room))
                } else {
                    fit::head(&format!("{prefix}{question}{wait}"), room)
                }
            }
            AsideState::Answered => {
                let answer = pearl_core::one_line(
                    pearl_core::next::split(aside.answer.as_deref().unwrap_or("")).0,
                );
                let tail = match &aside.cost {
                    Some(cost) => format!(" {}", cost.describe()),
                    None => String::new(),
                };
                aside_fit("btw: ", &question, " -- ", &answer, &tail, room)
            }
            AsideState::Failed => {
                let why = pearl_core::one_line(aside.answer.as_deref().unwrap_or(""));
                aside_fit("btw: ", &question, " -- failed: ", &why, "", room)
            }
        })
    }

    /// The two addresses the endpoint stage teaches, split where the human's
    /// part begins and ends: the scheme, the base to type, and the path the
    /// provider appends. `None` unless that stage is open.
    #[allow(clippy::type_complexity)]
    pub fn endpoint_examples(&self) -> Option<[(&'static str, &'static str, &'static str); 2]> {
        match &self.mode {
            Mode::Input(input) if matches!(&input.kind, InputKind::Endpoint(_)) => Some([
                ("https://", "openrouter.ai/api/v1", "/chat/completions"),
                ("http://", "localhost:11434/v1", "/chat/completions"),
            ]),
            _ => None,
        }
    }

    /// The footer prompt: what the human is typing, or what is in the hand.
    pub fn prompt_line(&self) -> String {
        let (label, body) = self.prompt_parts();
        format!("{label}{body}")
    }

    /// The prompt split where a narrow window may cut it: the label says which
    /// act is being typed and survives, and the body is what the human is
    /// typing and yields from the front.
    pub fn prompt_parts(&self) -> (String, String) {
        match &self.mode {
            Mode::Input(input) => {
                let body = input.draft.text().to_string();
                let mut label = match &input.kind {
                    // The level is the one thing a human cannot read off the
                    // words they are typing, so the line that asks for them
                    // names it. Read now rather than when the line opened: the
                    // same reading `place` will use, so the label cannot
                    // promise a level the row will not land on.
                    InputKind::Append => format!("append {}: ", self.level_said()),
                    InputKind::InsertNow => format!("insert first {}: ", self.level_said()),
                    InputKind::Topic => String::from("new topic: "),
                    InputKind::Steer(_) => String::from("steer: "),
                    InputKind::Answer(_) => String::from("answer: "),
                    InputKind::Nest(id) => {
                        let parent = self.queue.get(*id);
                        let title = parent
                            .as_ref()
                            .map(|n| n.title.clone())
                            .unwrap_or_else(|| String::from("this task"));
                        // Say what nesting does, not just where it goes: under
                        // a task the part runs first and the whole reads what
                        // it found; under a topic there is nothing to run
                        // first, the part simply joins the line of work.
                        let topic = parent
                            .map(|n| n.form == pearl_core::Form::Topic)
                            .unwrap_or(false);
                        if topic {
                            format!("part of \"{title}\": ")
                        } else {
                            format!("part of \"{title}\" (runs before it): ")
                        }
                    }
                    InputKind::Redirect(_) => String::from("rewrite: "),
                    InputKind::EditHand => String::from("in hand: "),
                    InputKind::Aside => String::from("btw: "),
                    InputKind::Config => String::from("set: "),
                    InputKind::Scope => String::from("scope: "),
                    InputKind::Endpoint(None) => {
                        String::from("new model: address (underlined part only) ")
                    }
                    InputKind::Endpoint(Some(n)) => {
                        format!("edit model {}: address (underlined part only) ", n + 1)
                    }
                    InputKind::ModelOf { row: None, .. } => String::from("new model: model id "),
                    InputKind::ModelOf { row: Some(n), .. } => {
                        format!("edit model {}: model id ", n + 1)
                    }
                };
                if !input.pictures.is_empty() {
                    // The keys travel with the count they act on: a picture
                    // the human can take back need not be memorised as a
                    // chord. Shown only while a picture is actually staged,
                    // so an ordinary draft keeps its clean prompt (ADR 109).
                    label.push_str(&format!(
                        "{} attached · C-M-i add · C-M-k drop · ",
                        input.pictures.len()
                    ));
                }
                (label, body)
            }
            Mode::Normal => {
                let sep = pearl_core::FIELD_SEP;
                let tail = self.tail_items().join(sep);
                (
                    String::new(),
                    format!("{}{sep}{tail}", self.key_items().join(sep)),
                )
            }
        }
    }
}

/// One `btw: question -- answer` line fitted to `room` columns: the question
/// yields first, then the bill, so the answer or the failure survives a
/// narrow pane with a marker that says it was cut.
fn aside_fit(
    prefix: &str,
    question: &str,
    sep: &str,
    answer: &str,
    tail: &str,
    room: usize,
) -> String {
    let whole = format!("{prefix}{question}{sep}{answer}{tail}");
    if fit::width_of(&whole) <= room {
        return whole;
    }
    // Keep the bill only when it leaves the answer enough room to be read.
    let tail = if fit::width_of(tail) + 12 <= room {
        tail
    } else {
        ""
    };
    let fixed = fit::width_of(prefix) + fit::width_of(sep) + fit::width_of(tail);
    let budget = room.saturating_sub(fixed);
    let q_room = (budget / 3).min(fit::width_of(question));
    let shown_q = fit::head(question, q_room);
    let a_room = budget.saturating_sub(fit::width_of(&shown_q));
    if a_room >= 8 {
        format!("{prefix}{shown_q}{sep}{}{tail}", fit::head(answer, a_room))
    } else {
        // Too narrow for both: the answer alone, with its prefix and bill.
        let a_room = room.saturating_sub(fit::width_of(prefix) + fit::width_of(tail));
        format!("{prefix}{}{tail}", fit::head(answer, a_room))
    }
}
