//! worktree --- the git facts a fixed work line stands on.
//!
//! A line is a git worktree, a branch and a base commit. Pearl reads where a
//! checkout stands, what it changed and how to commit it; it brings a line's
//! worktree up to date and merges an idle line's branch back, but never
//! invents a commit message: every commit it makes carries one the model wrote
//! through Pearl's commit tool, so the repository's commit-msg hook decides.

use std::collections::{HashMap, HashSet};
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
    let mut name = None;
    let mut email = None;
    if let Ok(out) = crate::command()
        .arg("-C")
        .arg(dir)
        .args(["config", "-z", "--get-regexp", r"^user\.(name|email)$"])
        .output()
    {
        if out.status.success() {
            for entry in out.stdout.split(|byte| *byte == 0) {
                let Some(at) = entry.iter().position(|byte| *byte == b'\n') else {
                    continue;
                };
                let key = &entry[..at];
                let value = String::from_utf8_lossy(&entry[at + 1..]).trim().to_string();
                // A later empty value is the effective one: it overrides an
                // earlier global, exactly as `git config --get` would.
                let value = (!value.is_empty()).then_some(value);
                if key == b"user.name" {
                    name = value;
                } else if key == b"user.email" {
                    email = value;
                }
            }
        }
    }
    (
        name.unwrap_or_else(|| PLACEHOLDER_NAME.to_string()),
        email.unwrap_or_else(|| PLACEHOLDER_EMAIL.to_string()),
    )
}

/// A git command in `dir` without an injected identity: every read-only fact
/// stays down to one process instead of also asking git for the user's name.
fn git_command(dir: &Path) -> std::process::Command {
    let mut command = crate::command();
    command.arg("-C").arg(dir);
    command
}

fn git(dir: &Path, args: &[&str]) -> io::Result<Output> {
    git_command(dir).args(args).output()
}

/// The errors git prints when it cannot find an author or committer. They
/// arrive before hooks run, so a plain commit that fails this way can be
/// retried with Pearl's stable fallback identity.
fn identity_missing(out: &Output) -> bool {
    if out.status.success() {
        return false;
    }
    let said = String::from_utf8_lossy(&out.stderr);
    said.contains("Author identity unknown")
        || said.contains("Committer identity unknown")
        || said.contains("fatal: empty ident name")
        || said.contains("fatal: unable to auto-detect email address")
        || said.contains("fatal: no email was given and auto-detection is disabled")
}

/// Run a git command that may create a commit, letting git resolve the
/// configured or detected identity itself. Only when git has no identity at
/// all does it retry with the effective config or Pearl's stable placeholder.
fn commit_with_identity(dir: &Path, args: &[&str]) -> io::Result<Output> {
    let out = git(dir, args)?;
    if !identity_missing(&out) {
        return Ok(out);
    }
    let (name, email) = identity(dir);
    let mut command = crate::command();
    command
        .arg("-c")
        .arg(format!("user.name={name}"))
        .arg("-c")
        .arg(format!("user.email={email}"))
        .arg("-C")
        .arg(dir)
        .args(args);
    command.output()
}

