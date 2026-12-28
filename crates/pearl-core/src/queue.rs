//! queue --- the persistent, editable flat list of work, and its state machine.
//!
//! The queue is the product. It lives outside the model's context so fold
//! cannot drop a task the human asked for. The list is flat: every row stands
//! in one order, belongs to one fixed work line (a git worktree, branch and
//! base commit), and the human edits that list directly.
//!
//! `Queue` is a handle, cheap to clone: the surface edits one clone while the
//! runner drains another, and both see one list. Every method locks for the
//! length of its own call and no longer.

use std::collections::{HashMap, HashSet};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, MutexGuard};

/// One answer's reading, as a number a carrier can be compared against.
///
/// It is written by hand rather than taken from the standard library so two
/// builds read the same log the same way: FNV-1a over the answer's bytes, and
/// zero when the row has no answer yet.
fn reading(node: &Node) -> u64 {
    let Some(answer) = node.result.as_deref() else {
        return 0;
    };
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in answer.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Whether two repository paths name the same directory. Equal strings answer
/// without touching the filesystem; otherwise the real paths are compared, so
/// a symlink or trailing slash still finds the line that already names it.
pub fn same_repo(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    match (crate::paths::canonical(a), crate::paths::canonical(b)) {
        (Some(a), Some(b)) => crate::paths::same_canonical(&a, &b),
        _ => {
            #[cfg(windows)]
            {
                crate::paths::key(a) == crate::paths::key(b)
            }
            #[cfg(not(windows))]
            {
                a.trim_end_matches(['/', '\\']) == b.trim_end_matches(['/', '\\'])
            }
        }
    }
}

/// A stable identity for a piece of work named by a row title: runs of
/// whitespace collapse to one space, surrounding space is dropped, and ASCII
/// letters are lowercased. Structural guards compare this instead of exact
/// strings, so a dispatch cannot carry the same work round a loop under a
/// different case or spacing.
pub fn canonical_work(title: &str) -> String {
    title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// Whether a changed path is scratch rather than tracked work: a hidden
/// path, whose first component starts with a dot. A row whose only changes
/// are scratch left the repository as it found it, so an action that failed
/// there is still a dead end.
fn scratch_path(path: &str) -> bool {
    let path = path.trim();
    let path = path.strip_prefix("./").unwrap_or(path);
    path.starts_with('.')
}

/// Whether a row left no tracked work behind: no commits and no changed
/// path outside scratch. That is the condition under which a failed action
/// is recorded as a dead end for the chain.
fn leaves_no_tracked_work(node: &Node) -> bool {
    node.commits.unwrap_or(0) == 0 && node.changed_paths.iter().all(|path| scratch_path(path))
}

/// Lowercase an action or a move and keep only the characters a command or
/// a path is made of. Everything else -- markdown dressing, quotes, prose
/// and wide punctuation -- becomes a space, so a command copied into a
/// sentence still reads as the same sequence of tokens.
fn action_normal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let low = ch.to_ascii_lowercase();
        if low.is_ascii_alphanumeric()
            || matches!(
                low,
                '/' | '\\' | '.' | '_' | '-' | ':' | '=' | '@' | '+' | '~'
            )
        {
            out.push(low);
        } else {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The alphanumeric words of a normalised action. Paths split on their
/// punctuation, so `/usr/bin/python3` and `/opt/python3` share `python3`.
fn action_words(normal: &str) -> Vec<String> {
    normal
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether `needle` appears in `haystack` as a whole token rather than as
/// the middle of a longer word. Slashes, dots and colons are boundaries, so
/// `foo.py` matches inside `scripts/foo.py` but not inside `barfoo.py`.
fn contains_token(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    haystack.match_indices(needle).any(|(at, _)| {
        let before = haystack[..at].chars().next_back();
        let after = haystack[at + needle.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            && !after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The tokens of a normalised action that name a path.
fn action_paths(normal: &str) -> Vec<String> {
    normal
        .split_whitespace()
        .filter(|token| {
            token.len() >= 4
                && token.chars().any(|c| c.is_ascii_alphanumeric())
                && (token.contains('/') || token.contains('\\') || token.contains('.'))
        })
        .map(str::to_string)
        .collect()
}

/// The longest run of words two normalised actions share in the same order,
/// returned as `(words, characters, first matched word)`.
fn longest_common_run(fp: &[String], mv: &[String]) -> (usize, usize, String) {
    let mut best = (0usize, 0usize, String::new());
    for i in 0..fp.len() {
        for j in 0..mv.len() {
            let mut k = 0;
            let mut chars = 0;
            while i + k < fp.len() && j + k < mv.len() && fp[i + k] == mv[j + k] {
                chars += fp[i + k].len();
                k += 1;
            }
            if k > best.0 || (k == best.0 && chars > best.1) {
                best = (k, chars, if k > 0 { fp[i].clone() } else { String::new() });
            }
        }
    }
    best
}

/// The words of a shell command after the wrappers that only launch it.
/// `timeout 120 /usr/bin/python3 probe.py` starts at `/usr/bin/python3`, and
/// `sh -c 'exit 1'` starts at `exit`.
fn command_tokens(normal: &str) -> Vec<String> {
    let tokens: Vec<&str> = normal.split_whitespace().collect();
    let mut at = 0;
    while at < tokens.len() {
        match tokens[at] {
            "bash" | "sh" | "zsh" | "dash" | "env" | "command" | "nohup" => {
                at += 1;
                if tokens.get(at) == Some(&"-c") {
                    at += 1;
                }
                while tokens
                    .get(at)
                    .is_some_and(|token| token.contains('=') && !token.starts_with('='))
                {
                    at += 1;
                }
            }
            "timeout" => {
                at += 1;
                if tokens.get(at).is_some_and(|token| {
                    token
                        .chars()
                        .all(|c| c.is_ascii_digit() || matches!(c, '.' | 's' | 'm' | 'h'))
                }) {
                    at += 1;
                }
            }
            _ => break,
        }
    }
    tokens[at..]
        .iter()
        .map(|token| (*token).to_string())
        .collect()
}

/// Whether the command's program is named in the move. A path program is
/// recognised by its leaf as well, so `/usr/bin/python3` matches both
/// `/usr/bin/python3` and `python3`.
fn program_mentioned(program: &str, move_norm: &str) -> bool {
    if program.contains('/') || program.contains('\\') {
        let leaf = program
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(program)
            .trim_start_matches('.');
        if !leaf.is_empty() && contains_token(move_norm, leaf) {
            return true;
        }
    }
    contains_token(move_norm, program)
}

/// The leaf of a path: everything after its last slash. `scripts/probe.py`
/// and `/repo/scripts/probe.py` share `probe.py`.
fn path_leaf(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Whether a move names a path by its leaf as a whole token. Short leaves are
/// not trusted on their own: `a.rs` can appear in prose by accident.
fn leaf_mentioned(path: &str, haystack: &str) -> bool {
    let leaf = path_leaf(path);
    leaf.len() >= 5
        && leaf.chars().any(|c| c.is_ascii_alphanumeric())
        && contains_token(haystack, leaf)
}

/// A `next` move only repeats a command when it names the same program and
/// at least one concrete part of the command: a path, another word, or the
/// whole command when it has no argument. Naming a file the command used is
/// not enough: `fix scripts/probe.py` edits it, it does not run it. Once the
/// command names a path, only that path or its leaf counts, so sharing an
/// interpreter with a different script is new work rather than a repeat.
fn bash_mentions_action(fp_norm: &str, mv_norm: &str) -> bool {
    let command = command_tokens(fp_norm);
    let Some(program) = command.first() else {
        return false;
    };
    if !program_mentioned(program, mv_norm) {
        return false;
    }
    let args = &command[1..];
    if args.is_empty() {
        return true;
    }
    let paths: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|token| {
            !token.starts_with('-')
                && token.len() >= 3
                && token.chars().any(|c| c.is_ascii_alphanumeric())
                && (token.contains('/') || token.contains('\\') || token.contains('.'))
        })
        .collect();
    if !paths.is_empty() {
        return paths
            .iter()
            .any(|path| contains_token(mv_norm, path) || leaf_mentioned(path, mv_norm));
    }
    let words: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|token| {
            !token.starts_with('-')
                && token.len() >= 2
                && token.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .collect();
    if words.is_empty() {
        return true;
    }
    words.iter().any(|word| contains_token(mv_norm, word))
}

fn generic_mentions_action(fp_norm: &str, mv_norm: &str) -> bool {
    if contains_token(mv_norm, fp_norm) || contains_token(fp_norm, mv_norm) {
        return true;
    }
    let fp_paths = action_paths(fp_norm);
    let mv_paths = action_paths(mv_norm);
    if !fp_paths.is_empty() || !mv_paths.is_empty() {
        return fp_paths
            .iter()
            .any(|path| contains_token(mv_norm, path) || leaf_mentioned(path, mv_norm))
            || mv_paths
                .iter()
                .any(|path| contains_token(fp_norm, path) || leaf_mentioned(path, fp_norm));
    }
    let (run, chars, _) = longest_common_run(&action_words(fp_norm), &action_words(mv_norm));
    run >= 2 && chars >= 5
}

/// Whether a failed action was the same one a `next` move named. The move's
/// kind is part of the identity: a `fix` that touches the file a failed
/// `bash` command used is new work, while a `check` that runs that command
/// again is the loop this guard exists to stop.
fn mentions_same_action(kind: Option<&str>, move_text: &str, fingerprint: &str) -> bool {
    let tool = fingerprint.split_whitespace().next().unwrap_or_default();
    let allowed = match kind {
        None => true,
        Some("check") => tool == "bash",
        Some("read") => matches!(tool, "read" | "search"),
        Some("fix") => matches!(tool, "edit" | "write"),
        Some("commit") => tool == "commit",
        Some(_) => true,
    };
    if tool.is_empty() || !allowed {
        return false;
    }
    let body = fingerprint
        .trim_start()
        .split_once(|c: char| c.is_whitespace())
        .map(|(_, body)| body)
        .unwrap_or_default();
    // `commit` carries no telling argument in its fingerprint. A failed
    // commit with nothing else to show is still the same move as another
    // commit, while a pathless read or search is too general to match.
    if body.trim().is_empty() {
        return tool == "commit" && kind == Some("commit");
    }
    let fp_norm = action_normal(body);
    let mv_norm = action_normal(move_text);
    if fp_norm.is_empty() || mv_norm.is_empty() {
        return false;
    }
    if tool == "bash" {
        bash_mentions_action(&fp_norm, &mv_norm)
    } else {
        generic_mentions_action(&fp_norm, &mv_norm)
    }
}

/// The external key that makes one dispatch batch's continuation idempotent.
fn dispatch_continuation_key(group: NodeId) -> String {
    format!("dispatch:{group}")
}

/// The user-facing title of an automatic continuation. Its job is to tell the
/// model what just finished, which lines ran, and how a further round is asked
/// for, without changing the static ground prefix every request shares. Naming
/// the lines matters: the continuation is the only place the model learns which
/// lines took part, and a `next` move only fans out again when it names them.
fn continuation_title(base: &str, lines: &[String]) -> String {
    const ROOM: usize = 140;
    let base = crate::one_line(base);
    let head: String = base.chars().take(ROOM).collect();
    let head = head.trim();
    let ran = if lines.is_empty() {
        String::from("the dispatched rows")
    } else {
        format!("the {} dispatched rows", lines.join(", "))
    };
    // The boundary is named in the row itself: the continuation stands on the
    // line that dispatched and a write into another line's checkout is refused
    // there. Left to a base title that names another repository, a row spent
    // rounds on refusals; the continuation says what it may do instead.
    const ASK: &str = "Review their results and carry the task forward on this line: read the dispatched rows and commit the pointers here, do not write inside another line's checkout, and end with a next block naming any line needed for another round, with `need: yes` when another round is required and `need: no` when the batch's work is done.";
    if head.is_empty() {
        format!("Continue after {ran} settled. {ASK}")
    } else {
        format!("Continue after {ran} settled: {head}. {ASK}")
    }
}

/// How many changed paths a row keeps for its report.
const KEPT_CHANGED_PATHS: usize = 8;

/// How many steering messages a row keeps after they were read.
const KEPT_STEERS: usize = 8;

use pearl_runtime::{LineQueue, Shared};

use serde::de::Deserializer;
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::event::Event;
use crate::id::NodeId;
use crate::node::{Frame, Line, Node, NodeState, Position, Request, Steering};
use crate::verb::Verb;

/// An illegal transition or a reference to a node that is not there.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum QueueError {
    #[error("no such task: {0}")]
    Unknown(NodeId),
    #[error("task {id} is {found:?}, expected {expected}")]
    WrongState {
        id: NodeId,
        found: NodeState,
        expected: &'static str,
    },
    #[error("task {0} is terminal and cannot change")]
    Terminal(NodeId),
    #[error("a steering request needs a target task")]
    SteeringNeedsTarget,
    #[error("a task needs a word: an empty title is not work")]
    Empty,
    #[error("a row carries at most four pictures")]
    TooManyImages,
    #[error("a row carries at most ten megabytes of pictures")]
    ImageBytes,
    #[error("row {0} is already on that line")]
    SameLine(NodeId),
    #[error("oneshot row {0} settles inside its own row and dispatches nothing")]
    Oneshot(NodeId),
    #[error("line {0} is a workline; a dispatch never lands on a workline")]
    WorklineTarget(NodeId),
}

type Result<T> = std::result::Result<T, QueueError>;

/// What one `! resume` did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resumed {
    /// Task rows that are dispatchable now: queued and not held.
    pub rows: usize,
    /// Rows whose question to the human was dropped on the way.
    pub dropped_questions: usize,
    pub events: Vec<Event>,
}

/// The task list. Serialize it to persist the list; deserialize to resume.
#[derive(Debug, Clone, Default)]
pub struct Queue {
    tree: Shared<Tree>,
    /// Moves on every write, so an event loop redraws even for a transient
    /// activity line that never reaches the journal.
    revision: Arc<AtomicU64>,
    /// Moves only when the serialized queue state changes, so the journal
    /// watcher does not serialize a list for every activity update.
    state_revision: Arc<AtomicU64>,
}

struct TreeGuard<'a> {
    inner: MutexGuard<'a, Tree>,
    revision: &'a AtomicU64,
    state_revision: &'a AtomicU64,
    wrote: bool,
}

impl Deref for TreeGuard<'_> {
    type Target = Tree;
    fn deref(&self) -> &Tree {
        &self.inner
    }
}

impl DerefMut for TreeGuard<'_> {
    fn deref_mut(&mut self) -> &mut Tree {
        self.wrote = true;
        &mut self.inner
    }
}

impl Drop for TreeGuard<'_> {
    fn drop(&mut self) {
        if self.wrote {
            self.revision.fetch_add(1, Ordering::Release);
        }
        if self.inner.state_changed {
            self.inner.state_changed = false;
            self.state_revision.fetch_add(1, Ordering::Release);
        }
    }
}

/// A merge request as older snapshots wrote it. `heal` turns each into a
/// merge row on the default line and then forgets it.
#[derive(Debug, Clone, Deserialize)]
struct LegacyMerge {
    line: NodeId,
    #[serde(default)]
    attempts: u32,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct Tree {
    #[serde(default)]
    nodes: HashMap<NodeId, Node>,
    #[serde(default)]
    order: Vec<NodeId>,
    #[serde(default)]
    lines: Vec<Line>,
    #[serde(default)]
    default_line: Option<NodeId>,
    /// Pearl's launch repository root, persisted so default-line
    /// classification does not depend on which slot is currently recorded as
    /// default. Empty in old snapshots; `heal` fills it from the default line.
    #[serde(default)]
    launch_root: String,
    #[serde(default)]
    serial: u64,
    /// Merge requests from older snapshots, read once and turned into merge
    /// rows on the default line by `heal`. New snapshots hold rows instead.
    #[serde(default, rename = "merges", skip_serializing)]
    legacy_merges: Vec<LegacyMerge>,
    focus: Option<NodeId>,
    /// The line whose header holds the cursor. Mutually exclusive with
    /// `focus`: the cursor rests either on one row or on one line header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    focus_line: Option<NodeId>,
    /// A counter that moves only when something a queue row draws changes.
    /// Report-only writes (activity, reasoning, bills, notes) leave it alone,
    /// so they never force the pane to re-lay its rows.
    #[serde(skip)]
    list_epoch: u64,
    /// Set by a mutation that changes a serialized field, and cleared by
    /// `TreeGuard` when it publishes the state revision.
    #[serde(skip)]
    state_changed: bool,
}

/// The display order of fixed lines, plus a by-id index when the queue has
/// enough lines that searching the order for every row would add up. Most
/// queues carry one or two lines, where the small linear scan is cheaper than
/// building a map.
struct LineOrder {
    ids: Vec<NodeId>,
    by_id: Option<HashMap<NodeId, usize>>,
}

impl LineOrder {
    const HASH_THRESHOLD: usize = 4;

    fn new(ids: Vec<NodeId>) -> Self {
        let by_id = (ids.len() > Self::HASH_THRESHOLD).then(|| {
            ids.iter()
                .copied()
                .enumerate()
                .map(|(at, id)| (id, at))
                .collect()
        });
        Self { ids, by_id }
    }

    fn len(&self) -> usize {
        self.ids.len()
    }

    fn get(&self, at: usize) -> Option<NodeId> {
        self.ids.get(at).copied()
    }

    fn position(&self, id: NodeId) -> Option<usize> {
        match &self.by_id {
            Some(by_id) => by_id.get(&id).copied(),
            None => self.ids.iter().position(|held| *held == id),
        }
    }

    fn into_ids(self) -> Vec<NodeId> {
        self.ids
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Landing {
    Free,
    Held,
}

/// Why a queued row is not being handed to a lane right now: the dispatch
/// scan's own test, read out one reason at a time.
///
/// `Queue::wait_reason` answers with this, and the scan that hands out rows is
/// that same answer with nothing claimed, so a reason shown to a human cannot
/// disagree with what the runner does. One reason at a time, in the order the
/// scan applies them: a row that is not queued is owed no turn, and a row whose
/// parent has not started is not asked about its line yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitReason {
    /// The row is not a queued one -- it has begun, settled, or is not in the
    /// queue at all -- so no turn is owed it.
    NotQueued,
    /// The human holds the row: only a press lets it go.
    Held,
    /// The row was split off a parent row that has not started yet.
    ParentQueued(NodeId),
    /// The row merges a source line that still has a queued or running row.
    SourceBusy(NodeId),
    /// A lane holds the row's line; the row's own line is `Queue::line_of`.
    LineBusy,
}

/// Where a fork is made from, as the human pointed at it. The three readings
/// are the three places the cursor can rest: on the line's header, which is
/// where the line itself started; on one of its rows, which is as far as the
/// fork reads; or on nothing in particular (a line picked in the list), which
/// falls back to the line's last finished row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForkAt {
    /// The cursor rests on the line's header: carry no history, stand on the
    /// line's own base.
    Start,
    /// The cursor rests on this row: carry the finished rows up to it.
    Row(NodeId),
    /// No row under the cursor: carry the line's last finished row.
    Last,
}

/// Which lines a queue view shows. Every filtered view keeps the default line
/// and the cursor's line visible, so the row under the cursor is never hidden
/// by switching views. The queue owns the reading so a surface can ask for the
/// focused row, a position or a step without building the whole list itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowsShown {
    /// Every line, including empty ones, in line-grouped order.
    All,
    /// Lines that hold at least one row, plus the default and cursor lines.
    NonEmpty,
    /// Lines with a row running right now, plus the default and cursor lines.
    Running,
}

/// What the cursor reads as, taken under one tree lock. A frame asks this
/// before it does anything heavier: if the list revision and the focused
/// row's state are what the last frame saw, there is nothing to repair.
#[derive(Clone, Copy, Debug, Default)]
pub struct FocusReading {
    /// Moves whenever a row, its order or the cursor changes.
    pub list_revision: u64,
    pub focus: Option<NodeId>,
    /// The line whose header holds the cursor, when the cursor is not on a row.
    pub focus_line: Option<NodeId>,
    /// The focused row's state, when that row exists.
    pub current: Option<(NodeId, NodeState)>,
    /// Whether the focused row, or the focused line header, is shown under the
    /// scope this was read for.
    pub shown: bool,
}

/// The rows in list order, borrowed from the tree under its one lock.
pub struct ViewRows<'a> {
    tree: &'a Tree,
    ids: Vec<NodeId>,
    line_by_id: std::collections::HashMap<NodeId, &'a Line>,
    merged: std::collections::HashSet<NodeId>,
}

impl<'a> ViewRows<'a> {
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// How many fixed work lines the queue carries, borrowed under the view.
    pub fn line_count(&self) -> usize {
        self.tree.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn ids(&self) -> &[NodeId] {
        &self.ids
    }

    pub fn node(&self, at: usize) -> Option<&'a Node> {
        self.ids.get(at).and_then(|id| self.tree.nodes.get(id))
    }

    pub fn nodes(&self) -> impl DoubleEndedIterator<Item = &'a Node> + '_ {
        self.ids.iter().filter_map(|id| self.tree.nodes.get(id))
    }

    pub fn get(&self, id: NodeId) -> Option<&'a Node> {
        self.tree.nodes.get(&id)
    }

    pub fn focus(&self) -> Option<NodeId> {
        self.tree.focus
    }

    /// The line whose header holds the cursor, if any.
    pub fn focus_line(&self) -> Option<NodeId> {
        self.tree.focus_line
    }

    /// The line whose header holds the cursor when that line is shown under
    /// `scope`.
    pub fn focus_line_in(&self, scope: RowsShown) -> Option<NodeId> {
        let line = self.tree.focus_line?;
        self.tree.line_shown_in(scope, line).then_some(line)
    }

    /// The focused row when it is shown under `scope`.
    pub fn focus_in(&self, scope: RowsShown) -> Option<NodeId> {
        let id = self.tree.focus?;
        let node = self.tree.nodes.get(&id)?;
        self.tree.shows_in(scope, node).then_some(id)
    }

    /// The line under the cursor, whether the cursor is on its header or on
    /// one of its rows. A hidden cursor reads as no line.
    pub fn cursor_line_in(&self, scope: RowsShown) -> Option<NodeId> {
        if let Some(line) = self.tree.focus_line {
            return self.tree.line_shown_in(scope, line).then_some(line);
        }
        let id = self.tree.focus?;
        let node = self.tree.nodes.get(&id)?;
        if !self.tree.shows_in(scope, node) {
            return None;
        }
        node.line.or(self.tree.default_line)
    }

    pub fn position(&self, id: NodeId) -> Option<usize> {
        self.ids.iter().position(|row| *row == id)
    }

    pub fn guarded(&self, id: NodeId) -> bool {
        self.tree.nodes.get(&id).is_some_and(|node| node.held)
    }

    pub fn shows(&self, id: NodeId) -> bool {
        self.tree.nodes.contains_key(&id)
    }

    /// The line ids shown under `scope`, in the same default-first order the
    /// list groups its rows in.
    pub fn shown_lines_in(&self, scope: RowsShown) -> Vec<NodeId> {
        self.tree.shown_lines_in(scope)
    }

    /// Every fixed work line, default first, cloned under the same lock as the
    /// rows. A frame that asks the queue for its lines once per frame pays a
    /// walk of the whole fence for each line on every draw; read under the
    /// view lock, the same reading comes with the rows it draws.
    pub fn lines(&self) -> Vec<Line> {
        self.tree
            .ordered_lines()
            .into_iter()
            .filter_map(|id| self.tree.lines.iter().find(|line| line.id == id).cloned())
            .collect()
    }

    /// The row ids shown under `scope`, in display order.
    pub fn shown_ids_in(&self, scope: RowsShown) -> Vec<NodeId> {
        self.tree.shown_ids_in(scope)
    }

    /// Whether the queue keeps more than one fixed work line.
    pub fn marks_lines(&self) -> bool {
        self.tree.lines.len() > 1
    }

    /// Whether a merge row that settled Done names `line` as its source: that
    /// line's commit is already in the baseline.
    pub fn merged_line(&self, line: NodeId) -> bool {
        self.merged.contains(&line)
    }

    pub fn line(&self, id: NodeId) -> Option<&'a Line> {
        let at = self.tree.nodes.get(&id)?.line.or(self.tree.default_line)?;
        if self.tree.lines.len() <= 1 {
            return self.tree.lines.first().filter(|line| line.id == at);
        }
        self.line_by_id.get(&at).copied()
    }

    /// The work line a row belongs to, when the node is already in hand.
    pub fn line_of(&self, node: &Node) -> Option<&'a Line> {
        let at = node.line.or(self.tree.default_line)?;
        if self.tree.lines.len() <= 1 {
            return self.tree.lines.first().filter(|line| line.id == at);
        }
        self.line_by_id.get(&at).copied()
    }

    /// The lines a lane holds under this view: the line every running row
    /// stands on. A list that reads the wait of every row in one pass reads
    /// this once, rather than walking the tree once per row.
    pub fn busy_lines(&self) -> Vec<Option<NodeId>> {
        self.tree
            .nodes
            .values()
            .filter(|node| node.state == NodeState::Running)
            .map(|node| self.tree.line_of_node(node.id))
            .collect()
    }

    /// Why the row with `id` is not runnable now, given the lines `busy` holds;
    /// `None` means the next dispatch may take it.
    ///
    /// The criterion is `Tree::wait_reason` -- the dispatch scan's own -- read
    /// without claiming anything or moving anything, so a phrase a surface
    /// draws for a human cannot promise a turn the runner will not give.
    pub fn wait_reason(&self, id: NodeId, busy: &[Option<NodeId>]) -> Option<WaitReason> {
        self.tree.wait_reason(id, busy)
    }

    /// The default line id, or the first line when no default is recorded.
    pub fn default_line(&self) -> Option<NodeId> {
        self.tree
            .default_line
            .or_else(|| self.tree.lines.first().map(|line| line.id))
    }
}

