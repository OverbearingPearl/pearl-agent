//! queue --- the persistent, editable tree of work, and its state machine.
//!
//! The queue is the product. It lives outside the model's context so fold
//! cannot drop a task the human asked for; "don't forget" is a property of this
//! data structure, not a hope pinned on the model. The data is a tree; the view
//! is always a single-focus flat list at the current level, so the human edits
//! a list and drills in and out, never the tree itself.
//!
//! The editing model is two verbs: `place` puts a request on the queue, and
//! `take` lifts an unexecuted node back into a request. An unexecuted node is a
//! loose part -- the human edits the request in hand and places it again in
//! another form or position. `append`, `steer` and `preempt` are sugar over
//! `place`; there is no separate draft type or staging area.
//!
//! `Queue` is a handle, cheap to clone: the surface edits one clone while the
//! runner drains another, and both see one tree. Every method locks for the
//! length of its own call and no longer, so the two never wait on each other
//! for more than the read or write they do.

use std::collections::{HashMap, HashSet};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, MutexGuard};

/// How many changed paths a row keeps for its report. The true count stays in
/// `changed`; the list only feeds "and N more", so a row that touched a whole
/// build tree cannot make every queue snapshot megabytes.
const KEPT_CHANGED_PATHS: usize = 8;

/// How many steering messages a row keeps after they were read. The words go
/// into the conversation at the boundary either way; this is the copy the
/// human reads back, so the tail is enough and the whole night is not.
const KEPT_STEERS: usize = 8;

use pearl_runtime::{LineQueue, Shared};

use serde::de::Deserializer;
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::event::Event;
use crate::id::NodeId;
use crate::node::{
    Form, Frame, MergeRequest, Node, NodeState, Position, Request, Steering, Worktree,
};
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
}

type Result<T> = std::result::Result<T, QueueError>;

/// What one `! resume` did.
///
/// The surface says how many rows will run, so the queue counts them and does
/// not leave the surface to count events: a topic opens for its parts and runs
/// nothing itself, a row a launch both held and paused was two facts about one
/// row, and a row that was already free raises no event at all. Events are not
/// rows, so the number the human reads has to come from here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resumed {
    /// Task rows that are dispatchable now: queued, not held, and not a topic.
    pub rows: usize,
    /// Rows whose question to the human was dropped on the way, because a
    /// question from an earlier process has no loop to answer it.
    pub dropped_questions: usize,
    /// What the queue reported upward.
    pub events: Vec<Event>,
}

/// The task tree. Serialize it to persist the list; deserialize to resume.
///
/// Cloning the queue does not copy the tree: every clone points at the same
/// one, which is what lets the surface and the runner share one queue.
#[derive(Debug, Clone, Default)]
pub struct Queue {
    tree: Shared<Tree>,
    /// Bumped whenever the tree is handed out mutably. The surface reads it to
    /// know its laid-out rows are still the rows the list holds, without
    /// walking every node again on a frame nothing changed.
    revision: Arc<AtomicU64>,
}

/// The tree under its one lock, counting a mutable borrow as an edit.
///
/// The surface wants to know whether anything moved since its last frame, and
/// a list has many small edits spread over many methods. Counting the borrow
/// is the one place they all pass through, so no edit can forget to say it
/// happened.
struct TreeGuard<'a> {
    inner: MutexGuard<'a, Tree>,
    revision: &'a AtomicU64,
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
    }
}

/// The state a queue holds, behind its shared handle.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct Tree {
    nodes: HashMap<NodeId, Node>,
    /// The last serial handed out. A row's place in this tree's order, which
    /// is what makes "the last few priced rows" a sentence instead of a
    /// shuffle through a hash map.
    #[serde(default)]
    serial: u64,
    roots: Vec<NodeId>,
    focus: Option<NodeId>,
    /// Narrow-to-subtree: `None` shows the top level, `Some(id)` shows that
    /// node's children. The view is flat either way.
    scope: Option<NodeId>,
    /// The level the human has said their next words go on, when they have
    /// said it: `u` steps out of the row the cursor is on, which is the one
    /// thing the cursor cannot say by itself. Nothing said is the cursor's
    /// reading, which is what keeps the common case free of a mode.
    #[serde(skip)]
    aim: Aim,
    /// Where the row in the hand was taken from, so a lift can be undone. A
    /// snapshot carries no hand -- a restart opens with nothing lifted -- so
    /// the place is not written to the log either.
    #[serde(skip)]
    restore: Option<Restore>,
    /// Merges topics asked the main line to carry in, in the order asked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    merges: Vec<MergeRequest>,
    /// The last merge id handed out, so a taken request cannot collide with
    /// one queued later.
    #[serde(default)]
    merge_serial: u64,
}

/// The level the human's words land on.
#[derive(Clone, Copy, Debug, Default)]
enum Aim {
    /// Nothing said: the row under the cursor decides.
    #[default]
    Cursor,
    /// Said by a step out: this level, whatever the cursor goes on to do.
    Level(Option<NodeId>),
}

/// Whether a row that lands is the queue's to start or the human's.
///
/// Everything the runner writes lands `Free`: a part of a task it is dividing,
/// a follow-up it was handed. That work is already under way, and a part that
/// waited for a keypress nobody was standing at would park the line it belongs
/// to with nothing on the screen to say why.
///
/// Words a human types land `Held`. They composed a row; a row that costs a
/// round the instant it is written is a row they cannot arrange, and the list
/// is the thing they are arranging. It wears `⋄`, the badge that already means
/// "waits for the human", and `␠` is the word it waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Landing {
    Free,
    Held,
}

/// A place a lifted row can be given back: the side it came from, and how far
/// down that side it stood.
#[derive(Clone, Copy, Debug)]
struct Restore {
    id: NodeId,
    parent: Option<NodeId>,
    index: usize,
    // The form the row had when it was lifted. A lift is a move, and putting
    // it back must put back the row, not a row that kept a topic it was
    // given while it was in the hand: `t`, `A`, `␛` must leave what it found.
    form: crate::node::Form,
}

/// The level in view, borrowed from the tree under its one lock.
///
/// The rows are read in the order the pane draws them, and every fact a row's
/// layout needs -- its depth, whether a place above it is held, how many of a
/// topic's parts have settled -- is answered from the same borrow. Nothing
/// here copies a node, and nothing here may hold the borrow past the call.
pub struct ViewRows<'a> {
    tree: &'a Tree,
    ids: Vec<NodeId>,
}

impl<'a> ViewRows<'a> {
    pub fn len(&self) -> usize {
        self.ids.len()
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

    pub fn scope(&self) -> Option<NodeId> {
        self.tree.scope
    }

    pub fn lifted(&self) -> Option<(NodeId, Option<NodeId>, usize)> {
        self.tree.restore.map(|r| (r.id, r.parent, r.index))
    }

    pub fn position(&self, id: NodeId) -> Option<usize> {
        self.ids.iter().position(|row| *row == id)
    }

    pub fn guarded(&self, id: NodeId) -> bool {
        self.tree.guarded(id)
    }

    pub fn shows(&self, id: NodeId) -> bool {
        self.tree.shows(id)
    }

    /// How far in a row standing on this level stands: the number of topics
    /// over it.
    pub fn depth_of(&self, at: Option<NodeId>) -> usize {
        let mut depth = 0;
        let mut at = at;
        while let Some(parent) = at {
            depth += 1;
            at = self.tree.nodes.get(&parent).and_then(|n| n.parent);
        }
        depth
    }

    /// How many of a topic's parts have settled, without copying the parts.
    pub fn settled_children(&self, node: &Node) -> usize {
        node.children
            .iter()
            .filter(|id| {
                self.tree
                    .nodes
                    .get(id)
                    .map(|n| n.is_settled())
                    .unwrap_or(false)
            })
            .count()
    }
}

impl Queue {
    pub fn new() -> Self {
        Self::default()
    }

    /// The one lock. A panic that poisoned the tree did it after this was
    /// called, so the state is still consistent: recover it rather than
    /// handing every later caller an error they cannot act on.
    fn tree(&self) -> TreeGuard<'_> {
        TreeGuard {
            inner: self.tree.lock(),
            revision: &self.revision,
            wrote: false,
        }
    }

    /// A number that moves whenever the list changes, including its cursor
    /// and its level. A reader that lays rows out once can ask this before
    /// walking the tree at all.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// The tenths of a second the running rows have been at work, folded into
    /// one number. A live row counts up in the reading it prints without any
    /// edit to the tree; the surface folds this beside the revision so a
    /// clock that prints a new tenth redraws its row and an unchanged frame
    /// does not.
    pub fn running_clock(&self) -> u64 {
        let tree = self.tree();
        let mut acc = 0u64;
        for node in tree.nodes.values() {
            if node.state == NodeState::Running {
                acc = acc
                    .wrapping_mul(0x0000_0100_0000_01b3)
                    .wrapping_add(node.worked_ms().div_euclid(100));
            }
        }
        acc
    }

    /// Read the rows of the level in view under the tree's one lock, without
    /// copying the nodes out of it. The surface lays out and draws from this
    /// borrowing view, so a frame that changes nothing clones no node and a
    /// key that scrolls clones no node either.
    pub fn with_view_rows<R>(&self, read: impl FnOnce(ViewRows<'_>) -> R) -> R {
        let guard = self.tree();
        let tree: &Tree = &guard;
        let ids = tree.visible_ids();
        read(ViewRows { tree, ids })
    }

    /// The last `last` settled rows that spent a round, priced or not.
    ///
    /// A row that never wrote a price still has a bill, and the next row has
    /// to pay for work of that shape too. Leaving it out of the calibration
    /// made the price anchor name the last few *priced* rows as if they were
    /// the last rows on the tree, which they are not once a human asks a few
    /// questions in a row.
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
        let mut rows: Vec<(
            u64,
            String,
            Option<&'static str>,
            Option<crate::Plan>,
            pearl_cost::Cost,
        )> = tree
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

    /// A snapshot of one node. A copy, not a borrow: the surface reads it while
    /// the runner may be about to change it.
    pub fn get(&self, id: NodeId) -> Option<Node> {
        self.tree().nodes.get(&id).cloned()
    }

    /// Read a node without copying it.
    ///
    /// `get` hands back a whole node, and a node that has run twenty rounds
    /// carries every bill's note, the answer and the thinking with it. A
    /// window reading the focused row once per frame would copy all of that
    /// to draw the same words, so a reader that only looks asks this instead.
    pub fn with_task<R>(&self, id: NodeId, read: impl FnOnce(Option<&Node>) -> R) -> R {
        read(self.tree().nodes.get(&id))
    }

    /// Read a node together with whether it or a place above it is held,
    /// under one lock.
    ///
    /// A reader already holding the tree through `with_task` cannot ask
    /// `guarded`: that takes the same lock again and the reader waits on
    /// itself forever. Both facts come from the one tree, so they are read
    /// here together.
    pub fn with_task_guarded<R>(
        &self,
        id: NodeId,
        read: impl FnOnce(Option<&Node>, bool) -> R,
    ) -> R {
        let tree = self.tree();
        let guarded = tree.guarded(id);
        read(tree.nodes.get(&id), guarded)
    }

    /// Attach pictures to a row. The whole set is refused when it would
    /// overrun the row's allowance; a half-attached row is worse than a
    /// refused one, because the report would show only part of what the
    /// model was told.
    pub fn attach_images(&self, id: NodeId, add: Vec<pearl_image::ImageRef>) -> Result<()> {
        let mut tree = self.tree();
        let node = tree.nodes.get_mut(&id).ok_or(QueueError::Unknown(id))?;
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
        node.images.extend(add);
        Ok(())
    }

    /// Take one picture off a row. The file stays where it is: a wrong
    /// attachment is a mistake in a row, not in the workspace.
    pub fn detach_image(&self, id: NodeId, label: &str) -> Result<()> {
        let mut tree = self.tree();
        let node = tree.nodes.get_mut(&id).ok_or(QueueError::Unknown(id))?;
        let before = node.images.len();
        node.images.retain(|image| image.label != label);
        (node.images.len() < before)
            .then_some(())
            .ok_or_else(|| QueueError::Unknown(id))
    }

    /// The pictures this row will carry into its next request.
    pub fn images(&self, id: NodeId) -> Vec<pearl_image::ImageRef> {
        self.tree()
            .nodes
            .get(&id)
            .map(|node| node.images.clone())
            .unwrap_or_default()
    }

    /// Which row already carries these bytes, if any. A picture repeated on
    /// another row is worth a word to the human: the same evidence sent twice
    /// is billable twice, and a draft that quietly repeats it hides that from
    /// the person holding the keys. The fingerprint and size are the pair
    /// `ImageRef::matches` uses, so this is the same identity the row keeps.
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

    pub fn scope(&self) -> Option<NodeId> {
        self.tree().scope
    }

    /// The level a typed task would land on: the level of the row under the
    /// cursor, or the level on screen when the cursor is on no row. The surface
    /// asks so that what it says about a key and what the key does are one
    /// answer.
    pub fn place_level(&self) -> Option<NodeId> {
        self.tree().place_level()
    }

    // --- the two editing verbs: place / take -------------------------------

    /// Place a request on the queue. A `Task` form becomes a node at the
    /// position; a `Steering` form annotates its target. This is the primitive
    /// every convenience below delegates to.
    ///
    /// The row lands the queue's: the runner takes it at its next look. That is
    /// right for work somebody else is already carrying -- a follow-up from a
    /// settled row, a part a task is being divided into -- and wrong for the
    /// words a human is arranging, which go through [`Queue::place_held`].
    pub fn place(&self, request: Request, position: Position) -> Result<(NodeId, Vec<Event>)> {
        self.tree().place(request, position)
    }

    /// Place the words a human typed: the row waits for them to say `␠`.
    ///
    /// The surface's door. Composing a list is the one moment the human is not
    /// ready to pay for it, so a typed row stands where they aimed it, wearing
    /// the badge that means "waits for the human", and nothing runs until they
    /// let it go. A topic lands like any other place -- a topic has no round of
    /// its own -- so the parts written inside it wait in turn.
    pub fn place_held(&self, request: Request, position: Position) -> Result<(NodeId, Vec<Event>)> {
        self.tree().place_held(request, position)
    }

    /// The row placed with this external key, if any.
    pub fn find_by_key(&self, key: &str) -> Option<NodeId> {
        let tree = self.tree();
        tree.nodes
            .values()
            .filter(|node| node.key.as_deref() == Some(key))
            .min_by_key(|node| node.serial)
            .map(|node| node.id)
    }

    /// Place a request once per external key. The bool says whether a row was
    /// created; a second placement of the same key returns the existing row
    /// with no events and does nothing.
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
        let (id, events) = tree.place(request, position)?;
        Ok((id, true, events))
    }

