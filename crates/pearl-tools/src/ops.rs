//! ops --- the ledger of writes that can still be taken back.
//!
//! A write is only proved where a snapshot can take it back (ADR 16), and the
//! promise is the human's, not the model's: taking a write back must not need
//! the model's cooperation or a running round. So the ledger is a handle, like
//! the queue and the settings -- the runner records into it and the surface
//! restores from it, without asking the loop for permission.

use crate::baseline::{Baseline, Own, Seen};
use crate::scope::{Scope, skip_name};
use crate::snapshots::{FileSnapshot, Kept, SnapshotStore};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// What an op left behind: the paths a shell command changed, or one file's
/// two sides. Every entry keeps a path's two sides, so taking an op back needs
/// no tree at all and a path written afterwards can refuse it (ADR 28).
#[derive(Debug)]
enum Entry {
    Shell {
        task: String,
        label: String,
        files: Vec<Landed>,
        root: PathBuf,
        head: Option<String>,
        /// How many commits this command left, in the root repository and in
        /// every nested checkout it committed in, measured once when the op is
        /// recorded: the two snapshots already hold both ends of the range,
        /// and a later question about a row would have to ask git again for a
        /// range no snapshot covers any more. `None` when the tree cannot say
        /// -- no repository, or a `HEAD` the snapshot did not read.
        commits: Option<u32>,
        /// The nested checkouts whose `HEAD` moved while this command ran: the
        /// directory relative to `root`, and the `HEAD` before it. A workspace
        /// of submodules keeps one history per module, so a commit in
        /// `pearl-agent` leaves the root's `HEAD` alone; without this the undo
        /// sentence said no commit had landed.
        moved: Vec<(PathBuf, String)>,
    },
    File {
        task: String,
        label: String,
        path: PathBuf,
        /// What the file held before the op, spilled beside the log
        /// instead of held here: a two megabyte file written twenty times is
        /// forty megabytes of before-snapshots, and the human's undo is worth
        /// them only on disk until they ask for one.
        before: Kept,
        /// What the op wrote, as a fingerprint. The conflict check reads the
        /// file either way, so nothing is saved by keeping a copy of it.
        after: FileSnapshot,
    },
    /// A child's work applied to the trunk as one op. Every path it changed is
    /// kept together, so one undo puts all of them back and a file someone
    /// wrote afterwards refuses the whole landing rather than half of it
    /// (ADR 48: a landing is one op or it is not a landing).
    Landing {
        task: String,
        label: String,
        files: Vec<Landed>,
    },
}

/// One file a landing changed: what it held before, and what the landing left.
#[derive(Debug)]
struct Landed {
    path: PathBuf,
    before: Kept,
    /// `None` when the landing removed the file.
    after: Option<FileSnapshot>,
}

/// How many paths a note names before it summarises the rest.
const ELSEWHERE_NAMES: usize = 8;
/// How many characters a note may spend on the flat list of paths.
const ELSEWHERE_CHARS: usize = 1_200;

fn paths_to_note(paths: &[PathBuf]) -> Option<String> {
    // Machinery is not another line's work. A cargo target directory changes
    // by the thousand on every build, and naming those paths once cost a row
    // 140k tokens of context and a fold on every round.
    let mut kept: Vec<&PathBuf> = paths
        .iter()
        .filter(|path| {
            !path
                .components()
                .any(|c| c.as_os_str().to_str().is_some_and(skip_name))
        })
        .collect();
    if kept.is_empty() {
        return None;
    }
    kept.sort();
    kept.dedup();
    let names: Vec<String> = kept.iter().map(|p| p.display().to_string()).collect();
    let flat = format!(
        "elsewhere in this workspace, other work changed {}",
        names.join(", ")
    );
    if names.len() <= ELSEWHERE_NAMES && flat.len() <= ELSEWHERE_CHARS {
        return Some(flat);
    }
    // Too many paths to spell out: name the first few and group the rest
    // under the directory they share, so the model still knows what moved
    // without paying a token for every file.
    let prefix = common_prefix(&kept);
    let head = "elsewhere in this workspace, other work changed ";
    let mut shown: Vec<String> = Vec::new();
    let mut used = head.len();
    for name in &names {
        let add = name.len() + if shown.is_empty() { 0 } else { 2 };
        if shown.len() >= ELSEWHERE_NAMES || (used + add > ELSEWHERE_CHARS && !shown.is_empty()) {
            break;
        }
        shown.push(name.clone());
        used += add;
    }
    let rest = &kept[shown.len()..];
    let mut groups: HashMap<&str, usize> = HashMap::new();
    for path in rest {
        let rel = path.strip_prefix(&prefix).unwrap_or(path);
        let key = rel
            .parent()
            .and_then(|p| p.components().next())
            .and_then(|c| c.as_os_str().to_str())
            .filter(|dir| !dir.is_empty() && *dir != ".")
            .unwrap_or(".");
        *groups.entry(key).or_default() += 1;
    }
    let mut grouped: Vec<(&str, usize)> = groups.into_iter().collect();
    grouped.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let mut locations: Vec<String> = grouped
        .iter()
        .take(4)
        .map(|(dir, n)| format!("{dir} ({n})"))
        .collect();
    if grouped.len() > 4 {
        locations.push(format!("{} other places", grouped.len() - 4));
    }
    Some(format!(
        "{head}{}, and {} more under {}",
        shown.join(", "),
        rest.len(),
        locations.join(", ")
    ))
}