impl Queue {
    pub fn new() -> Self {
        Self::default()
    }

    fn tree(&self) -> TreeGuard<'_> {
        TreeGuard {
            inner: self.tree.lock(),
            revision: &self.revision,
            state_revision: &self.state_revision,
            wrote: false,
        }
    }

    /// A number that moves whenever the list changes, including its cursor
    /// and transient report fields.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// A number that moves only when the serialized list changes. The journal
    /// watcher samples this, so an activity line or a running clock does not
    /// make it copy and serialize every row.
    pub fn state_revision(&self) -> u64 {
        self.state_revision.load(Ordering::Acquire)
    }

    /// A number that moves only when a queue row, its order or the cursor
    /// changes. Report-only writes (activity, thoughts, bills, notices) leave
    /// this alone, so a live round does not invalidate the list's row cache.
    pub fn list_revision(&self) -> u64 {
        self.tree().list_epoch
    }

    /// The list revision and the whole seconds the running rows have been at
    /// work, under one lock. The frame cache reads both together so a redraw
    /// pays for one tree visit rather than two.
    pub fn list_state(&self) -> (u64, u64) {
        let tree = self.tree();
        let mut acc = 0u64;
        for node in tree.nodes.values() {
            if node.state == NodeState::Running {
                acc = acc.saturating_add(node.worked_ms().div_euclid(1_000));
            }
        }
        (tree.list_epoch, acc)
    }

    /// The whole seconds the running rows have been at work.
    pub fn running_clock(&self) -> u64 {
        self.list_state().1
    }

    /// Read the rows in list order under the tree's one lock.
    pub fn with_view_rows<R>(&self, read: impl FnOnce(ViewRows<'_>) -> R) -> R {
        let guard = self.tree();
        let tree: &Tree = &guard;
        let ids = tree.visible_ids();
        let line_by_id = if tree.lines.len() <= 1 {
            std::collections::HashMap::new()
        } else {
            tree.lines.iter().map(|line| (line.id, line)).collect()
        };
        let merged = tree.merged_lines();
        read(ViewRows {
            tree,
            ids,
            line_by_id,
            merged,
        })
    }

    /// Read the focused node under the tree lock, if the cursor is on one.
    pub fn with_focused_task<R>(&self, read: impl FnOnce(Option<&Node>) -> R) -> R {
        self.with_focused_task_in(RowsShown::All, read)
    }

    /// Read the focused node under `scope`, treating a row hidden by the
    /// current line view as no focus at all. One lock, no displayed list.
    pub fn with_focused_task_in<R>(
        &self,
        scope: RowsShown,
        read: impl FnOnce(Option<&Node>) -> R,
    ) -> R {
        let tree = self.tree();
        let node = tree
            .focus
            .and_then(|id| tree.nodes.get(&id))
            .filter(|node| tree.shows_in(scope, node));
        read(node)
    }

    /// How many fixed work lines the queue carries.
    pub fn line_count(&self) -> usize {
        self.tree().lines.len()
    }

    /// The last `last` settled rows that spent a round, priced or not.
    pub fn settled(
        &self,
        last: usize,
    ) -> Vec<(
        String,
        Option<&'static str>,
        Option<crate::Plan>,
        pearl_cost::Cost,
    )> {
        let tree = self.tree();
        let mut rows: Vec<_> = tree
            .nodes
            .values()
            .filter(|n| n.cost.rounds > 0)
            .filter_map(|n| {
                let ending = match n.state {
                    NodeState::Done => None,
                    NodeState::Cancelled => Some("stopped"),
                    NodeState::Failed => Some("failed"),
                    _ => return None,
                };
                Some((n.serial, n.title.clone(), ending, n.plan, n.cost))
            })
            .collect();
        rows.sort_by_key(|(serial, ..)| *serial);
        let from = rows.len().saturating_sub(last);
        rows[from..]
            .iter()
            .map(|(_, title, ending, plan, cost)| (title.clone(), *ending, *plan, *cost))
            .collect()
    }

    /// A snapshot of one node.
    pub fn get(&self, id: NodeId) -> Option<Node> {
        self.tree().nodes.get(&id).cloned()
    }

    /// Read a node without copying it.
    pub fn with_task<R>(&self, id: NodeId, read: impl FnOnce(Option<&Node>) -> R) -> R {
        read(self.tree().nodes.get(&id))
    }

    /// Read a node together with whether it is held, under one lock.
    pub fn with_task_guarded<R>(
        &self,
        id: NodeId,
        read: impl FnOnce(Option<&Node>, bool) -> R,
    ) -> R {
        let tree = self.tree();
        let guarded = tree.guarded(id);
        read(tree.nodes.get(&id), guarded)
    }

    /// Read the focused node under `scope` together with its id, whether it
    /// is held, and the work line it names (and whether that line is the
    /// default), all under one lock. A hidden row reads as absent.
    pub fn with_focused_task_guarded_in<R>(
        &self,
        scope: RowsShown,
        read: impl FnOnce(Option<NodeId>, Option<&Node>, bool, Option<&Line>, bool) -> R,
    ) -> R {
        let tree = self.tree();
        let found = tree.focus.and_then(|id| {
            let node = tree.nodes.get(&id)?;
            tree.shows_in(scope, node).then_some((id, node))
        });
        let guarded = found.is_some_and(|(id, _)| tree.guarded(id));
        let line = found
            .and_then(|(_, node)| node.line.or(tree.default_line))
            .and_then(|id| tree.lines.iter().find(|line| line.id == id));
        // A line is a default line when its repository root is Pearl's
        // launch root, which includes a default workline forked from the
        // default baseline.
        let line_is_default = line.is_some_and(|line| tree.line_is_default(line));
        read(
            found.map(|(id, _)| id),
            found.map(|(_, node)| node),
            guarded,
            line,
            line_is_default,
        )
    }

    /// The line a row takes when it names none.
    pub fn default_line(&self) -> NodeId {
        let mut tree = self.tree();
        {
            let read: &Tree = &tree;
            if let Some(id) = read.default_line
                && read.lines.iter().any(|line| line.id == id)
            {
                return id;
            }
        }
        tree.ensure_default_line()
    }

    /// The default line id without creating one: the recorded default when it
    /// still exists, else the first line, else nothing. Read and render paths
    /// use this so drawing cannot invent a line or move the revision.
    pub fn default_line_if_any(&self) -> Option<NodeId> {
        let tree = self.tree();
        tree.default_line
            .filter(|id| tree.lines.iter().any(|line| line.id == *id))
            .or_else(|| tree.lines.first().map(|line| line.id))
    }

    /// Every fixed work line, the default one first.
    pub fn lines(&self) -> Vec<Line> {
        let tree = self.tree();
        tree.ordered_lines()
            .into_iter()
            .filter_map(|id| tree.lines.iter().find(|line| line.id == id).cloned())
            .collect()
    }

    /// One line by id.
    pub fn line(&self, id: NodeId) -> Option<Line> {
        self.tree().lines.iter().find(|line| line.id == id).cloned()
    }

    /// Whether a merge row that settled Done names `line` as its source.
    pub fn merged_line(&self, line: NodeId) -> bool {
        self.tree().merged_lines().contains(&line)
    }

    /// Whether a fixed work line with this id exists, without copying it.
    pub fn has_line(&self, id: NodeId) -> bool {
        self.tree().lines.iter().any(|line| line.id == id)
    }

    /// Add a fixed work line, or replace the one with its id.
    pub fn add_line(&self, line: Line) -> NodeId {
        let mut tree = self.tree();
        {
            let read: &Tree = &tree;
            let known_default = read
                .default_line
                .is_some_and(|id| read.lines.iter().any(|held| held.id == id));
            if known_default && read.lines.iter().any(|held| *held == line) {
                return line.id;
            }
        }
        tree.ensure_default_line();
        let id = line.id;
        tree.lines.retain(|held| held.id != id);
        tree.lines.push(line);
        tree.seat_worklines();
        tree.resettle_merge_rows();
        tree.mark_list_changed();
        id
    }

    /// Find or create the one baseline for `repo`. A baseline has no linked
    /// worktree and runs in the repository's own checkout. If an existing
    /// baseline names the same repository it is reused. The bool is true when
    /// a new line was added.
    pub fn ensure_baseline_line(
        &self,
        name: &str,
        repo: &str,
        branch: &str,
        owned: bool,
    ) -> (NodeId, bool) {
        let branch = if branch.trim().is_empty() {
            "main"
        } else {
            branch
        };
        let mut tree = self.tree();
        if let Some(line) = tree
            .lines
            .iter()
            .find(|line| line.is_baseline() && same_repo(&line.repo, repo))
        {
            return (line.id, false);
        }
        let mut line = Line::baseline(name, repo, branch);
        line.owned = owned;
        if tree.is_submodule_repo(repo) {
            line.submodule = true;
        }
        let id = line.id;
        tree.ensure_default_line();
        tree.lines.push(line);
        tree.seat_worklines();
        tree.resettle_merge_rows();
        tree.mark_list_changed();
        (id, true)
    }

    /// Update the branch a baseline tracks after the repository's actual
    /// checked-out branch is discovered. Keeps the baseline worktree-free.
    pub fn reconcile_baseline_branch(&self, id: NodeId, branch: &str) -> bool {
        if branch.trim().is_empty() {
            return false;
        }
        let mut tree = self.tree();
        let Some(line) = tree.lines.iter_mut().find(|line| line.id == id) else {
            return false;
        };
        if !line.is_baseline() || line.branch == branch {
            return false;
        }
        line.branch = branch.to_string();
        tree.mark_list_changed();
        true
    }

    /// Compatibility helper: create a baseline for `repo` when none exists,
    /// naming a fresh `pearl/<slug>` branch. New code should prefer
    /// `ensure_baseline_line` with the repository's real branch.
    pub fn ensure_pending_line(&self, name: &str, repo: &str) -> (NodeId, String, bool) {
        if let Some(line) = self
            .lines()
            .into_iter()
            .find(|line| line.is_baseline() && same_repo(&line.repo, repo))
        {
            return (line.id, line.branch, false);
        }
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
        let slug = slug.trim_matches('-');
        let slug = if slug.is_empty() { "line" } else { slug };
        let taken = self.lines();
        let mut branch = format!("pearl/{slug}");
        let mut n = 2;
        while taken.iter().any(|line| line.branch == branch) {
            branch = format!("pearl/{slug}-{n}");
            n += 1;
        }
        let id = self.add_line(
            Line::new(name, repo, "", &branch, "", false)
                .owned()
                .submodule(),
        );
        (id, branch, true)
    }

    /// Replace the fields of the default baseline: what the launch root is.
    /// A default line is always bound to the launch repository itself and is
    /// always a baseline (no linked worktree). Forked default worklines are
    /// ordinary lines in the same repository.
    pub fn set_default_line(&self, repo: &str, path: &str, branch: &str, base: &str) {
        let launch = if repo.is_empty() { path } else { repo };
        let fallback_name = {
            let name = launch
                .trim_end_matches(['/', '\\'])
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or_default();
            if name.is_empty() {
                String::from("project")
            } else {
                name.to_string()
            }
        };
        let mut tree = self.tree();
        let existing = tree
            .default_line
            .filter(|id| tree.lines.iter().any(|line| line.id == *id));
        let id = match existing {
            Some(id) => {
                let Some(line) = tree.lines.iter().find(|line| line.id == id) else {
                    return;
                };
                let keeps_name = !(line.name.is_empty() || line.name == "main");
                let same = line.repo.as_str() == repo
                    && line.worktree_path().is_none()
                    && line.branch.as_str() == branch
                    && line.base.as_str() == base
                    && tree.launch_root.as_str() == launch
                    && (keeps_name || line.name == fallback_name);
                if same {
                    return;
                }
                id
            }
            None => tree.ensure_default_line(),
        };
        if let Some(line) = tree.lines.iter_mut().find(|line| line.id == id) {
            line.repo = repo.to_string();
            line.worktree = None;
            line.branch = branch.to_string();
            line.base = base.to_string();
            line.linked = false;
            if line.name.is_empty() || line.name == "main" {
                line.name = fallback_name;
            }
        }
        tree.launch_root = launch.to_string();
        tree.mark_list_changed();
    }

    /// Bind a line to the worktree the runner created for it, or to its
    /// repository checkout when `path` is empty. Binding materializes the
    /// line: a planned fork stops being planned once a checkout exists.
    pub fn bind_line(
        &self,
        id: NodeId,
        repo: &str,
        path: &str,
        branch: &str,
        base: &str,
        linked: bool,
    ) -> Result<()> {
        let mut tree = self.tree();
        let worktree = (!path.is_empty()).then(|| path.to_string());
        {
            let read: &Tree = &tree;
            let line = read
                .lines
                .iter()
                .find(|line| line.id == id)
                .ok_or(QueueError::Unknown(id))?;
            if !line.planned
                && line.repo.as_str() == repo
                && line.worktree == worktree
                && line.branch.as_str() == branch
                && line.base.as_str() == base
                && line.linked == linked
            {
                return Ok(());
            }
        }
        let line = tree
            .lines
            .iter_mut()
            .find(|line| line.id == id)
            .ok_or(QueueError::Unknown(id))?;
        line.repo = repo.to_string();
        line.worktree = worktree;
        line.branch = branch.to_string();
        line.base = base.to_string();
        line.linked = linked && line.is_workline();
        line.planned = false;
        tree.mark_list_changed();
        Ok(())
    }

    /// Mark a planned line as materialized without rewriting its metadata.
    /// Called when the runner finds the checkout already standing on the line's
    /// branch, so the plan is no longer merely a promise.
    pub fn mark_line_materialized(&self, id: NodeId) -> bool {
        let mut tree = self.tree();
        let Some(line) = tree.lines.iter_mut().find(|line| line.id == id) else {
            return false;
        };
        if !line.planned {
            return false;
        }
        line.planned = false;
        tree.mark_list_changed();
        true
    }

    /// The baseline line for `repo`, if one exists.
    pub fn baseline_for_repo(&self, repo: &str) -> Option<Line> {
        let tree = self.tree();
        if let Some(default) = tree.default_line_in() {
            if let Some(line) = tree.lines.iter().find(|line| {
                line.id == default && line.is_baseline() && same_repo(&line.repo, repo)
            }) {
                return Some(line.clone());
            }
        }
        tree.lines
            .iter()
            .find(|line| line.is_baseline() && same_repo(&line.repo, repo))
            .cloned()
    }

    /// The repository root Pearl was launched from. Falls back to the recorded
    /// default line's repository for old snapshots and direct queue fixtures.
    pub fn launch_root(&self) -> String {
        self.tree().launch_repo()
    }

    /// Whether `line` belongs to Pearl's launch repository (a default
    /// baseline or a default workline forked from it).
    pub fn line_is_default(&self, line: &Line) -> bool {
        self.tree().line_is_default(line)
    }

    /// The line a merge for `line` must be hosted on: the baseline of the same
    /// repository. `None` for a baseline (there is nothing to merge) or a line
    /// whose repository has no baseline at all.
    pub fn merge_host_line(&self, line: NodeId) -> Option<NodeId> {
        let tree = self.tree();
        let source = tree.lines.iter().find(|held| held.id == line)?;
        tree.merge_host_line_for(source)
    }

    /// The merge host line object, for the runner to place resolve rows and
    /// run tools in the right checkout.
    pub fn merge_host(&self, line: NodeId) -> Option<Line> {
        let tree = self.tree();
        let source = tree.lines.iter().find(|held| held.id == line)?;
        let host = tree.merge_host_line_for(source)?;
        tree.lines.iter().find(|held| held.id == host).cloned()
    }

    /// Put a row on another fixed work line.
    pub fn assign_line(&self, id: NodeId, line: NodeId) -> Result<()> {
        let mut tree = self.tree();
        {
            let read: &Tree = &tree;
            if !read.lines.iter().any(|held| held.id == line) {
                return Err(QueueError::Unknown(line));
            }
            let node = read.nodes.get(&id).ok_or(QueueError::Unknown(id))?;
            if node.line.or(read.default_line) == Some(line) {
                return Ok(());
            }
        }
        {
            let node = tree.node_mut(id)?;
            node.line = Some(line);
            // A human moved the row: it is theirs now, drawn bright even if
            // PEARL opened it.
            node.by_human = true;
        }
        tree.place_on_line_tail(id, line);
        Ok(())
    }

    /// Move one row onto a baseline and remember that the move was dispatched
    /// from `origin`, the line the row stood on (a baseline or a workline).
    /// Only a workline is ever refused as a target: every baseline-to-baseline
    /// move, a workline's move outward and a cross-repository move are allowed.
    /// A dispatch onto the line the row already stands on, or back onto a line
    /// this work has already visited, is a structural no-op: it returns the
    /// row's current batch token (or a fresh one) without re-tagging,
    /// reordering or opening a second continuation. The row is its own
    /// dispatch batch, so
    /// once it settles the origin line opens one continuation after it.
    pub fn dispatch_to_line(&self, id: NodeId, line: NodeId, origin: NodeId) -> Result<NodeId> {
        let mut tree = self.tree();
        let current = {
            let read: &Tree = &tree;
            if !read.lines.iter().any(|held| held.id == line) {
                return Err(QueueError::Unknown(line));
            }
            if !read.lines.iter().any(|held| held.id == origin) {
                return Err(QueueError::Unknown(origin));
            }
            let target = read
                .lines
                .iter()
                .find(|held| held.id == line)
                .ok_or(QueueError::Unknown(line))?;
            if !target.is_baseline() {
                return Err(QueueError::WorklineTarget(line));
            }
            let node = read.node(id)?;
            if node.oneshot.is_some() {
                return Err(QueueError::Oneshot(id));
            }
            let current = read.line_of_node(id);
            // Same line or a line this work already left: nothing to do. A
            // dispatch is a move, not a round the row owes itself.
            if current == Some(line) || node.dispatch_lineage.contains(&line) {
                return Ok(node.dispatch_group.unwrap_or_else(NodeId::new));
            }
            current
        };
        let group = NodeId::new();
        let node = tree.node_mut(id)?;
        let mut lineage = node.dispatch_lineage.clone();
        for at in [current, Some(origin), Some(line)].into_iter().flatten() {
            if !lineage.contains(&at) {
                lineage.push(at);
            }
        }
        node.line = Some(line);
        node.dispatch_group = Some(group);
        node.dispatch_origin = Some(origin);
        node.dispatch_continuation = false;
        node.dispatch_continued = false;
        node.dispatch_expected = 1;
        node.dispatch_lineage = lineage;
        Tree::mark_node_changed(node);
        tree.place_on_line_tail(id, line);
        Ok(group)
    }

    /// Place a row fanned out from `parent` on another line, as one member of
    /// `group`. Only a workline is refused as a target. A batch that already
    /// placed the same work on this line, or a target the work already visited
    /// in its chain, is a structural no-op rather than a duplicate row.
    pub fn place_split(
        &self,
        group: NodeId,
        parent: NodeId,
        line: NodeId,
        title: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        let origin = self.tree().line_of_node(parent);
        self.place_split_from(group, parent, line, title, origin)
    }

    /// Fan one row out onto `lines` as a single dispatch batch. The batch
    /// token is minted here, so a caller never assembles a group by hand; a
    /// line that refuses the child (a workline, a line the work already left)
    /// is left out of the answer, which holds the children the batch placed.
    pub fn fan_out(
        &self,
        parent: NodeId,
        lines: &[NodeId],
        title: impl Into<String>,
    ) -> Vec<NodeId> {
        let title = title.into();
        let group = NodeId::new();
        let mut placed = Vec::with_capacity(lines.len());
        for line in lines {
            if let Ok((child, _)) = self.place_split(group, parent, *line, title.clone())
                && child != parent
                && !placed.contains(&child)
            {
                placed.push(child);
            }
        }
        placed
    }

    /// The same placement with the batch's origin named by the caller: the
    /// continuation the settled batch is owed lands on that line, so a
    /// workline or another repository's line that dispatched gets its own
    /// round back.
    pub fn place_split_from(
        &self,
        group: NodeId,
        parent: NodeId,
        line: NodeId,
        title: impl Into<String>,
        origin: Option<NodeId>,
    ) -> Result<(NodeId, Vec<Event>)> {
        let title = title.into();
        if let Some(node) = self
            .tree()
            .nodes
            .get(&parent)
            .filter(|n| n.oneshot.is_some())
        {
            return Err(QueueError::Oneshot(node.id));
        }
        let mut tree = self.tree();
        let (parent_line, parent_lineage) = {
            let target = tree
                .lines
                .iter()
                .find(|held| held.id == line)
                .ok_or(QueueError::Unknown(line))?;
            if !target.is_baseline() {
                return Err(QueueError::WorklineTarget(line));
            }
            let parent_node = tree.node(parent)?;
            (
                tree.line_of_node(parent),
                parent_node.dispatch_lineage.clone(),
            )
        };
        // A child whose origin is the line it lands on never left that line:
        // it carries no dispatch batch and cannot wake a ping-pong round. It
        // keeps `split_from` so the text still never fans out a second time.
        let same_line = origin == Some(line);
        // Structural idempotency: a retried fan-out that already placed this
        // same work on this line returns the existing child instead of a
        // duplicate copy.
        let wanted = canonical_work(&title);
        if !wanted.is_empty() {
            let existing = tree.order.iter().copied().find(|id| {
                tree.nodes.get(id).is_some_and(|node| {
                    node.id != parent
                        && (node.split_from == Some(parent) || node.dispatch_group == Some(group))
                        && node.line == Some(line)
                        && canonical_work(&node.title) == wanted
                })
            });
            if let Some(id) = existing {
                return Ok((id, Vec::new()));
            }
        }
        // The same work must not visit a line its chain already left. A new
        // work title starts with an empty lineage and may go anywhere.
        if !same_line && parent_lineage.contains(&line) {
            return Ok((parent, Vec::new()));
        }
        let mut lineage = parent_lineage;
        for at in [parent_line, origin, Some(line)].into_iter().flatten() {
            if !lineage.contains(&at) {
                lineage.push(at);
            }
        }
        let request = Request::task(title).with_line(line);
        // Place and tag under one lock: another lane must never observe the
        // child queued before it carries its dispatch batch.
        let (id, events) = tree.place(request, Position::Last, Landing::Free)?;
        tree.place_on_line_tail(id, line);
        let round = tree
            .nodes
            .get(&parent)
            .map(|node| node.dispatch_round)
            .unwrap_or(0);
        if let Some(node) = tree.nodes.get_mut(&id) {
            node.split_from = Some(parent);
            node.dispatch_lineage = lineage;
            if !same_line {
                node.dispatch_group = Some(group);
                node.dispatch_origin = origin;
            }
            // A child carries the round it continues, so the batch's
            // continuation knows how deep the chain already is.
            node.dispatch_round = round;
            Tree::mark_node_changed(node);
            tree.mark_list_changed();
        }
        Ok((id, events))
    }

    pub fn attach_images(&self, id: NodeId, add: Vec<pearl_image::ImageRef>) -> Result<()> {
        let mut tree = self.tree();
        {
            let read: &Tree = &tree;
            let node = read.nodes.get(&id).ok_or(QueueError::Unknown(id))?;
            if add.is_empty() {
                return Ok(());
            }
            let count = node.images.len().saturating_add(add.len());
            if count > pearl_image::MAX_PER_ROW {
                return Err(QueueError::TooManyImages);
            }
            let bytes = node
                .images
                .iter()
                .chain(add.iter())
                .fold(0u64, |n, image| n.saturating_add(image.size));
            if bytes > pearl_image::MAX_BYTES_PER_ROW as u64 {
                return Err(QueueError::ImageBytes);
            }
        }
        tree.node_mut_report_state(id)?.images.extend(add);
        Ok(())
    }

    pub fn detach_image(&self, id: NodeId, label: &str) -> Result<()> {
        let mut tree = self.tree();
        {
            let read: &Tree = &tree;
            let node = read.nodes.get(&id).ok_or(QueueError::Unknown(id))?;
            if !node.images.iter().any(|image| image.label == label) {
                return Err(QueueError::Unknown(id));
            }
        }
        if let Some(node) = tree.report_mut_state(id) {
            node.images.retain(|image| image.label != label);
        }
        Ok(())
    }

    pub fn images(&self, id: NodeId) -> Vec<pearl_image::ImageRef> {
        self.tree()
            .nodes
            .get(&id)
            .map(|node| node.images.clone())
            .unwrap_or_default()
    }

    pub fn image_origin(&self, fingerprint: u128, size: u64) -> Option<NodeId> {
        self.tree().nodes.iter().find_map(|(id, node)| {
            node.images
                .iter()
                .any(|image| image.fingerprint == fingerprint && image.size == size)
                .then_some(*id)
        })
    }

    pub fn len(&self) -> usize {
        self.tree().nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tree().nodes.is_empty()
    }

    pub fn focus(&self) -> Option<NodeId> {
        self.tree().focus
    }

    /// The line whose header holds the cursor, if any.
    pub fn focus_line(&self) -> Option<NodeId> {
        self.tree().focus_line
    }

    pub fn place(&self, request: Request, position: Position) -> Result<(NodeId, Vec<Event>)> {
        self.place_landed(request, position, Landing::Free)
    }

    /// Place the words a human typed: the row waits for them to say `␠`.
    pub fn place_held(&self, request: Request, position: Position) -> Result<(NodeId, Vec<Event>)> {
        self.place_landed(request, position, Landing::Held)
    }

    /// Place a row and mark it the human's own under one tree lock. Setting
    /// `by_human` under a second lock paid a lock, a fence and two revision
    /// bumps for every key the human pressed.
    fn place_landed(
        &self,
        request: Request,
        position: Position,
        landing: Landing,
    ) -> Result<(NodeId, Vec<Event>)> {
        let mut tree = self.tree();
        let (id, events) = tree.place(request, position, landing)?;
        if let Some(node) = tree.list_mut(id) {
            node.by_human = true;
        }
        Ok((id, events))
    }

    /// Mark a row as the human's own: a row they made, moved, copied or took
    /// over by hand is drawn bright even when PEARL opened it.
    pub fn mark_human(&self, id: NodeId) -> Result<()> {
        self.tree().node_mut(id)?.by_human = true;
        Ok(())
    }

    pub fn find_by_key(&self, key: &str) -> Option<NodeId> {
        let tree = self.tree();
        tree.nodes
            .values()
            .filter(|node| node.key.as_deref() == Some(key))
            .min_by_key(|node| node.serial)
            .map(|node| node.id)
    }

    pub fn place_once(
        &self,
        request: Request,
        position: Position,
    ) -> Result<(NodeId, bool, Vec<Event>)> {
        let mut tree = self.tree();
        if let Some(key) = request.key.as_deref() {
            if let Some(node) = tree
                .nodes
                .values()
                .filter(|node| node.key.as_deref() == Some(key))
                .min_by_key(|node| node.serial)
            {
                return Ok((node.id, false, Vec::new()));
            }
        }
        let (id, events) = tree.place(request, position, Landing::Free)?;
        Ok((id, true, events))
    }

    /// Record how many rows a dispatch batch intended to place. Every member
    /// of `group` carries the count, so a member that never reached the queue
    /// (a failed placement or a row the human deleted) is reported against it
    /// instead of vanishing. A continuation is never counted as a member.
    pub fn set_dispatch_expected(&self, group: NodeId, count: u32) {
        let mut tree = self.tree();
        let members: Vec<NodeId> = tree
            .order
            .iter()
            .copied()
            .filter(|id| {
                tree.nodes.get(id).is_some_and(|node| {
                    !node.dispatch_continuation && node.dispatch_group == Some(group)
                })
            })
            .collect();
        if members.is_empty() {
            return;
        }
        let mut changed = false;
        for id in members {
            if let Some(node) = tree.nodes.get_mut(&id) {
                if node.dispatch_expected != count {
                    node.dispatch_expected = count;
                    Tree::mark_node_changed(node);
                    changed = true;
                }
            }
        }
        if changed {
            tree.mark_list_changed();
        }
    }

    /// The non-continuation rows that belong to one dispatch batch, in queue
    /// order. A continuation carries the same group token so it can name the
    /// batch it reviews, but it is not a member of that batch.
    pub fn dispatch_group_members(&self, group: NodeId) -> Vec<NodeId> {
        let tree = self.tree();
        tree.order
            .iter()
            .copied()
            .filter(|id| {
                tree.nodes.get(id).is_some_and(|node| {
                    !node.dispatch_continuation && node.dispatch_group == Some(group)
                })
            })
            .collect()
    }

    /// Whether `title` names work this row's dispatch chain already contains.
    /// The chain walks `opened_after` and `split_from` ancestors and every
    /// member of a batch any of them touched, with a visited set so a malformed
    /// chain terminates structurally rather than by a count.
    pub fn work_in_chain(&self, row: NodeId, title: &str) -> bool {
        let wanted = canonical_work(title);
        if wanted.is_empty() {
            return false;
        }
        let tree = self.tree();
        tree.chain_rows(row).into_iter().any(|id| {
            tree.nodes
                .get(&id)
                .is_some_and(|node| canonical_work(&node.title) == wanted)
        })
    }

    /// Record the concrete actions this row tried and that failed. The list
    /// is only kept when the row left no committed or tracked work behind
    /// (an empty change set, or one made only of scratch paths), so it is
    /// the chain's record of dead ends rather than every failed command in a
    /// row that made progress. A runner that made progress records nothing
    /// here, and a later repeat is free to try its action again.
    pub fn failed_actions_to(&self, id: NodeId, actions: Vec<String>) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        let kept: Vec<String> = actions
            .into_iter()
            .map(|action| action.trim().to_string())
            .filter(|action| !action.is_empty())
            .filter(|action| seen.insert(action.clone()))
            .collect();
        let mut tree = self.tree();
        {
            let read: &Tree = &tree;
            let node = read.node(id)?;
            if !leaves_no_tracked_work(node) || node.failed_actions == kept {
                return Ok(());
            }
        }
        tree.node_mut(id)?.failed_actions = kept;
        Ok(())
    }

    /// Whether `title`, taken as a `next` move of `kind`, names an action
    /// that a row in this chain already failed and left no work after. That
    /// action's row title may be worded differently -- the command or path
    /// is the identity here -- so it catches paraphrase loops the title
    /// guard cannot see. A chain row that left committed or uncommitted work
    /// makes earlier failures stale: the state they failed against changed.
    pub fn repeats_failed_action(&self, row: NodeId, kind: Option<&str>, title: &str) -> bool {
        let tree = self.tree();
        let chain = tree.chain_rows(row);
        let since = chain
            .iter()
            .filter(|id| **id != row)
            .filter_map(|id| tree.nodes.get(id))
            .filter(|node| {
                node.commits.unwrap_or(0) > 0
                    || node.uncommitted.iter().any(|path| !scratch_path(path))
            })
            .map(|node| node.serial)
            .max()
            .unwrap_or(0);
        chain.into_iter().any(|id| {
            tree.nodes.get(&id).is_some_and(|node| {
                (since == 0 || node.serial > since)
                    && node
                        .failed_actions
                        .iter()
                        .any(|failed| mentions_same_action(kind, title, failed))
            })
        })
    }

    /// Whether the same work already has a row on `line` inside this chain.
    /// The routing guard skips that line instead of dispatching a duplicate.
    pub fn work_in_chain_on_line(&self, row: NodeId, title: &str, line: NodeId) -> bool {
        let wanted = canonical_work(title);
        if wanted.is_empty() {
            return false;
        }
        let tree = self.tree();
        tree.chain_rows(row).into_iter().any(|id| {
            tree.nodes.get(&id).is_some_and(|node| {
                node.line == Some(line) && canonical_work(&node.title) == wanted
            })
        })
    }

    /// Whether this row's work has already stood on `line`. A dispatch back
    /// there would be a cycle of the same work, so it is not routed.
    pub fn line_in_lineage(&self, row: NodeId, line: NodeId) -> bool {
        self.tree()
            .nodes
            .get(&row)
            .is_some_and(|node| node.dispatch_lineage.contains(&line))
    }

    /// Open the one continuation the origin line owes after a dispatch batch
    /// settled. A batch is ready when every member is settled and they all
    /// name the same origin; unrelated work queued or running on a member's
    /// line does not hold the batch back. The continuation is keyed by the
    /// batch token, so calling this again (or racing two workers) opens it
    /// once; each member carries a tombstone so deleting the continuation
    /// does not reopen it.
    pub fn coordinate_dispatches(&self) -> Vec<NodeId> {
        self.tree().coordinate_dispatches()
    }

    /// Rename a node.
    pub fn retitle(&self, id: NodeId, title: impl Into<String>) -> Result<Vec<Event>> {
        let title = title.into();
        if title.trim().is_empty() {
            return Err(QueueError::Empty);
        }
        let mut tree = self.tree();
        tree.node_mut(id)?.title = title.clone();
        Ok(vec![Event::Redirected { id, title }])
    }

    /// Append a new task on the default line. It enters `Queued`.
    pub fn append(&self, title: impl Into<String>) -> (NodeId, Vec<Event>) {
        self.tree()
            .append(title.into())
            .unwrap_or_else(|_| (NodeId::new(), Vec::new()))
    }

    /// Open the row immediately before a row, on the row's own line: the row
    /// it waits for runs first and the row that needed it runs after.
    pub fn resolve_before(&self, row: NodeId, title: impl Into<String>) -> Result<NodeId> {
        let mut tree = self.tree();
        let line = tree.line_of_node(row).ok_or(QueueError::Unknown(row))?;
        tree.open_resolve(line, title.into(), Some(row), None)
    }

    /// Open a resolve row on the default line, ahead of that line's first
    /// unsettled row so it runs next there -- and never in front of another
    /// line's rows.
    pub fn resolve_on_default_line(&self, title: impl Into<String>) -> Result<NodeId> {
        let mut tree = self.tree();
        let line = tree.ensure_default_line();
        tree.open_resolve(line, title.into(), None, None)
    }

    /// Open a resolve row on one fixed line: ahead of its first unsettled row
    /// when it has one, otherwise after its settled rows so the line runs
    /// next. Used when a line's own worktree needs a commit before it merges.
    pub fn resolve_on_line(&self, line: NodeId, title: impl Into<String>) -> Result<NodeId> {
        let mut tree = self.tree();
        if !tree.lines.iter().any(|held| held.id == line) {
            return Err(QueueError::Unknown(line));
        }
        tree.open_resolve(line, title.into(), None, None)
    }

    /// Open a resolve row on one fixed line whose work runs in `workspace`
    /// instead of that line's own worktree. Used when a merge lands in another
    /// checkout, such as a submodule's own repository: the row belongs to the
    /// merging line but its tools must run where the merge is in progress.
    pub fn resolve_on_line_in(
        &self,
        line: NodeId,
        title: impl Into<String>,
        workspace: impl Into<String>,
    ) -> Result<NodeId> {
        let mut tree = self.tree();
        if !tree.lines.iter().any(|held| held.id == line) {
            return Err(QueueError::Unknown(line));
        }
        tree.open_resolve(line, title.into(), None, Some(workspace.into()))
    }

    /// Return a Pearl-owned line that may be reclaimed, without changing the
    /// queue. The check is deliberately conservative: the default line,
    /// manually created lines, submodule lines, lines holding any row (even a
    /// settled one, whose context the human may still need), lines with a
    /// pending merge, unbound pending lines, and lines whose worktree or
    /// branch is missing are all refused.
    pub fn reclaimable_line(&self, line: NodeId) -> Option<Line> {
        self.tree().reclaimable_line(line)
    }

    /// Remove an owned, non-submodule, unlinked pending line that no row or
    /// merge still references. A submodule line is never removed, even when
    /// empty: it is the human's way back into that submodule's own branch.
    pub fn prune_pending_line(&self, line: NodeId) -> Option<Line> {
        self.tree().prune_pending_line(line)
    }

    /// Every non-default line that holds no row, has no pending merge, and is
    /// not a submodule's main line. Numbered sibling lines of a submodule are
    /// ordinary work lines and appear here once empty. The caller must prove
    /// through git that the line's branch is already integrated (or gone)
    /// before retiring one; this list does not touch the filesystem and never
    /// decides safety on its own.
    pub fn empty_lines(&self) -> Vec<Line> {
        self.tree().empty_lines()
    }

    /// One line that may be retired without disturbing any row or merge, or
    /// `None` when it is the default, a submodule's main line, or still in
    /// use.
    pub fn empty_line(&self, line: NodeId) -> Option<Line> {
        self.tree().empty_line(line)
    }

    /// Forget an empty line after its worktree and branch have been proven
    /// safe to release. The caller holds the git proof; this only re-checks
    /// that no row or merge still depends on the line.
    pub fn retire_empty_line(&self, line: NodeId) -> Option<Line> {
        let mut tree = self.tree();
        let found = tree.empty_line(line)?;
        tree.lines.retain(|held| held.id != line);
        if tree.focus_line == Some(line) {
            tree.focus_line = None;
        }
        tree.mark_list_changed();
        Some(found)
    }

    /// Remove a reclaimed line from the queue. Only an owned workline that
    /// holds no row at all and has no pending merge can be reclaimed; the
    /// caller must have already released its worktree and branch safely.
    /// Baselines and the default line are never reclaimed.
    pub fn reclaim_line(&self, line: NodeId) -> Option<Line> {
        let mut tree = self.tree();
        let removed = tree.reclaimable_line(line)?;
        tree.lines.retain(|held| held.id != line);
        if tree.focus_line == Some(line) {
            tree.focus_line = tree.default_line_in();
        }
        tree.remove_merge_rows_for(line);
        tree.mark_list_changed();
        Some(removed)
    }

    /// Ask for a workline's branch to be merged back into the baseline of
    /// its own repository. A merge row is immediately queued on that baseline,
    /// so the baseline's serial order decides when the merge runs. Idempotent
    /// while the line already has an unsettled merge row. Baselines never need
    /// a merge request: their rows commit directly to their own branch.
    pub fn request_merge(&self, line: NodeId) -> bool {
        let mut tree = self.tree();
        let Some(source) = tree.lines.iter().find(|l| l.id == line) else {
            return false;
        };
        if source.is_baseline() {
            return false;
        }
        if tree.merge_row_for(line).is_some() {
            return true;
        }
        tree.create_merge_row(line).is_some()
    }

    /// The unsettled merge row waiting to merge `line` into the default line.
    pub fn merge_row_for(&self, line: NodeId) -> Option<NodeId> {
        self.tree().merge_row_for(line)
    }

    /// Drop every merge row for a line: the branch is in, or Pearl gave up on
    /// it.
    pub fn drop_merge(&self, line: NodeId) {
        self.tree().remove_merge_rows_for(line);
    }

    /// Drop one merge row.
    pub fn drop_merge_row(&self, row: NodeId) {
        self.tree().remove_node(row);
    }

    /// Remember how many resolve rows a still-waiting merge row has had.
    pub fn retry_merge_row(&self, row: NodeId, attempts: u32) {
        let mut tree = self.tree();
        if let Some(node) = tree.nodes.get_mut(&row) {
            if node.merge_of.is_some() {
                node.merge_attempts = attempts;
                Tree::mark_node_changed(node);
                tree.mark_list_changed();
            }
        }
    }

    /// Record the source branch tip a merge row is about to merge, so a
    /// failure stays pinned to the commit that failed.
    pub fn mark_merge_head(&self, row: NodeId, head: String) {
        let mut tree = self.tree();
        let Some(node) = tree.nodes.get_mut(&row) else {
            return;
        };
        if node.merge_of.is_none() || node.merge_head.as_deref() == Some(head.as_str()) {
            return;
        }
        node.merge_head = Some(head);
        Tree::mark_node_changed(node);
        tree.mark_list_changed();
    }

    /// Whether the newest merge row for `line` failed on the same branch tip
    /// `head`. The sweep leaves a failed merge alone until the workline moves
    /// or the human drops the row, instead of opening another row every tick.
    pub fn merge_failed_at(&self, line: NodeId, head: &str) -> bool {
        let tree = self.tree();
        tree.nodes
            .values()
            .filter(|node| node.merge_of == Some(line))
            .max_by_key(|node| node.serial)
            .is_some_and(|node| {
                node.state == NodeState::Failed && node.merge_head.as_deref() == Some(head)
            })
    }

    /// Open the row after a row, on the same line. The new row is a fresh
    /// work item: its dispatch lineage starts empty, so a genuinely new next
    /// move may route to a line an earlier round used. The runner's structural
    /// duplicate guard keeps the same title from being opened again.
    pub fn continue_after(
        &self,
        row: NodeId,
        title: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        let (line, round) = {
            let read = self.tree();
            let node = read.nodes.get(&row).ok_or(QueueError::Unknown(row))?;
            if node.oneshot.is_some() {
                return Err(QueueError::Oneshot(row));
            }
            (read.line_of_node(row), node.dispatch_round)
        };
        let mut request = Request::task(title);
        request.line = line;
        let (id, events) = self
            .tree()
            .place(request, Position::AfterRow(row), Landing::Free)?;
        if let Some(node) = self.tree().list_mut(id) {
            node.opened_after = Some(row);
            // The `next` move of a continuation or a hard-limit row stays in
            // the same dispatch chain; counting the round here is bookkeeping
            // for the surface. The row itself is fresh work, so it carries no
            // lineage and no batch token.
            node.dispatch_round = round;
            node.dispatch_lineage.clear();
        }
        Ok((id, events))
    }

    /// Open a held row on another fixed work line that carries `row`'s answer
    /// by reference. The source row keeps its line, its worktree and its
    /// answer; the carrier only names it, and `context_tasks` follows the
    /// link so the carrier may read what it carries. Nothing is paid until
    /// the human presses `␠` on the held row.
    pub fn carry_to(
        &self,
        row: NodeId,
        line: NodeId,
        title: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        {
            let read = self.tree();
            if !read.nodes.contains_key(&row) {
                return Err(QueueError::Unknown(row));
            }
            if !read.lines.iter().any(|held| held.id == line) {
                return Err(QueueError::Unknown(line));
            }
            if read.line_of_node(row) == Some(line) {
                return Err(QueueError::SameLine(row));
            }
        }
        let request = Request::task(title).with_line(line);
        let (id, events) = self.tree().place(request, Position::Last, Landing::Held)?;
        // The carrier joins the target line at its tail, like every other row
        // placed on a line it was not made on.
        self.tree().place_on_line_tail(id, line);
        if let Some(node) = self.tree().report_mut_state(id) {
            node.carried_from = Some(row);
        }
        Ok((id, events))
    }

    /// Open a held carrier on every line `row`'s answer points at.
    ///
    /// Nothing is paid here: each carrier lands held and waits for `␠`. The
    /// emission is idempotent per (source, line, answer): a carrier that
    /// already holds this reading is left alone, one holding an older reading
    /// is cancelled and withdrawn first, and a line that already has another
    /// source's carrier is skipped so the line never collects a pile.
    /// The newest row opened to carry another line's answer, preferring one
    /// still held: the one `C` jumps to. A carrier that was already sent still
    /// answers, so the key does not go dead the moment `␠` is pressed.
    pub fn latest_carrier(&self) -> Option<NodeId> {
        let tree = self.tree();
        let ids = tree.visible_ids();
        let find = |waiting: bool| {
            ids.iter().rev().copied().find(|id| {
                tree.nodes.get(id).is_some_and(|n| {
                    n.carried_from.is_some() && (!waiting || (n.held && !n.is_settled()))
                })
            })
        };
        find(true).or_else(|| find(false))
    }

    pub fn carry_offers(&self, row: NodeId) -> Result<Vec<Event>> {
        let (node, lines, rev) = {
            let read = self.tree();
            let Some(node) = read.nodes.get(&row).cloned() else {
                return Err(QueueError::Unknown(row));
            };
            let lines = read.lines.clone();
            let rev = reading(&node);
            (node, lines, rev)
        };
        let offered = crate::carry::offers(&node, &lines);
        let mut out = Vec::new();
        for offer in offered {
            let mut stale: Vec<NodeId> = Vec::new();
            let mut held = false;
            {
                let read = self.tree();
                for other in read.nodes.values() {
                    if other.carried_from != Some(row)
                        || other.line.or(read.default_line) != Some(offer.line)
                    {
                        continue;
                    }
                    if other.carried_rev == Some(rev) || other.is_settled() {
                        // Already read, or already sent and done: one carrier
                        // per source per line is enough.
                        held = true;
                    } else {
                        stale.push(other.id);
                    }
                }
                // One machine-opened carrier per line: another source already
                // waiting there is enough for a human to read.
                let busy = read.nodes.values().any(|other| {
                    other.carried_from.is_some_and(|from| from != row)
                        && other.held
                        && other.line.or(read.default_line) == Some(offer.line)
                });
                if busy {
                    continue;
                }
            }
            for old in stale {
                let _ = self.cancel(old);
                let _ = self.withdraw(old);
            }
            if held {
                continue;
            }
            let (id, events) = self.carry_to(row, offer.line, offer.title)?;
            if let Some(node) = self.tree().report_mut_state(id) {
                node.carried_rev = Some(rev);
            }
            out.extend(events);
        }
        Ok(out)
    }

    /// Open a resolve row after a row, on the same line: it follows work that
    /// ended with conflict paths still in the tree.
    pub fn resolve_after(
        &self,
        row: NodeId,
        title: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        let (id, events) = self.continue_after(row, title)?;
        if let Some(node) = self.tree().report_mut_state(id) {
            node.resolve = true;
        }
        Ok((id, events))
    }

    pub fn set_worked(&self, id: NodeId, worked: std::time::Duration) {
        let mut tree = self.tree();
        if tree
            .nodes
            .get(&id)
            .is_some_and(|node| node.worked == worked)
        {
            return;
        }
        if let Some(node) = tree.list_mut_ephemeral(id) {
            node.worked = worked;
        }
    }

    pub fn round_began(&self, id: NodeId, at: std::time::Instant) {
        if let Some(node) = self.tree().report_mut(id) {
            node.round_started = Some(at);
            node.round_first = None;
        }
    }

    pub fn round_first_token(&self, id: NodeId, at: std::time::Instant) {
        let mut tree = self.tree();
        if tree
            .nodes
            .get(&id)
            .is_none_or(|node| node.round_first.is_some())
        {
            return;
        }
        if let Some(node) = tree.report_mut(id) {
            node.round_first = Some(at);
        }
    }

    pub fn set_round_worked(&self, id: NodeId, elapsed: std::time::Duration) {
        let mut tree = self.tree();
        if tree
            .nodes
            .get(&id)
            .is_none_or(|node| node.state != NodeState::Running)
        {
            return;
        }
        if let Some(node) = tree.report_mut(id) {
            node.round_started = Some(
                std::time::Instant::now()
                    .checked_sub(elapsed)
                    .unwrap_or_else(std::time::Instant::now),
            );
            node.round_first = None;
        }
    }

    pub fn set_round_first(&self, id: NodeId, after: std::time::Duration) {
        let mut tree = self.tree();
        let Some(started) = tree.nodes.get(&id).and_then(|node| node.round_started) else {
            return;
        };
        if let Some(node) = tree.report_mut(id) {
            node.round_first = Some(started + after);
        }
    }

    /// The serialized list for the state journal. `activity` is transient and
    /// `changed_to`/`restore` already cap `changed_paths`, so this borrows the
    /// tree under its lock instead of copying and rewriting every row.
    pub fn log_snapshot(&self) -> String {
        serde_json::to_string(&*self.tree()).unwrap_or_default()
    }

    pub fn rehydrate(&self, id: NodeId, report: crate::Report) {
        let mut tree = self.tree();
        let Some(node) = tree.list_mut(id) else {
            return;
        };
        if node.state == NodeState::Done && node.result.is_none() {
            node.result = report.result;
        }
        if node.reasoning.is_none() {
            node.reasoning = report.reasoning;
        }
        if node.bills.is_empty() {
            node.bills = report.bills;
            if node.cost.is_empty() {
                for bill in &node.bills {
                    node.cost.add(bill.cost);
                }
            }
        }
    }

    pub fn bills_since(&self, id: NodeId, seen: usize) -> Vec<pearl_cost::Bill> {
        self.tree()
            .nodes
            .get(&id)
            .map(|node| node.bills.iter().skip(seen).cloned().collect())
            .unwrap_or_default()
    }

    pub fn charge(&self, id: NodeId, bill: impl Into<pearl_cost::Bill>) {
        let bill = bill.into();
        if let Some(node) = self.tree().list_mut_ephemeral(id) {
            node.cost.add(bill.cost);
            node.bills.push(bill);
        }
    }

    pub fn mark_round(&self, id: NodeId, outcome: pearl_cost::RoundOutcome) {
        if let Some(node) = self.tree().report_mut(id)
            && let Some(bill) = node.bills.last_mut()
        {
            bill.outcome = Some(outcome);
        }
    }

    pub fn folded(&self, id: NodeId) {
        if let Some(node) = self.tree().list_mut_ephemeral(id) {
            node.cost.folded = node.cost.folded.saturating_add(1);
        }
    }

    pub fn window_full(&self, id: NodeId, rounds: usize) {
        if let Some(node) = self.tree().list_mut_ephemeral(id) {
            node.cost.window_full = node.cost.window_full.saturating_add(1);
            node.cost.left_out = node.cost.left_out.saturating_add(rounds as u32);
        }
    }

    pub fn steer(&self, id: NodeId, text: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().steer(id, text)
    }

    pub fn drain_steering(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().drain_steering(id)
    }

    pub fn hold(&self, id: NodeId, progress: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().hold(id, progress)
    }

    pub fn run(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().run(id)
    }

    pub fn can(&self, id: NodeId, verb: Verb) -> bool {
        let tree = self.tree();
        tree.nodes
            .get(&id)
            .is_some_and(|n| verb.accepts(n.state, n.held))
    }

    pub fn guarded(&self, id: NodeId) -> bool {
        self.tree().guarded(id)
    }

    /// Which work line each task belongs to now, by id at the log.
    pub fn owners(&self) -> HashMap<String, String> {
        self.tree().owners()
    }

    /// The rows whose conversation may go into a request for `id`: rows up to
    /// and including it in list order, on its own work line.
    pub fn context_tasks(&self, id: NodeId) -> std::collections::HashSet<String> {
        self.tree().context_tasks(id)
    }

    pub fn redirect(&self, id: NodeId, new_title: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().redirect(id, new_title)
    }

    pub fn start(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().start(id)
    }

    pub fn note(&self, id: NodeId, act: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().note(id, act)
    }

    pub fn plan(&self, id: NodeId) -> Option<crate::Plan> {
        self.get(id).and_then(|n| n.plan)
    }

    pub fn plan_the_row(&self, id: NodeId, plan: crate::Plan) -> Result<()> {
        let mut tree = self.tree();
        let node = tree.node_mut_report_state(id)?;
        node.plan = Some(plan);
        Ok(())
    }

    pub fn add_time(&self, id: NodeId, ms: u64) {
        let mut tree = self.tree();
        let before = {
            let read: &Tree = &tree;
            let Some(last) = read.nodes.get(&id).and_then(|node| node.bills.last()) else {
                return;
            };
            last.cost.ms
        };
        if ms == 0 || before.saturating_add(ms) == before {
            return;
        }
        if let Some(node) = tree.report_mut(id) {
            if let Some(last) = node.bills.last_mut() {
                last.cost.ms = before.saturating_add(ms);
            }
        }
    }

    pub fn notice(&self, id: NodeId, round: usize, text: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().notice_at(id, "", round, text, false)
    }

    pub fn notice_at(
        &self,
        id: NodeId,
        when: &str,
        round: usize,
        text: impl Into<String>,
    ) -> Result<Vec<Event>> {
        self.tree().notice_at(id, when, round, text, false)
    }

    /// Record news on a row even after it settled.
    pub fn notice_topic(
        &self,
        id: NodeId,
        round: usize,
        text: impl Into<String>,
    ) -> Result<Vec<Event>> {
        self.tree().notice_at(id, "", round, text, true)
    }

    pub fn thought(&self, id: NodeId, text: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().thought(id, text)
    }

    pub fn ask(&self, id: NodeId, question: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().ask(id, question)
    }

    pub fn answer(&self, id: NodeId, text: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().answer(id, text)
    }

    pub fn complete(&self, id: NodeId, result: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().complete(id, result)
    }

    pub fn changed(&self, id: NodeId) -> Option<u32> {
        self.tree().nodes.get(&id).and_then(|n| n.changed)
    }

    pub fn changed_to(&self, id: NodeId, paths: Vec<String>) -> Result<()> {
        let unique: std::collections::BTreeSet<String> = paths.into_iter().collect();
        let changed = Some(unique.len() as u32);
        let mut kept: Vec<String> = unique.into_iter().collect();
        kept.truncate(KEPT_CHANGED_PATHS);
        let mut tree = self.tree();
        {
            let read: &Tree = &tree;
            let node = read.node(id)?;
            if node.changed == changed && node.changed_paths == kept {
                return Ok(());
            }
        }
        let node = tree.node_mut(id)?;
        node.changed = changed;
        node.changed_paths = kept;
        Ok(())
    }

    /// Record the paths a settled row left uncommitted on its line. The next
    /// row on that line is blocked until a Pearl-opened commit row commits
    /// them; the list is capped the same way `changed_paths` is, because it
    /// is the same row's work.
    pub fn uncommitted_to(&self, id: NodeId, paths: Vec<String>) -> Result<()> {
        let unique: std::collections::BTreeSet<String> = paths.into_iter().collect();
        let mut kept: Vec<String> = unique.into_iter().collect();
        kept.truncate(KEPT_CHANGED_PATHS);
        let mut tree = self.tree();
        {
            let read: &Tree = &tree;
            if read.node(id)?.uncommitted == kept {
                return Ok(());
            }
        }
        let node = tree.node_mut(id)?;
        node.uncommitted = kept;
        Ok(())
    }

    /// The uncommitted paths recorded on a row, when it left any.
    pub fn uncommitted_of(&self, id: NodeId) -> Vec<String> {
        self.tree()
            .nodes
            .get(&id)
            .map(|node| node.uncommitted.clone())
            .unwrap_or_default()
    }

    /// The row whose uncommitted paths a Pearl-opened commit row commits.
    pub fn commit_of(&self, id: NodeId) -> Option<NodeId> {
        self.tree().nodes.get(&id).and_then(|node| node.commit_of)
    }

    /// Mark a Pearl-opened row as the commit row for one settled row's
    /// uncommitted paths.
    pub fn commit_of_to(&self, id: NodeId, of: NodeId) -> Result<()> {
        let mut tree = self.tree();
        let node = tree.node_mut(id)?;
        node.commit_of = Some(of);
        Ok(())
    }

    /// Forget the uncommitted paths recorded on a row once they are committed.
    pub fn clear_uncommitted(&self, id: NodeId) {
        let mut tree = self.tree();
        let Some(node) = tree.nodes.get(&id) else {
            return;
        };
        if node.uncommitted.is_empty() {
            return;
        }
        if let Some(node) = tree.list_mut(id) {
            node.uncommitted.clear();
        }
    }

    /// The earlier row on `id`'s line whose uncommitted paths block it: the
    /// next row on a line does not run its own work while the row before it
    /// left changes in the tree, and Pearl opens a commit row ahead of it
    /// instead. A row that is already a commit row for the row before it is
    /// never blocked a second time, so a model that does not commit cannot
    /// make Pearl open commit rows forever.
    pub fn blocking_uncommitted(&self, id: NodeId) -> Option<(NodeId, Vec<String>)> {
        let tree = self.tree();
        let node = tree.nodes.get(&id)?;
        if node.commit_of.is_some() {
            return None;
        }
        let line = tree.line_of_node(id)?;
        let at = tree.order.iter().position(|row| *row == id)?;
        let before = tree.order[..at]
            .iter()
            .rev()
            .copied()
            .find(|row| tree.line_of_node(*row) == Some(line))?;
        let blocker = tree.nodes.get(&before)?;
        if blocker.commit_of.is_some() || blocker.uncommitted.is_empty() {
            return None;
        }
        Some((before, blocker.uncommitted.clone()))
    }

    /// The commit this row left on its line's branch, or `None` when it
    /// committed nothing. A fork looks at this to stand where the row stopped.
    pub fn end_head_of(&self, id: NodeId) -> Option<String> {
        self.tree()
            .nodes
            .get(&id)
            .and_then(|node| node.end_head.clone())
    }

    pub fn end_head_to(&self, id: NodeId, head: Option<String>) -> Result<()> {
        let mut tree = self.tree();
        {
            let read: &Tree = &tree;
            if read.node(id)?.end_head == head {
                return Ok(());
            }
        }
        tree.node_mut(id)?.end_head = head;
        Ok(())
    }

    /// The source rows a fork of `line` carries when made at `at`: every
    /// finished row up to and including a row under the cursor; nothing at all
    /// for the line's header, which is where the line itself started; and the
    /// last finished row of the line when no row is under the cursor. A row
    /// that has not finished has not happened yet, so it is never carried and
    /// neither is anything below it.
    pub fn fork_rows_of(&self, line: NodeId, at: ForkAt) -> Vec<NodeId> {
        if at == ForkAt::Start {
            return Vec::new();
        }
        let tree = self.tree();
        let in_line: Vec<NodeId> = tree
            .order
            .iter()
            .copied()
            .filter(|id| tree.line_of_node(*id) == Some(line))
            .collect();
        let stop = match at {
            ForkAt::Row(id)
                if in_line.contains(&id) && tree.nodes.get(&id).is_some_and(|n| n.is_settled()) =>
            {
                Some(id)
            }
            _ => in_line
                .iter()
                .rev()
                .copied()
                .find(|id| tree.nodes.get(id).is_some_and(|n| n.is_settled())),
        };
        let Some(stop) = stop else {
            return Vec::new();
        };
        in_line
            .into_iter()
            .take_while(|id| *id != stop)
            .chain(std::iter::once(stop))
            .filter(|id| tree.nodes.get(id).is_some_and(|n| n.is_settled()))
            .collect()
    }

    /// The commit the fork of `line` at `at` should stand on: the last commit
    /// made at or above the fork point, in placement order. Falls through rows
    /// that committed nothing (or are still running); `None` when no row up to
    /// the fork point committed, or when the fork is at the line's header,
    /// which stands on the line's own base, so the caller falls back.
    pub fn fork_commit_of(&self, line: NodeId, at: ForkAt) -> Option<String> {
        // `fork_rows_of` takes the tree lock itself, so the lookup must not
        // hold it first: the lock is not reentrant.
        let carried = self.fork_rows_of(line, at);
        let tree = self.tree();
        carried
            .into_iter()
            .rev()
            .find_map(|id| tree.nodes.get(&id).and_then(|n| n.end_head.clone()))
    }

    pub fn commits_to(&self, id: NodeId, commits: Option<u32>) -> Result<()> {
        let mut tree = self.tree();
        {
            let read: &Tree = &tree;
            if read.node(id)?.commits == commits {
                return Ok(());
            }
        }
        tree.node_mut(id)?.commits = commits;
        Ok(())
    }

    pub fn handover_of(&self, id: NodeId) -> Option<String> {
        self.tree().nodes.get(&id).and_then(|n| n.handover.clone())
    }

    pub fn handovers(&self) -> HashMap<String, String> {
        self.tree()
            .nodes
            .iter()
            .filter_map(|(id, n)| n.handover.as_ref().map(|h| (id.to_string(), h.clone())))
            .collect()
    }

    pub fn leave(&self, id: NodeId, handover: impl Into<String>) -> Result<()> {
        self.tree().node_mut_report_state(id)?.handover = Some(handover.into());
        Ok(())
    }

    pub fn fail(&self, id: NodeId, error: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().fail(id, error)
    }

    pub fn retry(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().retry(id)
    }

    pub fn resume_stopped(&self) -> Resumed {
        self.tree().resume_stopped()
    }

    pub fn can_resume_stopped(&self) -> bool {
        self.tree().can_resume_stopped()
    }

    /// Forget a settled task: the only removal there is.
    pub fn withdraw(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().withdraw(id)
    }

    pub fn cancel(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().cancel(id)
    }

    pub fn focus_on(&self, id: NodeId) -> Result<()> {
        let mut tree = self.tree();
        {
            let read: &Tree = &tree;
            read.node(id)?;
            if read.focus == Some(id) && read.focus_line.is_none() {
                return Ok(());
            }
        }
        tree.focus_on(id)
    }

    /// Put the cursor on a line header. The next task added while the cursor
    /// stays here belongs to this line.
    pub fn focus_line_on(&self, line: NodeId) -> Result<()> {
        let mut tree = self.tree();
        {
            let read: &Tree = &tree;
            if !read.lines.iter().any(|held| held.id == line) {
                return Err(QueueError::Unknown(line));
            }
            if read.focus.is_none() && read.focus_line == Some(line) {
                return Ok(());
            }
        }
        tree.focus_line_on(line);
        Ok(())
    }

    pub fn view(&self) -> Vec<Node> {
        self.tree().view()
    }

    pub fn view_ids(&self) -> Vec<NodeId> {
        self.tree().visible_ids()
    }

    pub fn view_len(&self) -> usize {
        self.tree().visible_ids().len()
    }

    /// The focused row when it is shown under `scope`.
    pub fn focus_in(&self, scope: RowsShown) -> Option<NodeId> {
        let tree = self.tree();
        let id = tree.focus?;
        let node = tree.nodes.get(&id)?;
        tree.shows_in(scope, node).then_some(id)
    }

    /// The cursor's reading for `scope`, under one lock. `carry_cursor` asks
    /// this once a frame instead of taking four locks to learn the same three
    /// facts.
    pub fn focus_reading(&self, scope: RowsShown) -> FocusReading {
        let tree = self.tree();
        let node = tree.focus.and_then(|id| tree.nodes.get(&id));
        let shown = match tree.focus_line {
            Some(line) => tree.line_shown_in(scope, line),
            None => node.is_some_and(|node| tree.shows_in(scope, node)),
        };
        FocusReading {
            list_revision: tree.list_epoch,
            focus: tree.focus,
            focus_line: tree.focus_line,
            current: node.map(|node| (node.id, node.state)),
            shown,
        }
    }

    /// The first displayed row under `scope`, if any.
    pub fn first_shown_in(&self, scope: RowsShown) -> Option<NodeId> {
        self.tree().first_shown_in(scope)
    }

    /// The line ids shown under `scope`, in display order.
    pub fn shown_lines(&self, scope: RowsShown) -> Vec<NodeId> {
        self.tree().shown_lines_in(scope)
    }

    /// The last row on `line` in placement order, when the line has any: the
    /// point a new line forked from it reads up to.
    pub fn last_row_of_line(&self, line: NodeId) -> Option<NodeId> {
        let tree = self.tree();
        tree.order
            .iter()
            .rev()
            .copied()
            .find(|id| tree.line_of_node(*id) == Some(line))
    }

    /// The first row on `line`, whether or not the current view shows it.
    pub fn first_row_of_line(&self, line: NodeId) -> Option<NodeId> {
        let tree = self.tree();
        tree.order
            .iter()
            .copied()
            .find(|id| tree.line_of_node(*id) == Some(line))
    }

    /// `id`'s position in the displayed order, without allocating it.
    pub fn position_in(&self, scope: RowsShown, id: NodeId) -> Option<usize> {
        self.tree().position_in(scope, id)
    }

    /// Every displayed row under `scope`, in display order.
    pub fn shown_ids(&self, scope: RowsShown) -> Vec<NodeId> {
        self.tree().shown_ids_in(scope)
    }

    /// Move focus by `delta` among the rows shown under `scope`, clamped to
    /// the ends. A hidden focus enters the list at the near end.
    pub fn focus_step_in(&mut self, scope: RowsShown, delta: isize) -> Option<NodeId> {
        let mut tree = self.tree();
        let id = tree.step_shown_in(scope, delta)?;
        let was_line = tree.lines.iter().any(|line| line.id == id);
        let changed = if was_line {
            tree.focus_line != Some(id) || tree.focus.is_some()
        } else {
            tree.focus != Some(id) || tree.focus_line.is_some()
        };
        if changed {
            if was_line {
                tree.focus = None;
                tree.focus_line = Some(id);
            } else {
                tree.focus = Some(id);
                tree.focus_line = None;
            }
            tree.mark_list_changed();
        }
        Some(id)
    }

    pub fn focus_step(&mut self, delta: isize) -> Option<NodeId> {
        self.focus_step_in(RowsShown::All, delta)
    }

    pub fn shows(&self, id: NodeId) -> bool {
        self.tree().nodes.contains_key(&id)
    }

    pub fn awaiting_question(&self, declined: &[NodeId]) -> Option<(NodeId, String)> {
        self.tree().awaiting_question(declined)
    }

    /// Every node, in placement order.
    pub fn all_nodes(&self) -> Vec<Node> {
        let tree = self.tree();
        tree.visible_ids()
            .into_iter()
            .filter_map(|id| tree.nodes.get(&id).cloned())
            .collect()
    }

    pub fn moving(&self) -> bool {
        self.tree().nodes.values().any(|node| match node.state {
            NodeState::Running | NodeState::AwaitingInput => true,
            NodeState::Queued => !node.held,
            _ => false,
        })
    }

    /// Whether a settled dispatch batch is still owed its continuation. The
    /// members have all settled, the origin line still exists and no row
    /// carries the batch's continuation key yet, so a coordinator pass would
    /// open a row. The surface keeps waking while this holds so the
    /// continuation appears without the human touching a key.
    pub fn dispatch_pending(&self) -> bool {
        self.tree().dispatch_pending()
    }

    pub fn running(&self) -> bool {
        self.tree()
            .nodes
            .values()
            .any(|node| node.state == NodeState::Running)
    }

    pub fn queue_counts(&self) -> (usize, usize) {
        let tree = self.tree();
        let mut running = 0;
        let mut waiting = 0;
        for node in tree.nodes.values() {
            match node.state {
                NodeState::Running => running += 1,
                NodeState::Queued if !node.held => waiting += 1,
                _ => {}
            }
        }
        (running, waiting)
    }

    pub fn running_tasks(&self) -> usize {
        self.tree()
            .nodes
            .values()
            .filter(|node| node.state == NodeState::Running)
            .count()
    }

    pub fn snapshot(&self) -> String {
        serde_json::to_string(&*self.tree()).unwrap_or_default()
    }

    /// Put a snapshot back, holding every task that had not settled.
    pub fn restore(&self, snapshot: &str) -> Option<usize> {
        let mut tree: Tree = serde_json::from_str(snapshot).ok()?;
        for node in tree.nodes.values_mut() {
            node.changed_paths.truncate(KEPT_CHANGED_PATHS);
        }
        tree.heal();
        let held = tree
            .nodes
            .values()
            .filter(|node| !node.is_settled())
            .count();
        let mut guard = self.tree();
        *guard = tree;
        guard.heal();
        for node in guard.nodes.values_mut() {
            if node.is_settled() {
                continue;
            }
            if node.state == NodeState::Running {
                node.state = NodeState::Paused;
            }
            node.restored_held =
                node.restored_held || (node.state == NodeState::Queued && !node.held);
            node.held = true;
        }
        for node in guard.nodes.values_mut() {
            Tree::mark_node_changed(node);
        }
        guard.mark_list_changed();
        Some(held)
    }

    /// The list as the model should see it: rows up to the one in hand.
    pub fn digest(&self, before: Option<NodeId>) -> String {
        self.tree().digest(before)
    }

    pub fn next_queued(&self) -> Option<NodeId> {
        self.tree().next_queued()
    }

    /// The line this row runs on.
    pub fn line_of(&self, id: NodeId) -> Option<NodeId> {
        let tree = self.tree();
        tree.nodes.get(&id)?;
        tree.line_of_node(id)
    }

    /// Whether a line has a row running right now. A row that names no line
    /// belongs to the default line, so it counts here too.
    pub fn line_has_running(&self, line: NodeId) -> bool {
        self.tree().line_has_running(line)
    }

    /// The next runnable row whose line is not in `busy`.
    pub fn next_queued_except(&self, busy: &[Option<NodeId>]) -> Option<NodeId> {
        self.tree().next_queued_except(busy)
    }

    /// Why the row with `id` is not runnable now, given the lines a lane holds;
    /// `None` means the next dispatch may take it. Read-only: nothing is
    /// claimed, nothing moves, and the answer is the criterion the dispatch
    /// scan applies, so the two cannot drift apart.
    pub fn wait_reason(&self, id: NodeId, busy: &[Option<NodeId>]) -> Option<WaitReason> {
        self.tree().wait_reason(id, busy)
    }
}