    /// Lift a node off the queue, keeping the node whole.
    ///
    /// The hand holds the node, not a request: a topic taken out of the list
    /// keeps its parts, and putting it back puts the whole line of work back.
    /// A lift changes where a row stands and nothing else: a row at work goes
    /// on working while it is in the hand, and one that had stopped is still
    /// stopped when it lands (ADR 80).
    pub fn take(&self, id: NodeId) -> Result<(NodeId, Vec<Event>)> {
        self.tree().take(id)
    }

    /// Put the node in the hand back on the list, keeping its parts.
    pub fn place_node(&self, id: NodeId, position: Position) -> Result<Vec<Event>> {
        self.tree().place_node(id, position)
    }

    /// Rename a node: what `⏎` does to the thing in the hand.
    pub fn retitle(&self, id: NodeId, title: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().retitle(id, title)
    }

    /// Where the row in the hand was taken from: the side, and how far down it
    /// stood. The list draws a placeholder there, so the human sees the hole
    /// their row will go back into.
    pub fn lifted(&self) -> Option<(NodeId, Option<NodeId>, usize)> {
        self.tree().restore.map(|r| (r.id, r.parent, r.index))
    }

    /// Put a lifted node back where it came from. A lift is a move half made,
    /// and a mis-tap must not cost a row: the queue remembers the place it was
    /// taken from, and gives it back.
    pub fn put_back(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().put_back(id)
    }

    // --- conveniences over place -------------------------------------------

    /// Append a new top-level task (follow-up). It enters `Queued`.
    pub fn append(&self, title: impl Into<String>) -> (NodeId, Vec<Event>) {
        self.tree().append(title)
    }

    /// Nest a child task under a parent (its work is a subtree).
    pub fn add_child(
        &self,
        parent: NodeId,
        title: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        self.tree().add_child(parent, title)
    }

    /// Open the row after a row, in the place that row stands in.
    ///
    /// A row that stops because it cannot go on leaves the rest of its work
    /// to a row of its own rather than to a key the human must press: the run
    /// opened it, so it is queued and goes on at once. It lands beside the row
    /// it continues, at the level the human was looking at, and a topic that
    /// had finished opens again because work was put in it.
    pub fn continue_after(
        &self,
        row: NodeId,
        title: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        self.tree().continue_after(row, title)
    }

    /// Add one bill to a task: what the round cost, and what it was doing.
    /// Presentation, like `note`: a task that has already settled still gets
    /// its bill, and a missing id is ignored. A caller that knows only the cost
    /// charges a bare `Cost` and the bill is written without a note. Set the
    /// work a task has already done, by hand: a story reads the row's clock
    /// without waiting for it.
    pub fn set_worked(&self, id: NodeId, worked: std::time::Duration) {
        if let Some(node) = self.tree().nodes.get_mut(&id) {
            node.worked = worked;
        }
    }

    /// Start the clock on the round now in hand. The runner calls this at the
    /// same moment it starts timing the request, so the report's reading and
    /// the bill that lands later answer the same span of the human's wait.
    pub fn round_began(&self, id: NodeId, at: std::time::Instant) {
        if let Some(node) = self.tree().nodes.get_mut(&id) {
            node.round_started = Some(at);
            node.round_first = None;
        }
    }

    /// Mark the first content delta of the round in hand. Only the first one
    /// counts; a later delta leaves the reading where it was.
    pub fn round_first_token(&self, id: NodeId, at: std::time::Instant) {
        if let Some(node) = self.tree().nodes.get_mut(&id) {
            if node.round_first.is_none() {
                node.round_first = Some(at);
            }
        }
    }

    /// Set the clock on the round in hand by hand: a story reads a ticking
    /// report without waiting for the provider. A row that is not running
    /// has no round to time.
    pub fn set_round_worked(&self, id: NodeId, elapsed: std::time::Duration) {
        if let Some(node) = self.tree().nodes.get_mut(&id) {
            if node.state == crate::NodeState::Running {
                node.round_started = Some(
                    std::time::Instant::now()
                        .checked_sub(elapsed)
                        .unwrap_or_else(std::time::Instant::now),
                );
                node.round_first = None;
            }
        }
    }

    /// Set the first-token mark by hand, as a duration after the round clock
    /// started, so a story reads the two-phase line without a network.
    pub fn set_round_first(&self, id: NodeId, after: std::time::Duration) {
        if let Some(node) = self.tree().nodes.get_mut(&id) {
            if let Some(started) = node.round_started {
                node.round_first = Some(started + after);
            }
        }
    }

    /// The snapshot the watcher writes when the list changed: the list as it
    /// stands, with each row's total and the cursor, without the line the work
    /// is saying right now or the paths past what a report names.
    pub fn log_snapshot(&self) -> String {
        let mut tree = (*self.tree()).clone();
        for node in tree.nodes.values_mut() {
            node.activity = None;
            node.changed_paths.truncate(KEPT_CHANGED_PATHS);
        }
        serde_json::to_string(&tree).unwrap_or_default()
    }

    /// Put back what the log recorded for one task: the answer it settled on,
    /// the thinking beside it, and the rounds it was billed for.
    ///
    /// A snapshot carries the list; the work stays where it was written. What
    /// is already on the node is left alone -- an older log's snapshot carries
    /// its own report, and a task the human cancelled has no answer to put
    /// back however many assistant messages it wrote on the way.
    pub fn rehydrate(&self, id: NodeId, report: crate::Report) {
        let mut tree = self.tree();
        let Some(node) = tree.nodes.get_mut(&id) else {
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
            // The row's total is a number the snapshot still carries. Only a
            // row without one is billed from the rounds read back, so a total
            // is never counted twice.
            if node.cost.is_empty() {
                for bill in &node.bills {
                    node.cost.add(bill.cost);
                }
            }
        }
    }

    /// The rounds of a task the caller has not seen yet, in order. A reader
    /// keeping its own count asks for the tail rather than the whole history,
    /// so writing the log does not copy every round on every round.
    pub fn bills_since(&self, id: NodeId, seen: usize) -> Vec<pearl_cost::Bill> {
        self.tree()
            .nodes
            .get(&id)
            .map(|node| node.bills.iter().skip(seen).cloned().collect())
            .unwrap_or_default()
    }

    pub fn charge(&self, id: NodeId, bill: impl Into<pearl_cost::Bill>) {
        let bill = bill.into();
        if let Some(node) = self.tree().nodes.get_mut(&id) {
            node.cost.add(bill.cost);
            node.bills.push(bill);
        }
    }

    /// Say what the round that was just charged did with its tools.
    ///
    /// A round is charged when the model answers and its tools run afterwards,
    /// so the outcome reaches the bill the round already has rather than a new
    /// one: the money and the failure are the same round's, and a reader
    /// asking which round of a row went wrong reads both off one line. A row
    /// with no bill yet is ignored, as a missing id is.
    pub fn mark_round(&self, id: NodeId, outcome: pearl_cost::RoundOutcome) {
        if let Some(node) = self.tree().nodes.get_mut(&id)
            && let Some(bill) = node.bills.last_mut()
        {
            bill.outcome = Some(outcome);
        }
    }

    /// `id`'s own history folded once more.
    ///
    /// A fold happens between rounds, so it has no bill to ride on: the round
    /// that follows it is cheaper than the one before, and the difference is
    /// the whole point of the design. Counted on the row's own ledger, where a
    /// surface can read it and a log can keep it.
    pub fn folded(&self, id: NodeId) {
        if let Some(node) = self.tree().nodes.get_mut(&id) {
            node.cost.folded = node.cost.folded.saturating_add(1);
        }
    }

    /// The endpoint refused `id`'s request for length, and the retry left
    /// `rounds` rounds out of its front.
    ///
    /// The refusal is the only reading of the window that is not a guess, and
    /// the rounds are the words that really went: the log keeps them, the
    /// request does not carry them. Both are counted so a night can be read
    /// back rather than reconstructed from a memory of it seeming to lose
    /// track.
    pub fn window_full(&self, id: NodeId, rounds: usize) {
        if let Some(node) = self.tree().nodes.get_mut(&id) {
            node.cost.window_full = node.cost.window_full.saturating_add(1);
            node.cost.left_out = node.cost.left_out.saturating_add(rounds as u32);
        }
    }

    /// Annotate a running or queued task. The message waits in the steering log
    /// until the next safe boundary; it does not interrupt mid-token.
    pub fn steer(&self, id: NodeId, text: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().steer(id, text)
    }

    /// Drain the pending steering at a boundary. The scheduler calls this when
    /// the loop reaches a safe point; each drained message is an injection.
    pub fn drain_steering(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().drain_steering(id)
    }

    /// Preempt: hold the running task, then place an urgent task at the front.
    /// Sugar over `hold` + `place(Now)`; the paused task resumes when the
    /// urgent one settles.
    pub fn preempt(
        &self,
        id: NodeId,
        urgent_title: impl Into<String>,
        progress: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        self.tree().preempt(id, urgent_title, progress)
    }

    /// Hold a task: stop it without abandoning it. On a running task this saves
    /// the frame and pauses; on a queued task it sets `held` so the scheduler
    /// skips it. Resume reverses either.
    pub fn hold(&self, id: NodeId, progress: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().hold(id, progress)
    }

    /// Resume a stopped task: a paused one goes back in line with its frame;
    /// a held queued one becomes dispatchable again.
    pub fn run(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().run(id)
    }

    /// Whether `verb` would be accepted by the task `id`, for a surface that
    /// writes the key on the row only while it would work. An unknown id takes
    /// nothing, which is the answer a key pressed on an empty list deserves.
    ///
    /// A place is asked a different question. It has no state of its own --
    /// `␠` on it asks its parts, and `c` may take it apart only while none of
    /// them has spoken -- so the tree answers from its parts and not from a
    /// state written on the row.
    pub fn can(&self, id: NodeId, verb: Verb) -> bool {
        let tree = self.tree();
        let Some(n) = tree.nodes.get(&id) else {
            return false;
        };
        if n.form == Form::Topic {
            return match verb {
                Verb::Hold | Verb::Run => false,
                Verb::Take => true,
                Verb::Dissolve => n.state == NodeState::Queued && !tree.parts_started(id),
                _ => verb.accepts_form(n.state, n.held, n.form),
            };
        }
        // A lift is a place change and asks the row nothing: every row on the
        // list can be picked up, whatever it is doing.
        verb.accepts_form(n.state, n.held, n.form)
    }

    /// Whether a row could be made a topic: it stands at the root, is a task,
    /// and is not in flight. `promote` asks this too, so the row that prints
    /// `A topic` and the key that changes the row are one answer and cannot
    /// drift into a promise the queue would refuse (a running row in the hand
    /// used to be offered a key that turned it down).
    pub fn can_promote(&self, id: NodeId) -> bool {
        self.tree().can_promote(id)
    }

    /// Whether `␠` on this place would run its parts: every part is stopped,
    /// or some are stopped and the rest are in flight. The surface reads this
    /// to say the word the key would say.
    pub fn parts_can_run(&self, id: NodeId) -> bool {
        let tree = self.tree();
        tree.nodes.get(&id).is_some_and(|n| n.form == Form::Topic) && tree.parts_can_run(id)
    }

    /// Whether `␠` on this place would pause its parts: at least one is queued
    /// and free to start. A part in flight is not counted, because the key
    /// does not touch it.
    pub fn parts_can_pause(&self, id: NodeId) -> bool {
        let tree = self.tree();
        tree.nodes.get(&id).is_some_and(|n| n.form == Form::Topic) && tree.parts_can_pause(id)
    }

    /// Say the one word `␠` says on a place: run the parts that are stopped,
    /// or pause the parts that are free to start. A place has no state of its
    /// own, so the key asks the work inside it and nothing else.
    pub fn toggle_parts(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().toggle_parts(id)
    }

    /// Whether nothing will pick this row up until the human says so: the row
    /// is held itself, or a place it sits in is. A held topic keeps everything
    /// inside it waiting, so a row there is no more runnable than a held row,
    /// whatever its own flag says -- and the badge has to say so, or the screen
    /// offers a row the runner never takes.
    pub fn guarded(&self, id: NodeId) -> bool {
        self.tree().guarded(id)
    }

    /// Which topic each task sits under now, by id.
    ///
    /// An entry belongs to the task it was spoken for, and the task belongs to
    /// wherever it sits on the list. This is that second half, read by the
    /// view: it is why moving a finished task under another topic moves its
    /// record too, instead of leaving entries in a conversation nobody reads.
    pub fn owners(&self) -> std::collections::HashMap<String, String> {
        self.tree().owners()
    }

    /// The rows whose conversation may go into a request for `id`: those at
    /// or above it in list order, on its own line -- the topic it sits under,
    /// or the shared line when it sits under none.
    ///
    /// The list is edited while the model works, so a row written below the
    /// one in hand is a plan the human has not asked about yet. A row on
    /// another line is another conversation, even when it sits above.
    pub fn context_tasks(&self, id: NodeId) -> std::collections::HashSet<String> {
        self.tree().context_tasks(id)
    }

    /// The topic this node's work belongs to, if any: the nearest ancestor
    /// that is a topic.
    pub fn topic_of(&self, id: NodeId) -> Option<NodeId> {
        let tree = self.tree();
        let mut at = tree.nodes.get(&id).and_then(|n| n.parent);
        while let Some(parent) = at {
            let node = tree.nodes.get(&parent)?;
            if node.form == Form::Topic {
                return Some(parent);
            }
            at = node.parent;
        }
        None
    }

