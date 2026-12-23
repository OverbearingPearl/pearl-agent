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

/// Whether a name is machinery rather than work. Kept here so discovery,
/// baselines, copies and landings share one answer instead of each carrying
/// a copy of the lists.
pub fn skip_name(name: &str) -> bool {
    SKIP_DIRS.contains(&name) || OS_STATE.contains(&name)
}

/// Whether a directory is machinery rather than work: a skipped name, or any
/// directory cargo tagged as a build cache, whatever it was named.
pub fn skip_dir(path: &Path, name: &str) -> bool {
    skip_name(name) || path.join("CACHEDIR.TAG").is_file()
}

#[derive(Debug, Default)]
struct Inner {
    /// Paths the human put back into discovery, relative to the root.
    exceptions: HashSet<PathBuf>,
    /// Bumped whenever a new exception is added, so a scope copied into a
    /// worktree can tell whether it needs to refresh without reading or
    /// allocating the exception set.
    generation: u64,
    /// Ignored paths last read from git, by root. A changed `.gitignore`
    /// only costs one fresh read at the next discovery.
    ignored: HashMap<PathBuf, HashSet<PathBuf>>,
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
        let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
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

    /// Put one path back into discovery. The human's word wins over git's,
    /// but never over the vault of version control itself: `.git` is not a
    /// place a search can be pointed at from the keyboard.
    pub fn include(&self, path: impl AsRef<Path>) -> Result<String, String> {
        let rel = Self::relative(path.as_ref())
            .ok_or_else(|| String::from("a scope exception must be a path inside the workspace"))?;
        if rel.starts_with(".git") {
            return Err(String::from(".git is not part of the workspace's work"));
        }
        let mut guard = self.lock();
        if guard.exceptions.insert(rel.clone()) {
            guard.generation = guard.generation.wrapping_add(1);
        }
        guard.ignored.remove(&self.root);
        Ok(format!("{} is in scope now", rel.display()))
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
        if guard.ignored.contains_key(&self.root) {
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
    }

    /// Whether a relative path is outside discovery. A relative path is
    /// answered without touching git, because a walk asks about every file.
    pub fn hidden(&self, rel: &Path) -> bool {
        let Some(rel) = Self::relative(rel) else {
            return true;
        };
        let mut guard = self.lock();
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
            set.contains(&rel)
                || rel.ancestors().skip(1).any(|a| set.contains(a))
                || set.iter().any(|p| p.starts_with(&rel))
        })
    }
}

/// Whether two relative paths are on the same line of discovery: one holds
/// the other. Naming a directory must let the walk reach the file inside it,
/// and naming a file must let the walk reach its parent.
fn related(a: &Path, b: &Path) -> bool {
    a == b || a.starts_with(b) || b.starts_with(a)
}
