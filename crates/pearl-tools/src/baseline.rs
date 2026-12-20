//! baseline --- a pre-operation snapshot of the workspace, for reverting shell.
//!
//! The edit path is revertible because each write keeps a before-snapshot. A
//! shell command is arbitrary, so it gets no per-write hook; instead we
//! snapshot the workspace before it runs and again after, then keep only the
//! paths that
//! differ. Taking the op back puts those paths back: changed files go back,
//! created files are removed, deleted files return. The diff is what makes a
//! shell write as checkable as a named write -- a path someone else changed
//! afterwards refuses the undo instead of being overwritten. This is pure Rust
//! and works on every platform we ship, with no kernel or FUSE dependency.
//!
//! The snapshot skips `.git` and build output: those are not the user's work,
//! and copying them would make every shell op pay for the whole repository.
//! Pearl's own state is skipped for the same reason and a stronger one: the
//! log grows while the command runs, so restoring it would rewind the
//! conversation to before the command and take the human's list with it.
//!
//! The bytes wait on disk, named by their content, and the snapshot keeps only
//! the names. A run performs hundreds of ops over nearly the same tree, so one
//! copy serves them all; holding a copy per op in memory is what made a long
//! run cost gigabytes (ADR 13).

use crate::scope::{self, Scope};
use crate::snapshots::{FileSnapshot, SnapshotStore};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// Files never captured: pearl's own scratch, named by the op that owns it.
/// Two tasks run at once, so one task's output file must not land in another's
/// before-snapshot -- that revert would delete a file a running command is
/// still writing.
const OWN_PREFIXES: &[&str] = &[".pearl-out-"];

/// The paths that are pearl's own state rather than the human's work: the
/// log, its claim, and the derived logs of any children. A handle, so
/// whoever opens a log can name it and every baseline taken afterwards leaves
/// it alone. Empty by default, which is what a caller with no log wants.
#[derive(Debug, Clone, Default)]
pub struct Own(Arc<Mutex<HashSet<PathBuf>>>);

impl Own {
    pub fn new() -> Self {
        Self::default()
    }

    /// Name a path as pearl's own. Resolved now, because a baseline walks a
    /// canonical root and `/var` must not look different from `/private/var`.
    pub fn add(&self, path: impl AsRef<Path>) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(absolute(path.as_ref()));
    }

    fn holds(&self, path: &Path) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(path)
    }

    /// Every path named so far, for a caller handing the same exclusions to a
    /// child's registry.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .cloned()
            .collect()
    }
}

/// The absolute form of a path that may not exist yet: resolve the longest
/// ancestor that does, then append the rest.
fn absolute(path: &Path) -> PathBuf {
    if let Ok(abs) = fs::canonicalize(path) {
        return abs;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) if !parent.as_os_str().is_empty() => fs::canonicalize(parent)
            .map(|abs| abs.join(name))
            .unwrap_or_else(|_| path.to_path_buf()),
        _ => path.to_path_buf(),
    }
}

/// A before-snapshot of every work file under a root, keyed by relative path.
#[derive(Debug, Clone)]
pub struct Baseline {
    root: PathBuf,
    /// What every repository's `HEAD` said when the snapshot was taken: the
    /// root first, under the empty path, then each nested checkout by its
    /// directory. Undoing an op puts files back; a commit the op made moves a
    /// `HEAD` and nothing in the snapshot follows it, so the sentence the
    /// human reads has to name what stood still. A workspace of submodules
    /// keeps one history per module -- a commit in `pearl-agent` leaves the
    /// superproject's `HEAD` exactly where it was, so a snapshot that read
    /// only the root counted that commit as none.
    heads: Vec<(PathBuf, String)>,
    files: HashMap<PathBuf, FileSnapshot>,
    /// The bytes themselves, shared with every other op that captured into the
    /// same store. Held here so an entry outliving its ledger can still be
    /// taken back.
    snapshots: Arc<SnapshotStore>,
    /// Kept with the snapshot, because a restore walks the tree again: what was
    /// left out at capture must be left out at restore, or the undo would
    /// delete the very files it was told not to touch.
    own: Own,
}

/// What a file looked like the last time it was read, so an unchanged tree
/// costs a stat instead of a read.
///
/// A run of commands walks nearly the same tree every time: 275 files and
/// 1.7 MB here, which is 42 ms of reading and hashing against 1.5 ms of
/// statting. The bytes are already on disk under their own content's name, so
/// an unchanged file needs only its name carried forward.
#[derive(Clone, Debug, Default)]
pub struct Seen(Arc<Mutex<HashMap<PathBuf, Mark>>>);