impl LineQueue for Queue {
    type Id = NodeId;

    fn next_queued_except(&self, busy: &HashSet<Option<NodeId>>) -> Option<NodeId> {
        self.tree()
            .next_queued_except_with(|line| busy.contains(&line))
    }

    fn line_of(&self, id: NodeId) -> Option<NodeId> {
        Queue::line_of(self, id)
    }
}

impl Serialize for Queue {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        self.tree().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Queue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let tree: Tree = Tree::deserialize(deserializer)?;
        Ok(Self {
            tree: Shared::new(tree),
            revision: Arc::new(AtomicU64::new(1)),
            state_revision: Arc::new(AtomicU64::new(1)),
        })
    }
}

impl Tree {
    fn node(&self, id: NodeId) -> Result<&Node> {
        self.nodes.get(&id).ok_or(QueueError::Unknown(id))
    }

    fn mark_node_changed(node: &mut Node) {
        node.report_version = node.report_version.wrapping_add(1);
        node.list_version = node.list_version.wrapping_add(1);
    }

    fn mark_node_report(node: &mut Node) {
        node.report_version = node.report_version.wrapping_add(1);
    }

    fn mark_state_changed(&mut self) {
        self.state_changed = true;
    }

    /// A visible row or the cursor changed: invalidate both the row cache and
    /// the serialized state watcher.
    fn mark_list_changed(&mut self) {
        self.list_epoch = self.list_epoch.wrapping_add(1);
        self.mark_state_changed();
    }

