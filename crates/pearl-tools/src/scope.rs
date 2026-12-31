//! scope --- what the agent may discover in the workspace.
//!
//! Git's ignored files are not the human's work any more than build output
//! is: a search that finds them spends the human's money reading what they
//! put outside the repository on purpose. The one exception is a path the
//! human names at the surface, which is visible on the header for as long as
//! it stands. Discovery asks this one object so search, baselines and copies
//! cannot disagree about what is in reach.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// Directories never discovered, whatever git's rules say. Version control
/// and build output are machinery, not work, and pearl's own scratch is the
/// record of the conversation rather than part of it.
const SKIP_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "dist",
    ".cache",
    ".cargo-check-target",
    ".pearl-verify-target",
];

/// Files an operating system writes to hold folder view state. They are not
/// work, and they turn up even where git's ignore rules do not reach -- a
/// child's copy of a tree, or a directory that is not a checkout at all.
const OS_STATE: &[&str] = &[".DS_Store", "Thumbs.db", "ehthumbs.db", "desktop.ini"];

/// Whether a name belongs to PEARL's own scratch or runtime state. These
/// files change while a row runs and are never the row's work, so discovery
/// hides them even where git's rules do not reach and even when the human
/// names an exception: `.pearl-*` is scratch, and the `pearl-*` records are
/// the conversation log, its lock, index, queue journal and failure record.
pub fn pearl_runtime(name: &str) -> bool {
    // Windows filesystems fold case, so `.PEARL-OUT` and `PEARL-LOG.JSONL`
    // name the same files there. Unix keeps the exact spelling.
    #[cfg(windows)]
    {
        return pearl_runtime_exact(&name.to_ascii_lowercase());
    }
    #[cfg(not(windows))]
    {
        pearl_runtime_exact(name)
    }
}

fn pearl_runtime_exact(name: &str) -> bool {
    name.starts_with(".pearl-")
        || matches!(
            name,
            "pearl-log.jsonl"
                | "pearl-log.lock"
                | "pearl-log.jsonl.idx"
                | "pearl-state.jsonl"
                | "pearl-round-failures.jsonl"
        )
        || (name.starts_with("pearl-log.before-fresh.") && name.ends_with(".jsonl"))
        || (name.starts_with("pearl-")
            && (name.ends_with(".jsonl.idx") || name.ends_with(".jsonl.state")))
}

/// Whether a name is machinery rather than work. Kept here so discovery,
/// baselines, copies and landings share one answer instead of each carrying
/// a copy of the lists.
///
/// Windows filesystems fold case, so `Target`, `NODE_MODULES` and `Thumbs.DB`
/// are the same directories as the spellings in the lists there. Unix keeps
/// its case-exact match.
pub fn skip_name(name: &str) -> bool {
    listed(name, SKIP_DIRS, cfg!(windows))
        || listed(name, OS_STATE, cfg!(windows))
        || pearl_runtime(name)
}

/// Whether `name` equals an entry in `list`. With `fold_case` the ASCII case
/// is ignored, which is how Windows decides two names are one file.
fn listed(name: &str, list: &[&str], fold_case: bool) -> bool {
    if fold_case {
        list.iter().any(|entry| name.eq_ignore_ascii_case(entry))
    } else {
        list.contains(&name)
    }
}

/// A file's size and modification time, enough to tell whether an ignore file
/// changed since git was last asked.
type FileStamp = (u64, u128);

#[derive(Debug, Default)]
struct Inner {
    /// Paths the human put back into discovery, relative to the root.
    exceptions: HashSet<PathBuf>,
    /// Bumped whenever a new exception is added, so a scope copied into a
    /// worktree can tell whether it needs to refresh without reading or
    /// allocating the exception set.
    generation: u64,
    /// Ignored paths last read from git, by root.
    ignored: HashMap<PathBuf, HashSet<PathBuf>>,
    /// The files whose movement invalidates `ignored`: the workspace root
    /// (so a newly created file or directory is seen), `.gitignore` and the
    /// repository's `info/exclude`, with the stamp each had when git ran.
    watch: HashMap<PathBuf, Vec<(PathBuf, FileStamp)>>,
    /// Exact files PEARL writes for itself, relative to the root. Kept out of
    /// discovery regardless of git's rules or a human exception.
    hidden: HashSet<PathBuf>,
}