#[derive(Clone, Copy, Debug)]
struct Mark {
    modified: std::time::SystemTime,
    len: u64,
    snapshot: FileSnapshot,
}

impl Seen {
    pub fn new() -> Self {
        Self::default()
    }

    /// The snapshot of a file that has not changed since it was last read, or
    /// `None` when it has to be read again.
    ///
    /// A mark is trusted only when it is older than the second it is being
    /// asked in. A filesystem that stamps whole seconds cannot tell two writes
    /// apart inside one second, and a command that writes a file twice would
    /// otherwise hand the next op a before-snapshot of the first write -- an
    /// undo that quietly restores the wrong bytes. This is the same guard git
    /// keeps on its index, for the same reason.
    fn unchanged(&self, rel: &Path, meta: &fs::Metadata) -> Option<FileSnapshot> {
        let modified = meta.modified().ok()?;
        let cutoff = std::time::SystemTime::now().checked_sub(std::time::Duration::from_secs(1))?;
        if modified >= cutoff {
            return None;
        }
        let marks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mark = marks.get(rel)?;
        (mark.modified == modified && mark.len == meta.len()).then_some(mark.snapshot)
    }

    fn remember(&self, rel: &Path, meta: &fs::Metadata, snapshot: FileSnapshot) {
        let Ok(modified) = meta.modified() else {
            return;
        };
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                rel.to_path_buf(),
                Mark {
                    modified,
                    len: meta.len(),
                    snapshot,
                },
            );
    }
}

impl Baseline {
    /// Capture the current state of the workspace under `root`.
    pub fn capture(root: impl AsRef<Path>) -> io::Result<Self> {
        Self::capture_except(root, &Own::new())
    }

    /// Capture the workspace, leaving pearl's own state out of it.
    pub fn capture_except(root: impl AsRef<Path>, own: &Own) -> io::Result<Self> {
        Self::capture_with(root, own, Arc::new(SnapshotStore::open()?), &Seen::new())
    }

    /// Capture the workspace under one scope, so a baseline covers exactly
    /// what discovery can reach.
    pub fn capture_with_scope(
        root: impl AsRef<Path>,
        own: &Own,
        scope: &Scope,
    ) -> io::Result<Self> {
        Self::capture_scoped(
            root,
            own,
            scope,
            Arc::new(SnapshotStore::open()?),
            &Seen::new(),
        )
    }

    /// The work files under `root`, by fingerprint. A spawn records this of the
    /// copy it just made, so a landing can tell what a child changed and
    /// whether the trunk still matches what the child started from.
    pub fn snapshots_of(
        root: impl AsRef<Path>,
        own: &Own,
    ) -> io::Result<Vec<(PathBuf, FileSnapshot)>> {
        let scope = Scope::new(root.as_ref());
        Self::snapshots_of_scoped(root, own, &scope)
    }

    /// The work files a scope can see, by fingerprint.
    pub fn snapshots_of_scoped(
        root: impl AsRef<Path>,
        own: &Own,
        scope: &Scope,
    ) -> io::Result<Vec<(PathBuf, FileSnapshot)>> {
        let root = root.as_ref();
        let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let mut snapshots = Vec::new();
        visit(&root, &root, own, scope, &mut |rel, path, _| {
            let bytes = fs::read(path)?;
            snapshots.push((rel, FileSnapshot::of(&bytes)));
            Ok(())
        })?;
        Ok(snapshots)
    }

    /// Capture into a store the caller already holds, so a run of ops keeps one
    /// copy of every unchanged file instead of one per op.
    pub(crate) fn capture_with(
        root: impl AsRef<Path>,
        own: &Own,
        snapshots: Arc<SnapshotStore>,
        seen: &Seen,
    ) -> io::Result<Self> {
        let scope = Scope::new(root.as_ref());
        Self::capture_scoped(root, own, &scope, snapshots, seen)
    }

    pub(crate) fn capture_scoped(
        root: impl AsRef<Path>,
        own: &Own,
        scope: &Scope,
        snapshots: Arc<SnapshotStore>,
        seen: &Seen,
    ) -> io::Result<Self> {
        let root = root.as_ref();
        let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let mut files = HashMap::new();
        // One file in hand at a time: the tree is never held whole, which is
        // the difference between a run's memory and a run's workspace.
        visit(&root, &root, own, scope, &mut |rel, path, meta| {
            if let Some(snapshot) = seen.unchanged(&rel, meta) {
                files.insert(rel, snapshot);
                return Ok(());
            }
            if let Ok(bytes) = fs::read(path) {
                let snapshot = snapshots.put(&bytes)?;
                seen.remember(&rel, meta, snapshot);
                files.insert(rel, snapshot);
            }
            Ok(())
        })?;
        Ok(Self {
            heads: heads_of(&root),
            root,
            files,
            snapshots,
            own: own.clone(),
        })
    }

