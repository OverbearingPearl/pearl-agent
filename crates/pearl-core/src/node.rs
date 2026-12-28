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

/// A fixed work line. Every line has two required pieces of metadata and one
/// optional piece:
///
/// * `repo` --- the top-level directory of the git repository the line belongs
///   to.
/// * `branch` --- the git branch the line is bound to.
/// * `worktree` --- an optional linked worktree directory.
///
/// A line without a worktree is a **baseline**: rows run in the repository's
/// own checkout and commit directly to its branch. A line with a worktree is a
/// **workline**: rows run in that linked worktree and its branch is merged back
/// into the baseline of the same repository when the work settles.
///
/// A line whose `repo` is Pearl's launch directory is a **default line**
/// (either the default baseline or, when it has a worktree, the default
/// workline). Every other line in a superproject project is a **submodule
/// line**. Nested submodules follow the same rule recursively: the defining
/// property is the repository root, not where the checkout sits on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub id: NodeId,
    pub name: String,
    /// Required: the git repository top-level directory this line belongs to.
    pub repo: String,
    /// Required: the git branch this line is bound to.
    pub branch: String,
    /// Optional: a linked worktree directory. `None` (or empty) makes this a
    /// baseline; `Some(path)` makes it a workline.
    #[serde(default, alias = "path", skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// Whether this workline was planned by a fork and its checkout has not
    /// been materialized yet. A planned line has neither a worktree directory
    /// nor a git branch: both are created by the runner on the first row. The
    /// flag lets cleanup keep the line the human just forked while still
    /// retiring a materialized line whose checkout was already removed.
    #[serde(default)]
    pub planned: bool,
    /// The commit the line started from.
    #[serde(default)]
    pub base: String,
    /// Deprecated compatibility flag. Worktree presence, not this bit,
    /// determines whether a line is a workline.
    #[serde(default)]
    pub linked: bool,
    /// Whether Pearl created this line for transient work and may reclaim it
    /// once every row settled and the branch merged. Manual and adopted lines
    /// stay unowned so Pearl never removes a workspace the human owns.
    #[serde(default)]
    pub owned: bool,
    /// Whether this line was auto-provisioned for a repository discovered as a
    /// submodule. Kept as descriptive metadata; behavior is determined by the
    /// repository root and worktree, never by this bit.
    #[serde(default)]
    pub submodule: bool,
    /// The rows this line was forked from, in placement order as they stood
    /// when `L` was pressed: a snapshot of pointers, not a copy. The source
    /// rows keep their line, their worktree and their answers; `context_tasks`
    /// reads exactly this list so a row added above the fork afterwards is not
    /// read by the fork. Empty for a line that was not forked (or one forked
    /// before this list existed, which falls back to `forked_from`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forked_rows: Vec<NodeId>,
    /// The single-pointer form of ADR 165, kept so a snapshot written before
    /// `forked_rows` still names the row its fork stopped at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_from: Option<NodeId>,
}

fn same_path(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b || a.trim_end_matches('/') == b.trim_end_matches('/') {
        return true;
    }
    if crate::paths::key(a) == crate::paths::key(b) {
        return true;
    }
    match (crate::paths::canonical(a), crate::paths::canonical(b)) {
        (Some(x), Some(y)) => crate::paths::same_canonical(&x, &y),
        _ => false,
    }
}

impl Line {
    /// Compatibility constructor. `path` is mapped to the optional worktree:
    /// an empty path creates a baseline, a non-empty path a workline.
    pub fn new(
        name: impl Into<String>,
        repo: impl Into<String>,
        path: impl Into<String>,
        branch: impl Into<String>,
        base: impl Into<String>,
        linked: bool,
    ) -> Self {
        let path = path.into();
        Self {
            id: NodeId::new(),
            name: name.into(),
            repo: repo.into(),
            branch: branch.into(),
            worktree: (!path.is_empty()).then_some(path),
            planned: false,
            base: base.into(),
            linked,
            owned: false,
            submodule: false,
            forked_rows: Vec::new(),
            forked_from: None,
        }
    }

    /// A baseline: rows run in the repository checkout on `branch`.
    pub fn baseline(
        name: impl Into<String>,
        repo: impl Into<String>,
        branch: impl Into<String>,
    ) -> Self {
        Self {
            id: NodeId::new(),
            name: name.into(),
            repo: repo.into(),
            branch: branch.into(),
            worktree: None,
            planned: false,
            base: String::new(),
            linked: false,
            owned: false,
            submodule: false,
            forked_rows: Vec::new(),
            forked_from: None,
        }
    }

    /// A workline: rows run in the linked worktree on `branch`, forked from
    /// `base`.
    pub fn workline(
        name: impl Into<String>,
        repo: impl Into<String>,
        worktree: impl Into<String>,
        branch: impl Into<String>,
        base: impl Into<String>,
    ) -> Self {
        let worktree = worktree.into();
        Self {
            id: NodeId::new(),
            name: name.into(),
            repo: repo.into(),
            branch: branch.into(),
            worktree: (!worktree.is_empty()).then_some(worktree),
            planned: false,
            base: base.into(),
            linked: true,
            owned: false,
            submodule: false,
            forked_rows: Vec::new(),
            forked_from: None,
        }
    }

    /// Mark this line as Pearl-owned, eligible for automatic reclamation once
    /// its work is merged and no row still depends on it.
    pub fn owned(mut self) -> Self {
        self.owned = true;
        self
    }