/// The deepest directory every path shares, so a grouped note names a path
/// relative to the workspace's own root rather than repeating it.
fn common_prefix(paths: &[&PathBuf]) -> PathBuf {
    let mut prefix = paths.first().map(|p| p.to_path_buf()).unwrap_or_default();
    for path in paths.iter().skip(1) {
        while !path.starts_with(&prefix) {
            if !prefix.pop() {
                break;
            }
        }
    }
    prefix
}

impl Entry {
    fn label(&self) -> &str {
        match self {
            Entry::Shell { label, .. }
            | Entry::File { label, .. }
            | Entry::Landing { label, .. } => label,
        }
    }

    fn task(&self) -> &str {
        match self {
            Entry::Shell { task, .. } | Entry::File { task, .. } | Entry::Landing { task, .. } => {
                task
            }
        }
    }
}

#[derive(Debug, Default)]
struct Ledger {
    entries: HashMap<u64, Entry>,
    /// Where the before-snapshots wait, opened on the first capture and shared
    /// by every op after it: a run over an unchanged tree keeps one copy of
    /// each file, not one per command. Dropped with the ledger, which takes the
    /// directory with it.
    snapshots: Option<Arc<SnapshotStore>>,
    /// What each file looked like when it was last read, so a run of commands
    /// over an unchanged tree stats it instead of reading it again.
    seen: Seen,
    /// The next id, kept here rather than in a tool registry: two tasks run on
    /// two registries over one ledger, and ids that restart at zero would let
    /// one task's op 0 stand in for the other's.
    next: u64,
}

/// What taking an op back did, and what it left standing.
///
/// The two are different claims and the sentence has to keep them apart:
/// restoring files is this undo's whole job, and a commit an op made is git's
/// history, which no file snapshot covers (ADR 13 skips `.git` on purpose).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Undone {
    /// Paths put back by the restore.
    pub paths: usize,
    /// Commits the repository took on since the op's snapshot, when that is a
    /// question the tree can answer.
    pub commits: Option<u32>,
}

impl Undone {
    /// The half of the sentence nobody would otherwise read: what this undo
    /// did not touch. Empty when nothing moved under git.
    pub fn note(&self) -> String {
        match self.commits {
            Some(0) | None => String::new(),
            Some(1) => String::from("; 1 commit landed since, and this does not undo a commit"),
            Some(n) => format!("; {n} commits landed since, and this does not undo a commit"),
        }
    }
}

/// How many commits `HEAD` has taken on since `head`, when the tree can say.
///
/// Only asked after a revert found `HEAD` moved, so the process costs nothing
/// on the ordinary path. `head` is whatever the snapshot read -- `ref: …` or a
/// bare sha -- and git reads both, so neither side is resolved here.
fn commits_since(root: &Path, head: Option<&str>) -> Option<u32> {
    commits_between(root, head?, "HEAD")
}

/// How many commits a command left, across every repository the two
/// snapshots read a `HEAD` from: the root, then each nested checkout whose
/// `HEAD` moved. `None` when nothing could be measured at all.
fn commits_of_heads(root: &Path, head: Option<&str>, moved: &[(PathBuf, String)]) -> Option<u32> {
    let mut total = None;
    let mut add = |n: Option<u32>| {
        if let Some(n) = n {
            total = Some(total.unwrap_or(0) + n);
        }
    };
    add(commits_since(root, head));
    for (rel, from) in moved {
        add(commits_since(&root.join(rel), Some(from)));
    }
    total
}

