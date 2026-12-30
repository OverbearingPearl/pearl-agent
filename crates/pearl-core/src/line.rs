//! line --- a fixed work line: one repository, one branch, an optional
//! linked worktree.
//!
//! A line is the unit of concurrency and of conversation. Rows on one line
//! run serially; rows on different lines run together in their own checkout.
//! A baseline is the repository checkout itself; a workline is a linked
//! worktree whose branch merges back into its repository's baseline.

use serde::{Deserialize, Serialize};

use crate::id::NodeId;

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
    crate::paths::same_text(a, b)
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
        let path = crate::paths::real(path);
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