    /// Every task under a topic, as the strings the log and the ledger use.
    pub fn tasks_under(&self, id: NodeId) -> Vec<String> {
        self.tree()
            .descendants(id)
            .into_iter()
            .map(|d| d.to_string())
            .collect()
    }

    /// A new topic at the end of the roots: a topic for a line of work.
    pub fn topic(&self, title: impl Into<String>) -> Result<(NodeId, Vec<Event>)> {
        self.tree().place(Request::topic(title), Position::Root)
    }

    /// Rewrite a live task in place: replace its objective and preserve the
    /// work done. A running task also gets a re-plan at the boundary. Distinct
    /// from steer (additive) and from cancel+append (which throws the progress
    /// away), and it keeps the task where it is instead of moving it through
    /// the hand.
    pub fn redirect(&self, id: NodeId, new_title: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().redirect(id, new_title)
    }

    /// Dispatch a queued task into the running state.
    pub fn start(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().start(id)
    }

    /// Say what the task is doing right now. Only live work has an act; the
    /// note is the newest one, and the report replaces it when the task ends.
    pub fn note(&self, id: NodeId, act: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().note(id, act)
    }

    /// What this row said its work would cost, if it has said yet.
    pub fn plan(&self, id: NodeId) -> Option<crate::Plan> {
        self.get(id).and_then(|n| n.plan)
    }

    /// Record what the row said its work would cost. The estimate is the row's
    /// own words about itself, so it is stored where a snapshot keeps it and a
    /// fold cannot reach it: the report reads it above the bills long after the
    /// first round has left the window.
    pub fn plan_the_row(&self, id: NodeId, plan: crate::Plan) -> Result<()> {
        let mut tree = self.tree();
        let node = tree.node_mut(id)?;
        node.plan = Some(plan);
        Ok(())
    }

    /// Tell the human what the environment did to this task: the sandbox
    /// refused a write, or history was folded into a summary. Unlike the
    /// activity note it outlives the answer, because the answer was shaped by
    /// it. An unknown task is the only refusal: the news is about something
    /// that happened, so no state is wrong to carry it. Add time a round spent
    /// running tools to the bill of the round that asked for them, so one line
    /// reports one round-trip rather than the model alone.
    pub fn add_time(&self, id: NodeId, ms: u64) {
        if let Some(node) = self.tree().nodes.get_mut(&id) {
            if let Some(last) = node.bills.last_mut() {
                last.cost.ms = last.cost.ms.saturating_add(ms);
            }
        }
    }

    /// Record what happened, in the round it happened in. A notice is read as
    /// part of a sequence -- a fold, a refusal, a landing -- and the round is
    /// what places it there; a line without one is a sentence cut out of the
    /// report. `round` counts from one, and zero means the news is not about a
    /// round at all.
    pub fn notice(&self, id: NodeId, round: usize, text: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().notice(id, round, text)
    }

    /// A notice that says when it happened. The clock is the runner's, because
    /// a queue has no clock: it takes the words it is given and puts them where
    /// the report reads them.
    pub fn notice_at(
        &self,
        id: NodeId,
        when: &str,
        round: usize,
        text: impl Into<String>,
    ) -> Result<Vec<Event>> {
        self.tree().notice_at(id, when, round, text)
    }

    /// Record news on a topic even after it settled. A drop refusal or a
    /// merge note is about the place, not a round it ran, and the human must
    /// still read why the topic stayed on the list.
    pub fn notice_topic(
        &self,
        id: NodeId,
        round: usize,
        text: impl Into<String>,
    ) -> Result<Vec<Event>> {
        self.tree().notice_topic(id, round, text)
    }

    /// Keep what the model worked out before answering. Presentation, like a
    /// note: a cancelled node refuses it and the work goes on.
    pub fn thought(&self, id: NodeId, text: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().thought(id, text)
    }

    /// The model asks a question; the task waits for an answer.
    pub fn ask(&self, id: NodeId, question: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().ask(id, question)
    }

    /// Answer the question; the answer is injected as steering and it runs.
    pub fn answer(&self, id: NodeId, text: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().answer(id, text)
    }

    /// Record a result. The task finishes only when every child has settled;
    /// otherwise it stays running, waiting on its subtree.
    pub fn complete(&self, id: NodeId, result: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().complete(id, result)
    }

    /// How many paths in the tree a row's stretch changed, when it was
    /// measured.
    pub fn changed(&self, id: NodeId) -> Option<u32> {
        self.tree().changed(id)
    }

    /// Record what a stretch changed, after it settled: the row says which
    /// paths moved, and the count is how many there were. What its answer
    /// cannot say for it is either.
    pub fn changed_to(&self, id: NodeId, paths: Vec<String>) -> Result<()> {
        self.tree().changed_to(id, paths)
    }

    /// Record how many commits the row's commands left, beside the paths it
    /// moved: a badge that can say "this row committed" needs both facts.
    pub fn commits_to(&self, id: NodeId, commits: Option<u32>) -> Result<()> {
        self.tree().commits_to(id, commits)
    }

    /// The line a settled row leaves for the row after it.
    pub fn handover_of(&self, id: NodeId) -> Option<String> {
        self.tree().handover_of(id)
    }

    /// Every row on this tree that left one, keyed by the name a log stamps an
    /// entry with: the request builder collapses a settled row's entries into
    /// the line it left.
    pub fn handovers(&self) -> std::collections::HashMap<String, String> {
        self.tree().handovers()
    }

    /// Leave the row after this one the line it needs: what was promised, what
    /// was billed, what the tree moved. Written once, when the row settles.
    pub fn leave(&self, id: NodeId, handover: impl Into<String>) -> Result<()> {
        self.tree().leave(id, handover)
    }

    /// End a task in error; it may be retried.
    pub fn fail(&self, id: NodeId, error: impl Into<String>) -> Result<Vec<Event>> {
        self.tree().fail(id, error)
    }

    /// Retry a failed task back to the queue.
    pub fn retry(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().retry(id)
    }

    /// Let every stopped row on the list go on: every row a resume held, a
    /// pause stopped or a question left waiting, wherever it stands -- in any
    /// topic, at any depth. No row is chosen: the key is about the whole list,
    /// because a resume holds every open line and the human wants their work
    /// back, not the tail of one level. What runs after that is still one
    /// round per line of work at a time, which is the runner's rule and not
    /// the key's.
    pub fn resume_stopped(&self) -> Resumed {
        self.tree().resume_stopped()
    }

    /// Whether `!` would let anything run: at least one unsettled row is held,
    /// paused or waiting on a question. The surface asks this so a key that
    /// would free nothing is not on the row.
    pub fn can_resume_stopped(&self) -> bool {
        self.tree().can_resume_stopped()
    }

    /// Cancel a task and, recursively, its unfinished children.
    /// Forget a settled task and everything under it. A finished row is the
    /// human's reading material, but it is not a fact that must stay on the
    /// list for ever: this is the only removal there is, and it refuses a task
    /// that is still alive, so no work is lost by pressing it too early.
    pub fn withdraw(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().withdraw(id)
    }

    pub fn cancel(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().cancel(id)
    }

    /// Take a topic apart: its parts stand where it stood, in their order.
    ///
    /// Only while none of them has run. A round that ran under a topic
    /// belongs to that topic, and moving it afterwards would make the log
    /// say the work was done somewhere it was not.
    pub fn dissolve(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().dissolve(id)
    }

    /// Make a task into a topic for a line of work, keeping its parts.
    ///
    /// Only work that has not started can become one: a task that has asked
    /// the model for words already has entries, and those entries belong to the
    /// conversation they were spoken in -- the shared line.
    pub fn promote(&self, id: NodeId) -> Result<Vec<Event>> {
        self.tree().promote(id)
    }

    // --- the single-focus view ---------------------------------------------

    /// Move the focus cursor to a node.
    pub fn focus_on(&self, id: NodeId) -> Result<()> {
        self.tree().focus_on(id)
    }

    /// Narrow the view to a node's children (drill in).
    pub fn narrow(&self, id: NodeId) -> Result<()> {
        self.tree().narrow(id)
    }

    /// Widen the view one level (drill out).
    pub fn unnarrow(&self) {
        self.tree().unnarrow()
    }

    /// Step the words out of the row the cursor stands on, leaving the view
    /// where it can: a row that holds work means inside it, so the level beside
    /// it is a thing only the human can say.
    pub fn step_out(&self) {
        self.tree().step_out()
    }

    /// The level the human's next words land on, as the screen should say it.
    pub fn level(&self) -> Option<NodeId> {
        self.tree().place_level()
    }

    /// The flat list at the current level: the roots, or the scoped node's
    /// children. This is what the surface renders and the human edits.
    pub fn view(&self) -> Vec<Node> {
        self.tree().view()
    }

    /// The ids of the flat list, without cloning the nodes: a motion or a
    /// focus check needs the order and membership, not every field.
    pub fn view_ids(&self) -> Vec<NodeId> {
        self.tree().view_ids()
    }

    /// How many rows the flat list holds, without building it: a pane that
    /// only divides the screen asks for a count, and a count is not a walk
    /// that copies every node out of the lock.
    pub fn view_len(&self) -> usize {
        self.tree().visible_count()
    }

    /// Move the cursor `delta` rows down the level in view, clamped to its
    /// ends: one motion, one lock, no list copied out of it.
    pub fn focus_step(&mut self, delta: isize) -> Option<NodeId> {
        self.tree().focus_step(delta)
    }

    /// Whether a node is on the level the surface is showing.
    pub fn shows(&self, id: NodeId) -> bool {
        self.tree().shows(id)
    }

    /// The first row on the level in view that is waiting for the human's
    /// answer and has not been declined. One scan under the lock, without
    /// copying the list out of it for the screen to look at.
    pub fn awaiting_question(&self, declined: &[NodeId]) -> Option<(NodeId, String)> {
        self.tree().awaiting_question(declined)
    }

    /// Every node in the tree, in placement order. The dashboard reports on
    /// the whole directory rather than the level in view.
    pub fn all_nodes(&self) -> Vec<Node> {
        let tree = self.tree();
        let mut nodes: Vec<Node> = tree.nodes.values().cloned().collect();
        nodes.sort_by_key(|node| node.serial);
        nodes
    }

    /// Whether any row may change on its own: one the runner is working on,
    /// one waiting for the human's answer, or a queued row the human has not
    /// held. The screen asks this to decide whether a frame can still change
    /// without a key, without copying the whole list out of the lock on every
    /// tick.
    ///
    /// A topic is a place, not a round: the runner is never handed one, so a
    /// fresh topic waiting for its first part is as still as an empty list.
    /// Counting it would keep the light moving over a queue with nothing to
    /// run, and wake the loop every tick for a screen that cannot change.
    pub fn moving(&self) -> bool {
        self.tree().nodes.values().any(|node| match node.state {
            crate::NodeState::Running | crate::NodeState::AwaitingInput => true,
            crate::NodeState::Queued => !node.held && node.form != crate::Form::Topic,
            _ => false,
        })
    }

    /// Whether a row is actually running: the `◉` the surface draws. The
    /// title's flowing light follows this and only this -- a queued row, a
    /// row waiting for the human's answer and a side question are all waiting,
    /// not working, and a light that flows over them says work is going when
    /// nothing is.
    pub fn running(&self) -> bool {
        self.tree()
            .nodes
            .values()
            .any(|node| node.state == crate::NodeState::Running)
    }

    /// How many rows are running and how many are waiting to run, anywhere
    /// on the list. A topic is a place, not work, and a held row is waiting
    /// for the human rather than for the runner, so neither is counted.
    pub fn queue_counts(&self) -> (usize, usize) {
        let tree = self.tree();
        let mut running = 0;
        let mut waiting = 0;
        for node in tree.nodes.values() {
            match node.state {
                NodeState::Running => running += 1,
                NodeState::Queued if node.form != crate::Form::Topic && !node.held => waiting += 1,
                _ => {}
            }
        }
        (running, waiting)
    }

    /// How many rows are actually running anywhere in the tree.
    pub fn running_tasks(&self) -> usize {
        self.tree()
            .nodes
            .values()
            .filter(|node| node.state == NodeState::Running)
            .count()
    }

    /// The next dispatchable queued task at the top level, in order. A held
    /// task is skipped until resumed.
    /// The queue as words, so a log can carry it to a run that has not
    /// started yet. It is the same form `Serialize` writes.
    pub fn snapshot(&self) -> String {
        serde_json::to_string(&*self.tree()).unwrap_or_default()
    }

