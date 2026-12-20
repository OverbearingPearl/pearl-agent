//! commit --- a commit made from the ledger's paths through an index of its
//! own, and a throwaway tree for reading a commit's result.
//!
//! Two lines of work share one trunk. A commit built from the working tree
//! takes whatever is dirty in it, so a `git add .` in one line carries the
//! other line's half-written file, the commit lands, and undo does not reach
//! it. A line that plays safe adds only its own paths by hand -- and when a
//! path is shared or the tree moved under it, there is no safe commit to make,
//! so it makes none and the work stays uncommitted with nobody able to say
//! whose it was.
//!
//! The ledger already knows whose write is whose (ADR 88). So the commit is
//! made here, from those paths, through a scratch index seeded from `HEAD`:
//! the repository's own index is never touched, nothing else in the tree can
//! ride along, and the commit says which line of work it belongs to. That is
//! what makes committing at the end of a row safe to do without asking.
//!
//! The tests a commit has to pass belong to the commit, not to the trunk. A
//! test run on the shared tree reads another line's work in progress, so its
//! verdict is about a tree that nobody committed. `tree_at` puts a commit in a
//! detached worktree of its own: no write lane is held while a build runs, and
//! what is tested is exactly the sha that would be pushed.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Output;

/// What a commit left: the new `HEAD`, or the old one when there was nothing
/// of this line's work to commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Committed {
    /// The commit that is now `HEAD`.
    pub head: Option<String>,
    /// The paths it holds, as the ledger named them.
    pub paths: Vec<String>,
    /// True when nothing was committed, because the paths held no change
    /// against `HEAD`.
    pub empty: bool,
}

fn run(root: &Path, index: Option<&Path>, args: &[&str]) -> io::Result<Output> {
    let mut command = crate::git_command();
    command.arg("-C").arg(root).args(args);
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    command.output()
}

/// The sha `HEAD` names, or `None` in a repository with no commit yet.
pub fn head_of(root: &Path) -> Option<String> {
    let out = run(root, None, &["rev-parse", "--verify", "HEAD^{commit}"]).ok()?;
    if !out.status.success() {
        return None;
    }
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!sha.is_empty()).then_some(sha)
}

/// The directory git keeps this repository's object store in, so a scratch
/// index can be seeded without naming the repository twice.
fn git_dir(root: &Path) -> io::Result<PathBuf> {
    let out = run(root, None, &["rev-parse", "--absolute-git-dir"])?;
    if !out.status.success() {
        return Err(io::Error::other(format!(
            "{root:?} is not a git repository: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(PathBuf::from(
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
    ))
}

/// A scratch directory that no other line can be using.
fn scratch(tag: &str) -> io::Result<PathBuf> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("pearl-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Commit exactly `paths` -- and nothing else in the tree -- with `message`.
///
/// The index is a scratch file seeded from `HEAD`, so the repository's own
/// index is left as it was: a change another line has staged is still staged,
/// and a dirty file nobody named cannot be carried. `paths` are relative to
/// `root`; a path that no longer exists is removed from the commit rather than
/// refused, because a deleted file is part of what a line did.
pub fn commit_paths(root: &Path, paths: &[String], message: &str) -> io::Result<Committed> {
    let mut paths: Vec<String> = paths.to_vec();
    paths.sort();
    paths.dedup();
    let before = head_of(root);
    if paths.is_empty() {
        return Ok(Committed {
            head: before,
            paths,
            empty: true,
        });
    }
    let dir = scratch("commit")?;
    let index = dir.join("index");
    let run_scratch = |args: &[&str]| -> io::Result<Output> { run(root, Some(&index), args) };
    let finish = |result: io::Result<Committed>, dir: &Path| {
        let _ = std::fs::remove_dir_all(dir);
        result
    };
    let seeded = {
        // `read-tree HEAD` makes the scratch index hold exactly what the last
        // commit held, which is what makes the diff below this line's own.
        let out = match &before {
            Some(sha) => run_scratch(&["read-tree", sha.as_str()])?,
            None => {
                // A repository with no commit yet: an empty index is the same
                // starting point.
                let _ = git_dir(root)?;
                run_scratch(&["read-tree", "--empty"])?
            }
        };
        if !out.status.success() {
            return finish(
                Err(io::Error::other(format!(
                    "cannot seed the scratch index: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ))),
                &dir,
            );
        }
        out
    };
    let _ = seeded;
    let mut add: Vec<&str> = vec!["add", "--all", "--"];
    add.extend(paths.iter().map(String::as_str));
    let out = run_scratch(&add)?;
    if !out.status.success() {
        return finish(
            Err(io::Error::other(format!(
                "cannot stage the ledger's paths: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))),
            &dir,
        );
    }
    // Nothing staged means nothing of this line's work is uncommitted: the
    // commit already holds it, or the paths went back to what they were.
    let staged = run_scratch(&["diff", "--cached", "--name-only", "HEAD"])?;
    let staged_names: Vec<String> = String::from_utf8_lossy(&staged.stdout)
        .lines()
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect();
    if staged.status.success() && staged_names.is_empty() && before.is_some() {
        return finish(
            Ok(Committed {
                head: before,
                paths: Vec::new(),
                empty: true,
            }),
            &dir,
        );
    }
    let out = run_scratch(&["commit", "-m", message, "--no-edit"])?;
    if !out.status.success() {
        return finish(
            Err(io::Error::other(format!(
                "cannot commit: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))),
            &dir,
        );
    }
    let head = head_of(root);
    finish(
        Ok(Committed {
            head,
            paths: staged_names,
            empty: false,
        }),
        &dir,
    )
}

/// Put `sha` in a detached worktree of its own, so a test can read what the
/// commit says instead of what the shared tree happens to hold.
pub fn tree_at(root: &Path, sha: &str, tag: &str) -> io::Result<PathBuf> {
    let dir = scratch(&format!("tree-{tag}"))?;
    // `git worktree add` wants a path that does not exist yet.
    let _ = std::fs::remove_dir(&dir);
    let out = run(
        root,
        None,
        &[
            "worktree",
            "add",
            "--detach",
            dir.to_str().unwrap_or_default(),
            sha,
        ],
    )?;
    if !out.status.success() {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(io::Error::other(format!(
            "cannot put {sha} in a tree of its own: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(dir)
}

/// Drop a tree `tree_at` made. The checkout is forced away: it was never the
/// human's, and a build inside it leaves files a plain remove refuses.
pub fn drop_tree(root: &Path, tree: &Path) {
    let _ = run(
        root,
        None,
        &["worktree", "remove", "--force", &tree.to_string_lossy()],
    );
    let _ = std::fs::remove_dir_all(tree);
    let _ = run(root, None, &["worktree", "prune"]);
}
