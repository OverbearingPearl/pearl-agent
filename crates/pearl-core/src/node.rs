//! node --- one unit of work in the queue, and the states it moves through.
//!
//! A task is a request that has been placed on the queue. Before it executes
//! it is a loose part: the human may take it off the queue, edit the request,
//! and place it again in another form or position. The node carries only what
//! survives that round trip: its intent, its state, and the frame that lets a
//! paused task resume.

use serde::{Deserialize, Serialize};

use crate::id::NodeId;

/// Where a request is placed relative to the level the human is aiming at.
///
/// The level is the queue's, not the variant's: `After`, `Last` and `Now` all
/// answer "somewhere on the level the human named", and `Into` is the one that
/// names a level of its own. `Root` names one too, because a topic is a root by
/// nature and a topic started while the cursor stands on another must not be
/// read as its part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Position {
    /// After the focused task: do it after this one. The deliberate move a
    /// taken request is placed with. A cursor that is not a row of the aimed
    /// level has no "after", so the row lands at the level's end instead.
    After,
    /// At the end of the level the words are aimed at: do it last. What
    /// append means.
    Last,
    /// Before everything on the aimed level: do it now. The urgent insert.
    Now,
    /// Into this parent, last: a part inside a topic. The parent is named
    /// rather than read from the cursor, for a caller that is not the surface
    /// -- the surface places at the level the words are aimed at, which is what
    /// makes `a` and `i` one place seen from its two ends.
    Into(NodeId),
    /// At the end of the roots, whatever level the cursor is aimed at. A topic
    /// is a root by nature: starting one over another topic's row is starting a
    /// line of work beside it, never a part of it.
    Root,
}

/// The form a request takes when placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Form {
    /// An independent task node with its own lifecycle.
    Task,
    /// A hint attached to another task; it has no lifecycle of its own.
    Steering,
    /// A place to keep work, a topic: it holds parts and runs none of them
    /// itself. It settles when its parts have, and it is a root by nature.
    Topic,
}

/// A unit of intent the human places on the queue. An unexecuted node is a
/// loose part: `take` lifts it back into a request, the human edits that value
/// in hand, and `place` puts it back in a different form or position. The
/// request is the disassembled form; there is no separate draft type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub title: String,
    pub form: Form,
    /// The task a steering form attaches to; `None` for an independent task.
    pub target: Option<NodeId>,
    /// An external identity for idempotent placement (an event id, a job key).
    /// Two requests with the same key are one row; `None` places a new row
    /// every time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl Request {
    pub fn task(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            form: Form::Task,
            target: None,
            key: None,
        }
    }

    /// Attach an external key, so placing this request again finds the row
    /// the first placement made instead of making a second one.
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn steering(title: impl Into<String>, target: NodeId) -> Self {
        Self {
            title: title.into(),
            form: Form::Steering,
            target: Some(target),
            key: None,
        }
    }

    /// A topic: a topic for a line of work, placed like a task and run like
    /// nothing at all.
    pub fn topic(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            form: Form::Topic,
            target: None,
            key: None,
        }
    }
}

/// The tree a topic works in, when it has been moved out of the launch root.
///
/// This is not a form: the row is still a topic and its parts still run in
/// The git worktree a topic owns: where it stands, which repository it came
/// from, and the branch its rows commit to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    /// The repository top level the worktree was cut from.
    pub repo: String,
    /// The worktree's directory, its repository top level.
    pub path: String,
    /// The branch checked out in the worktree.
    pub branch: String,
}

/// A merge a topic asked the main line to carry in. The queue keeps one per
/// topic: a later row updates the branch tip instead of piling up requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeRequest {
    /// Stable id within the queue, so a merge can be taken and finished.
    pub id: u64,
    /// The topic whose work is coming home.
    pub topic: NodeId,
    /// The branch to merge into the main line.
    pub branch: String,
    /// The main repository root this branch merges into. Empty on a request
    /// from a log that predates per-repository targets, which falls back to
    /// the launch root.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub repo: String,
    /// The worktree the branch belongs to.
    pub worktree: String,
    /// The tip asked for, when one was known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// How many times the merge was tried without landing. Bounded so a
    /// blocked merge does not spin the main line forever.
    #[serde(default)]
    pub attempts: u32,
    /// Whether the topic asked to leave the queue once this merge lands.
    #[serde(default, skip_serializing_if = "is_false")]
    pub drop: bool,
}

/// The observable state of a task. The running state is composite in the
/// scheduler (executing, draining steering at a boundary, waiting on children)
/// but a reader of the queue sees one `Running`; the sub-phase is not a state
/// the human edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NodeState {
    /// Placed, waiting for the scheduler to dispatch it.
    Queued,
    /// The runner is working on it.
    Running,
    /// The model asked a question and waits for an answer.
    AwaitingInput,
    /// Held by the human; its frame is saved for resume.
    Paused,
    /// Finished successfully.
    Done,
    /// Finished with an error.
    Failed,
    /// Abandoned by the human or the system.
    Cancelled,
}

/// A steering hint waiting to be injected at a safe boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Steering {
    pub text: String,
}