    /// Put a snapshot back, holding every task that had not settled. A restore
    /// never starts work: the human comes back to the list they left, and says
    /// which row goes on. Returns how many tasks came back.
    pub fn restore(&self, snapshot: &str) -> Option<usize> {
        let mut tree: Tree = serde_json::from_str(snapshot).ok()?;
        // Logs written before the list was bounded carry every path a row
        // touched; trim it here so the next snapshot does not write the
        // megabytes forward again.
        for node in tree.nodes.values_mut() {
            node.changed_paths.truncate(KEPT_CHANGED_PATHS);
        }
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
            // Nothing is running it any more: a row that says "asking the
            // model" on a launch that has asked nothing is the screen lying
            // about who is working. It comes back `Paused`, which is what it
            // is -- a row that had begun and stopped -- so that every row a
            // launch brings back that had begun wears one badge (`¦`) and
            // answers one key (`!`); `⋄` is left for the words the human wrote
            // and has not started.
            if node.state == NodeState::Running {
                node.state = NodeState::Paused;
            }
            node.held = true;
        }
        Some(held)
    }

    /// The list as the model should see it: what is done, with the one line
    /// each task concluded in, and what is still waiting.
    ///
    /// A conversation carries how a task was reached -- the dead ends, the
    /// tool noise. This carries what was reached, which is what a person reads
    /// off the same screen, and it keeps two lines of work from having to share
    /// a conversation to know about each other.
    pub fn digest(&self, before: Option<NodeId>) -> String {
        self.tree().digest(before)
    }

    pub fn next_queued(&self) -> Option<NodeId> {
        self.tree().next_queued()
    }

    /// Bind a topic to the worktree its runner cut for it.
    pub fn bind_worktree(&self, id: NodeId, worktree: Worktree) -> Result<()> {
        self.tree().node_mut(id)?.worktree = Some(Box::new(worktree));
        Ok(())
    }

    /// The worktree bound to a node, if the runner has cut one.
    pub fn worktree_of(&self, id: NodeId) -> Option<Worktree> {
        self.get(id).and_then(|n| n.worktree.map(|w| *w))
    }

    /// Every topic with a bound worktree, so a fresh runner can recover work
    /// a previous process committed but did not get to merge.
    pub fn worktree_topics(&self) -> Vec<(NodeId, Worktree)> {
        let tree = self.tree();
        tree.nodes
            .iter()
            .filter_map(|(id, node)| node.worktree.as_deref().map(|wt| (*id, wt.clone())))
            .collect()
    }

    /// Every topic worktree with the paths its rows changed, so a fresh
    /// surface can name the repositories a restored topic worked in without
    /// running git or copying every node.
    pub fn worktree_changes(&self) -> Vec<(Worktree, Vec<String>)> {
        let tree = self.tree();
        let mut out = Vec::new();
        for node in tree.nodes.values() {
            let Some(wt) = node.worktree.as_deref() else {
                continue;
            };
            let mut paths = Vec::new();
            let mut stack = vec![node.id];
            while let Some(id) = stack.pop() {
                if let Some(current) = tree.nodes.get(&id) {
                    paths.extend(current.changed_paths.iter().cloned());
                    stack.extend(current.children.iter().copied());
                }
            }
            out.push((wt.clone(), paths));
        }
        out
    }

    /// A row opened to resolve a sync conflict: it stands as the sibling just
    /// before the row that met the conflict, so that row waits for it and the
    /// rows already settled above keep the order they had.
    pub fn add_resolve_before(
        &self,
        row: NodeId,
        title: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        self.tree().add_resolve_before(row, title)
    }

    /// A row opened to settle what the row it follows left behind -- a commit
    /// the repository hook refused. It stands as the sibling just after that
    /// row, so it runs next without reading as older than the work that asked
    /// for it.
    pub fn add_resolve_after(
        &self,
        row: NodeId,
        title: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        self.tree().add_resolve_after(row, title)
    }

    /// Queue a merge of a topic's branch into the main line. One pending
    /// request per topic and repository: a newer tip replaces the older one.
    pub fn request_merge(
        &self,
        topic: NodeId,
        branch: impl Into<String>,
        worktree: impl Into<String>,
        commit: Option<String>,
    ) -> MergeRequest {
        self.tree()
            .request_merge(String::new(), topic, branch, worktree, commit, false)
    }

    /// Queue a merge of a topic's branch into a named repository's main line.
    /// A topic that changes several submodules has one request per repository.
    pub fn request_merge_in(
        &self,
        repo: impl Into<String>,
        topic: NodeId,
        branch: impl Into<String>,
        worktree: impl Into<String>,
        commit: Option<String>,
    ) -> MergeRequest {
        self.tree()
            .request_merge(repo.into(), topic, branch, worktree, commit, false)
    }

    /// Remove a topic from the queue after its final merge landed.
    pub fn finish_drop(&self, topic: NodeId) -> Result<()> {
        self.tree().finish_drop(topic)
    }

    /// The final merge failed: the topic stays on the list and can be dropped
    /// again once its merge can land.
    pub fn clear_drop(&self, topic: NodeId) {
        if let Ok(node) = self.tree().node_mut(topic) {
            node.dropping = false;
        }
    }

    /// A row opened at the root to resolve a merge conflict on the main line,
    /// in the main checkout of `repo` -- the repository whose merge conflicted,
    /// which is a submodule's when the merge came from one.
    pub fn add_resolve_root(
        &self,
        repo: impl Into<String>,
        title: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        self.tree().add_resolve_root(repo, title)
    }

    /// The oldest merge still waiting for the main line.
    pub fn next_merge(&self) -> Option<MergeRequest> {
        self.tree().merges.first().cloned()
    }

    /// Take the oldest merger off the queue, so a later request for the same
    /// topic can queue behind the one being carried out.
    pub fn take_merge(&self) -> Option<MergeRequest> {
        let mut tree = self.tree();
        if tree.merges.is_empty() {
            None
        } else {
            Some(tree.merges.remove(0))
        }
    }

    /// Put a merge back at the front of the queue when it could not run.
    pub fn requeue_merge(&self, request: MergeRequest) {
        let mut tree = self.tree();
        if !tree.merges.iter().any(|m| m.id == request.id) {
            tree.merges.insert(0, request);
        }
    }

    /// Whether any merge is waiting on the main line.
    pub fn has_merges(&self) -> bool {
        !self.tree().merges.is_empty()
    }

    /// The line this row runs on. A topic is a line of its own, and every
    /// bare row under the root shares the default line, which is what makes
    /// two loose rows serial without making two topics wait on each other.
    /// `None` is the default line.
    pub fn line_of(&self, id: NodeId) -> Option<NodeId> {
        self.tree().line_of(id)
    }

    /// The next runnable row whose line is not in `busy`. A runner working a
    /// line keeps that line busy until the row settles, so another runner can
    /// take work from a different line while this one is still going.
    pub fn next_queued_except(&self, busy: &[Option<NodeId>]) -> Option<NodeId> {
        self.tree().next_queued_except(busy)
    }
}

/// The runtime's view of the queue for line claims.
impl LineQueue for Queue {
    type Id = NodeId;

    fn next_queued_except(&self, busy: &[Option<NodeId>]) -> Option<NodeId> {
        Queue::next_queued_except(self, busy)
    }

    fn line_of(&self, id: NodeId) -> Option<NodeId> {
        Queue::line_of(self, id)
    }
}

/// The queue as data: a snapshot through the lock, taken at serialization.
impl Serialize for Queue {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        self.tree().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Queue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let mut tree = Tree::deserialize(deserializer)?;
        tree.heal();
        Ok(Self {
            tree: Shared::new(tree),
            revision: Arc::new(AtomicU64::new(0)),
        })
    }
}

impl Tree {
    fn node(&self, id: NodeId) -> Result<&Node> {
        self.nodes.get(&id).ok_or(QueueError::Unknown(id))
    }

    fn node_mut(&mut self, id: NodeId) -> Result<&mut Node> {
        self.nodes.get_mut(&id).ok_or(QueueError::Unknown(id))
    }

    /// Drop what the list cannot answer for: an id in a level with no node
    /// behind it.
    ///
    /// A level and a count are two readings of one list. An id no node answers
    /// to is drawn by nobody and reached by no key, but it is still counted --
    /// a topic reading `7/8` over seven rows, where finishing everything would
    /// never make the count whole. Nothing can reach such an id, so dropping it
    /// loses no work; it only stops the two readings disagreeing.
    ///
    /// A queue written before `dissolve` learned to take its own row out of the
    /// level carries these, so the healing belongs on the way in, at both doors
    /// a queue can come through.
    fn heal(&mut self) {
        let known: HashSet<NodeId> = self.nodes.keys().copied().collect();
        self.roots.retain(|r| known.contains(r));
        for node in self.nodes.values_mut() {
            node.children.retain(|c| known.contains(c));
        }
        if self.focus.is_some_and(|f| !known.contains(&f)) {
            self.focus = self.roots.first().copied();
        }
        if self.scope.is_some_and(|s| !known.contains(&s)) {
            self.scope = None;
        }
    }

    fn expect(&self, id: NodeId, expected: NodeState, label: &'static str) -> Result<()> {
        let n = self.node(id)?;
        if n.state == expected {
            Ok(())
        } else {
            Err(QueueError::WrongState {
                id,
                found: n.state,
                expected: label,
            })
        }
    }