/// A git command that may create commits through a rebase. Its identity is
/// resolved before the first process because a failed rebase leaves state that
/// a blind retry would mistake for staged work.
fn git_with_identity(dir: &Path, args: &[&str]) -> io::Result<Output> {
    let (name, email) = identity(dir);
    let mut command = crate::command();
    command
        .arg("-c")
        .arg(format!("user.name={name}"))
        .arg("-c")
        .arg(format!("user.email={email}"))
        .arg("-C")
        .arg(dir)
        .args(args);
    command.output()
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
    if !same_path(&real_root, &workspace) {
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

/// Whether `dir` is a checkout top level, read from its `.git` entry without
/// starting git. A vanished worktree and a plain directory both answer false;
/// anything unusual falls through to `discover`.
pub fn is_checkout(dir: &Path) -> bool {
    dir.is_dir() && (dir.join(".git").is_dir() || checkout_git_dir(dir).is_some())
}

/// Whether `path` is a link of `repo`'s checkout currently standing on
/// `branch`. Both the shared git directory and the checked-out branch must
/// match, so a plain directory, a stale checkout on another branch, or an
/// unrelated repository nested at the same path is refused.
pub fn line_checkout_ready(repo: &Path, path: &Path, branch: &str) -> bool {
    if branch.trim().is_empty() || !is_checkout(path) {
        return false;
    }
    let Some(repo_common) = common_git_dir(repo) else {
        return false;
    };
    let Some(path_common) = common_git_dir(path) else {
        return false;
    };
    if !same_path(&path_common, &repo_common) {
        return false;
    }
    let on_branch = discover(path)
        .and_then(|found| found.current_branch())
        .is_some_and(|on| on == branch);
    // A rebase leaves HEAD detached while it replays the branch's commits. The
    // worktree is still that branch's, and repairing it would try to check the
    // branch out a second time.
    on_branch || rebasing_branch(path).is_some_and(|on| on == branch)
}

/// The branch a rebase in `dir` is replaying, when one is paused mid-way.
fn rebasing_branch(dir: &Path) -> Option<String> {
    let gitdir = checkout_git_dir(dir)?;
    for state in ["rebase-merge", "rebase-apply"] {
        let Ok(body) = std::fs::read_to_string(gitdir.join(state).join("head-name")) else {
            continue;
        };
        if let Some(name) = body.trim().strip_prefix("refs/heads/") {
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

impl Repository {
    /// The user's current branch, named as `git branch` shows it; detached
    /// HEAD falls back to the short commit.
    pub fn current_branch(&self) -> Option<String> {
        if let Some(name) = read_branch(&self.root) {
            return Some(name);
        }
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

/// A checkout's git directory, read from `.git` without starting git.
///
/// A normal checkout keeps `.git` as a directory; a linked worktree or a
/// submodule keeps a `.git` file naming the directory that holds its `HEAD`
/// and operation state. `None` means the layout is not one of those, so the
/// caller falls back to asking git (which also handles an enclosing
/// repository when `dir` is below its top).
pub(crate) fn checkout_git_dir(dir: &Path) -> Option<PathBuf> {
    let dot = dir.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let body = std::fs::read_to_string(&dot).ok()?;
    let rest = body.trim().strip_prefix("gitdir:")?.trim();
    if rest.is_empty() {
        return None;
    }
    let path = PathBuf::from(rest);
    let gitdir = if path.is_absolute() {
        path
    } else {
        dir.join(path)
    };
    gitdir.is_dir().then_some(gitdir)
}

/// The shared git directory of a checkout: the directory itself for a normal
/// repository, or the `commondir` a linked worktree names.
fn shared_git_dir(gitdir: &Path) -> PathBuf {
    if let Ok(body) = std::fs::read_to_string(gitdir.join("commondir")) {
        let name = body.trim();
        if !name.is_empty() {
            let path = PathBuf::from(name);
            let path = if path.is_absolute() {
                path
            } else {
                gitdir.join(path)
            };
            return std::fs::canonicalize(&path).unwrap_or(path);
        }
    }
    gitdir.to_path_buf()
}

fn is_commit_id(text: &str) -> bool {
    (text.len() == 40 || text.len() == 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

enum RefRead {
    Commit(String),
    Missing,
    Unreadable,
}

/// Resolve a ref by reading loose refs and then `packed-refs`, so ordinary
/// reads do not pay for a git process. `Unreadable` hands the question back to
/// git.
fn read_ref(gitdir: &Path, shared: &Path, name: &str, depth: u8) -> RefRead {
    if depth > 4 || name.is_empty() {
        return RefRead::Unreadable;
    }
    for base in [gitdir, shared] {
        let path = base.join(name);
        match std::fs::read_to_string(&path) {
            Ok(body) => {
                let body = body.trim();
                if let Some(target) = body.strip_prefix("ref:") {
                    return read_ref(gitdir, shared, target.trim(), depth + 1);
                }
                return if is_commit_id(body) {
                    RefRead::Commit(body.to_string())
                } else {
                    RefRead::Unreadable
                };
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return RefRead::Unreadable,
        }
    }
    let mut unreadable = false;
    for base in [shared, gitdir] {
        let body = match std::fs::read_to_string(base.join("packed-refs")) {
            Ok(body) => body,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => {
                unreadable = true;
                continue;
            }
        };
        for line in body.lines() {
            if line.starts_with('#') || line.starts_with('^') {
                continue;
            }
            let mut parts = line.split_whitespace();
            let (Some(sha), Some(found)) = (parts.next(), parts.next()) else {
                continue;
            };
            if found == name {
                return if is_commit_id(sha) {
                    RefRead::Commit(sha.to_string())
                } else {
                    RefRead::Unreadable
                };
            }
        }
    }
    if unreadable {
        RefRead::Unreadable
    } else {
        RefRead::Missing
    }
}

/// `HEAD` read from the filesystem: `Some(Some(sha))` is a commit,
/// `Some(None)` an unborn branch, and `None` a layout worth asking git about.
fn read_head(dir: &Path) -> Option<Option<String>> {
    let gitdir = checkout_git_dir(dir)?;
    let body = std::fs::read_to_string(gitdir.join("HEAD")).ok()?;
    let body = body.trim();
    if let Some(target) = body.strip_prefix("ref:") {
        let shared = shared_git_dir(&gitdir);
        return match read_ref(&gitdir, &shared, target.trim(), 0) {
            RefRead::Commit(sha) => Some(Some(sha)),
            RefRead::Missing => Some(None),
            RefRead::Unreadable => None,
        };
    }
    is_commit_id(body).then(|| Some(body.to_string()))
}

/// The branch named by `HEAD` when it is a local branch, or the short commit
/// when it is detached. `None` hands the question back to git.
pub(crate) fn read_branch(dir: &Path) -> Option<String> {
    let gitdir = checkout_git_dir(dir)?;
    let body = std::fs::read_to_string(gitdir.join("HEAD")).ok()?;
    let body = body.trim();
    if let Some(target) = body.strip_prefix("ref:") {
        let name = target.trim().strip_prefix("refs/heads/")?;
        return (!name.is_empty()).then(|| name.to_string());
    }
    is_commit_id(body).then(|| body[..7].to_string())
}

/// The branch a checkout at `dir` stands on, read from its `HEAD` without
/// starting git. A layout the files cannot answer falls back to `discover`.
///
/// Launch calls this for every submodule it auto-provisions a line for; a git
/// process each turned a dozen submodules into a visible pause before the
/// first frame.
pub fn branch_at(dir: &Path) -> Option<String> {
    if let Some(name) = read_branch(dir) {
        return Some(name);
    }
    discover(dir).and_then(|found| found.current_branch())
}

/// A local branch commit read from the ref files, or `None` when the layout is
/// unusual enough to ask git.
fn branch_commit(dir: &Path, branch: &str) -> Option<String> {
    if !dir.is_dir() || branch.is_empty() {
        return None;
    }
    let gitdir = checkout_git_dir(dir)?;
    let shared = shared_git_dir(&gitdir);
    match read_ref(&gitdir, &shared, &format!("refs/heads/{branch}"), 0) {
        RefRead::Commit(sha) => Some(sha),
        RefRead::Missing | RefRead::Unreadable => None,
    }
}

/// The commit a local branch names in `repo`, or `None` when the branch does
/// not exist there. A fork's base is frozen at the commit, not the branch
/// name: the branch moves on with every row, and what was forked was the
/// commit standing there when the key was pressed.
pub fn branch_head_sha(repo: &Path, branch: &str) -> Option<String> {
    if branch.trim().is_empty() || !repo.is_dir() {
        return None;
    }
    if let Some(sha) = branch_commit(repo, branch) {
        return Some(sha);
    }
    let out = git(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{branch}^{{commit}}"),
        ],
    )
    .ok()?;
    if !out.status.success() {
        return None;
    }
    let sha = text(&out);
    (!sha.is_empty()).then_some(sha)
}

/// The first line of the commit message of the commit `sha` names in `repo`,
/// or `None` when it cannot be read. It is the commit-msg subject as git
/// itself reads it, so a merge row can say what landed and not only which
/// commit did.
pub fn commit_subject(repo: &Path, sha: &str) -> Option<String> {
    if sha.trim().is_empty() || !repo.is_dir() {
        return None;
    }
    let out = git(repo, &["log", "-1", "--pretty=format:%s", sha, "--"]).ok()?;
    if !out.status.success() {
        return None;
    }
    let subject = text(&out);
    (!subject.is_empty()).then_some(subject)
}

/// Whether a local branch exists, or `None` when the layout is unusual enough
/// to ask git.
fn branch_ref_present(dir: &Path, branch: &str) -> Option<bool> {
    if !dir.is_dir() || branch.is_empty() {
        return None;
    }
    let gitdir = checkout_git_dir(dir)?;
    let shared = shared_git_dir(&gitdir);
    match read_ref(&gitdir, &shared, &format!("refs/heads/{branch}"), 0) {
        RefRead::Commit(_) => Some(true),
        RefRead::Missing => Some(false),
        RefRead::Unreadable => None,
    }
}

/// Whether a local branch exists in `repo`.
pub fn branch_exists(repo: &Path, branch: &str) -> bool {
    if branch.trim().is_empty() || !repo.is_dir() {
        return false;
    }
    branch_ref_exists(repo, branch).unwrap_or(false)
}

/// Whether a branch exists, falling back to git for unusual checkouts.
fn branch_ref_exists(repo: &Path, branch: &str) -> io::Result<bool> {
    if let Some(exists) = branch_ref_present(repo, branch) {
        return Ok(exists);
    }
    let out = git(
        repo,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )?;
    Ok(out.status.success())
}

/// The commit named by `MERGE_HEAD`, read from the checkout's git directory.
fn merge_head(dir: &Path) -> Option<String> {
    let gitdir = checkout_git_dir(dir)?;
    let body = std::fs::read_to_string(gitdir.join("MERGE_HEAD")).ok()?;
    let sha = body.trim();
    is_commit_id(sha).then(|| sha.to_string())
}

/// The `HEAD` commit of a checkout, or `None` before its first commit.
pub fn head_sha(dir: &Path) -> Option<String> {
    if !dir.is_dir() {
        return None;
    }
    if let Some(head) = read_head(dir) {
        return head;
    }
    let out = git(dir, &["rev-parse", "--verify", "HEAD^{commit}"]).ok()?;
    if !out.status.success() {
        return None;
    }
    let sha = text(&out);
    (!sha.is_empty()).then_some(sha)
}

/// How many commits a checkout gained on top of `before`, whoever made
/// them: a row commits through its own tool or in a shell, and the branch is
/// the one record of what the row's work came to.
pub fn commits_since(dir: &Path, before: &str) -> u32 {
    if head_sha(dir).as_deref() == Some(before) {
        return 0;
    }
    let range = format!("{before}..HEAD");
    let Ok(out) = git(dir, &["rev-list", "--count", &range]) else {
        return 0;
    };
    if !out.status.success() {
        return 0;
    }
    text(&out).parse().unwrap_or(0)
}

/// How many commits `branch` holds that `base` does not: the work a
/// workline still has waiting to merge back into its baseline.
pub fn branch_commits_ahead(dir: &Path, base: &str, branch: &str) -> u32 {
    if base.is_empty() || branch.is_empty() {
        return 0;
    }
    let range = format!("{base}..{branch}");
    let Ok(out) = git(dir, &["rev-list", "--count", &range]) else {
        return 0;
    };
    if !out.status.success() {
        return 0;
    }
    text(&out).parse().unwrap_or(0)
}

/// Paths a checkout has changed relative to its index and HEAD: staged,
/// unstaged and untracked, excluding pearl's own scratch files. Read from
/// git, so nothing private has to remember what a row wrote. Untracked files
/// are listed one by one (`-uall`) so a directory's contents can never hide
/// behind a single entry.
pub fn dirty_paths(dir: &Path) -> Vec<String> {
    changed_paths(dir).unwrap_or_default()
}

/// How many paths git reports changed, or `None` when git did not answer: an
/// unknown count is not a clean tree.
pub(crate) fn dirty_count(dir: &Path) -> Option<usize> {
    changed_paths(dir).map(|paths| paths.len())
}

/// The changed paths, or `None` when git could not be asked or refused.
fn changed_paths(dir: &Path) -> Option<Vec<String>> {
    let out = git(
        dir,
        &["status", "--porcelain", "-z", "--untracked-files=all"],
    )
    .ok()?;
    if !out.status.success() {
        return None;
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
            if let Some(old) = parts.next()
                && !old.is_empty()
                && !is_pearl_scratch(old)
            {
                paths.push(old.to_string());
            }
        }
    }
    Some(paths)
}

fn is_pearl_scratch(name: &str) -> bool {
    name.split('/').any(|part| part.starts_with(".pearl"))
}

/// A compact description of the work a commit would record, for writing a
/// meaningful message from an LLM: the branch, the repository's recent commit
/// style, the pending status and diff for the row's paths, and short excerpts
/// of small untracked files. Empty paths describe the whole checkout, which is
/// what a merge or rebase in progress needs.
pub fn change_summary(root: &Path, paths: &[String]) -> String {
    let mut sections: Vec<String> = Vec::new();
    if let Ok(out) = git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"]) {
        let branch = text(&out);
        if !branch.is_empty() {
            sections.push(format!("Branch: {branch}"));
        }
    }
    if let Ok(out) = git(root, &["log", "-8", "--pretty=format:%s"]) {
        let log = text(&out);
        if !log.is_empty() {
            sections.push(format!("Recent commit subjects:\n{log}"));
        }
    }

    let mut status_args = vec!["status", "--short", "--untracked-files=all", "--"];
    status_args.extend(paths.iter().map(String::as_str));
    let status = git(root, &status_args)
        .ok()
        .filter(|out| out.status.success());
    let status_text = status.as_ref().map(text).unwrap_or_default();
    if !status_text.is_empty() {
        sections.push(format!("Pending status:\n{status_text}"));
    }

    let diff = |kind: &[&str]| -> String {
        let mut args = kind.to_vec();
        args.push("--");
        args.extend(paths.iter().map(String::as_str));
        git(root, &args)
            .ok()
            .filter(|out| out.status.success())
            .map(|out| text(&out))
            .unwrap_or_default()
    };
    let staged = diff(&["diff", "--cached"]);
    if !staged.is_empty() {
        sections.push(format!("Staged diff:\n{}", clip_text(&staged, 5_000)));
    }
    let unstaged = diff(&["diff"]);
    if !unstaged.is_empty() {
        sections.push(format!("Unstaged diff:\n{}", clip_text(&unstaged, 5_000)));
    }

    // A new file has no diff yet, so show a short excerpt of up to three of
    // them; a commit message that cannot see the new file often only repeats
    // its path.
    for line in status_text
        .lines()
        .filter_map(|line| line.strip_prefix("?? "))
        .take(3)
    {
        let path = root.join(line);
        if let Ok(body) = std::fs::read_to_string(&path) {
            let body = body.trim();
            if !body.is_empty() {
                sections.push(format!("New file {line}:\n{}", clip_text(body, 2_000)));
            }
        }
    }

    clip_text(&sections.join("\n\n"), 14_000)
}

/// The first `limit` characters of `text`, so one huge diff cannot crowd the
/// commit-message request out of the model's window.
fn clip_text(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut clipped: String = text.chars().take(limit).collect();
    clipped.push_str("\n[... truncated ...]");
    clipped
}

/// Whether a checkout has a merge or a rebase in progress.
pub fn in_merge(dir: &Path) -> bool {
    if let Some(gitdir) = checkout_git_dir(dir) {
        return gitdir.join("MERGE_HEAD").exists() || rebase_in_progress(&gitdir);
    }
    let Ok(out) = git(dir, &["rev-parse", "--verify", "-q", "MERGE_HEAD"]) else {
        return false;
    };
    if out.status.success() {
        return true;
    }
    rebasing_git(dir)
}

/// Whether operation state under a checkout's git directory says a rebase is
/// stopped part-way.
fn rebase_in_progress(gitdir: &Path) -> bool {
    gitdir.join("rebase-merge").exists() || gitdir.join("rebase-apply").exists()
}

/// Whether a rebase is stopped part-way in a checkout.
fn rebasing(dir: &Path) -> bool {
    if let Some(gitdir) = checkout_git_dir(dir) {
        return rebase_in_progress(&gitdir);
    }
    rebasing_git(dir)
}

fn rebasing_git(dir: &Path) -> bool {
    for name in ["rebase-merge", "rebase-apply"] {
        let Ok(out) = git(dir, &["rev-parse", "--git-path", name]) else {
            continue;
        };
        let path = text(&out);
        if !path.is_empty() && (Path::new(&path).exists() || dir.join(&path).exists()) {
            return true;
        }
    }
    false
}

/// The paths a merge still has in conflict, relative to the checkout's top
/// level. A file an edit resolved in the working tree is no longer a conflict
/// even though its index entry stays unmerged until the merge is committed.
pub fn conflict_paths(dir: &Path) -> Vec<String> {
    let Ok(out) = git(dir, &["diff", "--name-only", "--diff-filter=U"]) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    text(&out)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter(|line| {
            let path = dir.join(line);
            match std::fs::read_to_string(&path) {
                Ok(body) => body
                    .lines()
                    .any(|line| line.starts_with("<<<<<<<") || line.starts_with(">>>>>>>")),
                Err(_) => path.exists(),
            }
        })
        .map(str::to_string)
        .collect()
}

/// What syncing a line's worktree with the repository's current commit did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncOutcome {
    /// The worktree already contains the current commit.
    UpToDate,
    /// The current commit was replayed into the worktree.
    Merged,
    /// A merge or rebase is in progress with no conflicts left; committing it
    /// through Pearl's commit tool finishes it.
    NeedsCommit,
    /// A merge is in progress in the worktree and holds these paths.
    Conflicts(Vec<String>),
}

/// What merging a line's branch back into the repository's branch did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeOutcome {
    /// The branch fast-forwarded into the repository's current branch.
    Merged,
    /// The branch was already contained in the current branch.
    UpToDate,
    /// A non-fast-forward merge is staged with `MERGE_HEAD`; committing it
    /// through Pearl's commit tool finishes it with a message the repository
    /// accepts.
    NeedsCommit,
    /// A merge is in progress in the checkout and holds these paths.
    Conflicts(Vec<String>),
}

/// Every path the index still holds unmerged, whether or not its file still
/// carries conflict markers.
fn unmerged_paths(dir: &Path) -> Vec<String> {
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

/// Every path staged for the next commit, relative to `HEAD`.
fn staged_paths(dir: &Path) -> Vec<String> {
    let Ok(out) = git(dir, &["diff", "--cached", "--name-only"]) else {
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

/// Bring the repository's current commit into a line's worktree. The commit is
/// read now rather than remembered: the human may have committed or switched
/// branches since the line was cut. A merge or rebase already in progress is
/// left for a resolve row while its paths are still in conflict, or for a row
/// to commit through Pearl's commit tool once they are resolved.
pub fn sync_from_main(worktree_root: &Path, main_root: &Path) -> io::Result<SyncOutcome> {
    if in_merge(worktree_root) {
        let conflicts = conflict_paths(worktree_root);
        if !conflicts.is_empty() {
            return Ok(SyncOutcome::Conflicts(conflicts));
        }
        return Ok(SyncOutcome::NeedsCommit);
    }
    let Some(main_head) = head_sha(main_root) else {
        return Ok(SyncOutcome::UpToDate);
    };
    if head_sha(worktree_root).as_deref() == Some(main_head.as_str()) {
        return Ok(SyncOutcome::UpToDate);
    }
    let contains = git(
        worktree_root,
        &["merge-base", "--is-ancestor", &main_head, "HEAD"],
    )?;
    if contains.status.success() {
        return Ok(SyncOutcome::UpToDate);
    }
    // Rebasing rather than merging keeps the line's history its own work:
    // no commit naming the branch it was brought up to date with.
    let out = git_with_identity(worktree_root, &["rebase", &main_head])?;
    if out.status.success() {
        return Ok(SyncOutcome::Merged);
    }
    let conflicts = conflict_paths(worktree_root);
    if !conflicts.is_empty() {
        return Ok(SyncOutcome::Conflicts(conflicts));
    }
    Err(failed(
        "cannot sync the line's worktree with the current commit",
        &out,
    ))
}

/// Drop a merge that is in progress in a checkout, leaving the branch where it
/// was.
pub fn abort_merge(root: &Path) -> io::Result<()> {
    if !in_merge(root) {
        return Ok(());
    }
    let out = if rebasing(root) {
        git(root, &["rebase", "--abort"])?
    } else {
        git(root, &["merge", "--abort"])?
    };
    if !out.status.success() {
        return Err(failed("cannot abort the merge", &out));
    }
    Ok(())
}

/// Merge a line's branch into the repository's current branch, read at the
/// moment of the merge so commits made after the request was queued are
/// included. A fast-forward needs no new commit; a non-fast-forward merge is
/// staged and left for a row to commit through Pearl's commit tool, and a
/// conflict leaves the merge in progress for a resolve row.
pub fn merge_into_main(main_root: &Path, branch: &str) -> io::Result<MergeOutcome> {
    let branch_head = match branch_commit(main_root, branch) {
        Some(sha) => sha,
        None => {
            let out = git(
                main_root,
                &["rev-parse", "--verify", &format!("{branch}^{{commit}}")],
            )?;
            if !out.status.success() {
                return Err(failed("cannot read the line's branch", &out));
            }
            text(&out)
        }
    };
    if in_merge(main_root) {
        if rebasing(main_root) {
            return Err(io::Error::other(
                "a rebase is in progress in the repository; pearl leaves it to the human",
            ));
        }
        if merge_head(main_root).as_deref() != Some(branch_head.as_str()) {
            return Err(io::Error::other(
                "a different merge is in progress in the repository",
            ));
        }
        let conflicts = conflict_paths(main_root);
        if conflicts.is_empty() {
            return Ok(MergeOutcome::NeedsCommit);
        }
        return Ok(MergeOutcome::Conflicts(conflicts));
    }
    if head_sha(main_root).as_deref() == Some(branch_head.as_str()) {
        return Ok(MergeOutcome::UpToDate);
    }
    let contained = git(
        main_root,
        &["merge-base", "--is-ancestor", &branch_head, "HEAD"],
    )?;
    if contained.status.success() {
        return Ok(MergeOutcome::UpToDate);
    }
    // The line is rebased onto the current commit before its rows, so in the
    // ordinary case this fast-forwards and the line's own commits land as
    // themselves, with no merge commit. Only work committed after the line was
    // last brought up to date needs a merge commit, and that commit's message
    // is written and checked through Pearl's commit tool.
    let out = git_with_identity(main_root, &["merge", "--no-commit", branch])?;
    if out.status.success() {
        return Ok(if in_merge(main_root) {
            MergeOutcome::NeedsCommit
        } else {
            MergeOutcome::Merged
        });
    }
    let conflicts = conflict_paths(main_root);
    if !conflicts.is_empty() {
        return Ok(MergeOutcome::Conflicts(conflicts));
    }
    Err(failed(
        "cannot merge the line's branch into the current branch",
        &out,
    ))
}

/// Commit only `paths` in a worktree, leaving unrelated dirty files alone:
/// other unstaged files stay untouched and anything already staged for another
/// path stays staged, never entering this commit. A merge or rebase in
/// progress is committed whole with `message`, so git records the merge and
/// runs the repository's commit-msg hook against the message the model wrote.
pub fn commit_paths(root: &Path, message: &str, paths: &[String]) -> io::Result<CommitOutcome> {
    commit_paths_with_links(root, message, paths, None)
}

/// Like [`commit_paths`], when the caller already knows the checkout's
/// gitlinks. A row that already read them avoids a `git ls-files` process
/// just to commit its own paths.
pub fn commit_paths_with_links(
    root: &Path,
    message: &str,
    paths: &[String],
    links: Option<&[String]>,
) -> io::Result<CommitOutcome> {
    if in_merge(root) {
        return commit_merge_in_progress(root, message);
    }
    let owned;
    let links: &[String] = match links {
        Some(links) => links,
        None => {
            owned = gitlinks(root);
            &owned
        }
    };
    let mut wanted: Vec<&str> = Vec::new();
    for path in paths {
        let path = path.as_str();
        if path.is_empty()
            || links.iter().any(|l| crate::paths::is_under(path, l))
            || wanted.iter().any(|w| crate::paths::same_rel(w, path))
        {
            continue;
        }
        wanted.push(path);
    }
    if wanted.is_empty() {
        return Ok(CommitOutcome::Empty);
    }
    // Ignored and vanished paths make `git add` fail, but that is the rare
    // case: try the batch first and only ask git which names are ignored or
    // gone when it refuses the whole call.
    let mut ignored: Vec<String> = Vec::new();
    let mut vanished: Vec<String> = Vec::new();
    loop {
        let mut add = vec!["add", "--"];
        add.extend(wanted.iter().copied());
        let out = git(root, &add)?;
        if out.status.success() {
            break;
        }
        if !ignored.is_empty() || !vanished.is_empty() {
            return Err(failed("cannot stage the row's changes", &out));
        }
        let asked: Vec<String> = wanted.iter().map(|path| path.to_string()).collect();
        ignored = ignored_paths(root, &asked);
        // A row can record a path and then delete it, leaving a name in its
        // changed paths that is gone from disk. If git does not track that
        // path, no `git add` can ever stage it and one such stale name would
        // sink the whole commit. A deleted path git *does* track is a real
        // deletion, so it stays in the batch and is committed as one.
        let indexed = indexed_paths(root, &asked);
        vanished = asked
            .iter()
            .filter(|path| {
                if root.join(path.as_str()).symlink_metadata().is_ok() {
                    return false;
                }
                // `git add -- dir/` stages a deleted tracked directory even
                // though the directory is gone, so a trailing slash must not
                // hide its indexed files from this check.
                let dir = crate::paths::trim_separators(path);
                !dir.is_empty()
                    && !indexed
                        .iter()
                        .any(|known| crate::paths::is_under(known, dir))
            })
            .cloned()
            .collect();
        if ignored.is_empty() && vanished.is_empty() {
            return Err(failed("cannot stage the row's changes", &out));
        }
        wanted.retain(|path| {
            !ignored.iter().any(|i| crate::paths::same_rel(i, path))
                && !vanished.iter().any(|v| crate::paths::same_rel(v, path))
        });
        if wanted.is_empty() {
            if !ignored.is_empty() {
                // Every path the row named is one git refuses to track:
                // saying the tree matches HEAD would tell the row its work is
                // saved when nothing was.
                return Err(io::Error::other(format!(
                    "nothing to commit: git ignores {} — work inside an ignored path is not \
                     tracked and will not reach the branch",
                    ignored.join(", ")
                )));
            }
            // Everything the row recorded no longer exists and was not tracked:
            // there is nothing left for this commit to carry.
            return Ok(CommitOutcome::Empty);
        }
    }
    let mut diff = vec!["diff", "--cached", "--name-only", "--"];
    diff.extend(wanted.iter().copied());
    let staged = git(root, &diff)?;
    if !staged.status.success() {
        return Err(failed("cannot read the row's staged changes", &staged));
    }
    let names: Vec<String> = text(&staged)
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
    if names.is_empty() {
        return Ok(CommitOutcome::Empty);
    }
    let mut command = vec!["commit", "-m", message, "--"];
    command.extend(wanted.iter().copied());
    let out = commit_with_identity(root, &command)?;
    if !out.status.success() {
        return Err(failed("cannot commit the row's changes", &out));
    }
    let head = head_sha(root).unwrap_or_default();
    Ok(CommitOutcome::Committed { head, paths: names })
}

/// Finish a merge or rebase in progress with a message the model wrote, so
/// the repository's commit-msg hook decides whether the commit may land. A
/// resolved rebase is committed and continued; an empty resolution is dropped
/// by git and needs no message.
fn commit_merge_in_progress(root: &Path, message: &str) -> io::Result<CommitOutcome> {
    let conflicts = conflict_paths(root);
    if !conflicts.is_empty() {
        return Ok(CommitOutcome::Conflicts(conflicts));
    }
    let unmerged = unmerged_paths(root);
    if !unmerged.is_empty() {
        let mut add = vec!["add", "--"];
        add.extend(unmerged.iter().map(String::as_str));
        let out = git(root, &add)?;
        if !out.status.success() {
            return Err(failed("cannot stage the resolved merge", &out));
        }
    }
    if rebasing(root) {
        let cached = git(root, &["diff", "--cached", "--quiet"])?;
        if cached.status.success() {
            let out = git_with_identity(root, &["-c", "core.editor=true", "rebase", "--continue"])?;
            if out.status.success() {
                return Ok(CommitOutcome::Empty);
            }
            let conflicts = conflict_paths(root);
            if !conflicts.is_empty() {
                return Ok(CommitOutcome::Conflicts(conflicts));
            }
            return Err(failed("cannot continue the rebase", &out));
        }
        let paths = staged_paths(root);
        let out = commit_with_identity(root, &["commit", "-m", message])?;
        if !out.status.success() {
            return Err(failed("cannot commit the resolved merge", &out));
        }
        let out = git_with_identity(root, &["-c", "core.editor=true", "rebase", "--continue"])?;
        if !out.status.success() && conflict_paths(root).is_empty() {
            return Err(failed("cannot continue the rebase", &out));
        }
        let head = head_sha(root).unwrap_or_default();
        return Ok(CommitOutcome::Committed { head, paths });
    }
    let paths = staged_paths(root);
    let out = commit_with_identity(root, &["commit", "-m", message])?;
    if !out.status.success() {
        return Err(failed("cannot commit the merge", &out));
    }
    let head = head_sha(root).unwrap_or_default();
    Ok(CommitOutcome::Committed { head, paths })
}

/// The paths an ignore rule covers. A row that wrote into a scratch directory
/// or a build output tree has not made work git will track, and one such path
/// must not sink the commit of the rest: `git add` fails the whole call when
/// any name it is given is ignored.
fn ignored_paths(root: &Path, paths: &[String]) -> Vec<String> {
    if paths.is_empty() {
        return Vec::new();
    }
    // `-z` and a NUL-separated list on stdin, so a path with a space or a
    // quote in it is read as one name and the answer is one name per line
    // whatever characters it holds.
    use std::io::Write;
    use std::process::Stdio;
    let Ok(mut child) = git_command(root)
        .args(["check-ignore", "-z", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return Vec::new();
    };
    if let Some(mut stdin) = child.stdin.take() {
        for path in paths {
            let _ = stdin.write_all(path.as_bytes());
            let _ = stdin.write_all(b"\0");
        }
    }
    let Ok(out) = child.wait_with_output() else {
        return Vec::new();
    };
    // 0 is "some are ignored", 1 is "none are"; anything else is a git that
    // could not answer, and `git add` is then the one that says what is wrong.
    if !matches!(out.status.code(), Some(0) | Some(1)) {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

/// The paths among `paths` that git already tracks in the index. A path that
/// is gone from disk but still in the index is a deletion `git add` stages
/// normally; a path that is gone and untracked is stale bookkeeping.
fn indexed_paths(root: &Path, paths: &[String]) -> Vec<String> {
    if paths.is_empty() {
        return Vec::new();
    }
    let mut command = vec!["ls-files", "-z", "--"];
    command.extend(paths.iter().map(String::as_str));
    let Ok(out) = git(root, &command) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

/// Commit everything in a worktree, including a resolved merge. Used by
/// Pearl's commit tool and by callers that already decided the whole tree is
/// the work.
pub fn commit_worktree(root: &Path, message: &str) -> io::Result<CommitOutcome> {
    let paths = dirty_paths(root);
    commit_paths(root, message, &paths)
}

/// Which submodule repositories a task text names, as indices into `repos`
/// (the repository the scan started from is index 0 and is never returned). A
/// task names one by its declared name, by its path under that repository, or
/// by the path of a submodule whose working directory sits outside it.
pub fn named_submodules(repos: &[(String, PathBuf)], text: &str) -> Vec<usize> {
    if repos.len() <= 1 {
        return Vec::new();
    }
    let root = &repos[0].1;
    let lower = text.to_lowercase().replace('\\', "/");
    let mut hits = Vec::new();
    for (i, (name, path)) in repos.iter().enumerate().skip(1) {
        let name = name.to_lowercase();
        let by_name = mentions_at_boundary(&lower, &name);
        let by_path = path_candidates(root, path)
            .iter()
            .any(|candidate| mentions_at_boundary(&lower, candidate));
        if by_name || by_path {
            hits.push(i);
        }
    }
    hits
}

/// Whether `text` names the repository at `path` (known as `name`), using
/// any spelling a task may write: its declared name, its directory basename,
/// or a path relative to `root` -- including `../` forms, interior suffixes
/// and the absolute path. Matching respects identifier boundaries, so
/// `parser` never matches inside `parser-core` and `libs/sub` never matches
/// inside `libs/sub2`.
pub fn names_repo(root: &Path, name: &str, path: &Path, text: &str) -> bool {
    let lower = text.to_lowercase().replace('\\', "/");
    let name = name.to_lowercase();
    if !name.is_empty() && mentions_at_boundary(&lower, &name) {
        return true;
    }
    if let Some(base) = path.file_name() {
        let base = base.to_string_lossy().to_lowercase();
        if !base.is_empty() && mentions_at_boundary(&lower, &base) {
            return true;
        }
    }
    path_candidates(root, path)
        .iter()
        .any(|candidate| mentions_at_boundary(&lower, candidate))
}

/// The path or command in `text` that names work in the origin repository
/// itself, if any, as the token the task wrote.
///
/// A task that drives the origin repository -- runs a script at its root or
/// edits a file there -- names submodules as arguments or subjects without
/// standing inside them. Routing on those names alone would move or fan the
/// row onto the submodules, and the script would never run where it lives.
/// So this looks for a token that resolves on disk to an existing file in the
/// origin checkout, or to an existing path written with a separator, outside
/// every submodule repository. That is a fact about the checkout, not a guess
/// about the words: a bare submodule name resolves inside that submodule and
/// is not origin work, a path inside a submodule stays the submodule's, and a
/// token that names nothing on disk is left to the ordinary submodule scan.
pub fn names_origin_work(repos: &[(String, PathBuf)], text: &str) -> Option<String> {
    let (_, root) = repos.first()?;
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.clone());
    let submodules: Vec<PathBuf> = repos
        .iter()
        .skip(1)
        .map(|(_, path)| std::fs::canonicalize(path).unwrap_or_else(|_| path.clone()))
        .collect();
    for token in path_tokens(text) {
        let Ok(resolved) = std::fs::canonicalize(root.join(&token)) else {
            continue;
        };
        if !resolved.starts_with(&root) {
            continue;
        }
        if submodules
            .iter()
            .any(|sub| resolved == *sub || resolved.starts_with(sub))
        {
            continue;
        }
        let written_as_path = token.contains('/') || token.contains('\\');
        if resolved.is_file() || written_as_path {
            return Some(token);
        }
    }
    None
}

/// The runs of path letters a task text can name a file with: ASCII letters,
/// digits, `_`, `-`, `.`, `/` and `\\`. Written without CJK or shell
/// punctuation, so a path named inside a sentence written without spaces
/// around it is still one token and a backtick or comma is never part of it.
fn path_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '\\') {
            at.push(c);
        } else {
            push_token(&mut out, &mut at);
        }
    }
    push_token(&mut out, &mut at);
    out
}

fn push_token(out: &mut Vec<String>, at: &mut String) {
    let token = at.trim_end_matches('.').to_string();
    at.clear();
    if token.is_empty() || token == "." || token == ".." {
        return;
    }
    if !token.chars().any(|c| c.is_ascii_alphanumeric()) {
        return;
    }
    out.push(token);
}

/// The path spellings a task may use to name `path`. Inside the superproject
/// that is the relative path; outside it we also try the relative `../...`
/// form and interior suffixes such as `libs/tks` so a task never has to write
/// the whole absolute path.
pub fn path_candidates(root: &Path, path: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rel) = path.strip_prefix(root) {
        let rel = rel.to_string_lossy().replace('\\', "/").to_lowercase();
        if !rel.is_empty() {
            out.push(rel);
        }
        return out;
    }
    let full = path.to_string_lossy().replace('\\', "/").to_lowercase();
    let trimmed = full.trim_start_matches('/').to_string();
    if !trimmed.is_empty() {
        out.push(trimmed.clone());
    }
    // A `../relative` spelling computed from the two absolute paths.
    let root_parts: Vec<String> = root
        .to_string_lossy()
        .replace('\\', "/")
        .split('/')
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    let path_parts: Vec<String> = path
        .to_string_lossy()
        .replace('\\', "/")
        .split('/')
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    let common = root_parts
        .iter()
        .zip(path_parts.iter())
        .take_while(|(a, b)| a == b)
        .count();
    if common < root_parts.len() && common < path_parts.len() {
        let mut relative = String::new();
        for _ in common..root_parts.len() {
            relative.push_str("../");
        }
        relative.push_str(&path_parts[common..].join("/"));
        let relative = relative.to_lowercase();
        if !relative.is_empty() {
            out.push(relative.clone());
            if let Some(stripped) = relative.strip_prefix("../") {
                out.push(stripped.to_string());
            }
        }
    }
    // Interior two-component suffixes (or longer) of an absolute outside path.
    let parts: Vec<&str> = trimmed.split('/').filter(|part| !part.is_empty()).collect();
    for start in 0..parts.len().saturating_sub(1) {
        let suffix = parts[start..].join("/");
        if !suffix.is_empty() && !out.contains(&suffix) {
            out.push(suffix);
        }
    }
    out
}

/// Whether `haystack` mentions `needle` without running into a neighbouring
/// identifier character. This keeps `parser` from matching inside
/// `parser-core` and `libs/sub` from matching inside `libs/sub2`, while a
/// trailing `/` still lets a submodule path match a file below it. Only ASCII
/// counts as an identifier character, so a submodule named inside a sentence
/// written without spaces around it (`是不是pearl-text/pearl-vim的bug`) is still
/// named.
pub fn mentions_at_boundary(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    haystack.match_indices(needle).any(|(at, _)| {
        let before = haystack[..at].chars().next_back();
        let after = haystack[at + needle.len()..].chars().next();
        !before.is_some_and(is_identifier_char) && !after.is_some_and(is_identifier_char)
    })
}

fn is_identifier_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// The repositories a launch can cut a work line from: the superproject's
/// root, then every submodule declared in `.gitmodules`, recursively through
/// nested submodules. Paths are absolute so a line always cuts from the
/// repository it names, never from whichever checkout happens to be the launch
/// root. A submodule directory may live outside the superproject directory
/// (a `../libs/tks` path in `.gitmodules`); it is still discovered. Each
/// repository is visited once, which also breaks any `.gitmodules` cycle.
pub fn repositories(root: &Path) -> Vec<(String, PathBuf)> {
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let root_name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| String::from("root"));
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    seen.insert(root.clone());
    out.push((root_name, root.clone()));
    discover_submodules(&root, &mut out, &mut seen, 0);
    out
}

fn discover_submodules(
    repo: &Path,
    out: &mut Vec<(String, PathBuf)>,
    seen: &mut HashSet<PathBuf>,
    depth: usize,
) {
    if depth > 32 {
        return;
    }
    let modules = repo.join(".gitmodules");
    if !modules.is_file() {
        return;
    }
    let file = modules.to_string_lossy().to_string();
    let Ok(out_git) = git(
        repo,
        &[
            "config",
            "-f",
            &file,
            "--get-regexp",
            r"^submodule\..*\.path$",
        ],
    ) else {
        return;
    };
    for line in text(&out_git).lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let Some(rel) = parts.next() else { continue };
        let name = key
            .strip_prefix("submodule.")
            .and_then(|k| k.strip_suffix(".path"))
            .unwrap_or(rel);
        let name = name.rsplit('/').next().unwrap_or(name).to_string();
        let path = repo.join(rel);
        let Ok(canonical) = std::fs::canonicalize(&path) else {
            continue;
        };
        if !canonical.is_dir() || !seen.insert(canonical.clone()) {
            continue;
        }
        out.push((name, canonical.clone()));
        discover_submodules(&canonical, out, seen, depth + 1);
    }
}

/// Paths recorded as gitlinks (submodule pointers) in this repository.
pub fn gitlink_paths(root: &Path) -> Vec<String> {
    gitlinks(root)
}

fn gitlinks(root: &Path) -> Vec<String> {
    let Ok(out) = git(root, &["ls-files", "--stage", "-z"]) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter_map(|entry| {
            let (meta, path) = entry.split_once('\t')?;
            meta.starts_with("160000 ").then(|| path.to_string())
        })
        .collect()
}

/// The absolute common git directory shared by a repository and its linked
/// worktrees. `None` when `dir` is not a checkout.
fn common_git_dir(dir: &Path) -> Option<PathBuf> {
    let out = git(
        dir,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = PathBuf::from(text(&out));
    if path.as_os_str().is_empty() {
        return None;
    }
    Some(std::fs::canonicalize(&path).unwrap_or(path))
}

/// Every registered worktree of `repo`, as `(path, checked-out branch)`.
fn registered_worktrees(repo: &Path) -> Option<Vec<(PathBuf, Option<String>)>> {
    let out = git(repo, &["worktree", "list", "--porcelain"]).ok()?;
    if !out.status.success() {
        return None;
    }
    let mut entries: Vec<(PathBuf, Option<String>)> = Vec::new();
    let mut current: Option<PathBuf> = None;
    let mut branch: Option<String> = None;
    let flush = |entries: &mut Vec<(PathBuf, Option<String>)>,
                 current: &mut Option<PathBuf>,
                 branch: &mut Option<String>| {
        if let Some(path) = current.take() {
            entries.push((path, branch.take()));
        }
    };
    for line in text(&out).lines() {
        if let Some(rest) = line.strip_prefix("worktree ") {
            flush(&mut entries, &mut current, &mut branch);
            current = Some(PathBuf::from(rest));
        } else if let Some(rest) = line.strip_prefix("branch refs/heads/") {
            branch = Some(rest.to_string());
        } else if line.is_empty() {
            flush(&mut entries, &mut current, &mut branch);
        }
    }
    flush(&mut entries, &mut current, &mut branch);
    Some(entries)
}

fn same_path(a: &Path, b: &Path) -> bool {
    crate::paths::same(a, b)
}

/// Safely release the linked worktree and branch of a reclaimed work line.
///
/// Returns `Ok(true)` only when the worktree and branch are gone (or already
/// absent) and it was safe to remove them. Refuses dirty or in-progress
/// checkouts, the main checkout, unmerged branches, branches checked out
/// elsewhere, and checkouts that do not belong to `repo`. It never forces a
/// removal and never deletes an unmerged branch.
pub fn release_line_worktree(repo: &Path, path: &Path, branch: &str) -> io::Result<bool> {
    let repo = std::fs::canonicalize(repo).unwrap_or_else(|_| repo.to_path_buf());
    if branch.trim().is_empty() {
        return Ok(false);
    }
    let requested_present = !path.as_os_str().is_empty() && path.exists();
    let requested = if requested_present {
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    if requested_present && same_path(&repo, &requested) {
        return Ok(false);
    }

    let Some(repo_common) = common_git_dir(&repo) else {
        return Ok(false);
    };
    let branch_ref = format!("refs/heads/{branch}");
    if !branch_ref_exists(&repo, branch)? {
        if requested_present {
            return Ok(false);
        }
        forget_worktree_label(&requested);
        return Ok(true);
    }

    // A branch is safe to forget when every commit it carries is either an
    // ancestor of HEAD or patch-equivalent to a commit already in HEAD. The
    // second arm is what lets a cherry-picked or rebased line be cleaned up:
    // `git branch -d` would refuse it even though none of its work is missing.
    if !branch_is_integrated(&repo, &branch_ref)? {
        return Ok(false);
    }

    let entries = registered_worktrees(&repo).unwrap_or_default();
    let worktree = if requested_present {
        let Some((_, checked_out)) = entries
            .iter()
            .find(|(entry_path, _)| same_path(entry_path, &requested))
        else {
            return Ok(false);
        };
        if checked_out.as_deref() != Some(branch) {
            return Ok(false);
        }
        Some(requested.clone())
    } else {
        // The line forgot its path, but the branch may still be checked out in
        // one of the repository's linked worktrees. Clean that worktree when
        // it is provably clean and the branch is already integrated.
        entries
            .iter()
            .find(|(entry_path, entry_branch)| {
                entry_branch.as_deref() == Some(branch) && !same_path(entry_path, &repo)
            })
            .map(|(entry_path, _)| entry_path.clone())
    };

    let Some(path) = worktree else {
        if requested_present {
            return Ok(false);
        }
        let deleted = git(&repo, &["branch", "-D", branch])?;
        if !deleted.status.success() {
            return Ok(false);
        }
        forget_worktree_label(&requested);
        return Ok(true);
    };

    if entries.iter().any(|(entry_path, entry_branch)| {
        entry_branch.as_deref() == Some(branch) && !same_path(entry_path, &path)
    }) {
        return Ok(false);
    }
    // A linked worktree shares the repository's git directory; an unrelated
    // repository nested at the same path would not.
    if common_git_dir(&path).is_none_or(|common| !same_path(&common, &repo_common)) {
        return Ok(false);
    }
    if head_sha(&path).is_none() || in_merge(&path) || !dirty_paths(&path).is_empty() {
        return Ok(false);
    }

    let path_text = path.to_string_lossy().to_string();
    let removed = git(&repo, &["worktree", "remove", &path_text])?;
    if !removed.status.success() {
        return Ok(false);
    }
    let deleted = git(&repo, &["branch", "-D", branch])?;
    if !deleted.status.success() {
        return Ok(false);
    }
    forget_worktree_label(&path);
    Ok(true)
}

/// Whether every commit on `branch_ref` is already in the repository's HEAD,
/// either as an ancestor or by patch-equivalence (a cherry-pick, rebase or
/// squash that kept the same diff). A branch with any unintegrated commit is
/// refused so cleanup can never drop work the human has not merged.
fn branch_is_integrated(repo: &Path, branch_ref: &str) -> io::Result<bool> {
    let contained = git(repo, &["merge-base", "--is-ancestor", branch_ref, "HEAD"])?;
    if contained.status.success() {
        return Ok(true);
    }
    let cherry = git(repo, &["cherry", "HEAD", branch_ref])?;
    if !cherry.status.success() {
        return Ok(false);
    }
    Ok(!text(&cherry).lines().any(|line| line.starts_with('+')))
}

/// Create a linked worktree and branch for a work line. The directory is a
/// sibling of the repository named `.pearl-line-<repo>-<slug>`, so it is never
/// tracked by the repository itself.
pub fn create_worktree(repo: &Path, slug: &str, branch: &str, base: &str) -> io::Result<PathBuf> {
    let repo = std::fs::canonicalize(repo)?;
    let name = repo
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| String::from("repo"));
    let path = repo
        .parent()
        .unwrap_or(&repo)
        .join(format!(".pearl-line-{name}-{slug}"));
    if path.exists() {
        if line_checkout_ready(&repo, &path, branch) {
            return Ok(path);
        }
        let why = if is_checkout(&path) {
            match discover(&path).and_then(|found| found.current_branch()) {
                Some(on) => format!("it is checked out on {on}, not {branch}"),
                None => format!("it is not standing on {branch}"),
            }
        } else {
            String::from("it is not a git checkout")
        };
        return Err(io::Error::other(format!(
            "cannot reuse the line worktree at {}: {why}",
            crate::paths::display(&path.to_string_lossy())
        )));
    }
    // A directory that vanished leaves its worktree registration behind, and
    // git refuses to add the same path until the stale entry is pruned. The
    // directory is already gone, so pruning removes only bookkeeping.
    let stale_registration = registered_worktrees(&repo)
        .unwrap_or_default()
        .iter()
        .any(|(entry, _)| same_path(entry, &path));
    if stale_registration {
        let pruned = git(&repo, &["worktree", "prune"])?;
        if !pruned.status.success() {
            return Err(failed("cannot clear the vanished line worktree", &pruned));
        }
    }
    let path_text = path.to_string_lossy().to_string();
    let exists = branch_ref_exists(&repo, branch)?;
    let out = if exists {
        git(&repo, &["worktree", "add", "-q", &path_text, branch])?
    } else {
        let base = if base.is_empty() { "HEAD" } else { base };
        git(
            &repo,
            &["worktree", "add", "-q", "-b", branch, &path_text, base],
        )?
    };
    if !out.status.success() {
        return Err(failed("cannot create the line's worktree", &out));
    }
    Ok(path)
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
            if crate::paths::is_under(path, sub) {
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