/// The saved progress of a paused task; resume restores rather than restarts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    pub progress: String,
}

/// What one task's work came to, read back from the log rather than from a
/// snapshot: the answer, the thinking, and the bill for each round.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub result: Option<String>,
    pub reasoning: Option<String>,
    pub bills: Vec<pearl_cost::Bill>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// One entry in the queue tree: a task with work of its own, or a topic that
/// holds work and runs none of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    /// The order the row was placed in, on this tree only: the ledger the
    /// model reads quotes the last few priced rows, and a hash map has no
    /// last. Old snapshots carry none, and sort before every new row.
    #[serde(default)]
    pub serial: u64,
    pub parent: Option<NodeId>,
    /// What this node is: a task with work of its own, or a topic that holds
    /// work and runs none of it.
    pub form: Form,
    pub title: String,
    /// The external key the request carried, kept so a restored queue still
    /// knows which row an idempotent placement refers to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub state: NodeState,
    pub children: Vec<NodeId>,
    pub steering: Vec<Steering>,
    /// The words the human steered this row with, in the order they were read
    /// at a boundary. Steering is drained into the conversation and the
    /// drained rows are the model's to keep; the human is the one who needs
    /// them back. A row that drains its steering and forgets it leaves a
    /// person reading the work with no way to check which sentence it is
    /// obeying, and the usual result is saying the same thing again. A
    /// handful is kept, the rest counted away the way the changed paths are:
    /// a row steered fifty times cannot grow a snapshot without end.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub said: Vec<String>,
    /// What this row said its work would cost, in the first message it wrote.
    /// It lives on the row rather than in the conversation because a fold
    /// keeps summaries, and a price a summary cannot carry is a price every
    /// round would have to guess at again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<crate::Plan>,
    /// Pictures the human attached to this row. They live here, not in the
    /// conversation: a fold replaces words and must not take the evidence
    /// with them. The bytes stay on disk until the request needs them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<pearl_image::ImageRef>,
    pub frame: Option<Frame>,
    pub question: Option<String>,
    /// What came of the work. The log holds it as the message that answered, so
    /// a snapshot leaves it out and a resume reads it back from there: a list
    /// written two hundred times must not carry the answers two hundred times
    /// (ADR 29). An older log's snapshots still carry it, and are still read.
    #[serde(default, skip_serializing)]
    pub result: Option<String>,
    pub error: Option<String>,
    /// The clock a running row reads: time this task has been at work, and
    /// the moment it last started. Not a record -- the log does not carry it,
    /// and a restored task simply has none.
    #[serde(skip)]
    pub worked: std::time::Duration,
    #[serde(skip)]
    pub started: Option<std::time::Instant>,
    /// When the round now in hand began. A row's own clock counts the whole
    /// stretch; the report also counts the round, because a bill is not
    /// written until the answer lands and a wait with no number on it looks
    /// like no work at all. Not a record: a resumed row starts a new round.
    #[serde(skip)]
    pub round_started: Option<std::time::Instant>,
    /// When the first content delta of the round in hand arrived. A row whose
    /// round has not produced a token yet has none; the report's in-flight
    /// line keeps to `so far` until this is set.
    #[serde(skip)]
    pub round_first: Option<std::time::Instant>,
    /// What the task is doing right now, in the runner's words. The human reads
    /// it while the work runs; the report takes its place when the task ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    /// What the model worked out before answering. The human's to read; it is
    /// never sent back to the endpoint.
    #[serde(default, skip_serializing)]
    pub reasoning: Option<String>,
    /// What this task's own rounds cost. A child's cost is its own: the parent
    /// is not charged twice for work it delegated.
    #[serde(default)]
    pub cost: pearl_cost::Cost,
    /// Each round's own bill, in order. Bounded by the loop's round limit, so
    /// the report can itemise them without the node growing without end.
    #[serde(default, skip_serializing)]
    pub bills: Vec<pearl_cost::Bill>,
    /// What the environment did to this task that the human must read: the
    /// sandbox refusing a write, history folded into a summary. The activity
    /// line is replaced by the answer; these are not, because an answer shaped
    /// by them is not the whole record.
    #[serde(default)]
    pub notices: Vec<String>,
    /// How many paths in the tree this stretch changed -- a file written, a
    /// file whose text moved. A settled row that changed nothing is the fact a
    /// human needs before reading its answer: the work that did not happen is
    /// the commonest reason a row ends and nothing is different. None means the
    /// row was never measured, which is what an older log and a launch with no
    /// tools look like.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<u32>,
    /// The paths that made that count, sorted, so a report can name what moved
    /// and two readings of one tree name it the same way. Empty in a row
    /// restored from a log written before names were kept; the count still
    /// reads true.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_paths: Vec<String>,
    /// How many commits this row's commands left in the repository, when any
    /// of them could be counted. A committed row is a fact a settled row's
    /// `✓` hides: the tree moved and the history did too, and the one who
    /// reads the row tomorrow needs to know which. None means the row had no
    /// command to measure, which is not the same as zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commits: Option<u32>,
    /// What this row leaves for the row after it. The answer is what the human
    /// reads; this is what the next row needs and a transcript cannot give it
    /// cheaply -- what was promised, what was billed, what the tree moved. A
    /// row that has one is collapsed into it in every later request of the
    /// line, so a line of work does not pay for the rounds behind it twice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover: Option<String>,
    /// The row this one continues, for a row PEARL opened by itself out of the
    /// `next` block of an answer: the row it was standing after when it was
    /// made. A row the human typed has none. It is kept on the row rather than
    /// in the title because the title is the request the model reads, and a
    /// mark in it would be a word no one wrote; the list paints the difference
    /// instead (ADR 129).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened_after: Option<NodeId>,
    /// Whether the row has already been told that the tree is as it found it.
    /// A row that works and then ends with nothing changed is asked to prove
    /// it once -- the change, or the sentence saying none was needed -- and a
    /// row that says it twice is believed, because a loop that doubts forever
    /// The worktree this topic owns, once the runner has cut it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Box<Worktree>>,
    /// A row PEARL opened to resolve a git conflict. It runs in the same tree
    /// as the row it stands in for and is exempt from opening another resolve
    /// row for itself.
    #[serde(default, skip_serializing_if = "is_false")]
    pub resolve: bool,
    /// The repository top level a resolve row opened at the root works in: the
    /// main checkout of the repository whose merge conflicted. Without it the
    /// row would fall back to the launch root, which is the superproject when
    /// the merge is a submodule's, and it would resolve the conflict in a tree
    /// that never had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolve_repo: Option<String>,
    /// A topic the human asked to drop whose work has not finished merging
    /// into the user's current branch yet. It leaves the queue only when the
    /// final merge succeeds.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dropping: bool,
    /// A queued task the human has held; the scheduler skips it until resumed.
    pub held: bool,
}