    fn set_state(&mut self, id: NodeId, to: NodeState) -> Result<Event> {
        let n = self.node_mut(id)?;
        let from = n.state;
        // The row's clock runs while the task is at work and stops when it
        // waits or ends, so the number beside a running row and the number
        // beside a finished one are the same reading at two moments.
        if from == NodeState::Running && to != NodeState::Running {
            if let Some(at) = n.started.take() {
                n.worked += at.elapsed();
            }
            // A round that ended is a bill, not a clock. The next round starts
            // its own clock from the runner, which is the only place that
            // knows when the model was asked again.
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

    fn place(&mut self, request: Request, position: Position) -> Result<(NodeId, Vec<Event>)> {
        self.land(request, position, Landing::Free)
    }

    /// Place the words a human typed: the row is theirs to start.
    fn place_held(&mut self, request: Request, position: Position) -> Result<(NodeId, Vec<Event>)> {
        self.land(request, position, Landing::Held)
    }

    fn land(
        &mut self,
        request: Request,
        position: Position,
        landing: Landing,
    ) -> Result<(NodeId, Vec<Event>)> {
        // Nothing typed is not a task. A row with no text costs a model request
        // that has no question in it, and on a resume it is a row nobody can
        // read either. The door a human types into refuses here, so every
        // caller -- the surface, a child, `pearl run` -- refuses with it.
        if request.title.trim().is_empty() {
            return Err(QueueError::Empty);
        }
        let key = request.key.clone();
        match request.form {
            Form::Steering => {
                let target = request.target.ok_or(QueueError::SteeringNeedsTarget)?;
                self.steer(target, request.title)?;
                Ok((target, vec![]))
            }
            Form::Task | Form::Topic => {
                let id = NodeId::new();
                let title = request.title.clone();
                let form = request.form;
                // The level is read before the row is made, because it is the
                // place the row lands in and the place the sentence about it
                // names.
                let level = match position {
                    Position::Into(parent) => {
                        self.node(parent)?;
                        Some(parent)
                    }
                    Position::Root => None,
                    _ => None,
                };
                let level = match position {
                    Position::Into(_) | Position::Root => level,
                    _ => self.place_level(),
                };
                // A task the human typed always waits, whatever level it
                // lands on: the same key costs the same thing at the root, in
                // a line that has stopped, and in a line that is going. What
                // a line looks like at this instant is not something the human
                // can read off the screen before pressing Enter, so it cannot
                // decide whether their words are paid for (ADR 81).
                let waits = landing == Landing::Held && form == Form::Task;
                // A place that receives work while that work will run is open
                // again: a held place, or one that says "done", has no path to
                // the runner. A part that will wait opens nothing -- opening
                // the line under it would start nothing and end its stop.
                if let Some(level) = level {
                    if waits {
                        self.reopen(level)?;
                    } else {
                        self.open_host(level)?;
                    }
                }
                match position {
                    Position::Into(parent) => {
                        let mut node = Node::with_form(id, Some(parent), title.clone(), form);
                        node.parent = Some(parent);
                        node.key = key;
                        node.serial = self.stamped();
                        self.nodes.insert(id, node);
                        self.node_mut(parent)?.children.push(id);
                    }
                    _ => {
                        // A place is a place on the screen, and the screen is
                        // one list: the level the human is aiming at is the
                        // level their words land on. Before this, `a` and `i`
                        // wrote to the roots whatever the screen showed, so a
                        // task typed on a part of a topic drawn at the root
                        // arrived at the root's end, outside the topic whose
                        // rows it was standing among.
                        let focus = self.focus;
                        let mut node = Node::with_form(id, level, title.clone(), form);
                        node.parent = level;
                        node.key = key;
                        node.serial = self.stamped();
                        self.nodes.insert(id, node);
                        let side = self.side(level)?;
                        match position {
                            Position::Now => side.insert(0, id),
                            Position::Last | Position::Root => side.push(id),
                            // After the cursor's row. A cursor that is not a
                            // row of this level -- none at all, or one lifted
                            // out of it -- has no "after" to stand on, and the
                            // end is the one answer that lies least: the row
                            // still lands where the human was looking.
                            _ => {
                                let at = focus
                                    .and_then(|f| side.iter().position(|r| *r == f))
                                    .map(|i| i + 1)
                                    .unwrap_or(side.len());
                                side.insert(at, id);
                            }
                        }
                    }
                }
                if self.focus.is_none() {
                    self.focus = Some(id);
                }
                // A row that waits stands where it landed and the runner
                // passes over it, which is what lets a list be composed before
                // any of it is paid for. A topic is a place, not a round: it
                // has nothing to start, and no badge of its own to hold.
                if waits {
                    self.node_mut(id)?.held = true;
                }
                // The level was said for the words just placed, not for the
                // next ones: the row that landed is where the human is now
                // looking, and it answers for itself.
                self.aim = Aim::Cursor;
                Ok((id, vec![Event::Appended { id, title }]))
            }
        }
    }

    /// A place that receives a row which will wait is open again without
    /// being started: a settled topic holding a row the human has not released
    /// has nothing for the runner to take, and a `Done` badge over a line that
    /// now holds an unrun part would be a lie about the line.
    fn reopen(&mut self, id: NodeId) -> Result<()> {
        let node = self.node_mut(id)?;
        if node.form == Form::Topic && matches!(node.state, NodeState::Done | NodeState::Failed) {
            node.state = NodeState::Queued;
            node.error = None;
        }
        Ok(())
    }

    /// A topic that receives work is open again.
    ///
    /// A resumed run brings every open topic back held, and a part added under
    /// one would otherwise have no path to the runner: a held place keeps
    /// everything inside it waiting, and a place that says "done" is not
    /// looked at at all. So the host opens. It does not start: it is as
    /// finished as its parts are, and the part that woke it is the human's to
    /// start.
    fn open_host(&mut self, id: NodeId) -> Result<()> {
        let host = self.node_mut(id)?;
        if host.held {
            host.held = false;
        }
        if matches!(host.state, NodeState::Done | NodeState::Failed) {
            host.state = NodeState::Queued;
            host.error = None;
        }
        Ok(())
    }

    /// The level a typed task lands on: where the human is aiming.
    ///
    /// One rule for every way into a level. A row that holds work -- a topic,
    /// or a task with steps of its own -- is a place the words can go into:
    /// naming a topic is how a human opens it, and the level beside it is what
    /// `u` says. Any other row means its own level, whether the human stepped
    /// into the topic or is reading a part the list drew at the root; a cursor
    /// on no row -- an empty topic, an empty queue -- falls back to the level
    /// they are looking at, because that is the only place left to mean.
    ///
    /// A step out is the one reading the cursor cannot express: standing on a
    /// topic means inside it, so the level beside it has to be said. `step_out`
    /// says it, and it holds until the cursor moves.
    ///
    /// The surface asks this before it decides whether a new topic has a root
    /// to start on, so the answer it reads and the answer `place` uses are the
    /// same answer.
    fn place_level(&self) -> Option<NodeId> {
        match self.aim {
            Aim::Level(level) => level,
            Aim::Cursor => match self.focus.and_then(|f| self.nodes.get(&f)) {
                Some(node) if node.form == Form::Topic => Some(node.id),
                Some(node) => node.parent,
                None => self.scope,
            },
        }
    }

    /// One level, read: the same rows `side` writes. A reader that only looks
    /// -- the cursor deciding which row is left to stand on -- must not ask for
    /// the writable door and hold it while it thinks.
    fn level(&self, level: Option<NodeId>) -> Result<&[NodeId]> {
        match level {
            Some(parent) => Ok(self.node(parent)?.children.as_slice()),
            None => Ok(&self.roots),
        }
    }

    /// The order of one level: the roots, or a node's children.
    ///
    /// Placing a task means inserting into the list the human sees, and the
    /// list they see is the scope's children when they are inside a topic.
    fn side(&mut self, level: Option<NodeId>) -> Result<&mut Vec<NodeId>> {
        match level {
            Some(parent) => Ok(&mut self.node_mut(parent)?.children),
            None => Ok(&mut self.roots),
        }
    }

    fn take(&mut self, id: NodeId) -> Result<(NodeId, Vec<Event>)> {
        // A lift is a place change, not a state change: any row can be picked
        // up, including one at work, and the row keeps the state it had. A row
        // that is running goes on running -- its entries name the task, not
        // the place it stood in -- and a row that had stopped is still stopped
        // when it lands. Neither the lift nor the landing starts or stops
        // anything, so there is nothing here to refuse (ADR 80).
        let events = Vec::new();
        // The node stays in `nodes`, and keeps its parent: a lifted topic is
        // still the topic of its parts, and putting it back is hanging the
        // whole subtree somewhere.
        // The cursor stays where the row was: the next row on that level takes
        // its place, and the one after the lift is the one the human was
        // reading. Jumping to the first root moved the screen under their
        // hands, so the place they meant to put the row down was no longer
        // the place they were looking at.
        let level = self.nodes.get(&id).and_then(|n| n.parent);
        let was = self
            .side(level)
            .ok()
            .and_then(|side| side.iter().position(|r| *r == id));
        let form = self
            .nodes
            .get(&id)
            .map(|n| n.form)
            .unwrap_or(crate::node::Form::Task);
        self.restore = Some(Restore {
            id,
            parent: level,
            index: was.unwrap_or(0),
            form,
        });
        // The hand reads its own place, not the row it was handed: the next row
        // on the level can be a topic, and a topic means inside it.
        self.aim = Aim::Level(level);
        self.detach(id);
        let side = self.side(level)?;
        let at = was.unwrap_or(0).min(side.len().saturating_sub(1));
        let next = side.get(at).or_else(|| side.last()).copied();
        if self.focus == Some(id) {
            self.focus = next;
        }
        Ok((
            id,
            events
                .into_iter()
                .chain([Event::Withdrawn { id }])
                .collect(),
        ))
    }

    /// Take a node out of the order it sits in, leaving the node itself alone.
    fn detach(&mut self, id: NodeId) {
        self.roots.retain(|r| *r != id);
        let parent = self.nodes.get(&id).and_then(|n| n.parent);
        if let Some(parent) = parent {
            if let Ok(p) = self.node_mut(parent) {
                p.children.retain(|c| *c != id);
            }
        }
        // A lifted node has no place: it is in the hand, not on a level. The
        // stale parent made `A` answer "needs a root task" about a root.
        if let Some(node) = self.nodes.get_mut(&id) {
            node.parent = None;
        }
    }

    /// A node and everything under it, in order.
    fn descendants(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = vec![id];
        let mut at = 0;
        while at < out.len() {
            if let Some(node) = self.nodes.get(&out[at]) {
                out.extend(node.children.iter().copied());
            }
            at += 1;
        }
        out
    }

    /// The tasks a place acts with: every part under it that has not settled,
    /// at any depth, because `␠` on a topic is one word for the work it holds.
    fn parts(&self, id: NodeId) -> Vec<NodeId> {
        self.descendants(id)
            .into_iter()
            .skip(1)
            .filter(|part| {
                self.nodes
                    .get(part)
                    .is_some_and(|n| n.form == Form::Task && !n.is_settled())
            })
            .collect()
    }

    /// A row that is not going to be dispatched until the human says so: a
    /// paused row, or a queued one held where it stands.
    fn is_stopped(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some_and(|n| {
            n.state == NodeState::Paused || (n.state == NodeState::Queued && n.held)
        })
    }

    /// Whether `␠` on this place would start something: a stopped part, or a
    /// part that only waits because the place itself is shut.
    fn parts_can_run(&self, id: NodeId) -> bool {
        let held = self.nodes.get(&id).is_some_and(|n| n.held);
        self.parts(id)
            .iter()
            .any(|part| self.is_stopped(*part) || (held && self.guarded(*part)))
    }

    /// Whether a place above this row is held, so nothing under it runs.
    fn under_held(&self, id: NodeId) -> bool {
        let mut at = self.nodes.get(&id).and_then(|n| n.parent);
        while let Some(id) = at {
            let Some(node) = self.nodes.get(&id) else {
                break;
            };
            if node.held {
                return true;
            }
            at = node.parent;
        }
        false
    }

    /// A row that is held, or sits under a place that is: nothing will pick it
    /// up until the human says so.
    pub fn guarded(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some_and(|n| n.held) || self.under_held(id)
    }

    /// Open every place this row sits in, so the press that starts the row is
    /// one press and not one per level. A topic a launch shut holds everything
    /// inside it, and the row the human picked is the word that lets it go.
    fn open_above(&mut self, id: NodeId) {
        let mut at = self.nodes.get(&id).and_then(|n| n.parent);
        while let Some(above) = at {
            let parent = self.nodes.get(&above).and_then(|n| n.parent);
            if let Some(node) = self.nodes.get_mut(&above) {
                node.held = false;
            }
            at = parent;
        }
    }

    fn parts_can_pause(&self, id: NodeId) -> bool {
        self.parts(id).iter().any(|part| {
            self.nodes
                .get(part)
                .is_some_and(|n| n.state == NodeState::Queued && !n.held)
        })
    }

    /// The one word `␠` says on a place: run every stopped part, or stop every
    /// part that is free to start. Work in flight is not touched either way --
    /// a part the runner is holding is stopped on the part itself, with the
    /// key the human pressed on it.
    fn toggle_parts(&mut self, id: NodeId) -> Result<Vec<Event>> {
        let node = self.node(id)?.clone();
        if node.form != Form::Topic {
            return Err(Verb::Hold.wrong_state(id, node.state));
        }
        // A held place opens first, whatever its parts say: the press on a
        // place that is shut is the word that opens it. Reading
        // `parts_can_pause` here instead turned that press into a second
        // hold, and the row then took two presses to start.
        if node.held || self.parts_can_run(id) {
            self.node_mut(id)?.held = false;
            let mut events = Vec::new();
            for part in self.parts(id) {
                if self.is_stopped(part) {
                    events.extend(self.run(part)?);
                }
            }
            return Ok(events);
        }
        if !self.parts_can_pause(id) {
            return Ok(Vec::new());
        }
        let mut events = Vec::new();
        for part in self.parts(id) {
            if self
                .nodes
                .get(&part)
                .is_some_and(|n| n.state == NodeState::Queued && !n.held)
            {
                self.node_mut(part)?.held = true;
                events.push(Event::Held { id: part });
            }
        }
        self.node_mut(id)?.held = true;
        Ok(events)
    }

    fn place_node(&mut self, id: NodeId, position: Position) -> Result<Vec<Event>> {
        // The move is finished the moment the row lands: the hole it left was
        // only ever a way of seeing where it would go, and a hole that stays
        // after the landing is drawn on top of whatever took the place.
        // What is left in the hand's place is that row's own; the row that
        // just landed has no remembered place to go back to.
        self.restore = self.restore.take().filter(|r| r.id != id);
        let node = self.node(id)?.clone();
        // Where the node goes is the caller's to say: a place is read from the
        // screen by the surface, which knows the cursor the human is on. The
        // queue does not guess from its own focus, because taking a node moves
        // that focus before the node is put back.
        let into = match position {
            Position::Into(parent) => Some(parent),
            _ => None,
        };
        if let Some(parent) = into {
            let host = self.node(parent)?.clone();
            if host.form != Form::Topic {
                return Err(Verb::Join.wrong_state(id, host.state));
            }
            if node.form == Form::Topic {
                // A topic dropped on another is a merge: the parts move in
                // and the empty topic goes. Only work that has not run can
                // change hands, and it is all or nothing -- half a line of work
                // in one conversation and half in another is two records of one
                // intention.
                return self.merge(id, parent);
            }
            if id == parent {
                return Err(Verb::Join.wrong_state(id, node.state));
            }
        }
        self.detach(id);
        match into {
            Some(parent) => {
                self.node(parent)?;
                // The hand put inside a topic joins its parts at the end: the
                // front of a level is what `i` names, and the surface places by
                // the level the cursor's row stands on, so it never needs to
                // name a parent from here.
                self.node_mut(parent)?.children.push(id);
                if let Some(n) = self.nodes.get_mut(&id) {
                    n.parent = Some(parent);
                }
            }
            None => {
                // The level the hand lands on is the one the human is aiming
                // at, which is the level the row was lifted from until they
                // say otherwise with `u`: the lift hands the cursor to the row
                // that took the hole, and that row can be a topic -- read from
                // it alone, a row taken off the root would come back inside a
                // line of work it was never in.
                let level = match position {
                    Position::Root => None,
                    _ => self.place_level(),
                };
                if let Some(n) = self.nodes.get_mut(&id) {
                    n.parent = level;
                }
                let at = match position {
                    Position::Now => 0,
                    Position::Last | Position::Root => usize::MAX,
                    _ => self
                        .focus
                        .and_then(|f| {
                            let side = self.side(level).ok()?;
                            side.iter().position(|r| *r == f)
                        })
                        .map(|i| i + 1)
                        .unwrap_or(usize::MAX),
                };
                let side = self.side(level)?;
                side.insert(at.min(side.len()), id);
            }
        }
        // The level was said for the hand, and the hand is empty: the row that
        // landed answers for itself from here.
        self.aim = Aim::Cursor;
        self.focus = Some(id);
        // A row that settled while it was in the hand settled with no parent to
        // tell: the place it goes back into has to hear it now, or a line whose
        // last part finished in the hand would still say it has work to run.
        let events = vec![Event::Appended {
            id,
            title: node.title,
        }];
        Ok(events.into_iter().chain(self.notify_parent(id)).collect())
    }

    fn retitle(&mut self, id: NodeId, title: impl Into<String>) -> Result<Vec<Event>> {
        let title = title.into();
        if title.trim().is_empty() {
            return Err(QueueError::Empty);
        }
        let changed = self.node_mut(id)?;
        changed.title = title.clone();
        Ok(vec![Event::Appended { id, title }])
    }

    /// The next place in this tree's order.
    fn stamped(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    fn put_back(&mut self, id: NodeId) -> Result<Vec<Event>> {
        let Some(restore) = self.restore.filter(|r| r.id == id) else {
            return Err(QueueError::Unknown(id));
        };
        self.restore = None;
        let node = self.node(id)?;
        let mut node = node.clone();
        node.parent = restore.parent;
        node.form = restore.form;
        self.nodes.insert(id, node);
        match restore.parent {
            Some(parent) => {
                let host = self.node_mut(parent)?;
                let at = restore.index.min(host.children.len());
                host.children.insert(at, id);
            }
            None => {
                let at = restore.index.min(self.roots.len());
                self.roots.insert(at, id);
            }
        }
        self.focus = Some(id);
        // The place it came back to hears what happened while the row was
        // lifted: a part that settled in the hand settled quietly.
        let events = vec![Event::Appended {
            id,
            title: self
                .nodes
                .get(&id)
                .map(|n| n.title.clone())
                .unwrap_or_default(),
        }];
        Ok(events.into_iter().chain(self.notify_parent(id)).collect())
    }

    fn append(&mut self, title: impl Into<String>) -> (NodeId, Vec<Event>) {
        // The convenience is for a title somebody wrote down, so an empty
        // one is a mistake in the caller rather than a thing a human typed:
        // the doors that take a human's words go through `place` and are
        // refused there.
        // Append means the end of the line, not "after whatever has the
        // cursor": the cursor is a place to *look*, and reading a row must not
        // decide where the next one lands. `Root` is the level that says so
        // without reading the cursor at all.
        self.place(Request::task(title), Position::Root)
            .expect("a task has a word")
    }

    fn add_child(
        &mut self,
        parent: NodeId,
        title: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        let state = self.node(parent)?.state;
        // A finished task cannot grow work: its answer is written, and a child
        // added under it would run with nothing waiting for the result.
        if !Verb::Nest.accepts(state, false) {
            return Err(Verb::Nest.wrong_state(parent, state));
        }
        self.place(Request::task(title), Position::Into(parent))
    }

    fn continue_after(
        &mut self,
        row: NodeId,
        title: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        let title = title.into();
        // Nothing typed is not a row, for the same reason a human's door
        // refuses it: a row with no words costs a request with no question.
        if title.trim().is_empty() {
            return Err(QueueError::Empty);
        }
        let parent = self.node(row)?.parent;
        if let Some(parent) = parent {
            self.open_host(parent)?;
        }
        let id = NodeId::new();
        let mut node = Node::with_form(id, parent, title.clone(), Form::Task);
        node.parent = parent;
        // The one row the human did not type: it carries the row it continues,
        // so the list can draw what PEARL opened as quieter than what the human
        // asked for -- the human's own rows are the bright ones.
        node.opened_after = Some(row);
        node.serial = self.stamped();
        self.nodes.insert(id, node);
        // Beside the row it continues, not at the end of the list: a line of
        // work goes on where it stopped, and the row after it is placed where
        // a human pressing `a` on it would have put their own.
        let side = self.side(parent)?;
        let at = side
            .iter()
            .position(|r| *r == row)
            .map(|i| i + 1)
            .unwrap_or(side.len());
        side.insert(at, id);
        Ok((id, vec![Event::Appended { id, title }]))
    }

    fn add_resolve_root(
        &mut self,
        repo: impl Into<String>,
        title: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        let title = title.into();
        if title.trim().is_empty() {
            return Err(QueueError::Empty);
        }
        let repo = repo.into();
        let id = NodeId::new();
        let mut node = Node::with_form(id, None, title.clone(), Form::Task);
        node.resolve = true;
        if !repo.is_empty() {
            node.resolve_repo = Some(repo);
        }
        node.serial = self.stamped();
        self.nodes.insert(id, node);
        self.roots.insert(0, id);
        if self.focus.is_none() {
            self.focus = Some(id);
        }
        Ok((id, vec![Event::Appended { id, title }]))
    }

    fn add_resolve_before(
        &mut self,
        row: NodeId,
        title: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        self.add_resolve_beside(row, title, false)
    }

    fn add_resolve_after(
        &mut self,
        row: NodeId,
        title: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        self.add_resolve_beside(row, title, true)
    }

    /// Open a resolve row beside `row` on the same level: before it when the
    /// row waits for the resolve to finish, after it when the resolve follows
    /// a row that already settled.
    fn add_resolve_beside(
        &mut self,
        row: NodeId,
        title: impl Into<String>,
        after: bool,
    ) -> Result<(NodeId, Vec<Event>)> {
        let title = title.into();
        if title.trim().is_empty() {
            return Err(QueueError::Empty);
        }
        let parent = self.node(row)?.parent;
        if let Some(parent) = parent {
            self.open_host(parent)?;
        }
        let id = NodeId::new();
        let mut node = Node::with_form(id, parent, title.clone(), Form::Task);
        node.resolve = true;
        node.opened_after = Some(row);
        node.serial = self.stamped();
        self.nodes.insert(id, node);
        let side = self.side(parent)?;
        let at = side
            .iter()
            .position(|r| *r == row)
            .map(|i| if after { i + 1 } else { i })
            .unwrap_or(side.len());
        side.insert(at, id);
        Ok((id, vec![Event::Appended { id, title }]))
    }

    fn request_merge(
        &mut self,
        repo: impl Into<String>,
        topic: NodeId,
        branch: impl Into<String>,
        worktree: impl Into<String>,
        commit: Option<String>,
        drop: bool,
    ) -> MergeRequest {
        let repo = repo.into();
        let branch = branch.into();
        let worktree = worktree.into();
        if let Some(existing) = self
            .merges
            .iter_mut()
            .find(|m| m.topic == topic && m.repo == repo)
        {
            existing.branch = branch;
            existing.worktree = worktree;
            existing.commit = commit;
            existing.drop |= drop;
            return existing.clone();
        }
        self.merge_serial += 1;
        let request = MergeRequest {
            id: self.merge_serial,
            topic,
            repo,
            branch,
            worktree,
            commit,
            attempts: 0,
            drop,
        };
        self.merges.push(request.clone());
        request
    }

    fn finish_drop(&mut self, topic: NodeId) -> Result<()> {
        self.merges.retain(|m| m.topic != topic);
        if !self.nodes.contains_key(&topic) {
            return Ok(());
        }
        self.remove_subtree(topic)
    }

    fn steer(&mut self, id: NodeId, text: impl Into<String>) -> Result<Vec<Event>> {
        let state = self.node(id)?.state;
        // A task waiting on an answer can still be steered: the human may want
        // to change what it was asked rather than answer it. A stopped one can
        // be steered too -- the words wait for the boundary that run brings.
        if !Verb::Steer.accepts(state, false) {
            return Err(Verb::Steer.wrong_state(id, state));
        }
        let text = text.into();
        self.node_mut(id)?
            .steering
            .push(Steering { text: text.clone() });
        Ok(vec![])
    }

    fn drain_steering(&mut self, id: NodeId) -> Result<Vec<Event>> {
        self.expect(id, NodeState::Running, "running")?;
        let node = self.node_mut(id)?;
        let drained: Vec<Steering> = std::mem::take(&mut node.steering);
        // The words are read into the conversation here, and the row keeps a
        // copy of its own: the human typed them, and the report has no other
        // way to say which sentence the work in front of them is obeying. A
        // bounded tail, so a row steered fifty times cannot grow a snapshot
        // without end.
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

    fn preempt(
        &mut self,
        id: NodeId,
        urgent_title: impl Into<String>,
        progress: impl Into<String>,
    ) -> Result<(NodeId, Vec<Event>)> {
        self.expect(id, NodeState::Running, "running")?;
        self.node_mut(id)?.frame = Some(Frame {
            progress: progress.into(),
        });
        let mut events = vec![self.set_state(id, NodeState::Paused)?];
        let (urgent, placed) = self.place(Request::task(urgent_title), Position::Now)?;
        events.extend(placed);
        self.focus = Some(urgent);
        events.push(Event::Preempted { paused: id, urgent });
        Ok((urgent, events))
    }

    fn hold(&mut self, id: NodeId, progress: impl Into<String>) -> Result<Vec<Event>> {
        let node = self.node(id)?.clone();
        if node.form == Form::Topic {
            return Err(Verb::Hold.wrong_state(id, node.state));
        }
        let state = node.state;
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
                self.node_mut(id)?.held = true;
                Ok(vec![Event::Held { id }])
            }
            _ => Err(Verb::Hold.wrong_state(id, state)),
        }
    }

    fn run(&mut self, id: NodeId) -> Result<Vec<Event>> {
        let n = self.node(id)?.clone();
        if n.form == Form::Topic {
            return Err(Verb::Run.wrong_state(id, n.state));
        }
        match n.state {
            // Back in line, not back in flight: only the runner dispatches,
            // and a row it was handed as `running` is one it will never look
            // at again. The frame stays, so the report still says where the
            // task was when it stopped.
            NodeState::Paused if Verb::Run.accepts(n.state, false) => {
                // A row that a launch brought back is held as well as paused:
                // nothing runs on a reopened list until the human says so. The
                // press that goes on from a paused row is that word, so the
                // hold comes off with it -- one press, not the release and
                // then the run.
                self.node_mut(id)?.held = false;
                self.open_above(id);
                let events = vec![
                    self.set_state(id, NodeState::Queued)?,
                    Event::Resumed { id },
                ];
                Ok(events)
            }
            NodeState::Queued if Verb::Run.accepts(n.state, n.held) => {
                self.node_mut(id)?.held = false;
                self.open_above(id);
                Ok(vec![Event::Resumed { id }])
            }
            // A row whose own hold is already off still sits inside a place a
            // launch shut, and the press is the human asking for it to run:
            // the place opens with it.
            NodeState::Queued if self.under_held(id) => {
                self.open_above(id);
                Ok(vec![Event::Resumed { id }])
            }
            _ => Err(Verb::Run.wrong_state(id, n.state)),
        }
    }

    fn redirect(&mut self, id: NodeId, new_title: impl Into<String>) -> Result<Vec<Event>> {
        let state = self.node(id)?.state;
        let new_title = new_title.into();
        match state {
            // A task that has not started has no loop to re-plan: the words
            // are the whole objective, and replacing them moves nothing.
            NodeState::Queued => {
                self.node_mut(id)?.title = new_title.clone();
                Ok(vec![Event::Redirected {
                    id,
                    title: new_title,
                }])
            }
            // The new objective is injected as steering so the loop
            // re-plans around it at the next boundary, keeping the frame
            // and the done children.
            NodeState::Running | NodeState::Paused | NodeState::AwaitingInput => {
                let n = self.node_mut(id)?;
                n.title = new_title.clone();
                n.steering.push(Steering {
                    text: format!(
                        "New objective: {new_title}. Re-plan around it, keeping completed work."
                    ),
                });
                Ok(vec![Event::Redirected {
                    id,
                    title: new_title,
                }])
            }
            _ => Err(Verb::Rewrite.wrong_state(id, state)),
        }
    }

    fn start(&mut self, id: NodeId) -> Result<Vec<Event>> {
        self.expect(id, NodeState::Queued, "queued")?;
        // The line a row left was for the row after it; a row that runs again
        // is not read through it, and its answer this time is its own.
        self.node_mut(id)?.handover = None;
        Ok(vec![self.set_state(id, NodeState::Running)?])
    }

    fn note(&mut self, id: NodeId, act: impl Into<String>) -> Result<Vec<Event>> {
        self.expect(id, NodeState::Running, "running")?;
        self.node_mut(id)?.activity = Some(act.into());
        Ok(vec![])
    }

    fn notice(&mut self, id: NodeId, round: usize, text: impl Into<String>) -> Result<Vec<Event>> {
        self.notice_at(id, "", round, text)
    }

    fn notice_at(
        &mut self,
        id: NodeId,
        when: &str,
        round: usize,
        text: impl Into<String>,
    ) -> Result<Vec<Event>> {
        // A task that has already settled cannot learn anything new, and a line
        // under a finished answer would be a change to a record the human has
        // read. Everything else carries the news.
        if self.node(id)?.is_settled() {
            return Err(QueueError::Terminal(id));
        }
        // The round is part of the line, not of the drawing: the report prints
        // the string it was given, and the log a human greps has to say when
        // the thing happened too. The clock leads because a list of news is
        // read against the wall the human remembers, and the round is the
        // coordinate the line is about. A notice from before either was known
        // is still read as it was written.
        let text = text.into();
        let line = match (when.is_empty(), round) {
            (true, 0) => text.clone(),
            (true, _) => format!("round {round}: {text}"),
            (false, 0) => format!("{when} {text}"),
            (false, _) => format!("{when} round {round}: {text}"),
        };
        // The same news twice is one line. A loop that says "the tree has not
        // changed" every round for twenty rounds has said it once, and a
        // report that repeats it twenty times is a wall a human scrolls past
        // to find the line that mattered.
        if self
            .node(id)?
            .notices
            .iter()
            .any(|said| said.ends_with(&text))
        {
            return Ok(vec![]);
        }
        self.node_mut(id)?.notices.push(line);
        Ok(vec![])
    }

    fn notice_topic(
        &mut self,
        id: NodeId,
        round: usize,
        text: impl Into<String>,
    ) -> Result<Vec<Event>> {
        let text = text.into();
        let line = if round == 0 {
            text.clone()
        } else {
            format!("round {round}: {text}")
        };
        if self
            .node(id)?
            .notices
            .iter()
            .any(|said| said.ends_with(&text))
        {
            return Ok(vec![]);
        }
        self.node_mut(id)?.notices.push(line);
        Ok(vec![])
    }

    fn thought(&mut self, id: NodeId, text: impl Into<String>) -> Result<Vec<Event>> {
        self.expect(id, NodeState::Running, "running")?;
        self.node_mut(id)?.reasoning = Some(text.into());
        Ok(vec![])
    }

    fn ask(&mut self, id: NodeId, question: impl Into<String>) -> Result<Vec<Event>> {
        self.expect(id, NodeState::Running, "running")?;
        self.node_mut(id)?.question = Some(question.into());
        Ok(vec![self.set_state(id, NodeState::AwaitingInput)?])
    }

    fn answer(&mut self, id: NodeId, text: impl Into<String>) -> Result<Vec<Event>> {
        self.expect(id, NodeState::AwaitingInput, "awaiting-input")?;
        self.node_mut(id)?.question = None;
        let mut events = vec![self.set_state(id, NodeState::Running)?];
        events.extend(self.steer(id, text)?);
        Ok(events)
    }

    fn changed(&self, id: NodeId) -> Option<u32> {
        self.node(id).ok().and_then(|n| n.changed)
    }

    fn changed_to(&mut self, id: NodeId, paths: Vec<String>) -> Result<()> {
        let node = self.node_mut(id)?;
        node.changed = Some(paths.len() as u32);
        let mut kept = paths;
        kept.truncate(KEPT_CHANGED_PATHS);
        node.changed_paths = kept;
        Ok(())
    }

    fn commits_to(&mut self, id: NodeId, commits: Option<u32>) -> Result<()> {
        self.node_mut(id)?.commits = commits;
        Ok(())
    }

    fn handover_of(&self, id: NodeId) -> Option<String> {
        self.node(id).ok().and_then(|n| n.handover.clone())
    }

    fn handovers(&self) -> std::collections::HashMap<String, String> {
        self.nodes
            .iter()
            .filter_map(|(id, node)| {
                node.handover
                    .as_ref()
                    .map(|said| (id.to_string(), said.clone()))
            })
            .collect()
    }

    fn leave(&mut self, id: NodeId, handover: impl Into<String>) -> Result<()> {
        self.node_mut(id)?.handover = Some(handover.into());
        Ok(())
    }

    fn complete(&mut self, id: NodeId, result: impl Into<String>) -> Result<Vec<Event>> {
        self.expect(id, NodeState::Running, "running")?;
        self.node_mut(id)?.result = Some(result.into());
        // A paused child is out of the parent's hands, not still in them:
        // see `children_out_of_hand`. A topic keeps the stricter rule, so a
        // line of work does not go Done while one of its parts waits.
        let settled = self.node(id)?.children_out_of_hand(&self.nodes);
        if settled {
            let mut events = vec![self.set_state(id, NodeState::Done)?];
            events.extend(self.notify_parent(id));
            Ok(events)
        } else {
            Ok(vec![])
        }
    }

    fn fail(&mut self, id: NodeId, error: impl Into<String>) -> Result<Vec<Event>> {
        self.expect(id, NodeState::Running, "running")?;
        self.node_mut(id)?.error = Some(error.into());
        let mut events = vec![self.set_state(id, NodeState::Failed)?];
        events.extend(self.notify_parent(id));
        Ok(events)
    }

    /// Every stopped row on the list goes on: no row is chosen and no level
    /// bounds the key. A resumed list holds every open line, and a list with
    /// two topics waiting has two places to start -- one key for both.
    /// Nothing here starts a round; that is the runner's job, and it still
    /// runs one line of work at a time.
    fn resume_stopped(&mut self) -> Resumed {
        let mut resumed = Resumed::default();
        let mut rows = Vec::new();
        for root in self.roots.clone() {
            self.collect_resumables(root, &mut rows);
        }
        // A paused or waiting row inside a held place cannot run until the
        // place opens: clear the held flags on the ancestors of every row we
        // are about to resume, and leave the held rows that have not started
        // alone. A `⋄` row is the human's unstarted work and is never started
        // by this key.
        let mut opened = std::collections::HashSet::new();
        for row in &rows {
            let mut at = self.nodes.get(row).and_then(|n| n.parent);
            while let Some(id) = at {
                if !opened.insert(id) {
                    break;
                }
                if let Some(node) = self.nodes.get_mut(&id) {
                    node.held = false;
                }
                at = self.nodes.get(&id).and_then(|n| n.parent);
            }
        }
        for row in rows {
            let Ok(before) = self.node(row) else { continue };
            if before.state == NodeState::AwaitingInput {
                // The question went with the earlier process: there is no loop
                // on this side waiting for the answer. Counted so the surface
                // can say so instead of dropping a question in silence.
                resumed.dropped_questions += 1;
            }
            if let Ok(events) = self.release(row) {
                resumed.events.extend(events);
            }
            // A row runs when it is a task, queued and free. A topic opens for
            // its parts and runs nothing itself, which is why the count is
            // read off the nodes and never off the events.
            if let Ok(after) = self.node(row) {
                if after.form != Form::Topic && after.state == NodeState::Queued && !after.held {
                    resumed.rows += 1;
                }
            }
        }
        resumed
    }

    fn can_resume_stopped(&mut self) -> bool {
        self.nodes.values().any(|n| {
            !n.is_settled() && matches!(n.state, NodeState::Paused | NodeState::AwaitingInput)
        })
    }

    /// Every row `! resume` would resume, in the order the list reads: a row
    /// that was paused or left waiting on a question. A queued held row -- the
    /// `⋄` badge -- has not begun and is not this key's work.
    fn collect_resumables(&self, id: NodeId, into: &mut Vec<NodeId>) {
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        if !node.is_settled() && matches!(node.state, NodeState::Paused | NodeState::AwaitingInput)
        {
            into.push(id);
        }
        for child in &node.children {
            self.collect_resumables(*child, into);
        }
    }

    /// Make a row dispatchable without moving it or spending a round. A
    /// question from an earlier process has no loop on this side of the
    /// resume; the row goes back into line carrying what the human said.
    fn release(&mut self, id: NodeId) -> Result<Vec<Event>> {
        let node = self.node(id)?.clone();
        let mut events = Vec::new();
        let was_held = node.held;
        if was_held {
            self.node_mut(id)?.held = false;
        }
        // One row, one resume: a row a launch both held and paused was two
        // facts about the same row, and reporting two `Resumed` for it made
        // every reader that counts events count the row twice.
        let mut resumed = was_held;
        match node.state {
            NodeState::Paused => {
                events.push(self.set_state(id, NodeState::Queued)?);
                resumed = true;
            }
            NodeState::AwaitingInput => {
                self.node_mut(id)?.question = None;
                events.push(self.set_state(id, NodeState::Queued)?);
                resumed = true;
            }
            _ => {}
        }
        if resumed {
            events.push(Event::Resumed { id });
        }
        Ok(events)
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
        Ok(vec![self.set_state(id, NodeState::Queued)?])
    }

    /// The one answer to "can this row become a topic?": it stands at the
    /// root, is a task, and is not in flight. Both the surface's key row and
    /// `promote` ask this, so a row that says `A topic` is a row the key takes.
    fn can_promote(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some_and(|n| {
            n.parent.is_none()
                && n.form == Form::Task
                && !matches!(n.state, NodeState::Running | NodeState::AwaitingInput)
        })
    }

    fn promote(&mut self, id: NodeId) -> Result<Vec<Event>> {
        let node = self.node(id)?.clone();
        // The two refusals stay distinct for the human: a part has to be
        // lifted out first, while a row in flight has to settle before it can
        // become a place.
        if !self.can_promote(id) {
            if node.parent.is_some() {
                return Err(QueueError::WrongState {
                    id,
                    found: node.state,
                    expected: "a root task",
                });
            }
            return Err(Verb::Join.wrong_state(id, node.state));
        }
        let node = self.node_mut(id)?;
        node.form = Form::Topic;
        Ok(vec![Event::Appended {
            id,
            title: node.title.clone(),
        }])
    }

    /// Move every part of one topic into another, then let the empty one go.
    fn merge(&mut self, from: NodeId, into: NodeId) -> Result<Vec<Event>> {
        if from == into {
            return Err(Verb::Join.wrong_state(from, NodeState::Queued));
        }
        let parts = self.node(from)?.children.clone();
        let ran = self
            .descendants(from)
            .into_iter()
            .filter(|d| *d != from)
            .filter_map(|d| self.nodes.get(&d))
            .any(|n| n.state != NodeState::Queued || !n.bills.is_empty());
        if ran {
            let state = self.node(from)?.state;
            return Err(Verb::Join.wrong_state(from, state));
        }
        for part in &parts {
            if let Some(n) = self.nodes.get_mut(part) {
                n.parent = Some(into);
            }
        }
        if let Some(host) = self.nodes.get_mut(&into) {
            host.children.extend(parts);
        }
        self.detach(from);
        self.nodes.remove(&from);
        self.roots.retain(|r| *r != from);
        if self.focus == Some(from) {
            self.focus = Some(into);
        }
        Ok(vec![Event::Withdrawn { id: from }])
    }

    /// Whether anything inside this place has begun: a part that settled, is
    /// working, or was given up.
    /// A topic's own state stays `Queued` while the work inside it moves, so
    /// this is the fact its state cannot carry. Two readers want it -- the
    /// refusal that will not take apart a topic whose messages already belong
    /// to it, and the table that offers its keys -- and they read it here so
    /// that they cannot come to different answers about the same line.
    fn parts_started(&self, id: NodeId) -> bool {
        self.nodes
            .get(&id)
            .map(|n| {
                n.children
                    .iter()
                    .filter_map(|c| self.nodes.get(c))
                    .any(|c| c.is_settled() || !c.bills.is_empty() || c.state != NodeState::Queued)
            })
            .unwrap_or(false)
    }

    fn dissolve(&mut self, id: NodeId) -> Result<Vec<Event>> {
        let node = self.node(id)?.clone();
        if node.form != Form::Topic {
            return Err(Verb::Dissolve.wrong_state(id, node.state));
        }
        if self.parts_started(id) || node.state != NodeState::Queued {
            // Refused with the state the work inside is in, so the sentence
            // says why: a topic whose parts have spoken is not `Queued` news,
            // it is a line already under way.
            let found = if self.parts_started(id) {
                NodeState::Running
            } else {
                node.state
            };
            return Err(Verb::Dissolve.wrong_state(id, found));
        }
        if self.scope == Some(id) {
            self.scope = node.parent;
        }
        // The parts take the topic's place, in their own order.
        let at = {
            let side = self.side(node.parent)?;
            side.iter().position(|r| *r == id).unwrap_or(side.len())
        };
        let parts = node.children.clone();
        for (offset, part) in parts.iter().enumerate() {
            if let Some(n) = self.nodes.get_mut(part) {
                n.parent = node.parent;
            }
            let side = self.side(node.parent)?;
            let at = at.min(side.len());
            side.insert(at + offset.min(side.len()), *part);
        }
        // The topic's own row leaves the level with the node. Without this the
        // level kept an id nothing answered to: no row could draw it and no key
        // could reach it, and every topic above it counted it -- a topic read
        // `7/8` with seven rows on the screen, and seven finished rows never
        // added up to the whole.
        self.detach(id);
        self.nodes.remove(&id);
        // The cursor stood on the row that is gone; it belongs on the row that
        // took its place -- the first part, where the topic stood -- and the
        // hand's hole moved with the parts, so a row lifted out of this topic
        // goes back onto the level the topic was on.
        if self.focus.is_some_and(|f| !self.nodes.contains_key(&f)) {
            self.focus = self.cursor_after(node.parent, at);
        }
        self.rehome_places(id, node.parent, at);
        Ok(vec![Event::Withdrawn { id }])
    }

    /// Where a remembered place goes when the row that held it is gone.
    ///
    /// A place is a level and an index, and the level can go: dissolve takes a
    /// topic apart under it, drop takes the whole topic away. The hand's hole
    /// is such a place: it belongs where the row that went stood, in its own
    /// order among the rows that took its place -- not inside a node nothing
    /// answers to, which is an ␛ that fails. A place whose own row went with
    /// it is forgotten: the key must not be offered for a row nobody can see.
    fn rehome_places(&mut self, gone: NodeId, level: Option<NodeId>, at: usize) {
        for slot in [&mut self.restore] {
            let had = slot.take();
            *slot = match had {
                Some(r) if r.id == gone || !self.nodes.contains_key(&r.id) => None,
                Some(r) if r.parent == Some(gone) => Some(Restore {
                    parent: level,
                    index: at + r.index,
                    ..r
                }),
                other => other,
            };
        }
    }

    /// Where the cursor stands once the row it was standing on is gone: the row
    /// that took its place on the same level, else that level's last row, else
    /// the parent row when the parent is a row of the level on screen -- and
    /// nothing at all when the level on screen has no rows left, because then
    /// there is nothing to stand on.
    ///
    /// A near miss here is not cosmetic: dropping a row inside a topic used
    /// to send the cursor to the topic's own id, which the list does not draw
    /// while the human is inside it, so the next key acted on a row that was
    /// not on the screen.
    fn cursor_after(&self, level: Option<NodeId>, at: usize) -> Option<NodeId> {
        let took_its_place = self
            .level(level)
            .ok()
            .and_then(|side| side.get(at).or_else(|| side.last()).copied());
        took_its_place.or(match self.scope {
            scope if scope == level => None,
            _ => level,
        })
    }

    fn withdraw(&mut self, id: NodeId) -> Result<Vec<Event>> {
        let node = self.node(id)?.clone();
        if !node.is_settled() {
            return Err(Verb::Drop.wrong_state(id, node.state));
        }
        // A topic with a worktree may still have work on its branch. Dropping
        // it is a final check: the topic stays on the list, marked as dropping,
        // and queues one last merge into the user's current branch. The runner
        // removes it only when that merge succeeds.
        if node.form == Form::Topic {
            if let Some(wt) = node.worktree.as_ref() {
                if node.dropping {
                    return Ok(vec![]);
                }
                self.request_merge(
                    wt.repo.clone(),
                    id,
                    wt.branch.clone(),
                    wt.path.clone(),
                    None,
                    true,
                );
                self.node_mut(id)?.dropping = true;
                return Ok(vec![]);
            }
        }
        self.remove_subtree(id)?;
        Ok(vec![])
    }

    /// Take a settled row and everything inside it off the list. The caller
    /// has already decided that nothing is owed for the row: a task's own
    /// state, or a topic's final merge.
    fn remove_subtree(&mut self, id: NodeId) -> Result<()> {
        let node = self.node(id)?.clone();
        // Where the row stood, read before it goes: the row that takes its
        // place is what the cursor should be looking at afterwards, and a row
        // lifted out of this one needs somewhere to go back to.
        let at = self
            .level(node.parent)
            .ok()
            .and_then(|side| side.iter().position(|r| *r == id));
        if let Some(parent) = node.parent.and_then(|p| self.nodes.get_mut(&p)) {
            parent.children.retain(|c| *c != id);
        } else {
            self.roots.retain(|r| *r != id);
        }
        let mut doomed = vec![id];
        while let Some(next) = doomed.pop() {
            if let Some(held) = self.nodes.remove(&next) {
                doomed.extend(held.children);
            }
        }
        // One row taken is one row fewer on the level it stood on, and the
        // count above it is the level's own list -- so the topic it was a part
        // of reads one part fewer the moment this returns. Two places can still
        // be pointing into what just went: the level on screen, when the
        // dropped row held the one the human had stepped into, and the
        // cursor, when the row under it is the one that went.
        if self.scope.is_some_and(|s| !self.nodes.contains_key(&s)) {
            self.scope = node.parent;
        }
        if self.focus.is_some_and(|f| !self.nodes.contains_key(&f)) {
            self.focus = self.cursor_after(node.parent, at.unwrap_or(0));
        }
        self.rehome_places(id, node.parent, at.unwrap_or(0));
        Ok(())
    }

    fn cancel(&mut self, id: NodeId) -> Result<Vec<Event>> {
        let n = self.node(id)?;
        if n.is_settled() {
            return Err(QueueError::Terminal(id));
        }
        let children = n.children.clone();
        let mut events = vec![self.set_state(id, NodeState::Cancelled)?];
        for c in children {
            if let Ok(mut more) = self.cancel(c) {
                events.append(&mut more);
            }
        }
        events.extend(self.notify_parent(id));
        Ok(events)
    }

    /// When a child settles, let the parent finish if it was waiting on it.
    fn notify_parent(&mut self, child: NodeId) -> Vec<Event> {
        let Some(parent) = self.nodes.get(&child).and_then(|n| n.parent) else {
            return vec![];
        };
        let mut events = vec![Event::ChildSettled { parent, child }];
        let waiting = self
            .node(parent)
            .map(|n| {
                let parts_done = n.children_settled(&self.nodes);
                // A topic is a place, not a task: when its last part settles it
                // is done, and no request of its own was ever made for it.
                if n.form == Form::Topic {
                    return parts_done && !n.is_settled();
                }
                n.state == NodeState::Running && n.result.is_some() && parts_done
            })
            .unwrap_or(false);
        if waiting {
            if let Ok(ev) = self.set_state(parent, NodeState::Done) {
                events.push(ev);
            }
            events.extend(self.notify_parent(parent));
        }
        events
    }

    fn focus_on(&mut self, id: NodeId) -> Result<()> {
        self.node(id)?;
        self.focus = Some(id);
        // Pointing somewhere else is aiming somewhere else: a level said for
        // the row the human left behind is not a level they still mean.
        self.aim = Aim::Cursor;
        Ok(())
    }

    /// Step the words out of the row the cursor stands on.
    ///
    /// Two moves, because a narrowed level is the view's and the words' at
    /// once: leaving the view is how the row stepped out of is drawn at all,
    /// and moving the words out is what the key means. The level the words
    /// leave is read before the view changes -- after it, the row under the
    /// cursor is the one they just stepped out of, and the level it stands on
    /// is the one they were leaving.
    fn step_out(&mut self) {
        let level = self.place_level();
        let out = level.and_then(|l| self.nodes.get(&l).and_then(|n| n.parent));
        if self.scope.is_some() {
            self.unnarrow();
        }
        self.aim = Aim::Level(out);
    }

    fn narrow(&mut self, id: NodeId) -> Result<()> {
        self.node(id)?;
        self.scope = Some(id);
        self.focus = self.node(id)?.children.first().copied();
        // The view is the level now, so a level said before it is stale: the
        // words go where the human just walked.
        self.aim = Aim::Cursor;
        Ok(())
    }

    fn unnarrow(&mut self) {
        let left = self.scope;
        self.scope = match self.scope {
            Some(id) => self.nodes.get(&id).and_then(|n| n.parent),
            None => None,
        };
        self.aim = Aim::Cursor;
        // The row the human stepped out of is a row of the level they stepped
        // out onto, so it is where the cursor belongs when it is standing
        // nowhere. Stepping into a topic with nothing in it left the cursor on
        // no row at all -- there was no part to stand on -- and stepping back
        // out kept it that way: the level was drawn, no row was lit, and every
        // key answered "nothing is focused". A focus inside the topic was a
        // row already, and the level above draws it stepped in, so it stays
        // where the human put it.
        let stands = self
            .focus
            .is_some_and(|f| self.view().iter().any(|n| n.id == f));
        if !stands {
            self.focus = left.filter(|id| self.nodes.contains_key(id));
        }
    }

    /// Which topic each task sits under, by id: the nearest ancestor that is
    /// a topic. Read by the view, so a moved task's record moves with it.
    fn owners(&self) -> std::collections::HashMap<String, String> {
        let mut out = std::collections::HashMap::new();
        for id in self.nodes.keys() {
            let mut at = self.nodes.get(id).and_then(|n| n.parent);
            while let Some(parent) = at {
                let Some(node) = self.nodes.get(&parent) else {
                    break;
                };
                if node.form == Form::Topic {
                    out.insert(id.to_string(), parent.to_string());
                    break;
                }
                at = node.parent;
            }
        }
        out
    }

    /// The nearest topic ancestor of a node.
    fn topic_of_node(&self, id: NodeId) -> Option<NodeId> {
        let mut at = self.nodes.get(&id).and_then(|n| n.parent);
        while let Some(parent) = at {
            let node = self.nodes.get(&parent)?;
            if node.form == Form::Topic {
                return Some(parent);
            }
            at = node.parent;
        }
        None
    }

    /// The rows a request for `id` may read, as the ids the log stamps.
    fn context_tasks(&self, id: NodeId) -> std::collections::HashSet<String> {
        fn walk(tree: &Tree, at: NodeId, rows: &mut Vec<NodeId>) {
            let Some(node) = tree.nodes.get(&at) else {
                return;
            };
            rows.push(at);
            for child in &node.children {
                walk(tree, *child, rows);
            }
        }

        let mut rows = Vec::new();
        for root in &self.roots {
            walk(self, *root, &mut rows);
        }
        let Some(at) = rows.iter().position(|row| *row == id) else {
            return std::collections::HashSet::new();
        };
        let line = self.topic_of_node(id);
        rows[..=at]
            .iter()
            .filter(|row| self.topic_of_node(**row) == line)
            .map(|row| row.to_string())
            .collect()
    }

    fn visible_ids(&self) -> Vec<NodeId> {
        let ids: &[NodeId] = match self.scope {
            None => &self.roots,
            Some(id) => self.node(id).map(|n| n.children.as_slice()).unwrap_or(&[]),
        };
        // Depth first, a topic before its parts: the list has to show that a
        // topic holds work, and a part the human cannot see is a part they
        // cannot move, stop or read. The parts are drawn stepped in, so the
        // shape of the line of work is the shape of the rows.
        // The walk carries its own stack instead of splicing the parts into the
        // row list: a splice per node moves every row after it, which made one
        // walk cost the square of the list -- under the lock the runner waits
        // on. Here every row is visited once and written once.
        let mut out: Vec<NodeId> = Vec::with_capacity(ids.len());
        let mut stack: Vec<NodeId> = ids.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            out.push(id);
            stack.extend(node.children.iter().rev().copied());
        }
        out
    }

    /// How many rows the level in view holds, without building the list: a
    /// count is all a division of the screen needs.
    fn visible_count(&self) -> usize {
        let ids: &[NodeId] = match self.scope {
            None => &self.roots,
            Some(id) => self.node(id).map(|n| n.children.as_slice()).unwrap_or(&[]),
        };
        let mut count = 0;
        let mut stack: Vec<NodeId> = ids.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            count += 1;
            stack.extend(node.children.iter().rev().copied());
        }
        count
    }

