//! status --- the rows, the legend, the pictures and the prompt line.
//!
//! What the screen reads out of the state to draw: header and footer items,
//! the key groups, the report and help pages, and the clipboard's pictures.

use super::*;

/// Below this share the last minute's cache reading takes the `alert` style.
const LOW_CACHE_SHARE: u32 = 90;
/// Above this wait for the first token, in milliseconds, the endpoint's
/// ttft reading takes the `alert` style. A healthy endpoint answers inside a
/// second; a minute that waited three has gone slow.
pub(super) const SLOW_TTFT_MS: u32 = 3_000;
/// Below this decode rate, in output tokens per second, the endpoint's
/// reading takes the `alert` style. A healthy endpoint streams near two
/// hundred and fifty; a minute that fell under two hundred has slowed.
pub(super) const SLOW_DECODE_PER_S: u32 = 200;

impl App {
    /// What `c` does to the row at hand, chosen by the queue's own table.
    ///
    /// One key, two readings, and the row names the one this row takes: a
    /// live row is cancelled, and a settled row leaves the list. The row and
    /// the key both ask this, so the word the row shows is always the act the
    /// key performs.
    pub(super) fn c_verb(&self, id: NodeId) -> Option<pearl_core::Verb> {
        [pearl_core::Verb::Cancel, pearl_core::Verb::Drop]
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
    fn row_label(
        &self,
        verb: &Verb,
        focused: Option<(NodeState, bool)>,
        resume_stopped: bool,
    ) -> Option<String> {
        use pearl_core::Verb as Act;
        let Some(row) = verb.row else { return None };
        let key = styled_key(verb, self.settings.keys());
        let spell = |said: &str| -> String {
            if key == verb.keys {
                String::from(said)
            } else {
                said.replacen(verb.keys, key, 1)
            }
        };
        let Some((state, held)) = focused else {
            return match verb.keys {
                "a" | "i" | "l" | "L" | "d" | "/" | "T" | "S" | "X" | ":" | "1|2|3" => {
                    Some(spell(row))
                }
                "!" => resume_stopped.then(|| spell(row)),
                _ => None,
            };
        };
        let label = match verb.keys {
            "␛" => None,
            "s" => match state {
                NodeState::AwaitingInput => Some("s answer"),
                _ if Act::Steer.accepts(state, held) => Some("s steer"),
                _ => None,
            },
            "r" => Act::Rewrite.accepts(state, held).then_some("r rewrite"),
            "c" => {
                if Act::Cancel.accepts(state, held) {
                    Some("c cancel")
                } else if Act::Drop.accepts(state, held) {
                    Some("c drop")
                } else {
                    None
                }
            }
            "␠" => {
                if Act::Run.accepts(state, held) {
                    Some("␠ run")
                } else if Act::Hold.accepts(state, held) {
                    Some("␠ pause")
                } else {
                    None
                }
            }
            "R" => Act::Retry.accepts(state, held).then_some(row),
            "!" => resume_stopped.then_some(row),
            "⏎|u" => None,
            _ => Some(row),
        };
        label.map(spell)
    }

    /// The focused row's state and held flag, and whether any stopped row can
    /// resume, under one read of the queue. Every key on the legend asks these
    /// questions; asking once avoids copying the focused node per verb.
    fn key_facts(&self) -> (Option<(NodeState, bool)>, bool) {
        let focused = self
            .queue
            .with_focused_task_in(self.focus_scope(), |node| node.map(|n| (n.state, n.held)));
        (focused, self.queue.can_resume_stopped())
    }

    /// The keys in the order a hand reaches for them, grouped by what the hand
    /// is doing. The order is the row's own (`ROW_GROUPS`), not the table's:
    /// the row is fitted from its end, so the group that rides last is the
    /// group a narrow window yields first.
    ///
    /// The knobs M, e and w are not here. The header already prints each with
    /// its key beside the reading it changes, which is a better place to learn
    /// it than a list of letters.
    pub fn key_groups(&self) -> Vec<(&'static str, Vec<String>)> {
        let (focused, resume_stopped) = self.key_facts();
        let mut groups: Vec<(&'static str, Vec<String>)> = Vec::new();
        for group in ROW_GROUPS {
            let items: Vec<String> = VERBS
                .iter()
                .filter(|verb| !verb.tail && verb.group == group)
                .filter_map(|verb| self.row_label(verb, focused, resume_stopped))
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
        let mut items = vec![String::from("? keys")];
        if self.running_tasks() == 0 {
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
    /// line, steer, hold, settle -- is explained where it is used, because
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
        let rules = crate::app::bindings(self.settings.keys(), self.support);
        let mut look: Vec<HelpRow> = Vec::new();
        for window in ["queue", "report"] {
            let line = |pick: bool| -> String {
                rules
                    .iter()
                    .filter(|rule| rule.window == window)
                    .map(|rule| {
                        format!(
                            "{} {}",
                            rule.keys,
                            if pick {
                                rule.en.as_str()
                            } else {
                                rule.zh.as_str()
                            }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(pearl_core::FIELD_SEP)
            };
            look.push(HelpRow {
                keys: String::from(window),
                en: line(true),
                zh: format!("{}  {}", window_names(window), line(false)),
            });
        }
        let mut groups: Vec<(&'static str, &'static str, Vec<HelpRow>)> = Vec::new();
        for verb in VERBS {
            let (en, zh) = group_names(verb.group);
            let keys = verb_keys(verb, self.settings.keys());
            if self.support != pearl_terminal::Support::Full && needs_encoded_chords(&keys) {
                continue;
            }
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
        let editor_rows: Vec<HelpRow> = if self.support == pearl_terminal::Support::Full {
            editor_rows
        } else {
            editor_rows
                .into_iter()
                .filter(|row| !needs_encoded_chords(&row.keys))
                .collect()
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
                    "one thing, run once; `a` adds one after the focused row, `i` at the front of the list",
                    "task：一件事，跑一次；`a` 在光标所在行之后新增，`i` 放到列表最前",
                ),
                row(
                    "line",
                    "a line binds one git repository and one branch, with an optional worktree: a line without a worktree is a baseline and rows commit directly to its branch; a line with a worktree is a workline and rows commit there. A line whose repository is the launch root is the default line, and any other repository is a submodule line. Rows on one line run serially, lines run in parallel. `Tab` cycles all lines, non-empty lines and lines with a running row, pinning the default line and the cursor's line; `l` opens the line picker (Enter moves the cursor to that line's header, `m` moves the focused row, `c` copies it as a held carrier, `L` forks a new numbered workline), `L` outside the picker one-key forks a numbered sibling; the runner creates a workline's worktree on first run. A workline merges back into its own repository's baseline with plain `git merge <branch>`; a row commits only its own changed paths",
                    "line：一条线绑定一个 git 仓库和一个分支，worktree 可选：没有 worktree 的是 baseline，行直接提交到其分支；有 worktree 的是 workline，行在其中提交。仓库为启动根目录的线是 default line，其余仓库是 submodule line。同线串行、跨线并行。`Tab` 在全部线、非空线和有运行任务的线之间循环，默认线与光标所在线常驻；`l` 打开线选择器（回车选定目标线，`m` 移动当前行，`c` 复制为待发副本，`L` fork 新编号 workline），选择器外 `L` 一键 fork 编号兄弟线；runner 在首次运行时创建 workline 的 worktree。workline 用普通 `git merge <分支>` 合回本仓库的 baseline；每行只提交自己改过的路径",
                ),
                row(
                    "⋄ waiting",
                    "a row just written waits for `␠` to start; `!` resumes paused rows and waiting questions but leaves `⋄` rows waiting",
                    "⋄ 等待：刚写好的行等 `␠` 才开始；`!` 只恢复暂停的行和等待回答的问题，`⋄` 行继续等着",
                ),
                row(
                    "steer",
                    "`s` adds a note to a queued, running or paused row, or answers its waiting question, without stopping it",
                    "steer：`s` 给排队、运行或暂停中的行补一句话，或回答它等待的问题，不打断它",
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
        crate::surface::ABOUT_CARD_LINES + groups.len() + cards + usize::from(self.notice.is_some())
    }

    /// Move through the key screen. True when the key was a movement, so the
    /// caller knows the human is still reading rather than leaving.
    /// The request in front of the cursor, which is what the queue row cuts.
    pub fn request_text(&self) -> String {
        self.queue.with_focused_task_in(self.focus_scope(), |node| {
            node.map(|n| n.title.clone()).unwrap_or_default()
        })
    }

    /// How far the request screen may move. The wrapped height is only known
    /// where the width is, so this counts whole characters as a floor: the
    /// screen clamps to its own lines when it draws.
    pub fn scroll_read(&mut self, key: KeyEvent) -> bool {
        let style = self.settings.keys();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        let bare = !ctrl && !alt;
        let ctrl_only = ctrl && !alt;
        let alt_only = alt && !ctrl;
        let line = match key.code {
            KeyCode::Down => 1,
            KeyCode::Up => -1,
            KeyCode::PageDown => 10,
            KeyCode::PageUp => -10,
            KeyCode::Home => isize::MIN / 2,
            KeyCode::End => isize::MAX / 2,
            KeyCode::Char('j') if style == Keys::Vim && bare => 1,
            KeyCode::Char('k') if style == Keys::Vim && bare => -1,
            KeyCode::Char('n') if style == Keys::Emacs && ctrl_only => 1,
            KeyCode::Char('p') if style == Keys::Emacs && ctrl_only => -1,
            KeyCode::Char('v') if style == Keys::Emacs && ctrl_only => 10,
            KeyCode::Char('v') if style == Keys::Emacs && alt_only => -10,
            KeyCode::Char('f') if style == Keys::Vim && bare => 10,
            KeyCode::Char('b') if style == Keys::Vim && bare => -10,
            _ => return false,
        };
        let total = self.read_total.get();
        let page = self.read_page.get().max(1);
        // Clamp the stored offset before moving, too: the glass may have grown
        // since the last draw, and a raw offset past the new end would swallow
        // the first step back up.
        let current = if total > 0 {
            self.read_at.min(total.saturating_sub(page))
        } else {
            self.read_at
        };
        let next = (current as isize + line).max(0) as usize;
        self.read_at = if total > 0 {
            next.min(total.saturating_sub(page))
        } else {
            next
        };
        true
    }

    /// How far the file list may move. The same keys as the read screen, so a
    /// hand that pages one pages the other.
    pub fn scroll_files(&mut self, key: KeyEvent) -> bool {
        let style = self.settings.keys();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        let bare = !ctrl && !alt;
        let ctrl_only = ctrl && !alt;
        let alt_only = alt && !ctrl;
        let line = match key.code {
            KeyCode::Down => 1,
            KeyCode::Up => -1,
            KeyCode::PageDown => 10,
            KeyCode::PageUp => -10,
            KeyCode::Home => isize::MIN / 2,
            KeyCode::End => isize::MAX / 2,
            KeyCode::Char('j') if style == Keys::Vim && bare => 1,
            KeyCode::Char('k') if style == Keys::Vim && bare => -1,
            KeyCode::Char('n') if style == Keys::Emacs && ctrl_only => 1,
            KeyCode::Char('p') if style == Keys::Emacs && ctrl_only => -1,
            KeyCode::Char('v') if style == Keys::Emacs && ctrl_only => 10,
            KeyCode::Char('v') if style == Keys::Emacs && alt_only => -10,
            KeyCode::Char('f') if style == Keys::Vim && bare => 10,
            KeyCode::Char('b') if style == Keys::Vim && bare => -10,
            _ => return false,
        };
        let total = self.files_total.get();
        let page = self.files_page.get().max(1);
        let current = if total > 0 {
            self.files_at.min(total.saturating_sub(page))
        } else {
            self.files_at
        };
        let next = (current as isize + line).max(0) as usize;
        self.files_at = if total > 0 {
            next.min(total.saturating_sub(page))
        } else {
            next
        };
        true
    }

    pub(super) fn scroll_help(&mut self, key: KeyEvent) -> bool {
        let style = self.settings.keys();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = meta(key.modifiers);
        let bare = !ctrl && !alt;
        let ctrl_only = ctrl && !alt;
        let alt_only = alt && !ctrl;
        let line = match key.code {
            KeyCode::Tab if bare => {
                self.help_lang = match self.help_lang {
                    Lang::En => Lang::Zh,
                    Lang::Zh => Lang::En,
                };
                self.help_total.set(0);
                return true;
            }
            KeyCode::Down => 1,
            KeyCode::Up => -1,
            KeyCode::PageDown => 10,
            KeyCode::PageUp => -10,
            KeyCode::Home => isize::MIN / 2,
            KeyCode::End => isize::MAX / 2,
            KeyCode::Char('j') if style == Keys::Vim && bare => 1,
            KeyCode::Char('k') if style == Keys::Vim && bare => -1,
            KeyCode::Char('f') if style == Keys::Vim && bare => 10,
            KeyCode::Char('b') if style == Keys::Vim && bare => -10,
            KeyCode::Char('n') if style == Keys::Emacs && ctrl_only => 1,
            KeyCode::Char('p') if style == Keys::Emacs && ctrl_only => -1,
            KeyCode::Char('v') if style == Keys::Emacs && ctrl_only => 10,
            KeyCode::Char('v') if style == Keys::Emacs && alt_only => -10,
            _ => return false,
        };
        let total = match self.help_total.get() {
            0 => self.help_len(),
            total => total,
        };
        let last = total.saturating_sub(self.help_page.get().max(1));
        // Clamp the stored offset before moving, too: the glass may have grown
        // since the last draw, and a raw offset past the new end would swallow
        // the first step back up.
        let current = self.help_at.min(last);
        self.help_at = ((current as isize + line).max(0) as usize).min(last);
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
        if self.settings.keys() == pearl_settings::Keys::Vim {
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
        if let Some(refusal) = self.draft_refusal() {
            return String::from(refusal);
        }
        let Mode::Input(input) = &self.mode else {
            unreachable!()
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
        if let Some(refusal) = self.draft_refusal() {
            self.notice = Some(String::from(refusal));
            return;
        }
        let text = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\t', " ");
        let path = text.trim();
        let path_obj = std::path::Path::new(path);
        let is_picture = !path.is_empty()
            && pearl_image::ImageMime::from_path(path_obj).is_some()
            && path_obj.is_file();
        let (model, vision) = if is_picture {
            let house = self.house_for_selection();
            let model = self.settings.model();
            let vision = self
                .card_for(&house, &model)
                .is_some_and(|card| card.vision);
            (model, vision)
        } else {
            (String::new(), false)
        };
        let mut notice = None;
        let mut staged = None;
        {
            let Mode::Input(input) = &mut self.mode else {
                unreachable!()
            };
            if !is_picture {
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
                match std::fs::read(path) {
                    Ok(bytes) if bytes.len() <= room => {
                        staged = Some((bytes, std::path::PathBuf::from(path), false));
                    }
                    Ok(bytes) => match pearl_image::shrink_to_fit(&bytes, room) {
                        Some(fit) => {
                            let png = path_obj.with_extension("png");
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
        if let Some(refusal) = self.draft_refusal() {
            self.notice = Some(String::from(refusal));
            return;
        }
        let house = self.house_for_selection();
        let model = self.settings.model();
        let vision = self
            .card_for(&house, &model)
            .is_some_and(|card| card.vision);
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
                None => Some(String::from(
                    "no picture on the clipboard (or no clipboard tool to read it)",
                )),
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
        if let Some(refusal) = self.draft_refusal() {
            return String::from(refusal);
        }
        let name = clip.name().to_string();
        let (count, used) = match &self.mode {
            Mode::Input(input) => (
                input.pictures.len(),
                input.pictures.iter().fold(0usize, |sum, picture| {
                    sum.saturating_add(picture.bytes.len())
                }),
            ),
            _ => (0, 0),
        };
        if count >= pearl_image::MAX_PER_ROW {
            return String::from("a row carries at most four pictures");
        }
        if used >= pearl_image::MAX_BYTES_PER_ROW {
            return String::from("a row carries at most ten megabytes of pictures");
        }
        let room = pearl_image::MAX_BYTES_PER_ROW - used;
        if clip.bytes.len() <= room {
            return self.stage_picture_bytes(clip.bytes, std::path::PathBuf::from(name), false);
        }
        match pearl_image::shrink_to_fit(&clip.bytes, room) {
            Some(fit) => {
                self.stage_picture_bytes(fit.bytes, std::path::PathBuf::from("clipboard.png"), true)
            }
            None if clip.bytes.len() > pearl_clipboard::MAX_CLIPBOARD_BYTES => {
                String::from("that picture is over ten megabytes and cannot be fitted")
            }
            None => String::from("that picture is not a picture PEARL can read or fit"),
        }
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
        if let Some(refusal) = self.draft_refusal() {
            self.notice = Some(String::from(refusal));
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
        if let Some(refusal) = self.draft_refusal() {
            self.picture_picker = false;
            self.notice = Some(String::from(refusal));
            return;
        }
        let Mode::Input(input) = &mut self.mode else {
            unreachable!()
        };
        let count = input.pictures.len();
        let said = if number > 0 && number <= count {
            self.picture_picker = false;
            input.pictures.remove(number - 1);
            for (index, picture) in input.pictures.iter_mut().enumerate() {
                picture.reference.label = (index + 1).to_string();
            }
            let left = input.pictures.len();
            format!("removed picture {number} from this draft ({left} left)")
        } else if count == 0 {
            self.picture_picker = false;
            String::from("no picture on this draft to remove")
        } else {
            // A mistyped label is not a choice: keep the list armed so the
            // next digit can still pick one, and say what the labels are.
            self.picture_picker = true;
            format!("no picture {number} on this draft -- choose 1..{count}")
        };
        self.notice = Some(said);
    }

    /// The single line of keys: the groups flattened in their own order.
    pub fn key_items(&self) -> Vec<String> {
        self.key_groups()
            .into_iter()
            .flat_map(|(_, items)| items)
            .collect()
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
        let budget = self.settings.context_budget();
        let context = format!("ctx {}", self.gauge.fill(budget.window));
        let mut items = vec![
            format!("{model}(m|M)"),
            match self.settings.stated_dialect() {
                Some(d) => format!("{effort} {}(e)", d.as_str()),
                None => format!("{effort}(e)"),
            },
            context,
            format!("lanes {}(N)", self.settings.lanes()),
            format!("{}(\\)", self.settings.keys().as_str()),
        ];
        items.extend(self.cache_item());
        items.extend(self.endpoint_items());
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

    /// Whether a rendered status item is in an alert band. The text carries no
    /// warning glyph: the alert style is the warning, and the band is read from
    /// the same gauge, settings and balance state that formatted the item.
    pub fn item_is_loud(&self, item: &str) -> bool {
        if item.starts_with("ctx ") {
            let budget = self.settings.context_budget();
            return budget.reached(self.gauge.peak_prompt_tokens());
        }
        if item.starts_with("cache ") {
            return self
                .gauge
                .cache_window()
                .is_some_and(|window| window.worst < LOW_CACHE_SHARE);
        }
        if item.starts_with("ttft ") {
            return self
                .gauge
                .endpoint_window()
                .is_some_and(|window| window.ttft_worst_ms >= SLOW_TTFT_MS);
        }
        if item.starts_with("dec ") {
            return self.gauge.endpoint_window().is_some_and(|window| {
                window
                    .decode_worst_per_s
                    .or(window.decode_avg_per_s)
                    .is_some_and(|rate| rate <= SLOW_DECODE_PER_S)
            });
        }
        if item.starts_with("bal ") {
            return self.balance_is_low();
        }
        false
    }

    /// The cache average of the last minute, beside the spend readings. The
    /// average is the steady behaviour; the worst share of the same minute
    /// still marks the reading loud when it drops below nine tenths, so a cold
    /// round is not averaged out of the warning. Nothing is shown before a
    /// round reports its cache share.
    fn cache_item(&self) -> Option<String> {
        let window = self.gauge.cache_window()?;
        Some(format!("cache {}%", window.average))
    }

    /// The endpoint's readings as status-row items: `ttft 5.2s`, `dec 170/s`.
    /// The wait for the first token and the decode rate are the two numbers
    /// that say the answer is slow before the clock on a round does. Their
    /// alert band is read from the same one-minute worst sample by
    /// [`App::item_is_loud`], while `telemetry` paints the same averages and
    /// worst values beside them, so both surfaces agree on what is healthy.
    fn endpoint_items(&self) -> Vec<String> {
        let Some(window) = self.gauge.endpoint_window() else {
            return Vec::new();
        };
        let mut items = vec![format!(
            "ttft {:.1}s",
            f64::from(window.ttft_avg_ms) / 1000.0
        )];
        if let Some(decode) = window.decode_avg_per_s {
            items.push(format!("dec {decode}/s"));
        }
        items
    }

    /// The second status row: the last few minutes of spend, as money. A
    /// balance is a single state of the selected house and stays on the first
    /// row beside the other always-on readings; three windows are a table and
    /// get a row of their own only when at least one can be priced. Tokens
    /// belong to the total on the first row and are not said twice here.
    ///
    /// The line is priced at whole-second resolution, so a live frame pays
    /// for one pass over the ledger per second rather than one per frame. A
    /// new bill, a rate refresh or a house/model switch invalidates it at once.
    pub fn meter_items(&self) -> Vec<String> {
        let now = now_millis();
        let second = now.div_euclid(1_000);
        let ctx = self.price_context();
        let bills = self.gauge.bill_count();
        if let Some(cache) = self.spend_cache.borrow().as_ref()
            && cache.bills == bills
            && cache.cards_epoch == self.cards_epoch
            && cache.house == ctx.house
            && cache.model == ctx.model
            && cache.second == second
        {
            return cache.items.clone();
        }
        let items = self.spend_items_for(now, &ctx);
        *self.spend_cache.borrow_mut() = Some(SpendCache {
            bills,
            cards_epoch: self.cards_epoch,
            house: ctx.house,
            model: ctx.model,
            second,
            items: items.clone(),
        });
        items
    }

    /// What this launch has cost so far, in the same spelling a task's row
    /// uses. `None` until something has been billed in this launch; bills
    /// read back off the log belong to the ledger, not to this session.
    pub fn money(&self) -> Option<String> {
        let total = self.gauge.launched();
        (!total.is_empty()).then(|| total.describe())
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

    /// What moves each window, in the style the human chose. The queue's rule
    /// names the keys that move the cursor through the tree; the report's rule
    /// names the keys that move the window down the answer. The row stopped
    /// naming them for the same reason it stopped naming the knobs: a key
    /// printed on the window it moves is learned where the eye already is, and
    /// the row's width goes back to the operations that need it.
    /// How this style spells "step the value under the cursor to its next
    /// rung", for the line above the oneshot page. The arrows answer in every
    /// style; the letters are the style's own.
    pub fn change_motion(&self) -> &'static str {
        match self.settings.keys() {
            Keys::Plain => "←→",
            Keys::Vim => "h|l",
            Keys::Emacs => "C-b|C-f",
        }
    }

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
        if self.support != pearl_terminal::Support::Full {
            return "⇧⇩|PgUp|PgDn";
        }
        match self.settings.keys() {
            Keys::Plain => "⇧⇩|PgUp|PgDn",
            Keys::Vim => "j|k|f|b",
            Keys::Emacs => "C-n|C-p|C-v|M-v",
        }
    }

    /// How this keyboard style spells "leave this screen". Emacs uses the
    /// standard abort chord; the other two styles use the escape key they
    /// already teach. Every overlay prints this label, so the key shown on
    /// the glass is the key the same hand is expected to press.
    pub fn close_label(&self) -> &'static str {
        match self.settings.keys() {
            Keys::Emacs => "C-g",
            Keys::Plain | Keys::Vim => "⎋",
        }
    }

    /// The queue's hint also carries `Tab`: the row leaves it out because it
    /// changes the shape of the list rather than the row in front of the cursor
    /// (ADR 74), and the title's dim view reading is no place for a key to be
    /// learned. The queue's hint is the one that has to hold `Tab view` beside
    /// the keys that move the queue, so its motion words are dropped to the
    /// bare pairs: with the line's banner in the title the rule has 39 cells of
    /// hint to spend at 120 columns, and a hint that reads `PgUp|PgDn` still
    /// names the keys. `?` keeps the sentences (`screen`, `ends`, `half`).
    pub fn motion_hints(&self) -> (String, String) {
        if self.support != pearl_terminal::Support::Full {
            return (
                String::from("⇧⇩ task⋮ PgUp|PgDn⋮ Home|End⋮ Tab view"),
                String::from("Alt+⇧⇩ line⋮ Alt+PgUp|PgDn screen⋮ Alt+Home|End ends"),
            );
        }
        match self.settings.keys() {
            Keys::Plain => (
                String::from("⇧⇩ task⋮ PgUp|PgDn⋮ Home|End⋮ Tab view"),
                String::from("Alt+⇧⇩ line⋮ Alt+PgUp|PgDn screen⋮ Alt+Home|End ends"),
            ),
            Keys::Vim => (
                String::from("j|k task⋮ f|b⋮ C-d|C-u⋮ gg|G⋮ Tab view"),
                String::from("M-j|M-k line⋮ M-f|M-b screen⋮ M-C-d|M-C-u half⋮ M-gg|M-G ends"),
            ),
            Keys::Emacs => {
                let (page_down, page_up) = self.emacs_page();
                let (oldest, newest) = self.emacs_ends();
                (
                    String::from("C-n|C-p task⋮ C-v|M-v⋮ M-/|M-\\⋮ Tab view"),
                    format!("M-n|M-p line⋮ {page_down}|{page_up} screen⋮ {oldest}|{newest} ends"),
                )
            }
        }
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

    /// The prompt split where a narrow window may cut it: the label says which
    /// act is being typed and survives, and the body is what the human is
    /// typing and yields from the front.
    pub fn prompt_parts(&self) -> (String, String) {
        match &self.mode {
            Mode::Input(input) => {
                let body = input.draft.text().to_string();
                let mut label = match &input.kind {
                    InputKind::Append => String::from("append: "),
                    InputKind::InsertNow => String::from("insert first: "),
                    InputKind::Oneshot => String::from("oneshot: "),
                    InputKind::Steer(_) => String::from("steer: "),
                    InputKind::Answer(_) => String::from("answer: "),
                    InputKind::Redirect(_) => String::from("rewrite: "),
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