    /// The row cache must re-lay, but nothing serialized changed (the running
    /// clock). The journal watcher can stay asleep.
    fn mark_list_only(&mut self) {
        self.list_epoch = self.list_epoch.wrapping_add(1);
    }

    fn node_mut(&mut self, id: NodeId) -> Result<&mut Node> {
        if !self.nodes.contains_key(&id) {
            return Err(QueueError::Unknown(id));
        }
        self.mark_list_changed();
        let node = self.nodes.get_mut(&id).expect("checked above");
        Self::mark_node_changed(node);
        Ok(node)
    }

    /// Write a transient report-only field: the report must re-lay, the list
    /// rows need not, and the serialized state did not change. Still bumps the
    /// queue revision so an event loop watching for changes redraws the frame.
    fn node_mut_report(&mut self, id: NodeId) -> Result<&mut Node> {
        if !self.nodes.contains_key(&id) {
            return Err(QueueError::Unknown(id));
        }
        let node = self.nodes.get_mut(&id).expect("checked above");
        Self::mark_node_report(node);
        Ok(node)
    }

    /// Write a report field that is part of the serialized state (images,
    /// plan, notice, handover). The row cache need not re-lay, but the journal
    /// watcher must see it.
    fn node_mut_report_state(&mut self, id: NodeId) -> Result<&mut Node> {
        self.mark_state_changed();
        self.node_mut_report(id)
    }