    /// Move the cursor `delta` rows down the level in view, clamped to its
    /// ends, under the one lock and leaving no copy of the list behind.
    fn focus_step(&mut self, delta: isize) -> Option<NodeId> {
        let rows = self.visible_ids();
        if rows.is_empty() {
            return None;
        }
        let current = self
            .focus
            .and_then(|f| rows.iter().position(|id| *id == f))
            .unwrap_or(0);
        let next = (current as isize + delta).clamp(0, rows.len() as isize - 1) as usize;
        let id = rows[next];
        self.focus_on(id).ok()?;
        Some(id)
    }

    fn view_ids(&self) -> Vec<NodeId> {
        self.visible_ids()
    }

    fn awaiting_question(&self, declined: &[NodeId]) -> Option<(NodeId, String)> {
        self.visible_ids().into_iter().find_map(|id| {
            let node = self.nodes.get(&id)?;
            (node.state == NodeState::AwaitingInput && !declined.contains(&id))
                .then(|| (id, node.question.clone().unwrap_or_default()))
        })
    }

    fn shows(&self, id: NodeId) -> bool {
        let Some(node) = self.nodes.get(&id) else {
            return false;
        };
        match self.scope {
            None => true,
            Some(scope) => {
                let mut at = node.parent;
                while let Some(parent) = at {
                    if parent == scope {
                        return true;
                    }
                    at = self.nodes.get(&parent).and_then(|n| n.parent);
                }
                false
            }
        }
    }

