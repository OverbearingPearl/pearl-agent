//! worktree --- the git facts a fixed work line stands on.
//!
//! A line is a git worktree, a branch and a base commit. Pearl reads where a
//! checkout stands, what it changed and how to commit it, and never merges,
//! syncs or cuts worktrees behind the human's back: merging is plain git.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::{Mutex, OnceLock};

/// The repository a workspace root belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// The repository's working tree top level.
    pub root: PathBuf,
    /// The shared git directory.
    pub common_dir: PathBuf,
}

/// What committing a worktree left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitOutcome {
    /// A commit was made, with the paths it holds.
    Committed { head: String, paths: Vec<String> },
    /// There was nothing to commit.
    Empty,
    /// A merge is still holding these unmerged paths.
    Conflicts(Vec<String>),
}

const PLACEHOLDER_NAME: &str = "pearl";
const PLACEHOLDER_EMAIL: &str = "pearl@localhost";

fn identity(dir: &Path) -> (String, String) {
    let read = |key: &str| -> Option<String> {
        let out = crate::git_command()
            .arg("-C")
            .arg(dir)
            .args(["config", "--get", key])
            .output()
            .ok()?;
        let said = text(&out);
        if said.is_empty() { None } else { Some(said) }
    };
    (
        read("user.name").unwrap_or_else(|| PLACEHOLDER_NAME.to_string()),
        read("user.email").unwrap_or_else(|| PLACEHOLDER_EMAIL.to_string()),
    )
}

fn git_in(dir: &Path) -> std::process::Command {
    let (name, email) = identity(dir);
    let mut command = crate::git_command();
    command
        .arg("-c")
        .arg(format!("user.name={name}"))
        .arg("-c")
        .arg(format!("user.email={email}"))
        .arg("-C")
        .arg(dir);
    command
}

fn git(dir: &Path, args: &[&str]) -> io::Result<Output> {
    git_in(dir).args(args).output()
}

fn text(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn failed(what: &str, out: &Output) -> io::Error {
    let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
    io::Error::other(format!("{what}: {said}"))
}

/// The repository a launch root is, requiring that root to be the
/// repository's own top level.
pub fn require(workspace_root: &Path) -> io::Result<Repository> {
    let workspace =
        std::fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf());
    let out = git(
        &workspace,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-common-dir",
        ],
    )?;
    if !out.status.success() {
        return Err(io::Error::other(format!(
            "{} is not a git repository; pearl starts inside a repository root",
            workspace.display()
        )));
    }
    let said = text(&out);
    let mut lines = said.lines();
    let root = PathBuf::from(lines.next().unwrap_or_default());
    let common_dir = PathBuf::from(lines.next().unwrap_or_default());
    let real_root = std::fs::canonicalize(&root).unwrap_or(root.clone());
    if real_root != workspace {
        return Err(io::Error::other(format!(
            "{} is not a repository root (the repository top is {}); start pearl there",
            workspace.display(),
            real_root.display()
        )));
    }
    Ok(Repository { root, common_dir })
}

/// The repository this workspace root is, if it is one.
pub fn discover(workspace_root: &Path) -> Option<Repository> {
    require(workspace_root).ok()
}

impl Repository {
    /// The user's current branch, named as `git branch` shows it; detached
    /// HEAD falls back to the short commit.
    pub fn current_branch(&self) -> Option<String> {
        let out = git(&self.root, &["symbolic-ref", "--quiet", "--short", "HEAD"]).ok()?;
        if out.status.success() {
            let name = text(&out);
            if !name.is_empty() {
                return Some(name);
            }
        }
        head_sha(&self.root).map(|sha| sha[..sha.len().min(7)].to_string())
    }

    /// The commit the repository is on now.
    pub fn current_head(&self) -> Option<String> {
        head_sha(&self.root)
    }
}

/// The `HEAD` commit of a checkout, or `None` before its first commit.
pub fn head_sha(dir: &Path) -> Option<String> {
    let out = git(dir, &["rev-parse", "--verify", "HEAD^{commit}"]).ok()?;
    if !out.status.success() {
        return None;
    }
    let sha = text(&out);
    (!sha.is_empty()).then_some(sha)
}

/// Paths a checkout has changed relative to its index and HEAD: staged,
/// unstaged and untracked, excluding pearl's own scratch files. Read from
/// git, so nothing private has to remember what a row wrote.
pub fn dirty_paths(dir: &Path) -> Vec<String> {
    let Ok(out) = git(dir, &["status", "--porcelain", "-z"]) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let mut parts = raw.split('\0');
    let mut paths = Vec::new();
    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let code = &entry[..2];
        let name = &entry[3..];
        if !is_pearl_scratch(name) {
            paths.push(name.to_string());
        }
        if code.contains('R') || code.contains('C') {
            let _ = parts.next();
        }
    }
    paths
}

fn is_pearl_scratch(name: &str) -> bool {
    name.split('/').any(|part| part.starts_with(".pearl"))
}

/// Whether a checkout has a merge in progress.
pub fn in_merge(dir: &Path) -> bool {
    let Ok(out) = git(dir, &["rev-parse", "--verify", "-q", "MERGE_HEAD"]) else {
        return false;
    };
    out.status.success()
}