/// The nested checkouts the two snapshots read different `HEAD`s for, root
/// excluded: the root's own head is carried beside them.
fn moved_heads(before: &Baseline, after: &Baseline) -> Vec<(PathBuf, String)> {
    after
        .heads()
        .iter()
        .filter(|(rel, _)| !rel.as_os_str().is_empty())
        .filter_map(|(rel, to)| {
            let (_, from) = before.heads().iter().find(|(was, _)| was == rel)?;
            (from != to).then(|| (rel.clone(), from.clone()))
        })
        .collect()
}

/// How many commits lie in `from..to`, when git can count them.
///
/// `from` is whatever the snapshot read -- a sha, since `head_of` resolves the
/// ref -- and `to` is either `HEAD` or the sha the command left, so neither
/// side is resolved here. A range whose two ends are the same sha is no range
/// at all: the answer is zero and git is never started, which is the ordinary
/// path for a command that committed nothing.
fn commits_between(root: &Path, from: &str, to: &str) -> Option<u32> {
    let from = from.strip_prefix("ref:").map(str::trim).unwrap_or(from);
    if from == to {
        return Some(0);
    }
    let out = crate::git_command()
        .arg("-C")
        .arg(root)
        .args(["rev-list", "--count", &format!("{from}..{to}")])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().parse().ok())
        .flatten()
}

/// The ops that can still be undone, shared by whoever writes and whoever
/// takes it back.
#[derive(Debug, Clone, Default)]
pub struct Ops {
    ledger: Arc<Mutex<Ledger>>,
    /// The same discovery rule the surface edits and the search tool reads.
    /// A baseline taken for an undo covers what the agent can reach.
    scope: Scope,
}

impl Ops {
    pub fn new() -> Self {
        Self::default()
    }

    /// Share one scope between the surface and the runner's baselines.
    pub fn with_scope(mut self, scope: Scope) -> Self {
        self.scope = scope;
        self
    }

    /// The scope the ledger captures under.
    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    fn ledger(&self) -> MutexGuard<'_, Ledger> {
        self.ledger.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Capture a workspace into this ledger's own store, so the ops recorded
    /// afterwards share one copy of every unchanged file. Capture before the
    /// command runs; `record` after it.
    pub fn capture(&self, root: impl AsRef<Path>, own: &Own) -> io::Result<Baseline> {
        let mut ledger = self.ledger();
        if ledger.snapshots.is_none() {
            ledger.snapshots = Some(Arc::new(SnapshotStore::open()?));
        }
        let snapshots = ledger.snapshots.clone().expect("just opened");
        let seen = ledger.seen.clone();
        drop(ledger);
        Baseline::capture_scoped(root, own, &self.scope, snapshots, &seen)
    }

    /// The next free op id, so a writer never has to own a counter.
    pub fn next_op(&self) -> u64 {
        let mut ledger = self.ledger();
        let op = ledger.next;
        ledger.next += 1;
        op
    }

    /// Record the paths a shell op actually changed, from snapshots taken on
    /// either side of the command. The whole tree is captured twice; only the
    /// difference is kept, so an undo can name each path and refuse one that
    /// somebody wrote afterwards. `root` and `head` stay for the sentence
    /// about commits the undo does not reach.
    pub fn record_shell(
        &self,
        op: u64,
        task: impl Into<String>,
        label: impl Into<String>,
        before: &Baseline,
        after: &Baseline,
    ) -> io::Result<()> {
        let changes = before.changes(after)?;
        let snapshots = self.snapshots();
        // A snapshot names paths relative to its root; the rest of the ledger
        // names them absolutely, because an undo reads them from the process's
        // working directory, not the workspace the command ran in.
        let root = before.root();
        // A command that committed nothing leaves `HEAD` where it was, and a
        // row of them costs no process: the snapshot already read both ends.
        // A commit in a nested checkout leaves the root's `HEAD` exactly where
        // it was, so both ends are compared per repository, not at the root
        // alone.
        let moved = moved_heads(before, after);
        let commits = commits_of_heads(root, before.head(), &moved);
        // A path at a time: the snapshot store already holds the bytes, so
        // only a store that does not have them pays for reading them, and
        // never more than one file's bytes are in memory at once.
        let mut files = Vec::with_capacity(changes.len());
        for (path, was, is) in changes {
            let before = match was {
                None => Kept::Nothing,
                Some(snapshot)
                    if snapshots
                        .as_deref()
                        .is_some_and(|store| store.holds(snapshot)) =>
                {
                    Kept::At(snapshot)
                }
                Some(snapshot) => {
                    let bytes = before.snapshot(snapshot)?;
                    Kept::save(snapshots.as_deref(), Some(bytes))
                }
            };
            files.push(Landed {
                path: root.join(path),
                before,
                after: is,
            });
        }
        self.ledger().entries.insert(
            op,
            Entry::Shell {
                task: task.into(),
                label: label.into(),
                files,
                root: before.root().to_path_buf(),
                head: before.head().map(str::to_string),
                commits,
                moved,
            },
        );
        Ok(())
    }