    fn view(&self) -> Vec<Node> {
        self.visible_ids()
            .into_iter()
            .filter_map(|id| self.nodes.get(&id).cloned())
            .collect()
    }

    /// The next dispatchable task, depth-first: a node's unsettled children
    /// are its decomposition, so the parts run before the whole. A held child
    /// holds its parent too -- the human paused a part, and running the whole
    /// without it would answer a question they stopped asking.
    fn digest(&self, before: Option<NodeId>) -> String {
        // The list tells the model what work is done, not what the human
        // intends to ask next. A row below the one in hand carries its request
        // in its title; printing it once is enough for a task to answer a
        // question nobody put to it. Stop at the row in hand, depth first.
        fn collapsed(node: &Node, tree: &Tree) -> String {
            let done = node
                .children
                .iter()
                .filter(|c| tree.nodes.get(c).map(|n| n.is_settled()).unwrap_or(false))
                .count();
            if node.form == Form::Topic {
                // A line of work that is not the one in flight is named,
                // counted, and holds its last conclusion: enough to know
                // what it settled, not enough to crowd out the page.
                let last = node.children.iter().rev().find_map(|c| {
                    tree.nodes
                        .get(c)
                        .filter(|n| n.state == NodeState::Done)
                        .and_then(|n| {
                            let said = n.result.as_deref()?.lines().next()?.trim();
                            (!said.is_empty()).then(|| format!("{}: {said}", n.title))
                        })
                });
                let head = format!("✚ {} ({done}/{})", node.title, node.children.len());
                return match last {
                    Some(said) => format!("{head} — {said}"),
                    None => head,
                };
            }
            match node.state {
                NodeState::Done => format!("✓ {}", node.title),
                NodeState::Failed => format!("✗ {}", node.title),
                _ => format!("· {}", node.title),
            }
        }

        fn walk(
            tree: &Tree,
            id: NodeId,
            before: Option<NodeId>,
            depth: usize,
            past: &mut bool,
            out: &mut Vec<String>,
        ) {
            if *past {
                return;
            }
            if Some(id) == before {
                *past = true;
                return;
            }
            let Some(node) = tree.nodes.get(&id) else {
                return;
            };
            let pad = "  ".repeat(depth);
            let done = node
                .children
                .iter()
                .filter(|c| tree.nodes.get(c).map(|n| n.is_settled()).unwrap_or(false))
                .count();
            match node.form {
                Form::Topic => out.push(format!(
                    "{pad}✚ {} ({done}/{})",
                    node.title,
                    node.children.len()
                )),
                _ => {
                    let (mark, words) = match node.state {
                        NodeState::Done => ("✓", node.result.as_deref()),
                        NodeState::Failed => ("✗", node.error.as_deref()),
                        NodeState::Cancelled => ("⊘", None),
                        _ => ("·", None),
                    };
                    let said = words
                        .map(|r| r.lines().next().unwrap_or_default().trim())
                        .filter(|line| !line.is_empty());
                    match said {
                        Some(line) => out.push(format!("{pad}{mark} {} — {line}", node.title)),
                        None => out.push(format!("{pad}{mark} {}", node.title)),
                    }
                }
            }
            // A topic of twenty parts is a page of the digest, not the whole
            // window: the first eight are named and the rest are counted, so a
            // long line of work cannot crowd out the list around it.
            let (named, rest) = if node.form == Form::Topic && node.children.len() > 8 {
                (8, node.children.len() - 8)
            } else {
                (node.children.len(), 0)
            };
            for child in node.children.iter().take(named) {
                walk(
                    tree,
                    *child,
                    before,
                    depth + usize::from(node.form == Form::Topic),
                    past,
                    out,
                );
            }
            if rest > 0 && !*past {
                out.push(format!("{pad}  … and {rest} more"));
            }
        }
        // Only the line of work the task stands in is printed row by row; the
        // rest of the list is named and counted. A queue of two hundred rows is
        // still a page of context, and what it says is that they exist.
        let mut chain: Vec<NodeId> = Vec::new();
        if let Some(start) = before {
            let mut at = self.nodes.get(&start).and_then(|n| n.parent);
            while let Some(id) = at {
                chain.push(id);
                at = self.nodes.get(&id).and_then(|n| n.parent);
            }
        }
        let mut out = Vec::new();
        let mut past = false;
        for root in &self.roots {
            if past {
                break;
            }
            if Some(*root) == before {
                break;
            }
            if !chain.contains(root) {
                if let Some(node) = self.nodes.get(root) {
                    out.push(collapsed(node, self));
                }
                continue;
            }
            walk(self, *root, before, 0, &mut past, &mut out);
        }
        out.join("\n")
    }