/// The unmerged paths a merge left in the index.
pub fn conflict_paths(dir: &Path) -> Vec<String> {
    let Ok(out) = git(dir, &["diff", "--name-only", "--diff-filter=U"]) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    text(&out)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// Commit everything in a line's worktree, including a resolved merge.
///
/// A line's worktree belongs to that line alone, so the whole tree is
/// committed with git's own index. The paths of the commit come back so the
/// row can report what moved.
pub fn commit_worktree(root: &Path, message: &str) -> io::Result<CommitOutcome> {
    let merging = in_merge(root);
    if merging {
        let conflicts = conflict_paths(root);
        if !conflicts.is_empty() {
            return Ok(CommitOutcome::Conflicts(conflicts));
        }
    } else {
        let status = git(root, &["status", "--porcelain"])?;
        if !status.status.success() {
            return Err(failed("cannot read the worktree's status", &status));
        }
        if text(&status).is_empty() {
            return Ok(CommitOutcome::Empty);
        }
    }
    let add = git(root, &["add", "-A"])?;
    if !add.status.success() {
        return Err(failed("cannot stage the worktree's changes", &add));
    }
    let out = if merging {
        git(root, &["commit", "--no-edit"])?
    } else {
        let staged = git(root, &["diff", "--cached", "--name-only"])?;
        if staged.status.success() && text(&staged).is_empty() && head_sha(root).is_some() {
            return Ok(CommitOutcome::Empty);
        }
        git(root, &["commit", "-m", message])?
    };
    if !out.status.success() {
        return Err(failed("cannot commit the worktree's changes", &out));
    }
    let head = head_sha(root).unwrap_or_default();
    let names = git(root, &["show", "--name-only", "--pretty=format:", "HEAD"])
        .map(|out| {
            text(&out)
                .lines()
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Ok(CommitOutcome::Committed { head, paths: names })
}

/// The last label computed for each worktree path. Rendering reads this map
/// rather than spawning git on every cursor move.
fn worktree_labels() -> &'static Mutex<HashMap<PathBuf, Vec<String>>> {
    static LABELS: OnceLock<Mutex<HashMap<PathBuf, Vec<String>>>> = OnceLock::new();
    LABELS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn worktree_label(active: &[String], main_root: &Path) -> String {
    if active.is_empty() {
        repo_name(main_root)
    } else if active.len() == 1 {
        active[0].clone()
    } else {
        format!("{} +{}", active[0], active.len() - 1)
    }
}

fn repo_name(root: &Path) -> String {
    let text = root.to_string_lossy();
    text.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(&text)
        .to_string()
}

/// The submodule paths recorded by a repository's `.gitmodules`, read once
/// per root.
pub fn submodule_paths(repo_root: &Path) -> Vec<String> {
    static PATHS: OnceLock<Mutex<HashMap<PathBuf, Vec<String>>>> = OnceLock::new();
    let cache = PATHS.get_or_init(|| Mutex::new(HashMap::new()));
    let key = repo_root.to_path_buf();
    if let Ok(paths) = cache.lock()
        && let Some(found) = paths.get(&key)
    {
        return found.clone();
    }
    let mut found = Vec::new();
    if let Ok(body) = std::fs::read_to_string(repo_root.join(".gitmodules")) {
        for line in body.lines() {
            let line = line.trim();
            if let Some((key, value)) = line.split_once('=')
                && key.trim() == "path"
            {
                let path = value.trim();
                if !path.is_empty() {
                    found.push(path.to_string());
                }
            }
        }
    }
    if !found.is_empty()
        && let Ok(mut paths) = cache.lock()
    {
        paths.insert(key, found.clone());
    }
    found
}

/// Remember a readable label for a worktree without consulting git.
pub fn remember_worktree_label(
    worktree_root: &Path,
    active: &[String],
    main_root: &Path,
) -> String {
    if let Ok(mut labels) = worktree_labels().lock() {
        let entry = labels.entry(worktree_root.to_path_buf()).or_default();
        for sub in active {
            if !entry.contains(sub) {
                entry.push(sub.clone());
            }
        }
        return worktree_label(entry, main_root);
    }
    worktree_label(active, main_root)
}

/// Remember the submodules a row is working in, read off the paths it wrote.
pub fn remember_worktree_label_from_paths(
    worktree_root: &Path,
    main_root: &Path,
    paths: &[String],
) -> Option<String> {
    let subs = submodule_paths(main_root);
    let mut found: Vec<String> = Vec::new();
    for path in paths {
        for sub in &subs {
            if path == sub || path.starts_with(&format!("{sub}/")) {
                if !found.contains(sub) {
                    found.push(sub.clone());
                }
                break;
            }
        }
    }
    if found.is_empty() {
        return None;
    }
    Some(remember_worktree_label(worktree_root, &found, main_root))
}

/// The label last computed for a worktree, or the repository's own name.
pub fn cached_worktree_label(worktree_root: &Path, main_root: &Path) -> String {
    if let Ok(labels) = worktree_labels().lock()
        && let Some(active) = labels.get(worktree_root)
    {
        return worktree_label(active, main_root);
    }
    worktree_label(&[], main_root)
}

/// Forget a cached label for a worktree that went away.
pub fn forget_worktree_label(worktree_root: &Path) {
    if let Ok(mut labels) = worktree_labels().lock() {
        labels.remove(worktree_root);
    }
}
