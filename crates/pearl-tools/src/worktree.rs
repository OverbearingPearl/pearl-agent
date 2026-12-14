//! worktree --- the second root a topic can work in.
//!
//! Git makes the directory. Pearl keeps the base the topic started from,
//! because a landing is checked against that base rather than against a diff
//! git happens to produce (ADR 95). The base lives beside the worktree in the
//! repository's own `.git`, so a restart finds it with the tree.

use crate::{Baseline, FileSnapshot, Own, Scope};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// Where a topic's worktrees wait, relative to the repository's `.git`.
const SHELF: &str = "pearl-worktrees";
const BASE: &str = "pearl-base.json";

/// A path git can take as an argument.
///
/// Rust's `canonicalize` returns a verbatim path on Windows. Git turns the
/// backslashes of `\\?\C:\...` into slashes and then refuses the `//?/`
/// prefix, so paths handed to git lose that prefix first.
#[cfg(windows)]
fn for_git(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text
    }
}

#[cfg(not(windows))]
fn for_git(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    /// The worktree's directory, absolute and canonical.
    pub path: PathBuf,
    /// The repository it was cut from, also canonical.
    pub repo: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredBase {
    entries: Vec<StoredFileSnapshot>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredFileSnapshot {
    path: String,
    id: String,
    len: u64,
}

/// The file that holds the base a landing is checked against.
pub fn base_path(worktree: &Path) -> PathBuf {
    dot_git(worktree).join(BASE)
}

/// The git directory behind either the main checkout or a linked worktree.
fn dot_git(worktree: &Path) -> PathBuf {
    let pointer = worktree.join(".git");
    if pointer.is_dir() {
        return pointer;
    }
    let Ok(said) = std::fs::read_to_string(&pointer) else {
        return worktree.join(".git");
    };
    let Some(rest) = said.strip_prefix("gitdir:") else {
        return pointer;
    };
    let git = PathBuf::from(rest.trim());
    if git.is_absolute() {
        git
    } else {
        worktree.join(git)
    }
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = crate::git_command()
        .arg("-C")
        .arg(for_git(dir))
        .args(args)
        .output()
        .map_err(|e| format!("git could not be started: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).trim().to_string());
    }
    Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
}

/// The top level of the worktree this directory stands in, if there is one.
/// On a linked worktree this is the linked checkout, not the repository's
/// main one; use `git_common_dir` when the question is about the repository.
pub fn repository(root: &Path) -> Option<PathBuf> {
    let said = git(root, &["rev-parse", "--show-toplevel"]).ok()?;
    let path = PathBuf::from(said);
    Some(std::fs::canonicalize(&path).unwrap_or(path))
}

/// The one `.git` directory every checkout of a repository shares. On the
/// main checkout it is `<root>/.git`; on a linked worktree `.git` is a file,
/// and this answers with the main checkout's directory instead. Pearl keeps
/// its shelves here so a topic cut from either checkout finds the same tree.
pub fn git_common_dir(root: &Path) -> Option<PathBuf> {
    let said = git(
        root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .ok()?;
    let path = PathBuf::from(said);
    Some(std::fs::canonicalize(&path).unwrap_or(path))
}

/// Cut a worktree for one topic, or find the one already there.
///
/// An existing tree is never recut: the base in its `.git` is the promise
/// landing was checked against, and a second entry must not make the second
/// landing carry the first one's work (ADR 95).
pub fn create(root: &Path, topic: &str) -> Result<Made, String> {
    let root = std::fs::canonicalize(root).map_err(|e| e.to_string())?;
    let git_dir = git_common_dir(&root)
        .ok_or_else(|| String::from("this launch is not in a git repository"))?;
    // git lets a linked worktree cut another worktree; the shelf just has to
    // live in the .git every checkout shares, because the linked checkout's
    // own `.git` is a file pointing at it.
    let shelf = git_dir.join(SHELF);
    std::fs::create_dir_all(&shelf).map_err(|e| e.to_string())?;
    let path = std::fs::canonicalize(&shelf).unwrap_or(shelf).join(topic);
    let made = Made {
        path: path.clone(),
        repo: git_dir.display().to_string(),
    };
    if path.is_dir() {
        verify(&root, &path, &made.repo)?;
        if !base_path(&path).is_file() {
            return Err(format!(
                "the worktree at {} has no pearl base; clear the binding before entering it again",
                path.display()
            ));
        }
        return Ok(made);
    }
    let worktree = for_git(&path);
    git(
        &git_dir,
        &["worktree", "add", "--quiet", "--detach", &worktree, "HEAD"],
    )?;
    let own = Own::new();
    let scope = Scope::new(&path);
    let snapshots =
        Baseline::snapshots_of_scoped(&path, &own, &scope).map_err(|e: io::Error| e.to_string())?;
    write_base(&path, &snapshots)?;
    Ok(made)
}

/// Write the base beside the worktree, so a restart reads the same promise.
pub fn write_base(worktree: &Path, snapshots: &[(PathBuf, FileSnapshot)]) -> Result<(), String> {
    let entries = snapshots
        .iter()
        .map(|(path, snapshot)| {
            let (id, len) = snapshot.parts();
            StoredFileSnapshot {
                path: path.to_string_lossy().into_owned(),
                id: format!("{id:032x}"),
                len,
            }
        })
        .collect();
    let text = serde_json::to_string(&StoredBase { entries }).map_err(|e| e.to_string())?;
    let path = base_path(worktree);
    std::fs::write(&path, text).map_err(|e| e.to_string())
}

/// Read back the base a landing has to be checked against.
pub fn read_base(worktree: &Path) -> Result<Vec<(PathBuf, FileSnapshot)>, String> {
    let path = base_path(worktree);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("the worktree base at {} is missing: {e}", path.display()))?;
    let stored: StoredBase = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    stored
        .entries
        .into_iter()
        .map(|entry| {
            let id = u128::from_str_radix(&entry.id, 16).map_err(|e| e.to_string())?;
            Ok((
                PathBuf::from(entry.path),
                FileSnapshot::from_parts(id, entry.len),
            ))
        })
        .collect()
}

/// Check that a persisted binding still points at the tree it was cut from.
pub fn verify(root: &Path, worktree: &Path, repo: &str) -> Result<(), String> {
    if !worktree.is_dir() {
        return Err(format!(
            "this topic's worktree is gone: {}",
            worktree.display()
        ));
    }
    let here = repository(worktree)
        .ok_or_else(|| format!("{} is no longer a git worktree", worktree.display()))?;
    if here != worktree {
        return Err(format!(
            "this topic's worktree now points at {}, not {}",
            here.display(),
            worktree.display()
        ));
    }
    let expected = git_common_dir(root)
        .ok_or_else(|| String::from("this launch is no longer in a git repository"))?;
    if expected.to_string_lossy() != repo {
        return Err(format!(
            "this topic belongs to the repository at {repo}, not {}",
            expected.display()
        ));
    }
    let listed = git(&expected, &["worktree", "list", "--porcelain"])?;
    if !listed.lines().any(|line| {
        let Some(path) = line.strip_prefix("worktree ") else {
            return false;
        };
        std::fs::canonicalize(path)
            .map(|p| p == worktree)
            .unwrap_or(false)
    }) {
        return Err(format!(
            "this topic's worktree is not registered: {}",
            worktree.display()
        ));
    }
    Ok(())
}

/// Remove a worktree and the base that went with it.
pub fn remove(root: &Path, worktree: &Path) -> Result<(), String> {
    let git_dir = git_common_dir(root)
        .ok_or_else(|| String::from("this launch is no longer in a git repository"))?;
    let git_path = for_git(worktree);
    git(&git_dir, &["worktree", "remove", "--force", &git_path])?;
    let _ = std::fs::remove_file(base_path(worktree));
    Ok(())
}