    /// Record one file's two sides, so an edit or a write can be taken back
    /// like a command. `before` is `None` when the tool created the file.
    pub fn record_file(
        &self,
        op: u64,
        task: impl Into<String>,
        label: impl Into<String>,
        path: PathBuf,
        before: Option<Vec<u8>>,
        after: Vec<u8>,
    ) {
        let snapshots = {
            let mut ledger = self.ledger();
            if ledger.snapshots.is_none() {
                ledger.snapshots = SnapshotStore::open().ok().map(Arc::new);
            }
            ledger.snapshots.clone()
        };
        let before = Kept::save(snapshots.as_deref(), before);
        self.ledger().entries.insert(
            op,
            Entry::File {
                task: task.into(),
                label: label.into(),
                path,
                before,
                after: FileSnapshot::of(&after),
            },
        );
    }

    /// Record a landing: the files a child's work left in the trunk, as one
    /// op so one undo takes back all of them. Each file is
    /// `(path, before, after)`; a `None` before is a file the landing created,
    /// a `None` after one it removed.
    pub fn record_landing(
        &self,
        op: u64,
        task: impl Into<String>,
        label: impl Into<String>,
        files: Vec<(PathBuf, Option<Vec<u8>>, Option<Vec<u8>>)>,
    ) {
        let snapshots = self.snapshots();
        let files = files
            .into_iter()
            .map(|(path, before, after)| Landed {
                path,
                before: Kept::save(snapshots.as_deref(), before),
                after: after.as_deref().map(FileSnapshot::of),
            })
            .collect();
        self.ledger().entries.insert(
            op,
            Entry::Landing {
                task: task.into(),
                label: label.into(),
                files,
            },
        );
    }

    /// The store the before-snapshots wait in, opened on first use. A file tool
    /// keeps its snapshot in the same one, so the same bytes are one blob.
    pub fn snapshots(&self) -> Option<Arc<SnapshotStore>> {
        let mut ledger = self.ledger();
        if ledger.snapshots.is_none() {
            ledger.snapshots = SnapshotStore::open().ok().map(Arc::new);
        }
        ledger.snapshots.clone()
    }

    /// The live ops, oldest first, with what they were.
    pub fn list(&self) -> Vec<(u64, String)> {
        let ledger = self.ledger();
        let mut ops: Vec<(u64, String)> = ledger
            .entries
            .iter()
            .map(|(id, entry)| (*id, entry.label().to_string()))
            .collect();
        ops.sort_by_key(|(id, _)| *id);
        ops
    }

    /// What one task touched, as words a screen can show: the paths a named
    /// write or a command actually changed, oldest first, and how many of
    /// those rounds were commands. A command no longer hides its paths behind
    /// a whole-tree snapshot; every path here is one the undo can name and
    /// check.
    pub fn report(&self, tasks: &[String]) -> Option<String> {
        let ledger = self.ledger();
        let mut ops: Vec<(u64, &Entry)> = ledger
            .entries
            .iter()
            .filter(|(_, entry)| tasks.iter().any(|t| entry.task() == t.as_str()))
            .map(|(id, entry)| (*id, entry))
            .collect();
        ops.sort_by_key(|(id, _)| *id);
        if ops.is_empty() {
            return None;
        }
        let mut out = String::from("what this task touched\n\n");
        let mut commands = 0;
        let mut files = 0;
        for (_, entry) in &ops {
            match entry {
                Entry::File { path, .. } => {
                    files += 1;
                    out.push_str(&format!("{}\n", path.display()));
                }
                Entry::Shell {
                    label,
                    files: touched,
                    ..
                } => {
                    commands += 1;
                    out.push_str(&format!("{label} ({} file(s))\n", touched.len()));
                    for file in touched {
                        files += 1;
                        out.push_str(&format!("{}\n", file.path.display()));
                    }
                }
                Entry::Landing {
                    label,
                    files: landed,
                    ..
                } => {
                    out.push_str(&format!("{label} ({} file(s))\n", landed.len()));
                    for file in landed {
                        files += 1;
                        out.push_str(&format!("{}\n", file.path.display()));
                    }
                }
            }
        }
        out.push_str(&format!(
            "\n{files} file(s) touched, {commands} command(s)\n"
        ));
        Some(out)
    }

