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

/// The readings a oneshot row carries: it must settle inside its own row, so
/// it may not open lines or dispatch the work elsewhere. `None` on `model`
/// follows the bar, while `effort` is the row's own -- `None` there is `auto`,
/// send nothing and let the endpoint decide, so a status bar rung never rides
/// a oneshot row. `None` on `rounds`, `tokens` or `spend` is a ceiling that is
/// not there. `endpoint` is the endpoint the chosen `model`
/// belongs to: `None` follows the status bar's candidate, `Some("")` is the
/// launch endpoint, and `Some(url)` is a candidate's own address.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Oneshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rounds: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend_unit: Option<String>,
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
    /// The readings of a oneshot row, when the human asked for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oneshot: Option<Oneshot>,
}

impl Request {
    pub fn task(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            target: None,
            key: None,
            line: None,
            oneshot: None,
        }
    }

    pub fn with_oneshot(mut self, oneshot: Oneshot) -> Self {
        self.oneshot = Some(oneshot);
        self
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
            oneshot: None,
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

/// What stopped a row, which is what tells `R` whether it goes on with the
/// conversation it built or starts a fresh attempt (ADR 228, ADR 237).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FailKind {
    /// The world the row ran in failed, not its work: a lost socket, a timeout
    /// that outlived the ladder, an endpoint that answered nothing. The
    /// conversation is intact and worth continuing, so retry resumes it.
    Environment,
    /// The work itself failed: the model's answer never parsed, the row ran
    /// out of rounds, the context outgrew the window, the checkout was missing.
    /// Retry starts the task again from its words.
    Task,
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
    /// How many fresh attempts this row has been started on. A retry that
    /// starts over raises it: every entry the runner appends carries this
    /// number, and replay ignores an earlier attempt of the same row. A retry
    /// that goes on with the conversation a lost network interrupted leaves it
    /// where it is (ADR 228, ADR 237).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub attempt: u32,
    /// Which kind of failure stopped the row, when the state is `Failed`. It is
    /// what `retry` reads to decide between resuming and starting over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fail_kind: Option<FailKind>,
    /// The failure a fresh attempt is told once: the one note that crosses
    /// from the attempt before it, and never the rounds that failed (ADR 228,
    /// ADR 237). A retry that goes on with the conversation it already has
    /// leaves this empty -- nothing was lost, so nothing is said. The runner
    /// takes it when it writes the next request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_note: Option<String>,
    /// The task line of the current attempt is in the log already. A run that
    /// goes on with an attempt already begun -- a pause resumed, a restart, a
    /// row a lost network failed -- must not write the task a second time, or
    /// every later request would carry it twice (ADR 237).
    #[serde(default, skip_serializing_if = "is_false")]
    pub task_logged: bool,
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
    /// The commit this row's work stood on when the row ended: the line's
    /// branch head the row left behind. `None` for a row that committed
    /// nothing, so a fork looks past it to the last row that did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened_after: Option<NodeId>,
    /// If this row was fanned out from a row, that parent row's id. The
    /// coordinator anchors the batch's continuation after it and the
    /// continuation's context reads the batch through it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_from: Option<NodeId>,
    /// One dispatch batch: every row placed on a baseline by one task carries
    /// the same token. It is not a row id: a retried task starts a fresh batch
    /// rather than joining the old one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_group: Option<NodeId>,
    /// The line that dispatched this row. Persisted separately from `line`
    /// because a one-line move carries the row off the origin while its
    /// continuation still belongs there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_origin: Option<NodeId>,
    /// A row PEARL opened on the origin line after a dispatch batch settled.
    /// One-shot: its own title never auto-routes, so the next round starts only
    /// from the `next` move its answer names.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dispatch_continuation: bool,
    /// Set on every member of a dispatch batch once its continuation has been
    /// opened, so a human deleting that row cannot make PEARL open it again.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dispatch_continued: bool,
    /// How many dispatch rounds deep this row is: 0 for a row no dispatch
    /// batch carried, 1 for the first continuation, and one more for each
    /// round its `next` move led to. This is bookkeeping for the surface and
    /// the tests; structural dedup and lineage are what stop a loop.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dispatch_round: u32,
    /// How many rows this dispatch batch intended to place. A member that
    /// never reached the queue -- a failed placement or a row the human
    /// deleted -- is reported against this count instead of vanishing. Zero
    /// means unknown, as on batches built before the count existed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dispatch_expected: u32,
    /// The lines this work item has already stood on in its dispatch chain.
    /// Moving or splitting the same work onto a line named here would be a
    /// cycle, so the dispatch is a structural no-op instead. A fresh `next`
    /// move is new work and starts with an empty lineage, which is how new
    /// work may revisit a line an earlier round used.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dispatch_lineage: Vec<NodeId>,
    /// The row stopped before it ran to ask the human whether to dispatch it,
    /// so the answer belongs to the question and not to a conversation. The
    /// row is waiting with this set; `answer` records the reply and puts the
    /// row back in the queue instead of resuming a round that never started.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dispatch_asked: bool,
    /// What the human said to that question, read by the runner on the row's
    /// next turn and cleared as it reads. `None` means no answer yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_reply: Option<String>,
    /// The human said no to this row's dispatch question: run it on its own
    /// line and do not ask again.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dispatch_declined: bool,
    /// The row on another line whose answer this row was opened to carry: a
    /// pointer, not a copy. The source row keeps its own line, its answer and
    /// its worktree, and `context_tasks` follows this link so the carrier can
    /// read what it carries.
    /// The readings of a oneshot row: it settles inside this row and dispatches
    /// nothing, so it never opens a line, splits onto submodules or continues a
    /// batch. Only merging back into the baseline settles it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oneshot: Option<Oneshot>,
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
    /// The source branch tip the merge row last ran against. A failed merge
    /// records it so the periodic sweep does not open a fresh row for the
    /// same dead end; a new commit moves the tip and lets the sweep ask again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_head: Option<String>,
    /// A checkout this row works in instead of its line's worktree. Pearl sets
    /// this on a merge resolve row whose merge sits in another checkout, such
    /// as a submodule's own repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    /// A queued task the human has held; the scheduler skips it until resumed.
    #[serde(default)]
    pub held: bool,
    /// A row that was dispatchable when the snapshot was written and was put
    /// back held by `restore` alone. It is approved work the restart stopped,
    /// not work the human never started, so `!` lets it go; a `⋄` row the
    /// human wrote and did not start carries `false`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub restored_held: bool,
    /// The paths this row changed and left uncommitted when it settled. The
    /// next row on the same line is blocked until a Pearl-opened commit row
    /// commits them, so the dirty work is recorded on the row and never
    /// silently stacked under the next row's own changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uncommitted: Vec<String>,
    /// The settled row whose uncommitted paths this Pearl-opened commit row
    /// exists to commit. Set only on such a commit row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_of: Option<NodeId>,
    /// A Pearl-opened resolve row whose only job is to commit a merge that is
    /// staged but not committed. It runs the commit row's short hand and
    /// lowered effort, and never opens a continuation.
    #[serde(default, skip_serializing_if = "is_false")]
    pub commit_only: bool,
    /// Set when a human made this row themselves or moved, copied or took it
    /// over by hand. It wins over the markers below: a row PEARL opened is
    /// drawn dim, one the human owns is drawn bright.
    #[serde(default, skip_serializing_if = "is_false")]
    pub by_human: bool,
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
            attempt: 0,
            fail_kind: None,
            retry_note: None,
            task_logged: false,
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
            end_head: None,
            handover: None,
            opened_after: None,
            split_from: None,
            dispatch_group: None,
            dispatch_origin: None,
            dispatch_continuation: false,
            dispatch_continued: false,
            dispatch_round: 0,
            dispatch_expected: 0,
            dispatch_lineage: Vec::new(),
            dispatch_asked: false,
            dispatch_reply: None,
            dispatch_declined: false,
            oneshot: None,
            carried_from: None,
            carried_rev: None,
            resolve: false,
            merge_of: None,
            merge_attempts: 0,
            merge_head: None,
            workspace: None,
            held: false,
            restored_held: false,
            uncommitted: Vec::new(),
            commit_of: None,
            commit_only: false,
            by_human: false,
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

    /// Whether PEARL opened this row on its own: a continuation after another
    /// row, a merge row, a conflict resolve row, a split child, a carrier of
    /// another line's answer, a commit of another row's paths, or a dispatch
    /// continuation. A row a human made or took over carries `by_human` and is
    /// not PEARL's.
    pub fn pearl_opened(&self) -> bool {
        !self.by_human
            && (self.opened_after.is_some()
                || self.merge_of.is_some()
                || self.resolve
                || self.commit_of.is_some()
                || self.split_from.is_some()
                || self.carried_from.is_some()
                || self.dispatch_continuation)
    }

    /// Whether the row's title is the person's own words rather than one of
    /// PEARL's templates.
    ///
    /// Every row PEARL opens for itself carries the pointer that opened it --
    /// `opened_after`, `commit_of`, `split_from`, `carried_from`, `merge_of`,
    /// `resolve` or `dispatch_continuation` -- and an English title built
    /// around it. A row with none of those is one a person wrote. `by_human`
    /// is deliberately not consulted: it marks a row the person took over, and
    /// a taken-over row keeps PEARL's template title, so it is not a voice to
    /// quote when a prompt asks which language the person writes in (ADR 242).
    pub fn typed_by_human(&self) -> bool {
        self.opened_after.is_none()
            && self.commit_of.is_none()
            && self.merge_of.is_none()
            && self.split_from.is_none()
            && self.carried_from.is_none()
            && !self.resolve
            && !self.dispatch_continuation
    }

    pub fn is_settled(&self) -> bool {
        matches!(
            self.state,
            NodeState::Done | NodeState::Failed | NodeState::Cancelled
        )
    }
}