impl Node {
    pub fn new(id: NodeId, parent: Option<NodeId>, title: impl Into<String>) -> Self {
        Self::with_form(id, parent, title, Form::Task)
    }

    /// A node of a given form: a task, a topic, never a steering hint (that is
    /// a request, not a node).
    pub fn with_form(
        id: NodeId,
        parent: Option<NodeId>,
        title: impl Into<String>,
        form: Form,
    ) -> Self {
        Self {
            id,
            serial: 0,
            parent,
            form,
            title: title.into(),
            key: None,
            state: NodeState::Queued,
            children: Vec::new(),
            steering: Vec::new(),
            said: Vec::new(),
            plan: None,
            images: Vec::new(),
            frame: None,
            question: None,
            result: None,
            error: None,
            worked: std::time::Duration::ZERO,
            started: None,
            round_started: None,
            round_first: None,
            activity: None,
            reasoning: None,
            cost: pearl_cost::Cost::default(),
            bills: Vec::new(),
            notices: Vec::new(),
            changed: None,
            changed_paths: Vec::new(),
            commits: None,
            handover: None,
            opened_after: None,
            worktree: None,
            resolve: false,
            resolve_repo: None,
            dropping: false,
            held: false,
        }
    }

    /// Whether the task has reached a terminal state.
    /// How long this task has been at work, counting the stretch it is in
    /// now. Time spent waiting for a human is not work and is not counted.
    pub fn worked_ms(&self) -> u64 {
        let live = self.started.map(|s| s.elapsed()).unwrap_or_default();
        (self.worked + live).as_millis() as u64
    }

    /// How long the round now in hand has been at work. A bill is written
    /// when the round ends, so this is the only reading of the wait before
    /// that; a restored or settled row has none.
    pub fn round_ms(&self) -> Option<u64> {
        self.round_started.map(|at| at.elapsed().as_millis() as u64)
    }

    /// How long the round in hand waited for its first content delta.
    pub fn round_ttft_ms(&self) -> Option<u64> {
        let started = self.round_started?;
        let first = self.round_first?;
        Some(first.saturating_duration_since(started).as_millis() as u64)
    }

    pub fn is_settled(&self) -> bool {
        matches!(
            self.state,
            NodeState::Done | NodeState::Failed | NodeState::Cancelled
        )
    }

    /// Whether every child has settled, so a waiting parent may finish.
    pub fn children_settled(&self, nodes: &std::collections::HashMap<NodeId, Node>) -> bool {
        self.children
            .iter()
            .all(|c| nodes.get(c).map(|n| n.is_settled()).unwrap_or(true))
    }

    /// Whether every child is over or waiting for the human.
    ///
    /// A child that stopped for want of rounds is not work its parent is
    /// still doing: the row waits for a person to say "go on", and a parent
    /// that could not finish until then would sit running for as long as the
    /// person is away. So the parent settles and reports what it heard, and
    /// the paused row stays where the person left it.
    pub fn children_out_of_hand(&self, nodes: &std::collections::HashMap<NodeId, Node>) -> bool {
        self.children.iter().all(|c| {
            nodes
                .get(c)
                .map(|n| n.is_settled() || n.state == NodeState::Paused)
                .unwrap_or(true)
        })
    }
}