/// A handle, like the queue: the surface names exceptions and the tools read
/// them, so a key pressed at the keyboard reaches the next call to `search`.
#[derive(Debug, Clone)]
pub struct Scope {
    root: PathBuf,
    inner: Arc<Mutex<Inner>>,
}

impl Default for Scope {
    fn default() -> Self {
        Self::new(".")
    }
}

impl Scope {
    /// A scope over one workspace. The root is resolved now so a path spelled
    /// through `/var` and the same path through `/private/var` are one.
    pub fn new(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        let root = pearl_core::paths::real(root);
        Self {
            root,
            inner: Arc::new(Mutex::new(Inner::default())),
        }
    }

    /// The workspace this scope reads.
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A relative path with no `./` or trailing slash. Anything that tries to
    /// escape the root is treated as hidden rather than guessed at.
    fn relative(path: &Path) -> Option<PathBuf> {
        let mut out = PathBuf::new();
        for part in path.components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
                Component::Normal(name) => out.push(name),
            }
        }
        (!out.as_os_str().is_empty()).then_some(out)
    }

    /// A path the human may name as a scope exception: inside the workspace,
    /// not version control and not PEARL's own runtime state.
    fn named(path: &Path) -> Result<PathBuf, String> {
        let rel = Self::relative(path)
            .ok_or_else(|| String::from("a scope exception must be a path inside the workspace"))?;
        if is_git(&rel) {
            return Err(String::from(".git is not part of the workspace's work"));
        }
        if rel
            .components()
            .any(|c| c.as_os_str().to_str().is_some_and(pearl_runtime))
        {
            return Err(String::from(
                "Pearl's own scratch and runtime files are not workspace work",
            ));
        }
        Ok(rel)
    }

    /// Put one path back into discovery. The human's word wins over git's,
    /// but never over the vault of version control itself: `.git` is not a
    /// place a search can be pointed at from the keyboard.
    pub fn include(&self, path: impl AsRef<Path>) -> Result<String, String> {
        let rel = Self::named(path.as_ref())?;
        let mut guard = self.lock();
        if guard.hidden.iter().any(|h| crate::paths::under(&rel, h)) {
            return Err(String::from(
                "Pearl's own scratch and runtime files are not workspace work",
            ));
        }
        if !guard
            .exceptions
            .iter()
            .any(|e| crate::paths::same_rel(e, &rel))
        {
            guard.exceptions.insert(rel.clone());
            guard.generation = guard.generation.wrapping_add(1);
        }
        guard.ignored.remove(&self.root);
        guard.watch.remove(&self.root);
        Ok(format!("{} is in scope now", rel.display()))
    }

    /// Take one path back out of discovery, the reverse of [`include`].
    /// Naming a directory removes every exception under it; naming a child of
    /// a standing exception points at the parent instead of guessing how much
    /// of the wider exception the human meant to withdraw.
    ///
    /// [`include`]: Self::include
    pub fn exclude(&self, path: impl AsRef<Path>) -> Result<String, String> {
        let rel = Self::named(path.as_ref())?;
        let mut guard = self.lock();
        let exact = guard
            .exceptions
            .iter()
            .find(|existing| crate::paths::same_rel(existing, &rel))
            .cloned();
        if let Some(exact) = exact {
            guard.exceptions.remove(&exact);
            guard.generation = guard.generation.wrapping_add(1);
        } else {
            let under: Vec<PathBuf> = guard
                .exceptions
                .iter()
                .filter(|e| crate::paths::under(e, &rel))
                .cloned()
                .collect();
            if under.is_empty() {
                if let Some(parent) = guard
                    .exceptions
                    .iter()
                    .find(|e| crate::paths::under(&rel, e))
                {
                    return Err(format!(
                        "{} is covered by the exception {}; name that path to take it back",
                        rel.display(),
                        parent.display()
                    ));
                }
                return Err(format!("{} is not in scope", rel.display()));
            }
            for e in under {
                guard.exceptions.remove(&e);
            }
            guard.generation = guard.generation.wrapping_add(1);
        }
        guard.ignored.remove(&self.root);
        guard.watch.remove(&self.root);
        Ok(format!("{} is out of scope now", rel.display()))
    }

    /// Keep one of PEARL's own runtime files out of discovery, whatever git
    /// says and whatever exception the human adds. The caller names the file
    /// the log actually uses, which may not follow the default `pearl-*` name
    /// when a launch points the store somewhere else. A path outside this
    /// scope is ignored.
    pub fn hide(&self, path: impl AsRef<Path>) {
        let path = path.as_ref();
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };
        let rel = crate::paths::strip_root(&full, &self.root)
            .and_then(|inside| Self::relative(&inside))
            .or_else(|| {
                let parent = full.parent()?;
                let real = std::fs::canonicalize(parent).ok()?;
                let full = real.join(full.file_name()?);
                let inside = crate::paths::strip_root(&full, &self.root)?;
                Self::relative(&inside)
            });
        if let Some(rel) = rel {
            self.lock().hidden.insert(rel);
        }
    }

    /// Drop git's cached answer so the next discovery reads the tree again.
    /// Called after a tool changes the tree: a new ignored file inside a
    /// directory moves neither the root nor `.gitignore`'s stamp, so the
    /// watch alone would not notice it.
    pub fn invalidate(&self) {
        let mut guard = self.lock();
        guard.ignored.remove(&self.root);
        guard.watch.remove(&self.root);
    }

    /// The exceptions as the human reads them, in a stable order.
    pub fn exceptions(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .lock()
            .exceptions
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        out.sort();
        out
    }

    /// A cheap marker for the exception set. A worktree copies the launch
    /// scope's exceptions; it compares this marker to decide whether another
    /// copy is needed, instead of re-reading and re-sorting the paths on every
    /// row it starts.
    pub fn exceptions_generation(&self) -> u64 {
        self.lock().generation
    }

    /// Carry the same exceptions as another scope, as a worktree follows the
    /// launch scope. The copy is replaced rather than added to, so a path
    /// taken back out of discovery does not stay widened in a worktree.
    pub fn mirror_exceptions(&self, other: &Scope) {
        let wanted = other.lock().exceptions.clone();
        let mut guard = self.lock();
        let same = guard.exceptions.len() == wanted.len()
            && guard
                .exceptions
                .iter()
                .all(|e| wanted.iter().any(|w| crate::paths::same_rel(e, w)));
        if same {
            return;
        }
        // A worktree's own hidden paths still win: no copied exception may
        // put PEARL's scratch back into discovery.
        let hidden = guard.hidden.clone();
        guard.exceptions = wanted;
        guard.exceptions.retain(|rel| {
            !hidden
                .iter()
                .any(|h| crate::paths::same_rel(rel, h) || crate::paths::under(rel, h))
        });
        guard.generation = guard.generation.wrapping_add(1);
        guard.ignored.remove(&self.root);
        guard.watch.remove(&self.root);
    }

    /// The header's short reading of the scope: the default rule and how many
    /// paths the human put back into it.
    pub fn label(&self) -> String {
        let n = self.lock().exceptions.len();
        if n == 0 {
            String::from("scope:gitignore")
        } else {
            format!("scope:gitignore+{n}")
        }
    }

    /// Read git's ignored paths once. `status` knows about nested ignore
    /// files, `.git/info/exclude` and the global excludes, which a hand
    /// rolled parser would have to grow to know as well.
    fn refresh(&self, guard: &mut Inner) {
        let fresh = guard.ignored.contains_key(&self.root)
            && guard.watch.get(&self.root).is_some_and(|watch| {
                watch
                    .iter()
                    .all(|(path, before)| file_stamp(path) == *before)
            });
        if fresh {
            return;
        }
        let mut set = HashSet::new();
        if let Ok(out) = pearl_git::command()
            .arg("-C")
            .arg(&self.root)
            .args([
                "status",
                "--porcelain=v1",
                "--ignored=matching",
                "--untracked-files=all",
                "-z",
            ])
            .output()
        {
            if out.status.success() {
                for record in out.stdout.split(|b| *b == 0) {
                    let Ok(text) = std::str::from_utf8(record) else {
                        continue;
                    };
                    let Some(path) = text.strip_prefix("!! ") else {
                        continue;
                    };
                    if let Some(rel) = Self::relative(Path::new(path.trim_end_matches('/'))) {
                        set.insert(rel);
                    }
                }
            }
        }
        guard.ignored.insert(self.root.clone(), set);
        guard
            .watch
            .insert(self.root.clone(), watch_paths(&self.root));
    }

    /// Whether a relative path is outside discovery. A relative path is
    /// answered without touching git, because a walk asks about every file.
    pub fn hidden(&self, rel: &Path) -> bool {
        let Some(rel) = Self::relative(rel) else {
            return true;
        };
        // PEARL's own files are never work, whatever git says and whatever
        // exception the human adds; this check runs before exceptions.
        if rel
            .components()
            .any(|c| c.as_os_str().to_str().is_some_and(pearl_runtime))
        {
            return true;
        }
        let mut guard = self.lock();
        if guard.hidden.iter().any(|h| crate::paths::under(&rel, h)) {
            return true;
        }
        if guard.exceptions.iter().any(|e| related(e, &rel)) {
            return false;
        }
        if rel
            .components()
            .any(|c| c.as_os_str().to_str().is_some_and(skip_name))
        {
            return true;
        }
        self.refresh(&mut guard);
        let ignored = guard.ignored.get(&self.root);
        ignored.is_some_and(|set| {
            set.iter().any(|p| crate::paths::same_rel(p, &rel))
                || rel
                    .ancestors()
                    .skip(1)
                    .any(|a| set.iter().any(|p| crate::paths::same_rel(p, a)))
                || set.iter().any(|p| crate::paths::under(p, &rel))
        })
    }
}