    fn next_queued(&self) -> Option<NodeId> {
        self.roots.iter().find_map(|id| self.ready(*id))
    }

    /// The topic a row belongs to, or `None` for the default line. A topic
    /// root is its own line rather than the line of the topic it sits under:
    /// a line is one serial conversation, and a nested topic starts a new one.
    fn line_of(&self, id: NodeId) -> Option<NodeId> {
        let node = self.nodes.get(&id)?;
        if node.form == Form::Topic {
            return Some(id);
        }
        self.topic_of_node(id)
    }

    fn next_queued_except(&self, busy: &[Option<NodeId>]) -> Option<NodeId> {
        self.roots.iter().find_map(|root| {
            let ready = self.ready(*root)?;
            (!busy.contains(&self.line_of(ready))).then_some(ready)
        })
    }

    /// The first runnable node in this subtree, or the node itself when every
    /// child has settled. A failed child is settled: the parent reads the
    /// failure and decides, rather than being stranded by it.
    fn ready(&self, id: NodeId) -> Option<NodeId> {
        let node = self.nodes.get(&id)?;
        // A held node is the human having stopped that work, so nothing under
        // it runs either: a paused topic would otherwise go on through its
        // parts, one level down.
        if node.held && !node.children.is_empty() {
            return None;
        }
        let mut waiting = false;
        for child in &node.children {
            let Some(c) = self.nodes.get(child) else {
                continue;
            };
            let settled = matches!(
                c.state,
                NodeState::Done | NodeState::Failed | NodeState::Cancelled
            );
            if !settled {
                // A held part stops itself and everything under it, not the
                // work beside it. The human can pick up one row of a resumed
                // line without first releasing every row above it. If every
                // unsettled part is held, the whole still waits for a part.
                if c.held {
                    waiting = true;
                    continue;
                }
                return self.ready(*child);
            }
        }
        if waiting {
            return None;
        }
        // A topic is a place to keep work: it has no model round of its own, so
        // the runner is never handed one.
        let runs = node.state == NodeState::Queued && !node.held && node.form != Form::Topic;
        runs.then_some(id)
    }
}
