//! spawn --- a node fans out into derived runs, each in its own copy.
//!
//! A subagent is a child task with its own log beside the parent's and
//! its own copy of the workspace. The copy is what makes the children parallel:
//! two children editing the same file cannot collide, because they are not
//! editing the same file. Its settled files land in the trunk as one op, and
//! its conversation never pollutes the parent's.

use std::path::{Path, PathBuf};

use pearl_core::{NodeId, Queue};
use pearl_log::Store;
use pearl_tools::{FileSnapshot, Own, copy_workspace_hashed};

use crate::runner::RunnerError;

/// The directory, beside the parent log, that holds the children's logs.
pub const CHILD_LOGS: &str = "children";

/// The directory, beside the trunk, that holds one copy of it per child.
pub const CHILD_COPY: &str = ".pearl-children";

/// The log a child's rounds are written to, under a directory beside the
/// parent's log.
pub fn child_log(dir: &Path, child: NodeId) -> PathBuf {
    dir.join(CHILD_LOGS).join(format!("parent-{child}.jsonl"))
}

/// The copy of the trunk a child works in. Beside the trunk and never inside
/// it: a copy within the source would copy itself, and the parent's baseline
/// would snapshot the children's work as if it were the human's.
pub fn child_copy(root: &Path, child: NodeId) -> PathBuf {
    root.parent()
        .unwrap_or(root)
        .join(CHILD_COPY)
        .join(child.to_string())
}

/// Where a child's before-snapshot is written down, beside its log.
fn base_path(log: &Path) -> PathBuf {
    log.with_extension("base.json")
}

/// Keep the before-snapshot the child was handed.
///
/// The landing diffs the copy against the bytes the child started from, so
/// that record has to outlive the process that made it: a child that stops for
/// want of rounds goes on later, in a run that never saw the copy being made,
/// and without this its second stretch would diff against the trunk as it
/// stands and call every earlier write its own.
fn write_base(log: &Path, base: &[(PathBuf, FileSnapshot)]) -> std::io::Result<()> {
    let named: Vec<(String, (u128, u64))> = base
        .iter()
        .map(|(path, snapshot)| (path.display().to_string(), snapshot.parts()))
        .collect();
    std::fs::write(base_path(log), serde_json::to_vec(&named)?)
}

/// The before-snapshot a child was handed, as it was written when the child was
/// spawned. `None` when the record is not there.
pub fn read_base(log: &Path) -> Option<Vec<(PathBuf, FileSnapshot)>> {
    let bytes = std::fs::read(base_path(log)).ok()?;
    let named: Vec<(String, (u128, u64))> = serde_json::from_slice(&bytes).ok()?;
    Some(
        named
            .into_iter()
            .map(|(path, (id, len))| (PathBuf::from(path), FileSnapshot::from_parts(id, len)))
            .collect(),
    )
}

/// A spawned child, the derived run it works in, and the copy it works on.
#[derive(Debug, Clone)]
pub struct Spawned {
    pub child: NodeId,
    pub log: PathBuf,
    pub workspace: PathBuf,
    /// The copy as it was handed to the child, by fingerprint. The landing
    /// diffs against this to know what the child changed, and checks the trunk
    /// against it to know whether someone else moved first.
    pub base: Vec<(PathBuf, FileSnapshot)>,
}

/// Creates child tasks under a parent, each with a derived log and a
/// workspace copy.
pub struct SubagentPool {
    dir: PathBuf,
    own: Own,
}

impl SubagentPool {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            own: Own::new(),
        }
    }

    /// Share the parent's notion of pearl's own state, so a child's copy holds
    /// the human's files and not the parent's conversation.
    pub fn with_own(mut self, own: Own) -> Self {
        self.own = own;
        self
    }

    /// Fan `parent` out into one child per title. Each child gets a log
    /// file `parent-<child>.jsonl` in a directory beside the parent's log,
    /// created empty so
    /// the subagent has its own context from the first append, and a copy of
    /// `workspace` under `children/<child>/` so its writes are its own.
    pub fn spawn(
        &self,
        queue: &mut Queue,
        parent: NodeId,
        titles: &[impl AsRef<str>],
        workspace: Option<&std::path::Path>,
    ) -> Result<Vec<Spawned>, RunnerError> {
        let mut out = Vec::new();
        for title in titles {
            let (child, _) = queue
                .add_child(parent, title.as_ref())
                .map_err(|e| RunnerError::Queue(e.to_string()))?;
            // Into a directory of their own: a child's log is part of the log
            // store, not of the human's tree, and a fan-out of ten that drops
            // ten `parent-*.jsonl` files into it looks exactly like litter to
            // someone reading `ls`. The record stays -- a child's report is
            // read back from here when the directory is reopened -- it just
            // stops sharing a directory with the work.
            let shelf = self.dir.join(CHILD_LOGS);
            std::fs::create_dir_all(&shelf).map_err(|e| RunnerError::Workspace(e.to_string()))?;
            let log = child_log(&self.dir, child);
            Store::open(&log)?;
            // The child's log sits beside the parent's log, which is usually
            // inside the parent's workspace: name it before any baseline is
            // taken.
            self.own.add(&log);
            self.own.add(log.with_extension("lock"));
            let mut copy: Option<PathBuf> = None;
            let mut base = Vec::new();
            if let Some(src) = workspace {
                // Copied and hashed in one pass: the bytes are in hand either
                // way, and the child's before-snapshot is the only other
                // thing it needs from the human's tree.
                let dest = child_copy(src, child);
                base = copy_workspace_hashed(src, &dest, &self.own)
                    .map_err(|e| RunnerError::Workspace(e.to_string()))?;
                copy = Some(dest);
            }
            // A child that spends its rounds stops with this copy in hand, and
            // the stretch that goes on has to land against the bytes this one
            // started from, not against the trunk as it stands.
            write_base(&log, &base).map_err(|e| RunnerError::Workspace(e.to_string()))?;
            self.own.add(base_path(&log));
            out.push(Spawned {
                child,
                log,
                workspace: copy.unwrap_or_default(),
                base,
            });
        }
        Ok(out)
    }
}