/// Whether two relative paths are on the same line of discovery: one holds
/// the other. Naming a directory must let the walk reach the file inside it,
/// and naming a file must let the walk reach its parent.
fn related(a: &Path, b: &Path) -> bool {
    crate::paths::related(a, b)
}

/// `.git` is never part of the work, however Windows spells its name.
fn is_git(rel: &Path) -> bool {
    let Some(first) = rel.components().next().and_then(|c| c.as_os_str().to_str()) else {
        return false;
    };
    #[cfg(windows)]
    {
        first.eq_ignore_ascii_case(".git")
    }
    #[cfg(not(windows))]
    {
        first == ".git"
    }
}

fn file_stamp(path: &Path) -> FileStamp {
    match std::fs::metadata(path) {
        Ok(meta) => {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            (meta.len(), mtime)
        }
        Err(_) => (0, 0),
    }
}

/// The files whose movement makes a cached `git status --ignored` stale: the
/// root itself (a new ignored file changes its mtime), `.gitignore`, and the
/// repository's `info/exclude`. Nested `.gitignore` edits are not watched;
/// they are rare enough that a fresh scope or an exception picks them up.
fn watch_paths(root: &Path) -> Vec<(PathBuf, FileStamp)> {
    let mut paths = vec![root.to_path_buf(), root.join(".gitignore")];
    let mut add_exclude = |dir: &Path| {
        let exclude = dir.join("info").join("exclude");
        if exclude.is_file() && !paths.contains(&exclude) {
            paths.push(exclude);
        }
    };
    add_exclude(&root.join(".git"));
    if let Ok(said) = std::fs::read_to_string(root.join(".git")) {
        if let Some(rest) = said.trim().strip_prefix("gitdir:") {
            let dir = PathBuf::from(rest.trim());
            let dir = if dir.is_absolute() {
                dir
            } else {
                root.join(dir)
            };
            add_exclude(&dir);
        }
    }
    paths
        .into_iter()
        .map(|path| {
            let stamp = file_stamp(&path);
            (path, stamp)
        })
        .collect()
}