    /// Take the newest op back, naming what it was so the human can match it
    /// against what they saw. `None` when nothing is left to undo.
    /// What other work in this workspace has touched since `own` last did.
    ///
    /// A topic scopes the conversation, not the files: two lines of work share
    /// one tree, so a task that starts after another line of work has written
    /// needs to be told which paths moved, or it will read a file as it was.
    pub fn elsewhere(&self, own: &[String]) -> Option<String> {
        let mine = self.last_of(own);
        // `foreign_paths` reports at `after` and newer; the note has always
        // meant writes strictly after the last one this line made.
        let (_, paths) = self.foreign_paths(own, mine.saturating_add(1));
        paths_to_note(&paths)
    }

    /// The newest op id in the ledger, as a point to read forward from. A
    /// fresh ledger reports zero, so a row starting now hears about every
    /// write that lands from here on and none that came before it.
    pub fn high_water(&self) -> u64 {
        self.ledger().next
    }

    /// What other work wrote after `after`, and the new point to read from.
    ///
    /// A row that spans many rounds asks this each round: a write that lands
    /// mid-row reaches the model in the very next request, instead of waiting
    /// for the one note the row was given when it began. The watermark is the
    /// op id, so a write is named once -- a line that keeps writing does not
    /// make the reader pay for the same sentence every round.
    pub fn elsewhere_since(&self, own: &[String], after: u64) -> (u64, Option<String>) {
        let (high, paths) = self.foreign_paths(own, after);
        let note = paths_to_note(&paths);
        (high, note)
    }