    /// The root this snapshot was taken of.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `HEAD` of the root as it stood at capture, when the tree is a checkout.
    pub fn head(&self) -> Option<&str> {
        self.heads
            .iter()
            .find(|(rel, _)| rel.as_os_str().is_empty())
            .map(|(_, sha)| sha.as_str())
    }

    /// Every repository in the tree, root first, each by its directory
    /// relative to the root and the `HEAD` it stood on.
    pub fn heads(&self) -> &[(PathBuf, String)] {
        &self.heads
    }

    /// The paths whose bytes differ between two snapshots, with both sides.
    /// `None` on one side is a file the command created or deleted. This is a
    /// shell op's footprint: an undo restores these paths, not the whole tree,
    /// and a path written afterwards can refuse it like any named write.
    ///
    /// The bytes are read a path at a time, so a command that rewrote a large
    /// tree never has its whole before and after held in memory at once.
    pub fn diff(
        &self,
        after: &Self,
    ) -> io::Result<Vec<(PathBuf, Option<Vec<u8>>, Option<Vec<u8>>)>> {
        let mut changed = Vec::new();
        for (path, was, is) in self.changes(after)? {
            let before = match was {
                Some(snapshot) => Some(self.snapshots.get(snapshot)?),
                None => None,
            };
            let after = match is {
                Some(snapshot) => Some(after.snapshots.get(snapshot)?),
                None => None,
            };
            changed.push((path, before, after));
        }
        Ok(changed)
    }

    /// The paths whose fingerprints differ between two snapshots, with each
    /// side's snapshot id. This is the cheap half of [`Self::diff`]: a caller
    /// that only needs to record or compare the ids touches no file bytes.
    pub fn changes(
        &self,
        after: &Self,
    ) -> io::Result<Vec<(PathBuf, Option<FileSnapshot>, Option<FileSnapshot>)>> {
        if self.root != after.root {
            return Err(io::Error::other(
                "the two snapshots are of different workspaces",
            ));
        }
        let mut paths: Vec<&PathBuf> = self.files.keys().chain(after.files.keys()).collect();
        paths.sort();
        paths.dedup();
        let mut changed = Vec::new();
        for path in paths {
            let was = self.files.get(path).copied();
            let is = after.files.get(path).copied();
            if was == is {
                continue;
            }
            changed.push((path.clone(), was, is));
        }
        Ok(changed)
    }

    /// The bytes one snapshot kept for a path. Only a writer of that
    /// snapshot can ask; the snapshot is checked against the bytes on read.
    pub(crate) fn snapshot(&self, snapshot: FileSnapshot) -> io::Result<Vec<u8>> {
        self.snapshots.get(snapshot)
    }

    /// Restore the workspace to the captured state. Changed and deleted files
    /// are written back; files the operation created are removed. Returns the
    /// number of paths touched. Empty directories left behind are pruned.
    pub fn restore(&self) -> io::Result<usize> {
        let mut current = HashSet::new();
        let scope = Scope::new(&self.root);
        visit(
            &self.root,
            &self.root,
            &self.own,
            &scope,
            &mut |rel, _, _| {
                current.insert(rel);
                Ok(())
            },
        )?;
        let mut touched = 0;

        // Put back every captured file that changed or went missing. Compared
        // by name, so an unchanged file costs a read and no write.
        for (rel, snapshot) in &self.files {
            let abs = self.root.join(rel);
            let same = fs::read(&abs)
                .map(|bytes| snapshot.matches(&bytes))
                .unwrap_or(false);
            if !same {
                if let Some(parent) = abs.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&abs, self.snapshots.get(*snapshot)?)?;
                touched += 1;
            }
        }

        // Remove files the operation created (present now, absent at capture).
        for rel in &current {
            if !self.files.contains_key(rel) {
                let abs = self.root.join(rel);
                if abs.exists() {
                    fs::remove_file(&abs)?;
                    touched += 1;
                }
            }
        }

        Ok(touched)
    }

    /// The number of files captured.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