    /// Mark this workline as planned: its worktree path and branch are
    /// declared, but the runner has not materialized either yet. The first row
    /// clears the flag through `Queue::bind_line` or
    /// `Queue::mark_line_materialized`.
    pub fn planned(mut self) -> Self {
        self.planned = true;
        self
    }

    /// Mark this line as a submodule line. Descriptive metadata only; a
    /// baseline is never reclaimed regardless of this flag.
    pub fn submodule(mut self) -> Self {
        self.submodule = true;
        self
    }

    /// Mark this line as forked from `row`: its rows read the source line up to
    /// that row before their own. A pointer, not a copy -- the source keeps its
    /// rows, its worktree and its answer.
    pub fn forked_from(mut self, row: NodeId) -> Self {
        self.forked_rows = vec![row];
        self
    }

    /// Carry `rows` -- the source line's finished rows as they stood when the
    /// fork was made -- before this line's own rows.
    pub fn forked_rows(mut self, rows: Vec<NodeId>) -> Self {
        self.forked_rows = rows;
        self
    }

    /// Every source row this line reads, whether it was forked with a list or
    /// with the older single pointer.
    pub fn fork_sources(&self) -> Vec<NodeId> {
        if self.forked_rows.is_empty() {
            self.forked_from.into_iter().collect()
        } else {
            self.forked_rows.clone()
        }
    }

    /// The non-empty worktree path, when this line is a workline.
    pub fn worktree_path(&self) -> Option<&str> {
        self.worktree.as_deref().filter(|path| !path.is_empty())
    }

    /// Baselines have no linked worktree and run in their repository checkout.
    pub fn is_baseline(&self) -> bool {
        self.worktree_path().is_none()
    }

    /// Worklines own a linked worktree and merge back into their repo baseline.
    pub fn is_workline(&self) -> bool {
        self.worktree_path().is_some()
    }

    /// The directory rows on this line run in: the worktree when present,
    /// otherwise the repository root. Note that a planned workline path may
    /// not exist on disk until the first row runs.
    pub fn checkout(&self) -> &str {
        match self.worktree_path() {
            Some(path) => path,
            None => &self.repo,
        }
    }

    /// Whether this line has a linked worktree distinct from the repository's
    /// main checkout (as opposed to a legacy line whose worktree path is the
    /// repository itself).
    pub fn has_linked_worktree(&self) -> bool {
        self.worktree_path()
            .is_some_and(|path| !same_path(path, &self.repo))
    }

    /// Whether this line belongs to Pearl's launch repository.
    pub fn is_default(&self, launch_root: &str) -> bool {
        !launch_root.is_empty() && same_path(&self.repo, launch_root)
    }

    /// The launch repository's baseline line.
    pub fn is_default_baseline(&self, launch_root: &str) -> bool {
        self.is_default(launch_root) && self.is_baseline()
    }

    /// A workline forked from the launch repository's baseline.
    pub fn is_default_workline(&self, launch_root: &str) -> bool {
        self.is_default(launch_root) && self.is_workline()
    }

    /// A line for any repository other than the launch repository. In a
    /// superproject this is a submodule line (at any nesting depth).
    pub fn is_submodule(&self, launch_root: &str) -> bool {
        !self.repo.is_empty() && !launch_root.is_empty() && !self.is_default(launch_root)
    }

    /// The deterministic sibling path used for a planned worktree, matching
    /// `pearl-git`'s `create_worktree`: a hidden sibling of the repository
    /// directory named `.pearl-line-<repo-name>-<slug>`.
    pub fn planned_worktree(repo: &str, slug: &str) -> String {
        if repo.is_empty() {
            return String::new();
        }
        let path = std::path::Path::new(repo);
        // `create_worktree` canonicalizes the repository before choosing the
        // sibling directory, so resolve symlinks here too: the planned path
        // the UI shows must be the path the runner later binds.
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let parent = path.parent().unwrap_or_else(|| std::path::Path::new(""));
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("repo");
        parent
            .join(format!(".pearl-line-{name}-{slug}"))
            .to_string_lossy()
            .into_owned()
    }
}

/// The readings a oneshot row carries: it must settle inside its own row, so
/// it may not open lines or dispatch the work elsewhere. `None` on the four the
/// status bar also has follows the bar; `None` on `rounds`, `tokens` and
/// `spend` is a ceiling that is not there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Oneshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl: Option<usize>,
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
    /// Concrete actions this row tried and that failed, as the runner names
    /// them (`bash <command>`, `edit <path>`). Recorded only when the row
    /// left no committed or uncommitted tracked work behind, so a later
    /// continuation can tell that a move names an action this chain already
    /// found useless even when the row titles are paraphrased.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_actions: Vec<String>,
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
            failed_actions: Vec::new(),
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
    /// another line's answer, or a dispatch continuation. A row a human made
    /// or took over carries `by_human` and is not PEARL's.
    pub fn pearl_opened(&self) -> bool {
        !self.by_human
            && (self.opened_after.is_some()
                || self.merge_of.is_some()
                || self.resolve
                || self.split_from.is_some()
                || self.carried_from.is_some()
                || self.dispatch_continuation)
    }

    pub fn is_settled(&self) -> bool {
        matches!(
            self.state,
            NodeState::Done | NodeState::Failed | NodeState::Cancelled
        )
    }
}