    fn list_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        if !self.nodes.contains_key(&id) {
            return None;
        }
        self.mark_list_changed();
        let node = self.nodes.get_mut(&id).expect("checked above");
        Self::mark_node_changed(node);
        Some(node)
    }

    /// For a visible field that is not part of the standing list: the running
    /// clock and the running cost total move the row cache but not the state
    /// revision, so the journal watcher does not serialize every round.
    fn list_mut_ephemeral(&mut self, id: NodeId) -> Option<&mut Node> {
        if !self.nodes.contains_key(&id) {
            return None;
        }
        self.mark_list_only();
        let node = self.nodes.get_mut(&id).expect("checked above");
        Self::mark_node_changed(node);
        Some(node)
    }

    /// Write a transient field that only the report draws (round timing,
    /// bill outcome, running time on the last bill).
    fn report_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        let node = self.nodes.get_mut(&id)?;
        Self::mark_node_report(node);
        Some(node)
    }

    /// Write a report field that is part of the serialized state (`resolve`,
    /// `carried_from`, `carried_rev`, images).
    fn report_mut_state(&mut self, id: NodeId) -> Option<&mut Node> {
        if !self.nodes.contains_key(&id) {
            return None;
        }
        self.mark_state_changed();
        self.report_mut(id)
    }

    fn ensure_default_line(&mut self) -> NodeId {
        if let Some(id) = self.default_line
            && self.lines.iter().any(|line| line.id == id)
        {
            return id;
        }
        if let Some(first) = self.lines.first() {
            let id = first.id;
            self.default_line = Some(id);
            self.mark_list_changed();
            return id;
        }
        let line = Line::baseline("main", "", "");
        let id = line.id;
        self.lines.push(line);
        self.default_line = Some(id);
        self.mark_list_changed();
        id
    }

    /// The repository root Pearl was launched from. Old snapshots predate the
    /// persisted `launch_root`, so fall back to the default line's repo.
    fn launch_repo(&self) -> String {
        if !self.launch_root.is_empty() {
            return self.launch_root.clone();
        }
        self.default_line
            .and_then(|id| self.lines.iter().find(|line| line.id == id))
            .map(|line| line.repo.clone())
            .unwrap_or_default()
    }

    /// Whether `line` is a default line (its repository root is the launch
    /// root). Works for the default baseline and default worklines alike.
    fn line_is_default(&self, line: &Line) -> bool {
        let root = self.launch_repo();
        if !root.is_empty() {
            return line.is_default(&root);
        }
        self.default_line_in() == Some(line.id)
    }

    /// Whether `repo` is a repository other than the launch repository, i.e.
    /// a submodule line's repository in a superproject.
    fn is_submodule_repo(&self, repo: &str) -> bool {
        let root = self.launch_repo();
        !repo.is_empty() && !root.is_empty() && !same_repo(repo, &root)
    }

    fn heal(&mut self) {
        // Normalize legacy snapshots: an empty worktree path means no
        // worktree, and a default line whose old "path" was the repository
        // itself is a baseline.
        let default_id = self.ensure_default_line();
        for line in &mut self.lines {
            if line.worktree.as_deref().is_some_and(str::is_empty) {
                line.worktree = None;
            }
            if line.id == default_id && line.worktree_path() == Some(line.repo.as_str()) {
                line.worktree = None;
            }
            line.linked = line.is_workline();
        }
        if self.launch_root.is_empty() {
            self.launch_root = self
                .default_line
                .and_then(|id| self.lines.iter().find(|line| line.id == id))
                .map(|line| line.repo.clone())
                .unwrap_or_default();
        }
        self.seat_worklines();
        let default = default_id;
        let known: std::collections::HashSet<NodeId> =
            self.lines.iter().map(|line| line.id).collect();
        for node in self.nodes.values_mut() {
            if !node.line.is_some_and(|id| known.contains(&id)) {
                node.line = Some(default);
                Self::mark_node_changed(node);
            }
        }
        let mut seen = std::collections::HashSet::new();
        self.order
            .retain(|id| self.nodes.contains_key(id) && seen.insert(*id));
        let mut missing: Vec<NodeId> = self
            .nodes
            .keys()
            .copied()
            .filter(|id| !seen.contains(id))
            .collect();
        missing.sort_by_key(|id| self.nodes.get(id).map(|n| n.serial).unwrap_or(0));
        self.order.extend(missing);
        if let Some(line) = self.focus_line
            && !self.lines.iter().any(|held| held.id == line)
        {
            self.focus_line = None;
        }
        // The two cursor fields are mutually exclusive. Snapshots written by
        // older builds have no focus_line, so a valid row focus always wins
        // when one is present.
        if self.focus_line.is_some() {
            self.focus = None;
        } else if let Some(focus) = self.focus
            && !self.nodes.contains_key(&focus)
        {
            self.focus = self.order.first().copied();
        }
        self.migrate_legacy_merges();
        self.mark_list_changed();
    }

    fn expect(&self, id: NodeId, expected: NodeState, label: &'static str) -> Result<()> {
        let node = self.node(id)?;
        if node.state != expected {
            return Err(QueueError::WrongState {
                id,
                found: node.state,
                expected: label,
            });
        }
        Ok(())
    }

    fn guarded(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some_and(|node| node.held)
    }

    fn line_of_node(&self, id: NodeId) -> Option<NodeId> {
        let node = self.nodes.get(&id)?;
        Some(node.line.unwrap_or(self.default_line?))
    }

    /// Strict reclamation check: only a Pearl-owned workline that holds no
    /// row at all and has no pending merge qualifies. A line holding any row is
    /// kept even after it settled and merged, because the human may continue
    /// that line's work from its context. Baselines (including submodule
    /// baselines) are never reclaimed; they are the human's way back into a
    /// repository's own checkout.
    fn reclaimable_line(&self, line: NodeId) -> Option<Line> {
        let found = self.lines.iter().find(|held| held.id == line)?.clone();
        if !found.owned || !found.is_workline() || !found.has_linked_worktree() {
            return None;
        }
        if self.line_is_default(&found) && found.is_baseline() {
            return None;
        }
        if self.default_line_in() == Some(line) {
            return None;
        }
        if self.has_unsettled_merge_for(line) {
            return None;
        }
        if self.nodes.values().any(|node| node.line == Some(line)) {
            return None;
        }
        if found.repo.is_empty() || found.branch.is_empty() {
            return None;
        }
        Some(found)
    }

    /// Remove an unused, Pearl-owned workline whose planned worktree was never
    /// materialized on disk. Any real worktree, baseline, default line, row or
    /// pending merge keeps the line. The caller uses this only for metadata
    /// cleanup; actual worktree removal goes through `reclaim_line` after git
    /// has proven the branch and directory safe to release.
    fn prune_pending_line(&mut self, line: NodeId) -> Option<Line> {
        let found = self.lines.iter().find(|held| held.id == line)?.clone();
        if !found.owned || !found.is_workline() {
            return None;
        }
        if self.default_line_in() == Some(line) {
            return None;
        }
        if self.has_unsettled_merge_for(line) {
            return None;
        }
        if self.nodes.values().any(|node| node.line == Some(line)) {
            return None;
        }
        if found
            .worktree_path()
            .is_some_and(|path| std::path::Path::new(path).exists())
        {
            return None;
        }
        self.lines.retain(|held| held.id != line);
        if self.focus_line == Some(line) {
            self.focus_line = None;
        }
        self.mark_list_changed();
        Some(found)
    }

    /// Worklines that hold nothing at all: no row, no pending merge. Baselines
    /// never appear here. The caller must prove through git that a workline's
    /// branch is already integrated (or gone) before retiring it; this list
    /// does not touch the filesystem and never decides safety on its own.
    fn empty_lines(&self) -> Vec<Line> {
        self.lines
            .iter()
            .filter(|line| self.empty_line(line.id).is_some())
            .cloned()
            .collect()
    }

    fn empty_line(&self, line: NodeId) -> Option<Line> {
        let found = self.lines.iter().find(|held| held.id == line)?.clone();
        if found.is_baseline() || self.default_line_in() == Some(line) {
            return None;
        }
        if self.has_unsettled_merge_for(line) {
            return None;
        }
        if self.nodes.values().any(|node| node.line == Some(line)) {
            return None;
        }
        Some(found)
    }

    fn set_state(&mut self, id: NodeId, to: NodeState) -> Result<Event> {
        let n = self.node_mut(id)?;
        let from = n.state;
        if from == NodeState::Running && to != NodeState::Running {
            if let Some(at) = n.started.take() {
                n.worked += at.elapsed();
            }
            n.round_started = None;
            n.round_first = None;
        }
        if to == NodeState::Running && from != NodeState::Running {
            n.started = Some(std::time::Instant::now());
            n.round_started = None;
            n.round_first = None;
        }
        n.state = to;
        Ok(Event::StateChanged { id, from, to })
    }

    fn stamped(&mut self) -> u64 {
        self.serial = self.serial.saturating_add(1);
        self.serial
    }

    fn place(
        &mut self,
        request: Request,
        position: Position,
        landing: Landing,
    ) -> Result<(NodeId, Vec<Event>)> {
        if request.title.trim().is_empty() {
            return Err(QueueError::Empty);
        }
        if request.target.is_some() && request.key.is_none() {
            let target = request.target.ok_or(QueueError::SteeringNeedsTarget)?;
            self.steer(target, request.title)?;
            return Ok((target, vec![]));
        }
        if let Some(target) = request.target {
            self.steer(target, request.title)?;
            return Ok((target, vec![]));
        }
        let default = self.ensure_default_line();
        let line = match request.line {
            Some(id) if self.lines.iter().any(|line| line.id == id) => id,
            Some(id) => return Err(QueueError::Unknown(id)),
            None => default,
        };
        let id = NodeId::new();
        let title = request.title;
        let mut node = Node::new(id, Some(line), title.clone());
        node.key = request.key.clone();
        node.oneshot = request.oneshot.clone();
        if landing == Landing::Held {
            node.held = true;
        }
        self.insert_built(node, position);
        Ok((id, vec![Event::Appended { id, title }]))
    }

    /// Put `id` at the tail of the rows its line holds: right after the last
    /// row already standing on `line` in the shared display order. A row that
    /// moved onto a line (a human move, a submodule dispatch or a split child)
    /// queues behind that line's existing work -- pending rows and waiting
    /// merge rows alike -- instead of keeping the place it had on the line it
    /// came from. A line that holds no row yet takes the row last.
    fn place_on_line_tail(&mut self, id: NodeId, line: NodeId) {
        if !self.nodes.contains_key(&id) {
            return;
        }
        self.order.retain(|row| *row != id);
        let at = self
            .order
            .iter()
            .rposition(|row| self.line_of_node(*row) == Some(line))
            .map(|i| i + 1)
            .unwrap_or(self.order.len());
        self.order.insert(at, id);
        self.mark_list_changed();
    }

    /// Put an already-built row into the tree and the display order. Every
    /// kind of row -- human, split child, merge row, dispatch continuation --
    /// is placed here, so serial stamping, focus and invalidation stay in one
    /// place.
    fn insert_built(&mut self, mut node: Node, position: Position) -> NodeId {
        let id = node.id;
        node.serial = self.stamped();
        self.nodes.insert(id, node);
        match position {
            Position::Now => self.order.insert(0, id),
            Position::After | Position::AfterRow(_) => {
                let anchor = match position {
                    Position::AfterRow(row) => Some(row),
                    _ => self.focus,
                };
                let at = anchor
                    .and_then(|f| self.order.iter().position(|row| *row == f))
                    .map(|i| i + 1)
                    .unwrap_or(self.order.len());
                self.order.insert(at, id);
            }
            Position::Last => self.order.push(id),
        }
        if self.focus.is_none() && self.focus_line.is_none() {
            self.focus = Some(id);
        }
        self.mark_list_changed();
        id
    }

    /// Open the one continuation a dispatch batch's origin line owes after
    /// the batch settled (ADR 190, amended). Any line that dispatched -- the
    /// default baseline, a submodule baseline or a workline -- is owed its
    /// continuation on the line it dispatched from; a batch whose members do
    /// not share one origin, or whose origin line is gone, is ignored. The
    /// continuation key is the idempotence guard; `dispatch_continued` is the
    /// tombstone that keeps a deleted continuation from being reopened.
    ///
    /// Readiness looks only at the batch's own members. A member line may have
    /// unrelated work queued or running: waiting for that whole line to fall
    /// idle stranded the continuation behind work that had nothing to do with
    /// the batch, and a long queue on one member line could hold every settled
    /// round indefinitely. The continuation is placed on the origin line's
    /// tail, so it still never cuts in front of the origin's own queued work.
    /// The read-only twin of `coordinate_dispatches`: whether that pass would
    /// open at least one continuation right now.
    fn dispatch_pending(&self) -> bool {
        let mut groups: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        for id in &self.order {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            if node.dispatch_continuation || node.dispatch_continued {
                continue;
            }
            let Some(group) = node.dispatch_group else {
                continue;
            };
            groups.entry(group).or_default().push(*id);
        }
        groups.iter().any(|(group, members)| {
            let Some(first) = members.first().and_then(|id| self.nodes.get(id)) else {
                return false;
            };
            let Some(origin) = first.dispatch_origin else {
                return false;
            };
            if !self.lines.iter().any(|line| line.id == origin) {
                return false;
            }
            let settled = members.iter().all(|id| {
                self.nodes
                    .get(id)
                    .is_some_and(|node| node.dispatch_origin == Some(origin) && node.is_settled())
            });
            if !settled {
                return false;
            }
            let key = dispatch_continuation_key(*group);
            !self
                .nodes
                .values()
                .any(|node| node.key.as_deref() == Some(key.as_str()))
        })
    }

    fn coordinate_dispatches(&mut self) -> Vec<NodeId> {
        let mut groups: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        for id in &self.order {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            if node.dispatch_continuation || node.dispatch_continued {
                continue;
            }
            let Some(group) = node.dispatch_group else {
                continue;
            };
            groups.entry(group).or_default().push(*id);
        }

        let mut ready: Vec<(u64, NodeId, NodeId)> = groups
            .iter()
            .filter_map(|(group, members)| {
                let first = self.nodes.get(members.first()?)?;
                let origin = first.dispatch_origin?;
                if !self.lines.iter().any(|line| line.id == origin) {
                    return None;
                }
                for id in members {
                    let node = self.nodes.get(id)?;
                    if node.dispatch_origin != Some(origin) || !node.is_settled() {
                        return None;
                    }
                }
                let serial = members
                    .iter()
                    .filter_map(|id| self.nodes.get(id).map(|node| node.serial))
                    .min()
                    .unwrap_or(0);
                Some((serial, *group, origin))
            })
            .collect();
        ready.sort_unstable_by_key(|(serial, _, _)| *serial);

        let mut opened = Vec::new();
        for (_, group, origin) in ready {
            let members: Vec<NodeId> = self
                .order
                .iter()
                .copied()
                .filter(|id| {
                    self.nodes.get(id).is_some_and(|node| {
                        !node.dispatch_continuation
                            && !node.dispatch_continued
                            && node.dispatch_group == Some(group)
                    })
                })
                .collect();
            if members.is_empty() {
                continue;
            }

            let key = dispatch_continuation_key(group);
            if self
                .nodes
                .values()
                .any(|node| node.key.as_deref() == Some(key.as_str()))
            {
                for id in members {
                    if let Some(node) = self.nodes.get_mut(&id) {
                        node.dispatch_continued = true;
                        Tree::mark_node_changed(node);
                    }
                }
                self.mark_list_changed();
                continue;
            }

            // One more round than the chain has already run, kept for the
            // surface's round accounting. Structural duplicate prevention in
            // the runner and the row lineage are what stop a loop; there is no
            // numeric cap here to trip a healthy collaboration.
            let round = members
                .iter()
                .filter_map(|id| self.nodes.get(id).map(|node| node.dispatch_round))
                .max()
                .unwrap_or(0)
                .saturating_add(1);
            let parent = members
                .iter()
                .filter_map(|id| self.nodes.get(id).and_then(|node| node.split_from))
                .find(|parent| self.nodes.contains_key(parent));
            let anchor = parent.or_else(|| members.first().copied());
            // The continuation belongs to the origin line, so it is placed on
            // that line and nowhere else: right after the parent row when the
            // parent stands on the origin line, otherwise at the tail of the
            // origin line's queue. A single moved row has no parent, and the
            // member it names stands on another line: anchoring after it would
            // land the continuation wherever that line's row happened to sit
            // in the shared order, cutting into the origin line's own work.
            let anchor_on_origin = parent.filter(|p| self.line_of_node(*p) == Some(origin));
            let base = anchor
                .and_then(|id| self.nodes.get(&id).map(|node| node.title.clone()))
                .unwrap_or_default();
            let mut lines: Vec<String> = members
                .iter()
                .filter_map(|id| self.line_of_node(*id))
                .filter_map(|line| self.lines.iter().find(|held| held.id == line))
                .map(|line| line.name.clone())
                .collect();
            lines.sort();
            lines.dedup();
            // A batch can lose a member before its continuation opens: a row
            // the human deleted, or a placement that failed during fan-out.
            // The expected count is the batch's own record of how many rows it
            // meant to place, so the gap is named rather than silently dropped.
            let expected = members
                .iter()
                .filter_map(|id| self.nodes.get(id).map(|node| node.dispatch_expected))
                .max()
                .unwrap_or(0);
            let done = members
                .iter()
                .filter(|id| {
                    self.nodes
                        .get(id)
                        .is_some_and(|node| node.state == NodeState::Done)
                })
                .count();
            let failed = members
                .iter()
                .filter(|id| {
                    self.nodes
                        .get(id)
                        .is_some_and(|node| node.state == NodeState::Failed)
                })
                .count();
            let cancelled = members
                .iter()
                .filter(|id| {
                    self.nodes
                        .get(id)
                        .is_some_and(|node| node.state == NodeState::Cancelled)
                })
                .count();
            let missing = expected.saturating_sub(members.len() as u32);
            let health = (failed > 0 || cancelled > 0 || missing > 0).then(|| {
                let mut parts = vec![format!("{done} done")];
                if failed > 0 {
                    parts.push(format!("{failed} failed"));
                }
                if cancelled > 0 {
                    parts.push(format!("{cancelled} cancelled"));
                }
                if missing > 0 {
                    parts.push(format!("{missing} missing"));
                }
                let counts = parts.join(", ");
                if expected > 0 {
                    format!("{counts} of {expected} member(s)")
                } else {
                    counts
                }
            });
            let id = NodeId::new();
            let mut title = continuation_title(&base, &lines);
            if let Some(health) = &health {
                // The continuation's title is also its task text: naming a
                // short batch here is the only way the model learns that a
                // member it cannot read never made it into the queue.
                title.push_str(&format!(" Batch health: {health}."));
            }
            let mut node = Node::new(id, Some(origin), title);
            node.key = Some(key);
            node.opened_after = anchor;
            node.dispatch_group = Some(group);
            node.dispatch_origin = Some(origin);
            node.dispatch_continuation = true;
            node.dispatch_round = round;
            let mut lineage: Vec<NodeId> = members
                .iter()
                .filter_map(|id| self.nodes.get(id))
                .flat_map(|node| node.dispatch_lineage.iter().copied())
                .collect();
            if !lineage.contains(&origin) {
                lineage.push(origin);
            }
            node.dispatch_lineage = lineage;
            let position = anchor_on_origin
                .map(Position::AfterRow)
                .unwrap_or(Position::Last);
            self.insert_built(node, position);
            if anchor_on_origin.is_none() {
                self.place_on_line_tail(id, origin);
            }
            if let Some(health) = health {
                let _ = self.notice_at(id, "", 0, format!("dispatch batch: {health}"), true);
            }
            for member in members {
                if let Some(node) = self.nodes.get_mut(&member) {
                    node.dispatch_continued = true;
                    Tree::mark_node_changed(node);
                }
            }
            self.mark_list_changed();
            opened.push(id);
        }
        opened
    }

    fn append(&mut self, title: String) -> Result<(NodeId, Vec<Event>)> {
        self.place(Request::task(title), Position::Last, Landing::Free)
    }

    /// Whether a line has no row running and none queued that the human has not
    /// held, with one row left out so a merge row sitting on its own source
    /// line is not counted against itself.
    fn line_idle_except(&self, line: NodeId, ignore: Option<NodeId>) -> bool {
        !self.nodes.values().any(|node| {
            Some(node.id) != ignore
                && self.line_of_node(node.id) == Some(line)
                && match node.state {
                    NodeState::Running => true,
                    NodeState::Queued => !node.held,
                    _ => false,
                }
        })
    }

    /// Whether a line still has a merge row that has not settled.
    fn has_unsettled_merge_for(&self, line: NodeId) -> bool {
        self.merge_row_for(line).is_some()
    }

    /// The work lines whose commit already landed in the baseline: a merge row
    /// naming the line settled Done. A resolve row never counts, and a failed
    /// or waiting merge leaves the line unmerged.
    fn merged_lines(&self) -> std::collections::HashSet<NodeId> {
        self.nodes
            .values()
            .filter(|node| node.state == NodeState::Done && !node.resolve)
            .filter_map(|node| node.merge_of)
            .collect()
    }

    /// The newest unsettled merge row for `line`.
    fn merge_row_for(&self, line: NodeId) -> Option<NodeId> {
        self.nodes
            .values()
            .filter(|node| node.merge_of == Some(line) && !node.is_settled())
            .max_by_key(|node| node.serial)
            .map(|node| node.id)
    }

    /// The line a merge row for `source` belongs to: the baseline of the
    /// source's own repository. A default workline merges into the default
    /// baseline; a submodule or nested-submodule workline merges into that
    /// repository's baseline. A baseline has nothing to merge. If no
    /// baseline exists (legacy fixtures or an ad hoc line), the source workline
    /// itself hosts the merge row so the runner can still run it in the right
    /// checkout; another repository's default line is never chosen.
    fn merge_host_line_for(&self, source: &Line) -> Option<NodeId> {
        if source.is_baseline() {
            return None;
        }
        if let Some(default) = self.default_line_in() {
            if let Some(line) = self.lines.iter().find(|held| held.id == default) {
                if line.id != source.id && line.is_baseline() && same_repo(&line.repo, &source.repo)
                {
                    return Some(line.id);
                }
            }
        }
        if let Some(base) = self.lines.iter().find(|held| {
            held.id != source.id && held.is_baseline() && same_repo(&held.repo, &source.repo)
        }) {
            return Some(base.id);
        }
        Some(source.id)
    }

    /// Add a queued merge row at the end of the line whose repository the
    /// merge lands in: the source repository's baseline. That line's serial
    /// order, not a separate request list, decides when the merge runs.
    fn create_merge_row(&mut self, line: NodeId) -> Option<NodeId> {
        let source = self.lines.iter().find(|held| held.id == line)?.clone();
        if source.is_baseline() {
            return None;
        }
        let branch = source.branch.clone();
        let host = self.merge_host_line_for(&source)?;
        let into = self
            .lines
            .iter()
            .find(|held| held.id == host)
            .map(|held| held.branch.clone())
            .filter(|held| !held.is_empty() && *held != branch)
            .unwrap_or_else(|| String::from("main"));
        let title = format!("Merge {branch} into {into}");
        let id = NodeId::new();
        let mut node = Node::new(id, Some(host), title);
        node.merge_of = Some(line);
        self.insert_built(node, Position::Last);
        // The merge row joins the host line at its tail: behind that line's
        // queued rows and any merge row already waiting there, so the baseline
        // finishes what it holds before a branch lands on top of it.
        self.place_on_line_tail(id, host);
        Some(id)
    }

    /// Move every unsettled merge row off the workline that hosted it because
    /// its repository had no baseline yet, onto the baseline that now exists.
    /// A merge row whose source is a baseline, or that already stands on a line
    /// other than its source (a human moved it), is left alone.
    fn resettle_merge_rows(&mut self) {
        let candidates: Vec<(NodeId, NodeId)> = self
            .nodes
            .values()
            .filter(|node| !node.is_settled())
            .filter_map(|node| node.merge_of.map(|source| (node.id, source)))
            .collect();
        let mut moved = Vec::new();
        for (row, source) in candidates {
            let Some(line) = self.lines.iter().find(|held| held.id == source) else {
                continue;
            };
            if line.is_baseline() || self.line_of_node(row) != Some(source) {
                continue;
            }
            let host = self.merge_host_line_for(line);
            if let Some(host) = host.filter(|host| *host != source) {
                moved.push((row, host));
            }
        }
        for (row, host) in moved {
            if let Some(node) = self.nodes.get_mut(&row) {
                node.line = Some(host);
            }
            self.place_on_line_tail(row, host);
        }
    }

    /// Forget one row and its position without requiring it to be settled.
    fn remove_node(&mut self, id: NodeId) {
        if self.nodes.remove(&id).is_none() {
            return;
        }
        self.order.retain(|row| *row != id);
        if self.focus == Some(id) {
            self.focus = self.order.last().copied();
        }
        self.mark_list_changed();
    }

    /// Remove every merge row that names `line` as its source.
    fn remove_merge_rows_for(&mut self, line: NodeId) {
        let rows: Vec<NodeId> = self
            .nodes
            .values()
            .filter(|node| node.merge_of == Some(line))
            .map(|node| node.id)
            .collect();
        for row in rows {
            self.remove_node(row);
        }
    }

    /// Turn merge requests from older snapshots into merge rows on the default
    /// line.
    fn migrate_legacy_merges(&mut self) {
        let legacy = std::mem::take(&mut self.legacy_merges);
        for merge in legacy {
            if self.lines.iter().all(|held| held.id != merge.line) {
                continue;
            }
            if self.merge_row_for(merge.line).is_some() {
                continue;
            }
            if let Some(row) = self.create_merge_row(merge.line) {
                if let Some(node) = self.nodes.get_mut(&row) {
                    node.merge_attempts = merge.attempts;
                }
            }
        }
    }

    /// Open a row Pearl itself asked for: before `before` when given, otherwise
    /// ahead of the line's first unsettled row.
    fn open_resolve(
        &mut self,
        line: NodeId,
        title: String,
        before: Option<NodeId>,
        workspace: Option<String>,
    ) -> Result<NodeId> {
        if title.trim().is_empty() {
            return Err(QueueError::Empty);
        }
        let id = NodeId::new();
        let mut node = Node::new(id, Some(line), title);
        node.resolve = true;
        node.workspace = workspace.filter(|root| !root.trim().is_empty());
        node.serial = self.stamped();
        self.nodes.insert(id, node);
        let at = match before {
            Some(row) => self
                .order
                .iter()
                .position(|r| *r == row)
                .unwrap_or(self.order.len()),
            None => {
                let ahead = self.order.iter().position(|r| {
                    self.line_of_node(*r) == Some(line)
                        && self.nodes.get(r).is_some_and(|n| !n.is_settled())
                });
                ahead.unwrap_or_else(|| {
                    self.order
                        .iter()
                        .rposition(|r| self.line_of_node(*r) == Some(line))
                        .map(|i| i + 1)
                        .unwrap_or(self.order.len())
                })
            }
        };
        self.order.insert(at, id);
        if self.focus.is_none() && self.focus_line.is_none() {
            self.focus = Some(id);
        }
        self.mark_list_changed();
        Ok(id)
    }

    fn steer(&mut self, id: NodeId, text: impl Into<String>) -> Result<Vec<Event>> {
        let state = self.node(id)?.state;
        if !Verb::Steer.accepts(state, false) {
            return Err(Verb::Steer.wrong_state(id, state));
        }
        let text = text.into();
        if text.trim().is_empty() {
            return Err(QueueError::Empty);
        }
        self.node_mut(id)?.steering.push(Steering { text });
        Ok(vec![])
    }

    fn drain_steering(&mut self, id: NodeId) -> Result<Vec<Event>> {
        self.expect(id, NodeState::Running, "running")?;
        let node = self.node_mut(id)?;
        let drained: Vec<Steering> = std::mem::take(&mut node.steering);
        for s in &drained {
            node.said.push(s.text.clone());
        }
        if node.said.len() > KEPT_STEERS {
            let drop = node.said.len() - KEPT_STEERS;
            node.said.drain(..drop);
        }
        Ok(drained
            .into_iter()
            .map(|s| Event::SteeringInjected { id, text: s.text })
            .collect())
    }

    fn hold(&mut self, id: NodeId, progress: impl Into<String>) -> Result<Vec<Event>> {
        let state = self.node(id)?.state;
        match state {
            NodeState::Running => {
                self.node_mut(id)?.frame = Some(Frame {
                    progress: progress.into(),
                });
                Ok(vec![
                    self.set_state(id, NodeState::Paused)?,
                    Event::Held { id },
                ])
            }
            NodeState::Queued if Verb::Hold.accepts(state, false) => {
                let node = self.node_mut(id)?;
                node.held = true;
                node.restored_held = false;
                Ok(vec![Event::Held { id }])
            }
            _ => Err(Verb::Hold.wrong_state(id, state)),
        }
    }

    fn run(&mut self, id: NodeId) -> Result<Vec<Event>> {
        let (state, held) = {
            let n = self.node(id)?;
            (n.state, n.held)
        };
        match state {
            NodeState::Paused if Verb::Run.accepts(state, false) => {
                {
                    let node = self.node_mut(id)?;
                    node.held = false;
                    node.restored_held = false;
                }
                let events = vec![
                    self.set_state(id, NodeState::Queued)?,
                    Event::Resumed { id },
                ];
                Ok(events)
            }
            NodeState::Queued if Verb::Run.accepts(state, held) => {
                {
                    let node = self.node_mut(id)?;
                    node.held = false;
                    node.restored_held = false;
                }
                Ok(vec![Event::Resumed { id }])
            }
            _ => Err(Verb::Run.wrong_state(id, state)),
        }
    }

    fn redirect(&mut self, id: NodeId, new_title: impl Into<String>) -> Result<Vec<Event>> {
        let state = self.node(id)?.state;
        if !Verb::Rewrite.accepts(state, false) {
            return Err(Verb::Rewrite.wrong_state(id, state));
        }
        let new_title = new_title.into();
        if new_title.trim().is_empty() {
            return Err(QueueError::Empty);
        }
        if state == NodeState::Queued {
            self.node_mut(id)?.title = new_title.clone();
            return Ok(vec![Event::Redirected {
                id,
                title: new_title,
            }]);
        }
        let n = self.node_mut(id)?;
        n.title = new_title.clone();
        n.steering.push(Steering {
            text: format!("New objective: {new_title}. Re-plan around it, keeping completed work."),
        });
        Ok(vec![Event::Redirected {
            id,
            title: new_title,
        }])
    }

    fn start(&mut self, id: NodeId) -> Result<Vec<Event>> {
        self.expect(id, NodeState::Queued, "queued")?;
        {
            let node = self.node_mut_report_state(id)?;
            node.handover = None;
            node.restored_held = false;
        }
        Ok(vec![self.set_state(id, NodeState::Running)?])
    }

    fn note(&mut self, id: NodeId, act: impl Into<String>) -> Result<Vec<Event>> {
        self.expect(id, NodeState::Running, "running")?;
        let act = act.into();
        if self.node(id)?.activity.as_deref() == Some(act.as_str()) {
            return Ok(vec![]);
        }
        self.node_mut_report(id)?.activity = Some(act);
        Ok(vec![])
    }

    fn notice_at(
        &mut self,
        id: NodeId,
        when: &str,
        round: usize,
        text: impl Into<String>,
        settled_ok: bool,
    ) -> Result<Vec<Event>> {
        if self.node(id)?.is_settled() && !settled_ok {
            return Err(QueueError::Terminal(id));
        }
        let text = text.into();
        let line = match (when.is_empty(), round) {
            (true, 0) => text.clone(),
            (true, _) => format!("round {round}: {text}"),
            (false, 0) => format!("{when} {text}"),
            (false, _) => format!("{when} round {round}: {text}"),
        };
        if self
            .node(id)?
            .notices
            .iter()
            .any(|said| said.ends_with(&text))
        {
            return Ok(vec![]);
        }
        self.node_mut_report_state(id)?.notices.push(line);
        Ok(vec![])
    }

    fn thought(&mut self, id: NodeId, text: impl Into<String>) -> Result<Vec<Event>> {
        self.expect(id, NodeState::Running, "running")?;
        let text = text.into();
        if text.is_empty() {
            return Ok(vec![]);
        }
        let node = self.node_mut_report(id)?;
        match &mut node.reasoning {
            Some(earlier) if !earlier.is_empty() => {
                earlier.push_str("\n\n");
                earlier.push_str(&text);
            }
            Some(earlier) => *earlier = text,
            slot => *slot = Some(text),
        }
        Ok(vec![])
    }

    fn ask(&mut self, id: NodeId, question: impl Into<String>) -> Result<Vec<Event>> {
        self.expect(id, NodeState::Running, "running")?;
        self.node_mut(id)?.question = Some(question.into());
        Ok(vec![self.set_state(id, NodeState::AwaitingInput)?])
    }

    fn answer(&mut self, id: NodeId, text: impl Into<String>) -> Result<Vec<Event>> {
        self.expect(id, NodeState::AwaitingInput, "awaiting-input")?;
        let text = text.into();
        if text.trim().is_empty() {
            return Err(QueueError::Empty);
        }
        self.node_mut(id)?.question = None;
        let mut events = vec![self.set_state(id, NodeState::Running)?];
        events.extend(self.steer(id, text)?);
        Ok(events)
    }

    fn complete(&mut self, id: NodeId, result: impl Into<String>) -> Result<Vec<Event>> {
        self.expect(id, NodeState::Running, "running")?;
        self.node_mut(id)?.result = Some(result.into());
        Ok(vec![self.set_state(id, NodeState::Done)?])
    }

    fn fail(&mut self, id: NodeId, error: impl Into<String>) -> Result<Vec<Event>> {
        self.expect(id, NodeState::Running, "running")?;
        self.node_mut(id)?.error = Some(error.into());
        Ok(vec![self.set_state(id, NodeState::Failed)?])
    }

    fn resume_stopped(&mut self) -> Resumed {
        let mut resumed = Resumed::default();
        let rows: Vec<NodeId> = self
            .visible_ids()
            .into_iter()
            .filter(|id| {
                self.nodes.get(id).is_some_and(|n| {
                    !n.is_settled()
                        && (matches!(n.state, NodeState::Paused | NodeState::AwaitingInput)
                            || (n.state == NodeState::Queued && n.restored_held))
                })
            })
            .collect();
        for row in rows {
            let Ok(node) = self.node(row) else { continue };
            if node.state == NodeState::AwaitingInput {
                resumed.dropped_questions += 1;
            }
            if let Ok(node) = self.node_mut(row) {
                node.held = false;
                node.restored_held = false;
            }
            let _ = self.node_mut(row).map(|n| n.question = None);
            if let Ok(events) = self.set_state(row, NodeState::Queued) {
                resumed.events.push(events);
                resumed.events.push(Event::Resumed { id: row });
                resumed.rows += 1;
            }
        }
        resumed
    }

    fn can_resume_stopped(&self) -> bool {
        self.nodes.values().any(|n| {
            !n.is_settled()
                && (matches!(n.state, NodeState::Paused | NodeState::AwaitingInput)
                    || (n.state == NodeState::Queued && n.restored_held))
        })
    }

    fn retry(&mut self, id: NodeId) -> Result<Vec<Event>> {
        let state = self.node(id)?.state;
        if !matches!(
            state,
            NodeState::Failed | NodeState::Cancelled | NodeState::Done
        ) {
            return Err(Verb::Retry.wrong_state(id, state));
        }
        let n = self.node_mut(id)?;
        n.error = None;
        n.result = None;
        n.held = false;
        n.restored_held = false;
        n.steering.clear();
        n.frame = None;
        n.question = None;
        n.activity = None;
        n.handover = None;
        if n.merge_of.is_some() {
            n.merge_attempts = 0;
        }
        Ok(vec![self.set_state(id, NodeState::Queued)?])
    }

    fn withdraw(&mut self, id: NodeId) -> Result<Vec<Event>> {
        let node = self.node(id)?.clone();
        if !node.is_settled() {
            return Err(Verb::Drop.wrong_state(id, node.state));
        }
        let line = node.line.or(self.default_line);
        let shown = self.visible_ids();
        let at = shown.iter().position(|row| *row == id);
        self.order.retain(|row| *row != id);
        self.nodes.remove(&id);
        if self.focus == Some(id) {
            // Dropping a row keeps the cursor on the same line when that line
            // still has rows: next row first, then the previous one. Only when
            // the line emptied does the cursor move to its header.
            let same_line = |row: NodeId| {
                self.nodes
                    .get(&row)
                    .and_then(|node| node.line.or(self.default_line))
                    == line
            };
            let next = at.and_then(|i| {
                shown
                    .get(i + 1..)
                    .and_then(|after| after.iter().copied().find(|row| same_line(*row)))
            });
            let previous = at.and_then(|i| {
                shown
                    .get(..i)
                    .and_then(|before| before.iter().rev().copied().find(|row| same_line(*row)))
            });
            if let Some(row) = next.or(previous) {
                self.focus = Some(row);
                self.focus_line = None;
            } else if let Some(line) =
                line.filter(|line| self.lines.iter().any(|held| held.id == *line))
            {
                self.focus = None;
                self.focus_line = Some(line);
            } else {
                self.focus = at
                    .and_then(|i| {
                        shown
                            .get(i + 1)
                            .or_else(|| i.checked_sub(1).and_then(|before| shown.get(before)))
                            .copied()
                            .filter(|row| self.nodes.contains_key(row))
                    })
                    .or_else(|| self.order.last().copied());
                self.focus_line = None;
            }
        }
        self.mark_list_changed();
        Ok(vec![Event::Withdrawn { id }])
    }

    fn cancel(&mut self, id: NodeId) -> Result<Vec<Event>> {
        let n = self.node(id)?;
        if n.is_settled() {
            return Err(QueueError::Terminal(id));
        }
        Ok(vec![self.set_state(id, NodeState::Cancelled)?])
    }

    fn focus_on(&mut self, id: NodeId) -> Result<()> {
        self.node(id)?;
        self.focus = Some(id);
        self.focus_line = None;
        self.mark_list_changed();
        Ok(())
    }

    fn focus_line_on(&mut self, line: NodeId) {
        self.focus = None;
        self.focus_line = Some(line);
        self.mark_list_changed();
    }

    /// Seat every workline directly after the baseline it merges into in the
    /// stored list, so the pair is adjacent from the moment the line is
    /// created rather than only on the way to the screen.
    fn seat_worklines(&mut self) {
        let order = self.ordered_lines();
        if order.len() != self.lines.len() {
            return;
        }
        let mut seated = Vec::with_capacity(self.lines.len());
        for id in order {
            let Some(at) = self.lines.iter().position(|line| line.id == id) else {
                return;
            };
            seated.push(self.lines.remove(at));
        }
        self.lines = seated;
    }

    /// The fixed lines in display order: the default line first, then the
    /// rest as they were added, except that a workline stands directly after
    /// the baseline it merges into so the pair reads as one unit. The list is
    /// small, so one ordered vector beats building a rank map on every read.
    fn ordered_lines(&self) -> Vec<NodeId> {
        let default_at = self
            .default_line
            .and_then(|id| self.lines.iter().position(|line| line.id == id));
        let mut ordered = Vec::with_capacity(self.lines.len());
        let mut placed = vec![false; self.lines.len()];
        // Each workline's host is worked out once for the pass: asking per
        // pair resolved the same repository paths again for every line on
        // every frame, and the list layout runs this on each draw.
        let hosts: Vec<Option<NodeId>> = self
            .lines
            .iter()
            .map(|line| self.merge_host_line_for(line))
            .collect();
        let emit = |at: usize, ordered: &mut Vec<NodeId>, placed: &mut Vec<bool>| {
            if placed[at] {
                return;
            }
            placed[at] = true;
            let anchor = self.lines[at].id;
            ordered.push(anchor);
            // Worklines anchored to this baseline follow it in declaration
            // order; a workline whose repository holds no baseline stays in
            // its declared place instead.
            for (other, line) in self.lines.iter().enumerate() {
                if placed[other] || line.is_baseline() {
                    continue;
                }
                if hosts[other] == Some(anchor) {
                    placed[other] = true;
                    ordered.push(line.id);
                }
            }
        };
        if let Some(at) = default_at {
            emit(at, &mut ordered, &mut placed);
        }
        for at in 0..self.lines.len() {
            emit(at, &mut ordered, &mut placed);
        }
        ordered
    }

    /// Whether a line has at least one row running right now.
    fn line_has_running(&self, line: NodeId) -> bool {
        self.nodes.values().any(|node| {
            node.state == NodeState::Running && node.line.or(self.default_line) == Some(line)
        })
    }

    /// Whether a line holds any row at all.
    fn line_has_rows(&self, line: NodeId) -> bool {
        self.nodes
            .keys()
            .any(|id| self.line_of_node(*id) == Some(line))
    }

    /// The default line, when it still exists.
    fn default_line_in(&self) -> Option<NodeId> {
        self.default_line
            .filter(|id| self.lines.iter().any(|line| line.id == *id))
            .or_else(|| self.lines.first().map(|line| line.id))
    }

    /// A filtered view always keeps the root's default line and the line the
    /// cursor is on on screen. Plain `l` no longer narrows the queue to one
    /// line, so this is what makes switching views safe.
    fn is_pinned_line(&self, line: NodeId) -> bool {
        if self.default_line_in() == Some(line) {
            return true;
        }
        self.focus_line == Some(line)
            || self
                .focus
                .and_then(|id| self.line_of_node(id))
                .is_some_and(|focused| focused == line)
    }

    /// Whether `line` is shown under `scope`.
    fn line_shown_in(&self, scope: RowsShown, line: NodeId) -> bool {
        if !self.lines.iter().any(|held| held.id == line) {
            return false;
        }
        match scope {
            RowsShown::All => true,
            _ if self.is_pinned_line(line) => true,
            RowsShown::NonEmpty => self.line_has_rows(line),
            RowsShown::Running => self.line_has_running(line),
        }
    }

    /// The shown line ids, default first and then in declaration order.
    fn shown_lines_in(&self, scope: RowsShown) -> Vec<NodeId> {
        if scope == RowsShown::All {
            return self.ordered_lines();
        }
        // One pass over the rows tells every line whether it qualifies, rather
        // than asking each line to walk the whole tree.
        let ordered = LineOrder::new(self.ordered_lines());
        let mut has_rows = vec![false; ordered.len()];
        let mut running = vec![false; ordered.len()];
        for node in self.nodes.values() {
            let Some(line) = node.line.or(self.default_line) else {
                continue;
            };
            let Some(at) = ordered.position(line) else {
                continue;
            };
            has_rows[at] = true;
            if node.state == NodeState::Running {
                running[at] = true;
            }
        }
        let default = self.default_line_in();
        let focus_line = self.focus_line;
        let focus_owned = self.focus.and_then(|id| self.line_of_node(id));
        ordered
            .into_ids()
            .into_iter()
            .enumerate()
            .filter_map(|(at, line)| {
                let qualifies = match scope {
                    RowsShown::All => true,
                    RowsShown::NonEmpty => has_rows[at],
                    RowsShown::Running => running[at],
                };
                (qualifies
                    || Some(line) == default
                    || Some(line) == focus_line
                    || Some(line) == focus_owned)
                    .then_some(line)
            })
            .collect()
    }

    /// Whether `node` is shown under `scope`.
    fn shows_in(&self, scope: RowsShown, node: &Node) -> bool {
        match scope {
            RowsShown::All => true,
            _ => node
                .line
                .or(self.default_line)
                .is_some_and(|line| self.line_shown_in(scope, line)),
        }
    }

    /// The first displayed row under `scope`, without allocating the list.
    fn first_shown_in(&self, scope: RowsShown) -> Option<NodeId> {
        let shown = LineOrder::new(self.shown_lines_in(scope));
        if shown.len() == 0 {
            return None;
        }
        let mut first: Option<(usize, NodeId)> = None;
        for id in &self.order {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            let Some(line) = node.line.or(self.default_line) else {
                continue;
            };
            let Some(at) = shown.position(line) else {
                continue;
            };
            if first.is_none_or(|(best, _)| at < best) {
                first = Some((at, *id));
            }
        }
        first.map(|(_, id)| id)
    }

    /// `id`'s position in the displayed order under `scope`, including the
    /// line header drawn before each shown line's rows.
    fn position_in(&self, scope: RowsShown, id: NodeId) -> Option<usize> {
        let target = self.nodes.get(&id)?;
        let target_line = target.line.or(self.default_line)?;
        let shown = LineOrder::new(self.shown_lines_in(scope));
        let target_at = shown.position(target_line)?;
        let mut before = 0usize;
        let mut within = 0usize;
        let mut seen = false;
        for row in &self.order {
            let Some(node) = self.nodes.get(row) else {
                continue;
            };
            let Some(line) = node.line.or(self.default_line) else {
                continue;
            };
            if line == target_line {
                if *row == id {
                    seen = true;
                } else if !seen {
                    within += 1;
                }
            } else if shown.position(line).is_some_and(|at| at < target_at) {
                before += 1;
            }
        }
        seen.then_some(before + target_at + 1 + within)
    }

    /// Step the cursor by `delta` through the displayed order without
    /// materialising it. Every shown line contributes its header as one item,
    /// then its rows.
    fn step_shown_in(&self, scope: RowsShown, delta: isize) -> Option<NodeId> {
        let shown = LineOrder::new(self.shown_lines_in(scope));
        if shown.len() == 0 {
            return None;
        }
        let mut counts = vec![0usize; shown.len()];
        let mut current_row = None;
        for id in &self.order {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            let Some(line) = node.line.or(self.default_line) else {
                continue;
            };
            let Some(at) = shown.position(line) else {
                continue;
            };
            if self.focus == Some(*id) {
                current_row = Some((at, counts[at]));
            }
            counts[at] += 1;
        }
        let item_counts: Vec<usize> = counts.iter().map(|count| count + 1).collect();
        let total: usize = item_counts.iter().sum();
        if total == 0 {
            return None;
        }
        let current_pos = if let Some(line) = self.focus_line {
            shown
                .position(line)
                .map(|at| item_counts[..at].iter().sum::<usize>())
        } else {
            current_row.map(|(at, within)| item_counts[..at].iter().sum::<usize>() + 1 + within)
        };
        let position = match current_pos {
            Some(position) => position,
            None if self.focus_line.is_some() => {
                if delta >= 0 {
                    0
                } else {
                    total - 1
                }
            }
            None if delta >= 0 => 0,
            None => total - 1,
        };
        let target_at = (position as i128 + delta as i128).clamp(0, total as i128 - 1) as usize;
        let mut before = 0usize;
        for at in 0..shown.len() {
            if target_at == before {
                return shown.get(at);
            }
            before += 1;
            let count = counts[at];
            if target_at < before + count {
                let want = target_at - before;
                let line = shown.get(at)?;
                let mut seen = 0usize;
                for id in &self.order {
                    let Some(node) = self.nodes.get(id) else {
                        continue;
                    };
                    if node.line.or(self.default_line) == Some(line) {
                        if seen == want {
                            return Some(*id);
                        }
                        seen += 1;
                    }
                }
            }
            before += count;
        }
        None
    }

    /// Every displayed row under `scope`, in display order.
    fn shown_ids_in(&self, scope: RowsShown) -> Vec<NodeId> {
        self.visible_ids_in(scope)
    }

    /// Every row under `scope`, grouped in the order its line is shown.
    fn visible_ids_in(&self, scope: RowsShown) -> Vec<NodeId> {
        self.visible_ids_for_lines(self.shown_lines_in(scope))
    }

    /// Every row, grouped in display line order.
    fn visible_ids(&self) -> Vec<NodeId> {
        self.visible_ids_for_lines(self.ordered_lines())
    }

    /// Group `order` by `lines`, keeping the given line order and the order
    /// rows were placed in.
    fn visible_ids_for_lines(&self, lines: Vec<NodeId>) -> Vec<NodeId> {
        if lines.is_empty() {
            return Vec::new();
        }
        if lines.len() == 1 {
            let line = lines[0];
            return self
                .order
                .iter()
                .copied()
                .filter(|id| {
                    self.nodes
                        .get(id)
                        .is_some_and(|node| node.line.or(self.default_line) == Some(line))
                })
                .collect();
        }
        let lines = LineOrder::new(lines);
        let mut buckets: Vec<Vec<NodeId>> = (0..lines.len()).map(|_| Vec::new()).collect();
        for id in &self.order {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            let Some(line) = node.line.or(self.default_line) else {
                continue;
            };
            if let Some(at) = lines.position(line) {
                buckets[at].push(*id);
            }
        }
        let mut out = Vec::with_capacity(self.order.len());
        for bucket in buckets {
            out.extend(bucket);
        }
        out
    }

    /// Every task's work line, keyed by the name a log stamps it with.
    fn owners(&self) -> HashMap<String, String> {
        let mut owners = HashMap::with_capacity(self.nodes.len());
        for (id, node) in &self.nodes {
            let Some(line) = node.line.or(self.default_line) else {
                continue;
            };
            owners.insert(id.to_string(), line.to_string());
        }
        owners
    }

    /// The rows whose words may go into a request for `id`: its own line up to
    /// and including it, plus — for a row that carries another line's answer —
    /// the same slice on the source row's line, plus — for a row on a line
    /// forked from a row — the same slice on the line it forked from, each
    /// followed at most `CARRY_HOPS` times. The later line reads the earlier
    /// one; the earlier line never sees what was forked from it.
    /// Every row in the dispatch chain `start` belongs to: `start`, its
    /// `opened_after` and `split_from` ancestors, and every row sharing a
    /// dispatch batch with any row reached. A visited set ends the walk, so a
    /// malformed chain can never loop.
    fn chain_rows(&self, start: NodeId) -> HashSet<NodeId> {
        let mut seen = HashSet::new();
        let mut next = vec![start];
        while let Some(id) = next.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            if let Some(previous) = node.opened_after {
                next.push(previous);
            }
            if let Some(parent) = node.split_from {
                next.push(parent);
            }
            if let Some(group) = node.dispatch_group {
                for other in &self.order {
                    if self
                        .nodes
                        .get(other)
                        .is_some_and(|held| held.dispatch_group == Some(group))
                    {
                        next.push(*other);
                    }
                }
            }
        }
        seen
    }

    fn context_tasks(&self, id: NodeId) -> std::collections::HashSet<String> {
        const CARRY_HOPS: usize = 2;
        let mut out = std::collections::HashSet::new();
        let mut seen: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
        let mut next = vec![(id, CARRY_HOPS)];
        // A dispatch continuation reads the dispatched rows whose completion
        // opened it as well as its own origin-line history. The group token
        // names exactly those rows; ordinary rows never take this path. A
        // member comes in alone (`hops` 0): its own row -- request, handover
        // and answer -- and not the history of the line it stood on, which is
        // another conversation the continuation never asked about.
        if let Some(group) = self
            .nodes
            .get(&id)
            .filter(|node| node.dispatch_continuation)
            .and_then(|node| node.dispatch_group)
        {
            for held in &self.order {
                if let Some(node) = self.nodes.get(held)
                    && node.dispatch_group == Some(group)
                    && !node.dispatch_continuation
                {
                    next.push((*held, 0));
                }
            }
        }
        while let Some((row, hops)) = next.pop() {
            if !seen.insert(row) {
                continue;
            }
            if hops == 0 {
                out.insert(row.to_string());
                continue;
            }
            let Some(line) = self.line_of_node(row) else {
                continue;
            };
            // In display order a line's rows keep the order they were placed
            // in, so the slice up to `row` is one pass over `order`.
            for held in &self.order {
                let Some(node) = self.nodes.get(held) else {
                    continue;
                };
                if node.line.or(self.default_line) == Some(line) {
                    out.insert(held.to_string());
                    if *held == row {
                        break;
                    }
                }
            }
            if hops == 0 {
                continue;
            }
            // A carrier row reads the row it carries; a row on a forked line
            // reads the source rows the fork was made with. Both are pointers,
            // so a row on the newer line can arrive at an older line's history
            // without any row being written twice.
            if let Some(source) = self.nodes.get(&row).and_then(|n| n.carried_from) {
                next.push((source, hops - 1));
            }
            if let Some(fork) = self.lines.iter().find(|held| held.id == line) {
                // The snapshot names exactly the rows that had finished when
                // `L` was pressed: a row added above the fork afterwards is
                // not something the fork ever read. The first source is the
                // slice's end; the rest are the rows before it, added whole.
                let sources = fork.fork_sources();
                if let Some(last) = sources.last() {
                    next.push((*last, hops - 1));
                }
                for earlier in sources.iter().rev().skip(1) {
                    out.insert(earlier.to_string());
                }
            }
        }
        out
    }

    fn view(&self) -> Vec<Node> {
        self.visible_ids()
            .into_iter()
            .filter_map(|id| self.nodes.get(&id).cloned())
            .collect()
    }

    fn awaiting_question(&self, declined: &[NodeId]) -> Option<(NodeId, String)> {
        // Walk the displayed order without building `visible_ids`, which runs
        // every frame: the default line first, then the declared line order
        // with each workline beside its baseline.
        let in_line = |line: NodeId| {
            self.order.iter().find_map(|id| {
                let node = self.nodes.get(id)?;
                if node.line.or(self.default_line) != Some(line)
                    || node.state != NodeState::AwaitingInput
                    || declined.contains(id)
                {
                    return None;
                }
                Some((*id, node.question.clone().unwrap_or_default()))
            })
        };
        for line in self.ordered_lines() {
            if let Some(found) = in_line(line) {
                return Some(found);
            }
        }
        None
    }

    fn digest(&self, before: Option<NodeId>) -> String {
        let mut out = Vec::new();
        for id in self.visible_ids() {
            if Some(id) == before {
                break;
            }
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            let line = match node.state {
                NodeState::Done => {
                    let said = node
                        .result
                        .as_deref()
                        .and_then(|r| r.lines().next())
                        .unwrap_or_default()
                        .trim();
                    if said.is_empty() {
                        format!("✓ {}", node.title)
                    } else {
                        format!("✓ {} — {said}", node.title)
                    }
                }
                NodeState::Failed => format!("✗ {}", node.title),
                NodeState::Cancelled => format!("⊘ {}", node.title),
                _ => format!("· {}", node.title),
            };
            out.push(line);
        }
        out.join("\n")
    }

    fn next_queued(&self) -> Option<NodeId> {
        self.order
            .iter()
            .copied()
            .find(|id| self.waiting(*id, &|_| false).is_none())
    }

    fn next_queued_except(&self, busy: &[Option<NodeId>]) -> Option<NodeId> {
        self.next_queued_except_with(|line| busy.contains(&line))
    }

    fn next_queued_except_with(&self, busy: impl Fn(Option<NodeId>) -> bool) -> Option<NodeId> {
        self.order
            .iter()
            .copied()
            .find(|id| self.waiting(*id, &busy).is_none())
    }

    /// Why a row is not runnable now, or `None` when it is. Every reader of the
    /// dispatch criterion comes through here: the scan that hands a row to a
    /// lane and the reason a surface shows the human, so the two cannot
    /// disagree about a row.
    fn wait_reason(&self, id: NodeId, busy: &[Option<NodeId>]) -> Option<WaitReason> {
        self.waiting(id, &|line| busy.contains(&line))
    }

    fn waiting(&self, id: NodeId, busy: &impl Fn(Option<NodeId>) -> bool) -> Option<WaitReason> {
        let Some(node) = self.nodes.get(&id) else {
            return Some(WaitReason::NotQueued);
        };
        if node.state != NodeState::Queued {
            return Some(WaitReason::NotQueued);
        }
        if node.held {
            return Some(WaitReason::Held);
        }
        // A child fanned out from a parent that has not started yet waits for
        // the parent's turn: the split is the parent's answer, so the child
        // must never run before the parent does. A parent that is running,
        // settled or gone lets the child go.
        if let Some(parent) = node.split_from
            && self
                .nodes
                .get(&parent)
                .is_some_and(|p| p.state == NodeState::Queued)
        {
            return Some(WaitReason::ParentQueued(parent));
        }
        // Normally the merge row lives on the default line and the source is
        // another line; wait until that line has no queued or running row.
        // When both are the same line (a test or a one-line queue), its own
        // row must not count.
        if let Some(source) = node.merge_of
            && !self.line_idle_except(source, Some(id))
        {
            return Some(WaitReason::SourceBusy(source));
        }
        if busy(self.line_of_node(id)) {
            return Some(WaitReason::LineBusy);
        }
        None
    }
}
