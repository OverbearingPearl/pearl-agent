//! node --- one unit of work in the queue, and the fixed lines it belongs to.
//!
//! The list is flat: a row stands in one place, belongs to one fixed work line
//! (a git worktree, branch and base commit), and carries only what survives a
//! restart. There is no hierarchy to promote, dissolve or hold in hand.

use serde::{Deserialize, Serialize};

use crate::id::NodeId;

/// Where a request is placed on the flat list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Position {
    /// After the focused row: the deliberate move.
    After,
    /// After one named row.
    AfterRow(NodeId),
    /// At the end of the list: do it last. What append means.
    Last,
    /// Before everything: do it now.
    Now,
}

/// A fixed work line: one git worktree, branch and base commit that rows
/// belong to. Lines are first-class and created by the host; a row never
/// creates, dissolves or merges one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub id: NodeId,
    pub name: String,
    /// The repository top level the worktree was cut from.
    pub repo: String,
    /// The worktree's directory, its repository top level.
    pub path: String,
    /// The branch checked out in the worktree.
    pub branch: String,
    /// The commit the line started from.
    #[serde(default)]
    pub base: String,
    /// Whether `path` is a linked worktree rather than the main checkout.
    #[serde(default)]
    pub linked: bool,
    /// Whether Pearl created this line for transient work and may reclaim it
    /// once every row settled and the branch merged. Manual and adopted lines
    /// stay unowned so Pearl never removes a workspace the human owns.
    #[serde(default)]
    pub owned: bool,
    /// Whether this line was provisioned for a submodule repository. A
    /// submodule line is never removed, even when it holds no row: the
    /// submodule still branches from its own repository and the human may
    /// return to it.
    #[serde(default)]
    pub submodule: bool,
}

impl Line {
    pub fn new(
        name: impl Into<String>,
        repo: impl Into<String>,
        path: impl Into<String>,
        branch: impl Into<String>,
        base: impl Into<String>,
        linked: bool,
    ) -> Self {
        Self {
            id: NodeId::new(),
            name: name.into(),
            repo: repo.into(),
            path: path.into(),
            branch: branch.into(),
            base: base.into(),
            linked,
            owned: false,
            submodule: false,
        }
    }

    /// Mark this line as Pearl-owned, eligible for automatic reclamation once
    /// its work is merged and no row still depends on it.
    pub fn owned(mut self) -> Self {
        self.owned = true;
        self
    }

    /// Mark this line as a submodule line, which is never removed.
    pub fn submodule(mut self) -> Self {
        self.submodule = true;
        self
    }
}

/// A unit of intent the human places on the queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub title: String,
    /// The task a steering request attaches to; `None` for an independent task.
    pub target: Option<NodeId>,
    /// An external identity for idempotent placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The line the row belongs to; `None` takes the queue's default line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<NodeId>,
}

impl Request {
    pub fn task(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            target: None,
            key: None,
            line: None,
        }
    }

    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn with_line(mut self, line: NodeId) -> Self {
        self.line = Some(line);
        self
    }

    pub fn steering(title: impl Into<String>, target: NodeId) -> Self {
        Self {
            title: title.into(),
            target: Some(target),
            key: None,
            line: None,
        }
    }
}

/// The observable state of a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NodeState {
    Queued,
    Running,
    AwaitingInput,
    Paused,
    Done,
    Failed,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    #[serde(default)]
    pub serial: u64,
    /// The fixed work line this row belongs to.
    #[serde(default)]
    pub line: Option<NodeId>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub state: NodeState,
    pub steering: Vec<Steering>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub said: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<crate::Plan>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<pearl_image::ImageRef>,
    pub frame: Option<Frame>,
    pub question: Option<String>,
    #[serde(default, skip_serializing)]
    pub result: Option<String>,
    pub error: Option<String>,
    #[serde(skip)]
    pub worked: std::time::Duration,
    #[serde(skip)]
    pub started: Option<std::time::Instant>,
    #[serde(skip)]
    pub round_started: Option<std::time::Instant>,
    #[serde(skip)]
    pub round_first: Option<std::time::Instant>,
    /// The current activity line. Transient: it is drawn live and never
    /// persisted, so a queue snapshot can borrow the tree instead of copying
    /// it to strip this field.
    #[serde(skip)]
    pub activity: Option<String>,
    #[serde(default, skip_serializing)]
    pub reasoning: Option<String>,
    #[serde(default)]
    pub cost: pearl_cost::Cost,
    #[serde(default, skip_serializing)]
    pub bills: Vec<pearl_cost::Bill>,
    #[serde(default)]
    pub notices: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commits: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened_after: Option<NodeId>,
    /// The row on another line whose answer this row was opened to carry: a
    /// pointer, not a copy. The source row keeps its own line, its answer and
    /// its worktree, and `context_tasks` follows this link so the carrier can
    /// read what it carries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_from: Option<NodeId>,
    /// Which reading of the source's answer this carrier holds. A carrier is
    /// opened once per (source, line, answer); when the source settles again
    /// with different words the old carrier is withdrawn and a new one opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_rev: Option<u64>,
    /// A row Pearl opened to resolve a merge or sync conflict.
    #[serde(default, skip_serializing_if = "is_false")]
    pub resolve: bool,
    /// A merge row: the line whose branch this row merges into its own
    /// (the default/main) line. `None` for ordinary work rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_of: Option<NodeId>,
    /// How many resolve or commit rows this merge row has opened so far.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub merge_attempts: u32,
    /// A checkout this row works in instead of its line's worktree. Pearl sets
    /// this on a merge resolve row whose merge sits in another checkout, such
    /// as a submodule's own repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    /// A queued task the human has held; the scheduler skips it until resumed.
    #[serde(default)]
    pub held: bool,
    /// Bumped whenever a field the report's cached layout depends on changes.
    /// Kept out of serialization: it is a cache marker, not task data.
    #[serde(skip)]
    pub report_version: u64,
    /// Bumped whenever a field a queue row's cached layout depends on changes.
    #[serde(skip)]
    pub list_version: u64,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

impl Node {
    pub fn new(id: NodeId, line: Option<NodeId>, title: impl Into<String>) -> Self {
        Self {
            id,
            serial: 0,
            line,
            title: title.into(),
            key: None,
            state: NodeState::Queued,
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
            carried_from: None,
            carried_rev: None,
            resolve: false,
            merge_of: None,
            merge_attempts: 0,
            workspace: None,
            held: false,
            report_version: 0,
            list_version: 0,
        }
    }

    pub fn worked_ms(&self) -> u64 {
        let live = self.started.map(|s| s.elapsed()).unwrap_or_default();
        (self.worked + live).as_millis() as u64
    }

    pub fn round_ms(&self) -> Option<u64> {
        self.round_started.map(|at| at.elapsed().as_millis() as u64)
    }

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
}