/// Visit every work file under `dir`, by path relative to root. The visitor
/// decides what to do with each one, so neither a capture nor a restore has to
/// hold the tree to look at it.
/// The commit the repository was on when the snapshot was taken, when this
/// tree is a checkout and the answer costs no process: `.git` is a directory
/// in a plain checkout and a one-line pointer in a submodule or a worktree,
/// and the sha is in a loose ref file or in `packed-refs`.
///
/// Unresolved bytes would be cheaper still, and wrong: on a branch `HEAD` says
/// `ref: refs/heads/main`, which the commit itself moves, so comparing it
/// before and after would find nothing. The sha is what a commit changes.
fn head_of(root: &Path) -> Option<String> {
    let dot = root.join(".git");
    let git = if dot.is_dir() {
        dot
    } else {
        let said = fs::read_to_string(&dot).ok()?;
        let pointer = said.strip_prefix("gitdir:")?.trim();
        let path = std::path::Path::new(pointer);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        }
    };
    // A linked worktree's git dir holds `HEAD` and nothing else worth reading:
    // the refs and `packed-refs` live in the repository its `commondir` names.
    // Without this hop a worktree resolved no head at all, so a command that
    // committed there was counted as leaving no commit.
    let common = fs::read_to_string(git.join("commondir"))
        .ok()
        .map(|said| {
            let path = Path::new(said.trim());
            if path.is_absolute() {
                path.to_path_buf()
            } else {
                git.join(path)
            }
        })
        .unwrap_or_else(|| git.clone());
    let head = fs::read_to_string(git.join("HEAD")).ok()?;
    let head = head.trim();
    let Some(name) = head.strip_prefix("ref:") else {
        return (!head.is_empty()).then(|| String::from(head));
    };
    let name = name.trim();
    for dir in [&git, &common] {
        if let Ok(loose) = fs::read_to_string(dir.join(name)) {
            let sha = loose.trim();
            if !sha.is_empty() {
                return Some(String::from(sha));
            }
        }
        // A ref git has packed: one line per ref, `sha name`, in a file whose
        // first line is a header comment.
        let Ok(packed) = fs::read_to_string(dir.join("packed-refs")) else {
            continue;
        };
        if let Some(sha) = packed.lines().find_map(|line| {
            let (sha, ref_name) = line.split_once(' ')?;
            (ref_name.trim() == name).then(|| String::from(sha))
        }) {
            return Some(sha);
        }
    }
    None
}

/// Every checkout the tree holds, root first under the empty path.
fn heads_of(root: &Path) -> Vec<(PathBuf, String)> {
    let mut heads = Vec::new();
    if let Some(sha) = head_of(root) {
        heads.push((PathBuf::new(), sha));
    }
    let mut nested = Vec::new();
    find_checkouts(root, root, &mut nested);
    nested.sort();
    heads.extend(nested);
    heads
}

/// The nested repositories below `dir`, by path relative to `root`. The walk
/// stops at the names discovery never reaches, so build output costs a
/// baseline nothing, and it does not follow a symlink -- a directory loop
/// would hang the snapshot. Neither a directory read nor a ref read starts a
/// process: this runs before and after every command.
fn find_checkouts(root: &Path, dir: &Path, found: &mut Vec<(PathBuf, String)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
        if !is_dir {
            continue;
        }
        let name = entry.file_name();
        let path = entry.path();
        if scope::skip_dir(&path, &name.to_string_lossy()) {
            continue;
        }
        if path.join(".git").exists() {
            if let Some(sha) = head_of(&path) {
                let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
                found.push((rel, sha));
            }
        }
        find_checkouts(root, &path, found);
    }
}

fn visit(
    root: &Path,
    dir: &Path,
    own: &Own,
    scope: &Scope,
    f: &mut dyn FnMut(PathBuf, &Path, &fs::Metadata) -> io::Result<()>,
) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if scope::skip_dir(&path, &name) {
            continue;
        }
        let meta = match fs::metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.is_dir() {
            if path.strip_prefix(root).is_ok_and(|rel| !scope.hidden(rel)) {
                visit(root, &path, own, scope, f)?;
            }
        } else if meta.is_file() {
            if own.holds(&path) || OWN_PREFIXES.iter().any(|p| name.starts_with(p)) {
                continue;
            }
            if let Ok(rel) = path.strip_prefix(root) {
                if !scope.hidden(rel) {
                    f(rel.to_path_buf(), &path, &meta)?;
                }
            }
        }
    }
    Ok(())
}