    /// Paths a commit between two snapshots touched that `own` never wrote.
    ///
    /// Two lines share one trunk, so a `git add .` in one line can sweep up
    /// another line's uncommitted file. The commit has landed and the undo
    /// does not reach it, so the paths it carried have to be named while the
    /// row is still being read. Git says what the range of commits touched;
    /// the ledger says which of those paths this line's rows actually wrote.
    pub fn carried_by_commit(
        &self,
        root: &Path,
        from: Option<&str>,
        to: Option<&str>,
        own: &[String],
    ) -> Vec<PathBuf> {
        let (Some(from), Some(to)) = (from, to) else {
            return Vec::new();
        };
        if from == to {
            return Vec::new();
        }
        let out = crate::git_command()
            .arg("-C")
            .arg(root)
            .args(["diff", "--name-only", &format!("{from}..{to}")])
            .output();
        let Ok(out) = out else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        // A topic's rows share one line of work, so a commit carrying a
        // sibling row's file is not carrying a foreign one.
        let mut mine: Vec<String> = Vec::new();
        for task in own {
            for path in self.paths_of(task, root) {
                if !mine.contains(&path) {
                    mine.push(path);
                }
            }
        }
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|name| !name.is_empty())
            .filter(|name| !mine.iter().any(|path| path == name))
            .map(PathBuf::from)
            .collect()
    }

    /// The largest op id belonging to `own`, or zero when it wrote nothing.
    fn last_of(&self, own: &[String]) -> u64 {
        self.ledger()
            .entries
            .iter()
            .filter(|(_, entry)| own.iter().any(|task| task == entry.task()))
            .map(|(id, _)| *id)
            .max()
            .unwrap_or(0)
    }

    /// Foreign paths written after `after`, with the ledger's new high water.
    /// Foreign paths at an op id of `after` or newer. `after` is the next
    /// free op id, so the watermark handed back by one call is exactly the
    /// point the next call reads from -- no write at the boundary is skipped
    /// or named twice.
    fn foreign_paths(&self, own: &[String], after: u64) -> (u64, Vec<PathBuf>) {
        let ledger = self.ledger();
        let high = ledger.next;
        let mut paths: Vec<&PathBuf> = Vec::new();
        let mut seen: HashSet<&PathBuf> = HashSet::new();
        for (id, entry) in &ledger.entries {
            if *id < after || own.iter().any(|task| task == entry.task()) {
                continue;
            }
            match entry {
                Entry::File { path, .. } => {
                    if seen.insert(path) {
                        paths.push(path);
                    }
                }
                Entry::Landing { files, .. } | Entry::Shell { files, .. } => {
                    for file in files {
                        if seen.insert(&file.path) {
                            paths.push(&file.path);
                        }
                    }
                }
            }
        }
        (high, paths.into_iter().cloned().collect())
    }

    /// True when a path has been written by a task outside `own`.
    ///
    /// A lightweight line shares the trunk with every other line. The ledger
    /// is the only record of whose write is whose: before a file tool
    /// overwrites a path, this says whether that path belongs to another
    /// line, so the write can be refused while the file is still intact.
    pub fn written_elsewhere(&self, root: &Path, path: &Path, own: &[String]) -> bool {
        let name = relative_name(root, &path.to_path_buf());
        self.ledger().entries.iter().any(|(_, entry)| {
            if own.iter().any(|task| task == entry.task()) {
                return false;
            }
            match entry {
                Entry::File { path: wrote, .. } => relative_name(root, wrote) == name,
                Entry::Shell { files, .. } | Entry::Landing { files, .. } => files
                    .iter()
                    .any(|file| relative_name(root, &file.path) == name),
            }
        })
    }

    /// The work files one task wrote, named relative to `root`, oldest write
    /// first and without repeats.
    ///
    /// A topic is a serial conversation, not a private tree: two lines share
    /// one trunk, so a whole-tree comparison taken across a row would name
    /// paths another line wrote while this one was reading. The ledger already
    /// records the task that made each write, and those are the paths a report
    /// can honestly put on this row. This is the same set `report` names and
    /// the undo can check (ADR 88).
    pub fn paths_of(&self, task: &str, root: &std::path::Path) -> Vec<String> {
        let ledger = self.ledger();
        let mut ops: Vec<(u64, &Entry)> = ledger
            .entries
            .iter()
            .filter(|(_, entry)| entry.task() == task)
            .map(|(id, entry)| (*id, entry))
            .collect();
        ops.sort_by_key(|(id, _)| *id);
        // A shell's paths are anchored to the canonical tree its baseline
        // captured (`/private/var/...` on macOS); a file tool's are anchored
        // to the workspace path the launch was given (`/var/...`, the same
        // directory through a symlink). Neither spelling is wrong, but a
        // report must show one name for one file. Try both roots, then a
        // canonicalised path, and only keep the whole spelling if a path has
        // been removed and cannot be resolved any other way.
        let mut paths: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut push = |path: &PathBuf| {
            let name = relative_name(root, path);
            if std::path::Path::new(&name)
                .components()
                .any(|c| c.as_os_str().to_str().is_some_and(skip_name))
            {
                return;
            }
            if seen.insert(name.clone()) {
                paths.push(name);
            }
        };
        for (_, entry) in &ops {
            match entry {
                Entry::File { path, .. } => push(path),
                Entry::Shell { files, .. } | Entry::Landing { files, .. } => {
                    for file in files {
                        push(&file.path);
                    }
                }
            }
        }
        paths
    }

    /// How many commits this task's commands left in the repository, when
    /// any of them could be measured. `None` for a row with no command at
    /// all, or one whose `HEAD` the snapshots could not read: a row that only
    /// wrote files through a tool commits nothing, and saying `Some(0)` there
    /// would claim a measurement nobody made.
    pub fn commits_of(&self, task: &str) -> Option<u32> {
        let ledger = self.ledger();
        let mut saw_shell = false;
        let mut total = 0;
        for entry in ledger.entries.values().filter(|e| e.task() == task) {
            if let Entry::Shell { commits, .. } = entry {
                saw_shell = true;
                total += commits.unwrap_or(0);
            }
        }
        saw_shell.then_some(total)
    }

    /// Take every write this row made back, in the order they landed.
    ///
    /// A row is the unit of undo (ADR 66): one op at a time was a promise no
    /// human could keep, because the row's own later ops overwrite what the
    /// earlier ones would restore -- undoing the third of four writes leaves
    /// the file holding the second, and the surface has no way to say so. What
    /// a human means by "take that back" is the row.
    ///
    /// The entries are restored newest first, so the earliest before-snapshot
    /// is the one the row is left in -- the tree as the row found it. A path
    /// the human (or another writer) touched after this row wrote it stops the
    /// whole undo before anything is restored: undoing a row must not take
    /// work that came after it. A refusal leaves the row on the ledger, so
    /// once that path holds what the row wrote again, the undo can be asked
    /// for a second time.
    pub fn take_back(&self, task: &str) -> std::io::Result<Undone> {
        let (mine, snapshots) = {
            let mut ledger = self.ledger();
            let ids: Vec<u64> = ledger
                .entries
                .iter()
                .filter(|(_, entry)| entry.task() == task)
                .map(|(id, _)| *id)
                .collect();
            let mut mine: Vec<(u64, Entry)> = ids
                .into_iter()
                .filter_map(|id| ledger.entries.remove(&id).map(|entry| (id, entry)))
                .collect();
            mine.sort_by_key(|(id, _)| std::cmp::Reverse(*id));
            (mine, ledger.snapshots.clone())
        };
        if mine.is_empty() {
            return Ok(Undone::default());
        }
        // What this row left, per path: the newest write's fingerprint. A file
        // holding anything else was written by someone else afterwards.
        let mut left: std::collections::HashMap<PathBuf, Option<FileSnapshot>> = HashMap::new();
        for (_, entry) in mine.iter().rev() {
            match entry {
                Entry::File { path, after, .. } => {
                    left.insert(path.clone(), Some(*after));
                }
                Entry::Landing { files, .. } => {
                    for file in files {
                        left.insert(file.path.clone(), file.after);
                    }
                }
                Entry::Shell { files, .. } => {
                    for file in files {
                        left.insert(file.path.clone(), file.after);
                    }
                }
            }
        }
        let attempt = (|| {
            for (path, after) in &left {
                let now = std::fs::read(path).ok();
                let same = match (after, &now) {
                    (Some(after), Some(bytes)) => after.matches(bytes),
                    (None, None) => true,
                    _ => false,
                };
                if !same {
                    return Err(std::io::Error::other(format!(
                        "{} changed after this row wrote it, so nothing was taken back",
                        path.display()
                    )));
                }
            }
            let mut paths = 0;
            let mut commits = None;
            for (_, entry) in &mine {
                match entry {
                    Entry::Shell {
                        files,
                        root,
                        head,
                        moved,
                        ..
                    } => {
                        for file in files {
                            file.before.restore(&file.path, snapshots.as_deref())?;
                            paths += 1;
                        }
                        // The command's first snapshot names the `HEAD` the
                        // commit count is read from, in the root and in every
                        // nested checkout the command committed in; the files
                        // undo does not reach git either way.
                        if let Some(n) = commits_of_heads(root, head.as_deref(), moved) {
                            commits = Some(n);
                        }
                    }
                    Entry::File { path, before, .. } => {
                        before.restore(path, snapshots.as_deref())?;
                        paths += 1;
                    }
                    Entry::Landing { files, .. } => {
                        for file in files {
                            file.before.restore(&file.path, snapshots.as_deref())?;
                            paths += 1;
                        }
                    }
                }
            }
            Ok(Undone { paths, commits })
        })();

        // Nothing is removed from the ledger until the row is really back.
        // The human may write the path back themselves and ask again, and a
        // restore that fails halfway must not leave the rest unclaimable.
        if attempt.is_err() {
            let mut ledger = self.ledger();
            for (id, entry) in mine {
                ledger.entries.insert(id, entry);
            }
        }
        attempt
    }
}

/// One spelling for one path across the two roots macOS hands out: a shell's
/// canonical tree and the workspace path a launch was given. A ledger entry
/// can name a file that has since been removed, so a failed canonicalisation
/// keeps the original spelling rather than losing the path.
fn relative_name(root: &Path, path: &PathBuf) -> String {
    if let Ok(name) = path.strip_prefix(root) {
        return name.display().to_string();
    }
    let canonical_root = std::fs::canonicalize(root).ok();
    if let Some(canonical) = canonical_root.as_ref() {
        if let Ok(name) = path.strip_prefix(canonical) {
            return name.display().to_string();
        }
        if let Ok(resolved) = std::fs::canonicalize(path) {
            if let Ok(name) = resolved.strip_prefix(canonical) {
                return name.display().to_string();
            }
        }
    }
    path.display().to_string()
}
