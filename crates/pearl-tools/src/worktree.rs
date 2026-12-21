//! worktree --- one git worktree per topic, and the commit, sync and merge
//! that carry its rows back to the main line.
//!
//! Every topic works in a worktree of its own, cut from the user's current
//! branch and kept under the repository's common git directory so it never
//! appears in `git status` or in the tree a subtree check walks. Its rows
//! write there without contending with another line: there is no shared
//! tree to guard and no write lock to take.
//!
//! The work comes home in two steps, and both are plain git operations the
//! runner can drive without a model until they conflict. Before a topic row
//! begins, the worktree is synced with the user's current branch; when a row
//! settles, whatever it changed is committed and a merge is queued for the
//! main line. A conflict is resolved by a row of its own, not by this module.

use std::collections::HashMap;
use std::io;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// The repository a workspace root belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// The repository's working tree top level, the directory `git worktree`
    /// and the main line's branch live in.
    pub root: PathBuf,
    /// The shared git directory, where the linked worktrees wait.
    pub common_dir: PathBuf,
}

/// A topic's worktree: where it stands, and the branch it commits to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicWorktree {
    /// The worktree's repository top level.
    pub root: PathBuf,
    /// The branch checked out in it.
    pub branch: String,
}

/// How the worktree compares with the main line after a sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncOutcome {
    /// The main line's current commit is already in the worktree.
    UpToDate,
    /// The main line was merged in, cleanly.
    Merged,
    /// The merge stopped on these paths; a resolve row is needed.
    Conflicts(Vec<String>),
}

/// How a merge back into the main line ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeOutcome {
    /// The topic branch is in the main line now.
    Merged,
    /// The merge stopped on these paths; a resolve row is needed.
    Conflicts(Vec<String>),
}

/// What committing the worktree left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitOutcome {
    /// A commit was made, with the paths it holds.
    Committed { head: String, paths: Vec<String> },
    /// There was nothing to commit.
    Empty,
    /// A merge is still holding these unmerged paths.
    Conflicts(Vec<String>),
}

/// pearl's placeholder author, used only where a repository names nobody.
const PLACEHOLDER_NAME: &str = "pearl";
const PLACEHOLDER_EMAIL: &str = "pearl@localhost";

/// What a repository signs its own commits with.
///
/// A commit pearl makes on the human's behalf carries the human's name, so
/// the repository's own `user.name` and `user.email` are read first and the
/// placeholder is kept only for a repository that configures nobody.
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

/// A git command on `dir`, signing with the repository's own identity.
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

/// Sign a command with the repository's own identity, so a commit pearl makes
/// on the human's behalf carries the human's name rather than a placeholder
/// nobody configured.
fn authored(mut command: std::process::Command, dir: &Path) -> std::process::Command {
    let (name, email) = identity(dir);
    command
        .env("GIT_AUTHOR_NAME", &name)
        .env("GIT_AUTHOR_EMAIL", &email)
        .env("GIT_COMMITTER_NAME", &name)
        .env("GIT_COMMITTER_EMAIL", &email);
    command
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
///
/// A plain directory that merely contains a repository is not one, and a
/// subdirectory of another repository is not started as if the parent were
/// its root. A submodule answers with its own top level, so it is its own
/// repository. One check at startup is all the discovery the product needs.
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
    /// The user's current branch in the main checkout, named as `git branch`
    /// shows it; detached HEAD falls back to the short commit.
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

    /// The commit the main line is on now.
    pub fn current_head(&self) -> Option<String> {
        head_sha(&self.root)
    }
}

/// The branch a topic's worktree commits to.
pub fn branch_for(topic: &str) -> String {
    format!("pearl/topic/{topic}")
}

/// Where a topic's worktree lives: under the shared git directory, beside the
/// repository's own refs, never in the working tree the human reads.
pub fn worktree_path(repo: &Repository, topic: &str) -> PathBuf {
    repo.common_dir.join("pearl-worktrees").join(topic)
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
/// unstaged and untracked, excluding `.pearl*` scratch files. Read from git,
/// so nothing private has to remember what a row wrote.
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

/// Whether a path is pearl's own scratch rather than the human's work.
fn is_pearl_scratch(name: &str) -> bool {
    name.split('/')
        .any(|part| part.starts_with(".pearl"))
}

/// Cut or reopen the worktree a topic owns. The first call cuts it from the
/// main line's current commit; later calls reuse the tree and its branch, so
/// a restored queue finds the work it left.
pub fn ensure_worktree(
    repo: &Repository,
    topic: &str,
    base: Option<&str>,
) -> io::Result<TopicWorktree> {
    let path = worktree_path(repo, topic);
    let branch = branch_for(topic);
    if is_worktree(&path) {
        ensure_submodules(&path, &repo.root, topic)?;
        return Ok(TopicWorktree { root: path, branch });
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // A worktree removed behind pearl's back leaves a stale entry that makes
    // `git worktree add` refuse the same path.
    let _ = git(&repo.root, &["worktree", "prune"]);
    let has_branch = git(
        &repo.root,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .map(|out| out.status.success())
    .unwrap_or(false);
    let path_text = path.to_string_lossy().into_owned();
    let out = if has_branch {
        git(&repo.root, &["worktree", "add", &path_text, &branch])?
    } else {
        match base {
            Some(base) => git(
                &repo.root,
                &["worktree", "add", "-b", &branch, &path_text, base],
            )?,
            None => git(
                &repo.root,
                &["worktree", "add", "--orphan", "-b", &branch, &path_text],
            )?,
        }
    };
    if !out.status.success() {
        return Err(failed("cannot create the topic's worktree", &out));
    }
    ensure_submodules(&path, &repo.root, topic)?;
    Ok(TopicWorktree { root: path, branch })
}

/// How deep a chain of submodules a topic's worktree follows. Two levels
/// below the launch tree is the same depth the sandbox's write root grants.
const SUBMODULE_DEPTH: usize = 2;

/// The message of a commit that snapshots uncommitted work in a submodule's
/// main checkout so a topic's linked worktree can start from it. The identity
/// and date are fixed, so the same tree over the same parent is the same
/// commit for every topic cut from that state.
const BASE_MESSAGE: &str = "Pearl working tree base";

/// The gitlinks a checkout records in its index, stage 0 only: a conflicted
/// gitlink has no single commit to check out.
fn gitlinks(dir: &Path) -> Vec<(String, String)> {
    let Ok(out) = git(dir, &["ls-files", "-s", "-z"]) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter_map(|entry| {
            let (meta, path) = entry.split_once('\t')?;
            let mut fields = meta.split_whitespace();
            let mode = fields.next()?;
            let sha = fields.next()?;
            let stage = fields.next()?;
            (mode == "160000" && stage == "0").then(|| (path.to_string(), sha.to_string()))
        })
        .collect()
}

fn ref_exists(dir: &Path, name: &str) -> bool {
    git(dir, &["show-ref", "--verify", "--quiet", name])
        .map(|out| out.status.success())
        .unwrap_or(false)
}

fn rev_parse(dir: &Path, rev: &str) -> Option<String> {
    let out = git(dir, &["rev-parse", "--verify", rev]).ok()?;
    out.status
        .success()
        .then(|| text(&out))
        .filter(|sha| !sha.is_empty())
}

fn sub_on_branch(dir: &Path, branch: &str) -> bool {
    git(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .map(|out| out.status.success() && text(&out) == branch)
        .unwrap_or(false)
}

fn base_ref(topic: &str) -> String {
    format!("refs/pearl/base/{topic}")
}

/// Whether a base commit is a snapshot of uncommitted work: a `BASE_MESSAGE`
/// commit whose tree differs from the commit it was cut from. A snapshot of a
/// clean checkout is the parent itself and says nothing.
fn base_carried_work(main_sub: &Path, base: &str) -> bool {
    let Ok(msg) = git(main_sub, &["show", "-s", "--format=%B", base]) else {
        return false;
    };
    if !msg.status.success() || text(&msg).trim() != BASE_MESSAGE {
        return false;
    }
    let Some(parent) = rev_parse(main_sub, &format!("{base}^")) else {
        return false;
    };
    let tree = rev_parse(main_sub, &format!("{base}^{{tree}}"));
    let parent_tree = rev_parse(main_sub, &format!("{parent}^{{tree}}"));
    matches!((tree, parent_tree), (Some(a), Some(b)) if a != b)
}

fn git_owned(dir: &Path, args: &[String]) -> io::Result<Output> {
    git_in(dir).args(args).output()
}

/// The tracked changes of a submodule's main checkout, excluding its own
/// nested submodules (each of those gets its own topic branch and merge).
fn dirty_patch(main_sub: &Path, exclude: &[String]) -> io::Result<Vec<u8>> {
    let mut args: Vec<String> = vec![
        String::from("diff"),
        String::from("HEAD"),
        String::from("--binary"),
        String::from("--"),
        String::from("."),
    ];
    for rel in exclude {
        args.push(format!(":(exclude){rel}"));
    }
    let out = git_owned(main_sub, &args)?;
    if !out.status.success() {
        return Err(failed("cannot read the submodule's changes", &out));
    }
    Ok(out.stdout)
}

fn apply_patch(dir: &Path, patch: &[u8]) -> io::Result<()> {
    let mut child = crate::git_command()
        .arg("-C")
        .arg(dir)
        .args(["apply", "--binary", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(patch)?;
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(failed(
            "cannot mirror the submodule's working changes",
            &out,
        ));
    }
    Ok(())
}

/// Whether a path is one of the files a Pearl run leaves in the directory it
/// was launched from: the conversation log, the claim beside it, and the
/// scratch shelves. Those are a run and not source, so a topic cut from a
/// submodule must not carry them into its base commit.
fn is_pearl_run_file(rel: &str) -> bool {
    let first = rel.split('/').next().unwrap_or(rel);
    first == "pearl-log.jsonl"
        || first == "pearl-log.lock"
        || first.starts_with(".pearl-out-")
        || first == ".pearl-children"
        || first == ".pearl-verify-target"
        || first == ".cargo-check-target"
}

fn copy_untracked(main_sub: &Path, sub: &Path, exclude: &[String]) -> io::Result<()> {
    let out = git(
        main_sub,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )?;
    if !out.status.success() {
        return Ok(());
    }
    for rel in String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter(|rel| !rel.is_empty())
    {
        if exclude
            .iter()
            .any(|dir| rel == dir || rel.starts_with(&format!("{dir}/")))
        {
            continue;
        }
        // Pearl's own run files are not the human's uncommitted work; a launch
        // inside a submodule leaves its log in that checkout, and snapshotting
        // it into the base commit carried a conversation log into the branch.
        if is_pearl_run_file(rel) {
            continue;
        }
        let src = main_sub.join(rel);
        let dst = sub.join(rel);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let meta = std::fs::symlink_metadata(&src)?;
        if meta.file_type().is_symlink() {
            #[cfg(unix)]
            {
                let target = std::fs::read_link(&src)?;
                let _ = std::fs::remove_file(&dst);
                std::os::unix::fs::symlink(target, &dst)?;
            }
            #[cfg(not(unix))]
            {
                let _ = std::fs::copy(&src, &dst);
            }
        } else if meta.is_file() {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

fn commit_snapshot(dir: &Path, tree: &str, parent: &str) -> io::Result<String> {
    let out = authored(git_in(dir), dir)
        .args(["commit-tree", tree, "-p", parent, "-m", BASE_MESSAGE])
        .env("GIT_AUTHOR_DATE", "2000-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2000-01-01T00:00:00Z")
        .output()?;
    if !out.status.success() {
        return Err(failed("cannot record the submodule's working base", &out));
    }
    let sha = text(&out);
    if sha.is_empty() {
        return Err(io::Error::other("the submodule's base commit was empty"));
    }
    Ok(sha)
}

/// Cut a topic worktree for one initialized submodule inside the topic's
/// superproject worktree.
///
/// The submodule's main checkout may be ahead of the superproject's recorded
/// gitlink, or carry uncommitted work. The topic starts from that checkout's
/// current tree: a deterministic base commit snapshots the uncommitted state,
/// and the topic branch is cut from it. This is the topic's own branch in the
/// submodule's repository -- work done under this path is committed and
/// merged back into the submodule, never as a pointer change in the
/// superproject.
fn create_submodule_worktree(main_sub: &Path, sub: &Path, topic: &str) -> io::Result<()> {
    let head = head_sha(main_sub).ok_or_else(|| {
        io::Error::other(format!(
            "the submodule {} has no commit to check out",
            main_sub.display()
        ))
    })?;
    let branch = branch_for(topic);
    let sub_text = sub.to_string_lossy().into_owned();
    let _ = git(main_sub, &["worktree", "prune"]);
    if ref_exists(main_sub, &format!("refs/heads/{branch}")) {
        let out = git(main_sub, &["worktree", "add", &sub_text, &branch])?;
        if !out.status.success() {
            return Err(failed("cannot open the topic's submodule worktree", &out));
        }
        if !ref_exists(main_sub, &base_ref(topic)) {
            let _ = git(main_sub, &["update-ref", &base_ref(topic), &branch]);
        }
        return Ok(());
    }
    let out = git(main_sub, &["worktree", "add", "--detach", &sub_text, &head])?;
    if !out.status.success() {
        return Err(failed(
            "cannot check out the submodule in the topic's worktree",
            &out,
        ));
    }
    let nested: Vec<String> = gitlinks(main_sub).into_iter().map(|(rel, _)| rel).collect();
    let status = git(
        main_sub,
        &[
            "status",
            "--porcelain",
            "--ignore-submodules=all",
            "--untracked-files=all",
        ],
    )?;
    let dirty = status.status.success() && !text(&status).is_empty();
    let base = if dirty {
        let patch = dirty_patch(main_sub, &nested)?;
        if !patch.is_empty() {
            apply_patch(sub, &patch)?;
        }
        copy_untracked(main_sub, sub, &nested)?;
        let add = git(sub, &["add", "-A"])?;
        if !add.status.success() {
            return Err(failed("cannot stage the submodule's working tree", &add));
        }
        let tree = git(sub, &["write-tree"])?;
        if !tree.status.success() {
            return Err(failed("cannot write the submodule's base tree", &tree));
        }
        let tree = text(&tree);
        let head_tree = rev_parse(main_sub, &format!("{head}^{{tree}}")).unwrap_or_default();
        if tree == head_tree {
            head
        } else {
            commit_snapshot(sub, &tree, &head)?
        }
    } else {
        head
    };
    let reset = git(sub, &["reset", "--hard", &base])?;
    if !reset.status.success() {
        return Err(failed("cannot set the submodule's working base", &reset));
    }
    let checkout = git(sub, &["checkout", "-b", &branch])?;
    if !checkout.status.success() {
        return Err(failed(
            "cannot start the topic's branch in the submodule",
            &checkout,
        ));
    }
    let _ = git(main_sub, &["update-ref", &base_ref(topic), &base]);
    Ok(())
}

/// Give a topic's worktree the working copy of every submodule the main
/// checkout has initialized, each on its own topic branch.
///
/// `git worktree add` leaves a gitlink's directory empty: the submodule is
/// recorded in the superproject's index but its repository lives under the
/// main checkout's `.git/modules/...` and was never checked out in this tree.
/// Each initialized submodule becomes a linked worktree of the main checkout's
/// submodule repository, so it shares git's object store (no fetch, no clone)
/// while keeping its own index, files and `pearl/topic/<id>` branch. Work in
/// a submodule is merged back into the submodule's own repository.
///
/// Uninitialized submodules stay empty, as they are in the main checkout: a
/// launch must not start cloning every submodule the superproject records.
pub fn ensure_submodules(worktree_root: &Path, main_root: &Path, topic: &str) -> io::Result<()> {
    ensure_submodules_at(worktree_root, main_root, topic, 0)?;
    refresh_worktree_label(worktree_root, main_root, topic);
    Ok(())
}

fn ensure_submodules_at(tree: &Path, main: &Path, topic: &str, depth: usize) -> io::Result<()> {
    if depth >= SUBMODULE_DEPTH || !tree.join(".gitmodules").is_file() {
        return Ok(());
    }
    let branch = branch_for(topic);
    for (rel, _) in gitlinks(tree) {
        let main_sub = main.join(&rel);
        if !is_worktree(&main_sub) {
            continue;
        }
        let sub = tree.join(&rel);
        if is_worktree(&sub) && !sub_on_branch(&sub, &branch) {
            let status = git(&sub, &["status", "--porcelain", "--ignore-submodules=all"])?;
            if status.status.success() && text(&status).is_empty() {
                let sub_text = sub.to_string_lossy().into_owned();
                let _ = git(&main_sub, &["worktree", "remove", "--force", &sub_text]);
            }
        }
        if !is_worktree(&sub) {
            create_submodule_worktree(&main_sub, &sub, topic)?;
        } else if !sub_on_branch(&sub, &branch) {
            return Err(io::Error::other(format!(
                "the submodule {rel} in the topic's worktree has uncommitted changes and is not on its topic branch"
            )));
        }
        ensure_submodules_at(&sub, &main_sub, topic, depth + 1)?;
    }
    Ok(())
}

/// The last label computed for each topic worktree. Rendering reads this
/// map rather than spawning git: a cursor move redraws the list, and probing
/// every submodule of every topic on that path costs hundreds of processes
/// (and seconds on a machine where process start is expensive).
fn worktree_labels() -> &'static Mutex<HashMap<PathBuf, Vec<String>>> {
    static LABELS: OnceLock<Mutex<HashMap<PathBuf, Vec<String>>>> = OnceLock::new();
    LABELS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The reading a topic row wears for the submodules its work is in.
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
/// per root. Only the file is read -- no git process -- because startup uses
/// it to name the repositories a restored topic worked in.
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
    // An empty reading is not remembered: a repository whose `.gitmodules` is
    // not there yet (a worktree cut a moment ago) would otherwise be answered
    // from that first miss for the rest of the process, and every later label
    // would be told the superproject has no submodules.
    if !found.is_empty()
        && let Ok(mut paths) = cache.lock()
    {
        paths.insert(key, found.clone());
    }
    found
}

/// Remember a readable label for a topic worktree without consulting git.
pub fn remember_worktree_label(
    worktree_root: &Path,
    active: &[String],
    main_root: &Path,
) -> String {
    if let Ok(mut labels) = worktree_labels().lock() {
        let entry = labels.entry(worktree_root.to_path_buf()).or_default();
        // A label already naming a submodule is never taken back by a probe
        // that saw nothing: `ensure_submodules` runs at every prepare, and a
        // topic that committed its work has a clean tree and a head level with
        // its base, so its probe comes back empty. Letting that empty answer
        // overwrite the name is how a row that lives in `pearl-agent` kept
        // wearing the superproject's name again after every restart.
        for sub in active {
            if !entry.contains(sub) {
                entry.push(sub.clone());
            }
        }
        return worktree_label(entry, main_root);
    }
    worktree_label(active, main_root)
}

/// Remember the submodules a topic is working in, read off the paths one of
/// its rows has written. The paths are relative to the topic worktree, the
/// form the row's ledger keeps them in. No git is run: the submodule list
/// comes from `.gitmodules`, which is cached. A submodule already named stays
/// beside a newly named one, so a later row does not erase an earlier row's
/// work. `None` when the paths name no submodule.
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
    let mut labels = worktree_labels().lock().ok()?;
    let active = labels.entry(worktree_root.to_path_buf()).or_default();
    for sub in found {
        if !active.contains(&sub) {
            active.push(sub);
        }
    }
    Some(worktree_label(active, main_root))
}

/// Record the row's readable worktree label for a topic tree and return it.
/// Called when a worktree is prepared or a row commits, not while drawing.
pub fn refresh_worktree_label(worktree_root: &Path, main_root: &Path, topic: &str) -> String {
    let active = active_repos(worktree_root, main_root, topic);
    remember_worktree_label(worktree_root, &active, main_root)
}

/// The label cached for a topic tree, falling back to the launch repository's
/// name without touching git.
pub fn cached_worktree_label(worktree_root: &Path, main_root: &Path) -> String {
    if let Ok(labels) = worktree_labels().lock()
        && let Some(active) = labels.get(worktree_root)
    {
        return worktree_label(active, main_root);
    }
    repo_name(main_root)
}

/// Drop a removed worktree's cached label.
pub fn forget_worktree_label(worktree_root: &Path) {
    if let Ok(mut labels) = worktree_labels().lock() {
        labels.remove(worktree_root);
    }
}

/// The relative paths of submodules in a topic worktree that carry work:
/// uncommitted changes, or a topic branch ahead of the base it was cut from.
/// A row reads this to name the repositories the topic is actually working
/// in instead of showing the worktree directory's UUID.
pub fn active_repos(worktree: &Path, main_root: &Path, topic: &str) -> Vec<String> {
    let mut found = Vec::new();
    collect_active_submodules(worktree, main_root, topic, 0, "", &mut found);
    found
}

fn collect_active_submodules(
    tree: &Path,
    main: &Path,
    topic: &str,
    depth: usize,
    prefix: &str,
    found: &mut Vec<String>,
) {
    if depth >= SUBMODULE_DEPTH || !tree.join(".gitmodules").is_file() {
        return;
    }
    for (rel, _) in gitlinks(tree) {
        let sub = tree.join(&rel);
        let main_sub = main.join(&rel);
        if !is_worktree(&sub) || !is_worktree(&main_sub) {
            continue;
        }
        let label = if prefix.is_empty() {
            rel.clone()
        } else {
            format!("{prefix}/{rel}")
        };
        let dirty = git(&sub, &["status", "--porcelain", "--ignore-submodules=all"])
            .map(|out| out.status.success() && !text(&out).is_empty())
            .unwrap_or(false);
        let head = rev_parse(&sub, "HEAD");
        let base = rev_parse(&main_sub, &base_ref(topic));
        let ahead = match (head.as_deref(), base.as_deref()) {
            (Some(head), Some(base)) => head != base,
            _ => false,
        };
        // A base commit cut from a dirty main checkout is the human's work
        // carried into this topic: the worktree is clean and its head is the
        // base itself, so neither probe above can see it. The snapshot's own
        // tree differing from its parent's says the topic is already holding
        // that work, and a row born to finish it is working in this submodule
        // from its first round.
        let carried = base
            .as_deref()
            .is_some_and(|base| base_carried_work(&main_sub, base));
        if dirty || ahead || carried {
            found.push(label.clone());
        }
        let child = if label.is_empty() {
            rel.clone()
        } else {
            format!("{label}/")
        };
        collect_active_submodules(&sub, &main_sub, topic, depth + 1, &child, found);
    }
}

/// Bring the topic worktrees of a superproject's submodules up to date with
/// each submodule's own main checkout.
///
/// A submodule's main line is the user's current branch in that submodule,
/// not the superproject's recorded gitlink: the user may keep working there
/// without bumping the superproject. Merging that branch into the topic's
/// branch keeps the topic row in step with the code the user is running.
fn sync_submodules_from_main(tree: &Path, main: &Path, depth: usize) -> io::Result<SyncOutcome> {
    if depth >= SUBMODULE_DEPTH || !tree.join(".gitmodules").is_file() {
        return Ok(SyncOutcome::UpToDate);
    }
    let mut merged = false;
    for (rel, _) in gitlinks(tree) {
        let sub = tree.join(&rel);
        let main_sub = main.join(&rel);
        if !is_worktree(&sub) || !is_worktree(&main_sub) {
            continue;
        }
        let Some(main_head) = head_sha(&main_sub) else {
            continue;
        };
        let contains = git(&sub, &["merge-base", "--is-ancestor", &main_head, "HEAD"])?;
        if !contains.status.success() {
            let out = git(&sub, &["merge", "--no-edit", &main_head])?;
            if out.status.success() {
                merged = true;
            } else {
                let mut conflicts = conflict_paths(&sub);
                if conflicts.is_empty() {
                    return Err(failed(
                        &format!("cannot sync the submodule {rel} with its main line"),
                        &out,
                    ));
                }
                for path in &mut conflicts {
                    *path = format!("{rel}/{path}");
                }
                return Ok(SyncOutcome::Conflicts(conflicts));
            }
        }
        match sync_submodules_from_main(&sub, &main_sub, depth + 1)? {
            SyncOutcome::Conflicts(paths) => return Ok(SyncOutcome::Conflicts(paths)),
            SyncOutcome::Merged => merged = true,
            SyncOutcome::UpToDate => {}
        }
    }
    Ok(if merged {
        SyncOutcome::Merged
    } else {
        SyncOutcome::UpToDate
    })
}

fn is_worktree(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    // `--is-inside-work-tree` is true for any directory under a checkout, and
    // an empty submodule directory under the topic worktree so answers as if
    // it were the superproject. A checkout of its own is its own top level.
    let Ok(out) = git(
        path,
        &["rev-parse", "--path-format=absolute", "--show-toplevel"],
    ) else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let top = text(&out);
    let top = std::fs::canonicalize(&top).unwrap_or_else(|_| PathBuf::from(&top));
    let here = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    top == here
}

/// Whether a merge is in progress in this checkout.
pub fn in_merge(dir: &Path) -> bool {
    git(dir, &["rev-parse", "--quiet", "--verify", "MERGE_HEAD"])
        .map(|out| out.status.success())
        .unwrap_or(false)
}

/// The paths a merge still has in conflict, relative to the checkout's top
/// level. A file an edit resolved in the working tree is no longer a conflict
/// even though its index entry stays unmerged until the merge is committed.
pub fn conflict_paths(dir: &Path) -> Vec<String> {
    let Ok(out) = git(dir, &["diff", "--name-only", "--diff-filter=U"]) else {
        return Vec::new();
    };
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

/// Bring the main line's current commit into a topic's worktree.
///
/// The main branch is read now rather than remembered: the user may have
/// switched branches or committed since the last row. A merge already in
/// progress is finished when its conflicts are gone, and handed back as
/// conflicts when they are not.
pub fn sync_from_main(worktree_root: &Path, main_root: &Path) -> io::Result<SyncOutcome> {
    if in_merge(worktree_root) {
        let conflicts = conflict_paths(worktree_root);
        if !conflicts.is_empty() {
            return Ok(SyncOutcome::Conflicts(conflicts));
        }
        finish_merge(worktree_root)?;
        let subs = sync_submodules_from_main(worktree_root, main_root, 0)?;
        return Ok(match subs {
            SyncOutcome::Conflicts(paths) => SyncOutcome::Conflicts(paths),
            _ => SyncOutcome::Merged,
        });
    }
    let Some(main_head) = head_sha(main_root) else {
        return sync_submodules_from_main(worktree_root, main_root, 0);
    };
    let contains = git(
        worktree_root,
        &["merge-base", "--is-ancestor", &main_head, "HEAD"],
    )?;
    if contains.status.success() {
        return sync_submodules_from_main(worktree_root, main_root, 0);
    }
    let out = git(worktree_root, &["merge", "--no-edit", &main_head])?;
    if out.status.success() {
        let subs = sync_submodules_from_main(worktree_root, main_root, 0)?;
        return Ok(match subs {
            SyncOutcome::Conflicts(paths) => SyncOutcome::Conflicts(paths),
            SyncOutcome::Merged => SyncOutcome::Merged,
            SyncOutcome::UpToDate => SyncOutcome::Merged,
        });
    }
    let conflicts = conflict_paths(worktree_root);
    if !conflicts.is_empty() {
        return Ok(SyncOutcome::Conflicts(conflicts));
    }
    Err(failed(
        "cannot sync the topic's worktree with the main line",
        &out,
    ))
}

/// Commit everything in a topic's worktree, including a resolved merge.
///
/// A dirty submodule is committed on its own first, so the superproject's
/// commit records the new gitlink rather than a dirty directory it cannot
/// stage. A submodule left with merge conflicts is reported through its
/// parent's path, because that is where the row will look.
pub fn commit_worktree(root: &Path, message: &str) -> io::Result<CommitOutcome> {
    commit_tree(root, message, 0)
}

fn diff_names(dir: &Path, from: &str, to: &str) -> Vec<String> {
    git(dir, &["diff", "--name-only", from, to])
        .ok()
        .filter(|out| out.status.success())
        .map(|out| {
            text(&out)
                .lines()
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Whether a topic branch in `main_sub` carries commits beyond the base the
/// topic was cut from, and those commits are not in the submodule's main line.
fn pending_submodule_work(
    main_sub: &Path,
    branch: &str,
    topic: &str,
) -> Option<(String, Vec<String>)> {
    let head = rev_parse(main_sub, &format!("refs/heads/{branch}"))?;
    let base = rev_parse(main_sub, &base_ref(topic));
    let has_work = match base.as_deref() {
        Some(base) => head != base,
        None => !branch_merged_in(main_sub, branch),
    };
    if !has_work || branch_merged_in(main_sub, branch) {
        return None;
    }
    let from = base.unwrap_or_else(|| head.clone());
    let paths = diff_names(main_sub, &from, &head);
    Some((head, paths))
}

fn pending_root_work(main_root: &Path, branch: &str) -> Option<(String, Vec<String>)> {
    let head = rev_parse(main_root, &format!("refs/heads/{branch}"))?;
    let main = head_sha(main_root)?;
    if head == main || branch_merged_in(main_root, branch) {
        return None;
    }
    let paths = diff_names(main_root, &main, &head);
    Some((head, paths))
}

/// Commit any dirty initialized submodules under `root`, then `root` itself.
fn commit_tree(root: &Path, message: &str, depth: usize) -> io::Result<CommitOutcome> {
    if let Some(conflicts) = commit_submodules(root, message, depth)? {
        return Ok(conflicts);
    }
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
        // A plain commit can find nothing staged when the only change was
        // ignored files or a mode the index already held.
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

/// One repository's committed work from a topic row: the branch in that
/// repository and the main checkout the branch merges back into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicCommit {
    /// The main repository root to merge into (the launch root or a submodule).
    pub repo: PathBuf,
    /// The linked worktree inside the topic tree where the commit was made.
    pub worktree: PathBuf,
    /// The topic branch in `repo`.
    pub branch: String,
    /// The new head commit on the branch.
    pub commit: String,
    /// The paths the commit changed in this repository.
    pub paths: Vec<String>,
}

/// What committing a topic's row produced across the repositories it touches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TopicCommits {
    /// Each repository that changed has one commit to merge into its own main
    /// checkout. An empty list means the row left every repository as it was.
    Committed(Vec<TopicCommit>),
    /// A repository still has unmerged paths; the names include the submodule
    /// prefix from the topic tree.
    Conflicts(Vec<String>),
}

fn collect_submodule_pairs(
    tree: &Path,
    main: &Path,
    depth: usize,
    prefix: &str,
    out: &mut Vec<(String, PathBuf, PathBuf)>,
) {
    if depth >= SUBMODULE_DEPTH || !tree.join(".gitmodules").is_file() {
        return;
    }
    for (rel, _) in gitlinks(tree) {
        let sub = tree.join(&rel);
        let main_sub = main.join(&rel);
        if !is_worktree(&sub) || !is_worktree(&main_sub) {
            continue;
        }
        let child = if prefix.is_empty() {
            format!("{rel}/")
        } else {
            format!("{prefix}{rel}/")
        };
        collect_submodule_pairs(&sub, &main_sub, depth + 1, &child, out);
        out.push((prefix.to_string(), sub, main_sub));
    }
}

/// Commit only what belongs to one repository, leaving its submodule gitlinks
/// alone: work inside a submodule is committed and merged in that submodule.
fn commit_repo_own(root: &Path, message: &str) -> io::Result<CommitOutcome> {
    let links: Vec<String> = gitlinks(root).into_iter().map(|(rel, _)| rel).collect();
    let merging = in_merge(root);
    if merging {
        let conflicts = conflict_paths(root);
        if !conflicts.is_empty() {
            return Ok(CommitOutcome::Conflicts(conflicts));
        }
    } else {
        let status = git(root, &["status", "--porcelain", "--ignore-submodules=all"])?;
        if !status.status.success() {
            return Err(failed("cannot read the worktree's status", &status));
        }
        if text(&status).is_empty() {
            return Ok(CommitOutcome::Empty);
        }
    }
    let mut args: Vec<String> = vec![
        String::from("add"),
        String::from("-A"),
        String::from("--"),
        String::from("."),
    ];
    for rel in &links {
        args.push(format!(":(exclude){rel}"));
    }
    let add = git_owned(root, &args)?;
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

/// Topic commits that exist on a topic's branches but are not yet in their
/// repositories' main lines. Used when a runner starts or a row settles after
/// a commit made by hand, so work already committed still queues its merge.
pub fn pending_commits(root: &Path, main_root: &Path, topic: &str) -> Vec<TopicCommit> {
    let branch = branch_for(topic);
    let mut pairs: Vec<(String, PathBuf, PathBuf)> = Vec::new();
    collect_submodule_pairs(root, main_root, 0, "", &mut pairs);
    let mut commits = Vec::new();
    for (_prefix, sub, main_sub) in pairs {
        if let Some((head, paths)) = pending_submodule_work(&main_sub, &branch, topic) {
            commits.push(TopicCommit {
                repo: main_sub,
                worktree: sub,
                branch: branch.clone(),
                commit: head,
                paths,
            });
        }
    }
    if let Some((head, paths)) = pending_root_work(main_root, &branch) {
        commits.push(TopicCommit {
            repo: main_root.to_path_buf(),
            worktree: root.to_path_buf(),
            branch,
            commit: head,
            paths,
        });
    }
    commits
}

/// Replace a chain that still starts at the hidden baseline snapshot with the
/// same chain rebased onto the baseline's parent, so the internal snapshot
/// commit never enters the topic branch history or the main line. Messages on
/// the real commits already passed the repository's hooks (or were corrected
/// by the model), and are kept verbatim.
fn normalize_baseline(main_sub: &Path, sub: &Path, topic: &str) -> io::Result<Option<String>> {
    let Some(base) = rev_parse(main_sub, &base_ref(topic)) else {
        return Ok(None);
    };
    let Some(head) = head_sha(sub) else {
        return Ok(None);
    };
    if head == base {
        return Ok(None);
    }
    let base_msg = git(main_sub, &["show", "-s", "--format=%B", &base])?;
    if !base_msg.status.success() || text(&base_msg).trim() != BASE_MESSAGE {
        return Ok(None);
    }
    let descended = git(main_sub, &["merge-base", "--is-ancestor", &base, &head])
        .map(|out| out.status.success())
        .unwrap_or(false);
    if !descended {
        return Ok(None);
    }
    let Some(parent) = rev_parse(main_sub, &format!("{base}^")) else {
        return Ok(None);
    };
    let out = git(
        main_sub,
        &["rev-list", "--reverse", &format!("{base}..{head}")],
    )?;
    if !out.status.success() {
        return Err(failed("cannot list the topic's commits", &out));
    }
    let mut new_parent = parent;
    for sha in text(&out).lines().filter(|line| !line.is_empty()) {
        let tree = rev_parse(main_sub, &format!("{sha}^{{tree}}"))
            .ok_or_else(|| io::Error::other(format!("the topic commit {sha} has no tree")))?;
        let meta = git(
            main_sub,
            &[
                "show",
                "-s",
                "--format=%an%x00%ae%x00%aI%x00%cn%x00%ce%x00%cI",
                sha,
            ],
        )?;
        if !meta.status.success() {
            return Err(failed("cannot read the topic commit's metadata", &meta));
        }
        let meta_text = text(&meta);
        let fields: Vec<&str> = meta_text.split('\0').collect();
        let body = git(main_sub, &["show", "-s", "--format=%B", sha])?;
        if !body.status.success() {
            return Err(failed("cannot read the topic commit's message", &body));
        }
        let mut command = git_in(main_sub);
        command.args([
            "commit-tree",
            &tree,
            "-p",
            &new_parent,
            "-m",
            text(&body).trim_end(),
        ]);
        if fields.len() >= 6 {
            command
                .env("GIT_AUTHOR_NAME", fields[0])
                .env("GIT_AUTHOR_EMAIL", fields[1])
                .env("GIT_AUTHOR_DATE", fields[2])
                .env("GIT_COMMITTER_NAME", fields[3])
                .env("GIT_COMMITTER_EMAIL", fields[4])
                .env("GIT_COMMITTER_DATE", fields[5]);
        }
        let made = command.output()?;
        if !made.status.success() {
            return Err(failed(
                "cannot rebase the topic's commits off its base",
                &made,
            ));
        }
        new_parent = text(&made);
    }
    let reset = git(sub, &["reset", "--soft", &new_parent])?;
    if !reset.status.success() {
        return Err(failed("cannot move the topic branch off its base", &reset));
    }
    Ok(Some(new_parent))
}

/// Commit a topic row's changes repository by repository.
///
/// The root worktree owns files directly in the launch repository; each
/// initialized submodule inside it is a linked worktree on its own topic
/// branch, and its changes are committed there. The result names each
/// repository that changed so the runner can queue a merge into that
/// repository's own main checkout.
pub fn commit_topic(
    root: &Path,
    main_root: &Path,
    topic: &str,
    message: &str,
) -> io::Result<TopicCommits> {
    let branch = branch_for(topic);
    let mut pairs: Vec<(String, PathBuf, PathBuf)> = Vec::new();
    collect_submodule_pairs(root, main_root, 0, "", &mut pairs);
    let mut commits = Vec::new();
    for (prefix, sub, main_sub) in pairs {
        match commit_repo_own(&sub, message)? {
            CommitOutcome::Committed { head, paths } => {
                let head = normalize_baseline(&main_sub, &sub, topic)?.unwrap_or(head);
                commits.push(TopicCommit {
                    repo: main_sub,
                    worktree: sub,
                    branch: branch.clone(),
                    commit: head,
                    paths,
                });
            }
            CommitOutcome::Conflicts(paths) => {
                return Ok(TopicCommits::Conflicts(
                    paths
                        .into_iter()
                        .map(|path| format!("{prefix}{path}"))
                        .collect(),
                ));
            }
            CommitOutcome::Empty => {
                normalize_baseline(&main_sub, &sub, topic)?;
                if let Some((head, paths)) = pending_submodule_work(&main_sub, &branch, topic) {
                    commits.push(TopicCommit {
                        repo: main_sub.clone(),
                        worktree: sub,
                        branch: branch.clone(),
                        commit: head,
                        paths,
                    });
                }
            }
        }
    }
    match commit_repo_own(root, message)? {
        CommitOutcome::Committed { head, paths } => commits.push(TopicCommit {
            repo: main_root.to_path_buf(),
            worktree: root.to_path_buf(),
            branch: branch.clone(),
            commit: head,
            paths,
        }),
        CommitOutcome::Conflicts(paths) => return Ok(TopicCommits::Conflicts(paths)),
        CommitOutcome::Empty => {
            if let Some((head, paths)) = pending_root_work(main_root, &branch) {
                commits.push(TopicCommit {
                    repo: main_root.to_path_buf(),
                    worktree: root.to_path_buf(),
                    branch,
                    commit: head,
                    paths,
                });
            }
        }
    }
    refresh_worktree_label(root, main_root, topic);
    Ok(TopicCommits::Committed(commits))
}

/// Commit dirty initialized submodules under `root`, returning a conflict
/// outcome when one of them still has unmerged paths.
fn commit_submodules(
    root: &Path,
    message: &str,
    depth: usize,
) -> io::Result<Option<CommitOutcome>> {
    if depth >= SUBMODULE_DEPTH || !root.join(".gitmodules").is_file() {
        return Ok(None);
    }
    for (rel, _) in gitlinks(root) {
        let sub = root.join(&rel);
        if !is_worktree(&sub) {
            continue;
        }
        match commit_tree(&sub, message, depth + 1)? {
            CommitOutcome::Conflicts(paths) => {
                return Ok(Some(CommitOutcome::Conflicts(
                    paths
                        .into_iter()
                        .map(|path| format!("{rel}/{path}"))
                        .collect(),
                )));
            }
            CommitOutcome::Committed { .. } | CommitOutcome::Empty => {}
        }
    }
    Ok(None)
}

/// Complete a merge in progress after its conflicts were resolved.
pub fn finish_merge(root: &Path) -> io::Result<CommitOutcome> {
    if let Some(conflicts) = commit_submodules(root, "resolve merge conflicts", 0)? {
        return Ok(conflicts);
    }
    let add = git(root, &["add", "-A"])?;
    if !add.status.success() {
        return Err(failed("cannot stage the resolved merge", &add));
    }
    let out = git(root, &["commit", "--no-edit"])?;
    if !out.status.success() {
        return Err(failed("cannot finish the merge", &out));
    }
    let head = head_sha(root).unwrap_or_default();
    Ok(CommitOutcome::Committed {
        head,
        paths: conflict_paths(root),
    })
}

/// The deterministic snapshot commit a submodule topic was cut from, when
/// the main checkout had uncommitted work at that time.
fn find_base_commit(dir: &Path, old: &str, branch: &str) -> Option<String> {
    let out = git(dir, &["rev-list", &format!("{old}..{branch}")]).ok()?;
    if !out.status.success() {
        return None;
    }
    for sha in text(&out).lines() {
        let msg = git(dir, &["show", "-s", "--format=%B", sha]).ok()?;
        if msg.status.success() && text(&msg).trim() == BASE_MESSAGE {
            return Some(sha.to_string());
        }
    }
    None
}

fn main_is_dirty(dir: &Path) -> bool {
    git(
        dir,
        &[
            "status",
            "--porcelain",
            "--untracked-files=no",
            "--ignore-submodules=all",
        ],
    )
    .map(|out| out.status.success() && !text(&out).is_empty())
    .unwrap_or(false)
}

fn merge_base(dir: &Path, a: &str, b: &str) -> Option<String> {
    let out = git(dir, &["merge-base", a, b]).ok()?;
    if !out.status.success() {
        return None;
    }
    let sha = text(&out);
    (!sha.is_empty()).then_some(sha)
}

/// Merge a topic's branch into the main line's current branch.
///
/// The branch is read by git at the moment of the merge, so commits made
/// after the request were queued are included without another request.
pub fn merge_into_main(main_root: &Path, branch: &str) -> io::Result<MergeOutcome> {
    Ok(merge_into_main_reporting(main_root, branch)?.0)
}

struct TempIndex(PathBuf);

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn temp_index() -> TempIndex {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("pearl-merge-index-{}-{n}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    TempIndex(path)
}

fn git_with_index(dir: &Path, args: &[&str], index: &Path) -> io::Result<Output> {
    git_in(dir).args(args).env("GIT_INDEX_FILE", index).output()
}

/// Snapshot a checkout's current working tree, including untracked files,
/// without touching its index or files.
fn snapshot_worktree(dir: &Path, parent: &str) -> io::Result<(String, String)> {
    let index = temp_index();
    for args in [&["read-tree", "HEAD"][..], &["add", "-A"][..]] {
        let out = git_with_index(dir, args, &index.0)?;
        if !out.status.success() {
            return Err(failed("cannot snapshot the main checkout", &out));
        }
    }
    let out = git_with_index(dir, &["write-tree"], &index.0)?;
    if !out.status.success() {
        return Err(failed("cannot write the main checkout's tree", &out));
    }
    let tree = text(&out);
    let out = authored(git_in(dir), dir)
        .args([
            "commit-tree",
            &tree,
            "-p",
            parent,
            "-m",
            "pearl: main checkout snapshot",
        ])
        .output()?;
    if !out.status.success() {
        return Err(failed("cannot record the main checkout snapshot", &out));
    }
    let snapshot = text(&out);
    if snapshot.is_empty() {
        return Err(io::Error::other("the main checkout snapshot was empty"));
    }
    Ok((snapshot, tree))
}

fn merge_tree_conflicts(out: &Output) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for line in text(out).lines() {
        let Some((meta, path)) = line.split_once('\t') else {
            continue;
        };
        let fields: Vec<&str> = meta.split_whitespace().collect();
        if fields.len() >= 3
            && fields[2] != "0"
            && !fields[2].is_empty()
            && !paths.iter().any(|seen| seen == path)
        {
            paths.push(path.to_string());
        }
    }
    paths
}

/// A message for a merge commit that was not made through `git commit`:
/// reuse the topic tip's message, which the repository's own hook already
/// accepted when that commit was made.
fn merge_message(main_root: &Path, branch_head: &str, branch: &str) -> String {
    let said = git(main_root, &["show", "-s", "--format=%B", branch_head])
        .ok()
        .filter(|out| out.status.success())
        .map(|out| text(&out))
        .unwrap_or_default();
    let said = said.trim();
    if said.is_empty() {
        format!("Merge topic branch {branch}")
    } else {
        said.to_string()
    }
}

/// Merge a topic branch into a dirty main checkout without discarding the
/// human's changes: the current tree is snapshotted, a three-way merge is
/// computed against the base the topic started from, and the working tree is
/// moved to the merged result while the main branch fast-forwards over the
/// topic's commits. Changes the human made after the topic started stay
/// uncommitted on top.
fn merge_dirty_topic(
    main_root: &Path,
    old: &str,
    branch_head: &str,
    branch: &str,
) -> io::Result<Option<MergeOutcome>> {
    let base = branch
        .strip_prefix("pearl/topic/")
        .and_then(|topic| rev_parse(main_root, &base_ref(topic)))
        .or_else(|| find_base_commit(main_root, old, branch))
        .or_else(|| merge_base(main_root, old, branch_head))
        .unwrap_or_else(|| old.to_string());
    let (snapshot, _) = snapshot_worktree(main_root, old)?;
    let merge_base = format!("--merge-base={base}");
    let out = git(
        main_root,
        &[
            "merge-tree",
            "--write-tree",
            &merge_base,
            &snapshot,
            branch_head,
        ],
    )?;
    if !out.status.success() {
        let conflicts = merge_tree_conflicts(&out);
        if !conflicts.is_empty() {
            return Ok(Some(MergeOutcome::Conflicts(conflicts)));
        }
        // Older git without merge-tree falls back to the direct merge below.
        let said = String::from_utf8_lossy(&out.stderr);
        if said.contains("unknown option")
            || said.contains("not a git command")
            || out.status.code() == Some(129)
        {
            return Ok(None);
        }
        return Err(failed(
            "cannot merge the topic branch into the main line",
            &out,
        ));
    }
    let merged_tree = text(&out);
    let merged_tree = merged_tree.lines().next().unwrap_or("").trim().to_string();
    if merged_tree.is_empty() {
        return Err(io::Error::other("git merge-tree produced no tree"));
    }
    let fast_forward = git(
        main_root,
        &["merge-base", "--is-ancestor", old, branch_head],
    )
    .map(|out| out.status.success())
    .unwrap_or(false);
    if fast_forward {
        let out = git(main_root, &["reset", "--soft", branch_head])?;
        if !out.status.success() {
            return Err(failed(
                "cannot move the main line to the topic branch",
                &out,
            ));
        }
        let out = git(main_root, &["read-tree", "-u", "--reset", &merged_tree])?;
        if !out.status.success() {
            return Err(failed("cannot lay out the merged main tree", &out));
        }
        let out = git(main_root, &["reset", "--mixed", branch_head])?;
        if !out.status.success() {
            return Err(failed("cannot settle the main line after merging", &out));
        }
    } else {
        let out = authored(git_in(main_root), main_root)
            .args([
                "commit-tree",
                &merged_tree,
                "-p",
                old,
                "-p",
                branch_head,
                "-m",
                &merge_message(main_root, branch_head, branch),
            ])
            .output()?;
        if !out.status.success() {
            return Err(failed("cannot commit the merged main tree", &out));
        }
        let merged = text(&out);
        let out = git(main_root, &["reset", "--hard", &merged])?;
        if !out.status.success() {
            return Err(failed("cannot move the main line to the merge", &out));
        }
    }
    Ok(Some(MergeOutcome::Merged))
}

/// The same merge, returning the warnings from submodule checkouts the main
/// tree refused to move because it had local changes there. The merge itself
/// has landed in that case; the warning names what the human still has to do.
pub fn merge_into_main_reporting(
    main_root: &Path,
    branch: &str,
) -> io::Result<(MergeOutcome, Vec<String>)> {
    let before = head_sha(main_root);
    if in_merge(main_root) {
        let conflicts = conflict_paths(main_root);
        if !conflicts.is_empty() {
            return Ok((MergeOutcome::Conflicts(conflicts), Vec::new()));
        }
        finish_merge(main_root)?;
        let warnings = update_merged_submodules(main_root, before.as_deref());
        return Ok((MergeOutcome::Merged, warnings));
    }
    if let Some(old) = before.as_deref()
        && main_is_dirty(main_root)
    {
        let branch_head = rev_parse(main_root, &format!("refs/heads/{branch}"))
            .or_else(|| rev_parse(main_root, branch));
        if let Some(branch_head) = branch_head
            && let Some(outcome) = merge_dirty_topic(main_root, old, &branch_head, branch)?
        {
            let warnings = match &outcome {
                MergeOutcome::Merged => update_merged_submodules(main_root, before.as_deref()),
                _ => Vec::new(),
            };
            return Ok((outcome, warnings));
        }
        if let Some(base) = find_base_commit(main_root, old, branch) {
            // Fallback for a git without merge-tree: move the index to the
            // topic's base without touching files, then merge normally.
            let _ = git(main_root, &["reset", "--mixed", &base]);
        }
    }
    let out = git(main_root, &["merge", "--no-edit", branch])?;
    if out.status.success() {
        let warnings = update_merged_submodules(main_root, before.as_deref());
        return Ok((MergeOutcome::Merged, warnings));
    }
    let conflicts = conflict_paths(main_root);
    if !conflicts.is_empty() {
        return Ok((MergeOutcome::Conflicts(conflicts), Vec::new()));
    }
    Err(failed(
        "cannot merge the topic branch into the main line",
        &out,
    ))
}

/// Update the initialized submodules the main line's merge moved.
///
/// Only paths the merge touched are checked out: the main checkout belongs to
/// the human, and a submodule it left dirty or ahead on its own branch is none
/// of the merge's business. When the checkout is refused because it has local
/// changes, the superproject merge still landed, so the refusal is returned as
/// a warning for the surface to name rather than made to fail the merge.
fn update_merged_submodules(main_root: &Path, before: Option<&str>) -> Vec<String> {
    let Some(before) = before else {
        return Vec::new();
    };
    update_merged_submodules_at(main_root, before, 0)
}

fn update_merged_submodules_at(tree: &Path, before: &str, depth: usize) -> Vec<String> {
    if depth >= SUBMODULE_DEPTH || !tree.join(".gitmodules").is_file() {
        return Vec::new();
    }
    let Ok(diff) = git(tree, &["diff", "--name-only", before, "HEAD"]) else {
        return Vec::new();
    };
    if !diff.status.success() {
        return Vec::new();
    }
    let recorded: HashMap<String, String> = gitlinks(tree).into_iter().collect();
    let mut warnings = Vec::new();
    for rel in text(&diff).lines().filter(|line| !line.is_empty()) {
        let Some(sha) = recorded.get(rel) else {
            continue;
        };
        let sub = tree.join(rel);
        if !is_worktree(&sub) {
            continue;
        }
        let old = head_sha(&sub);
        if old.as_deref() == Some(sha.as_str()) {
            continue;
        }
        match git(&sub, &["checkout", "--detach", sha]) {
            Ok(out) if out.status.success() => {
                if let Some(old) = old.as_deref() {
                    warnings.extend(update_merged_submodules_at(&sub, old, depth + 1));
                }
            }
            Ok(out) => {
                let short: String = sha.chars().take(7).collect();
                let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
                warnings.push(format!(
                    "submodule {rel} in the main tree was not updated to {short}: {said}"
                ));
            }
            Err(e) => warnings.push(format!(
                "submodule {rel} in the main tree was not updated: {e}"
            )),
        }
    }
    warnings
}

/// Drop a merge left in conflict, putting the checkout back to where it was
/// before the merge began. Called when automatic resolution has given up so
/// the next row does not inherit half a merge.
pub fn abort_merge(root: &Path) -> io::Result<()> {
    if !in_merge(root) {
        return Ok(());
    }
    let out = git(root, &["merge", "--abort"])?;
    if out.status.success() {
        Ok(())
    } else {
        Err(failed("cannot abort the conflicted merge", &out))
    }
}

/// Drop a topic's worktree and branch after its final merge landed. Best
/// effort: the work is already in the main line, so cleanup failures leave a
/// stale tree rather than blocking the queue.
pub fn remove_worktree(repo: &Repository, worktree: &Path, branch: &str) {
    forget_worktree_label(worktree);
    let topic = branch.strip_prefix("pearl/topic/").unwrap_or(branch);
    // Each initialized submodule inside the worktree is a linked worktree of
    // the main checkout's submodule repository on its own topic branch;
    // removing the superproject's tree does not remove those entries or the
    // branches, and a stale one keeps the submodule's worktree list dirty.
    remove_submodule_worktrees(worktree, &repo.root, branch, topic, 0);
    let path = worktree.to_string_lossy().into_owned();
    let _ = git(&repo.root, &["worktree", "remove", "--force", &path]);
    let _ = std::fs::remove_dir_all(worktree);
    let _ = git(&repo.root, &["branch", "-D", branch]);
    let _ = git(&repo.root, &["worktree", "prune"]);
    prune_submodule_worktrees(&repo.root, 0);
}

fn remove_submodule_worktrees(tree: &Path, main: &Path, branch: &str, topic: &str, depth: usize) {
    if depth >= SUBMODULE_DEPTH || !tree.join(".gitmodules").is_file() {
        return;
    }
    for (rel, _) in gitlinks(tree) {
        let sub = tree.join(&rel);
        let main_sub = main.join(&rel);
        if !is_worktree(&sub) || !is_worktree(&main_sub) {
            continue;
        }
        remove_submodule_worktrees(&sub, &main_sub, branch, topic, depth + 1);
        let sub_text = sub.to_string_lossy().into_owned();
        if sub_on_branch(&sub, branch) {
            let _ = git(&main_sub, &["worktree", "remove", "--force", &sub_text]);
        } else {
            let _ = git(
                &main_sub,
                &["worktree", "remove", "--force", "--", &sub_text],
            );
        }
        let _ = git(&main_sub, &["worktree", "prune"]);
        if ref_exists(&main_sub, &format!("refs/heads/{branch}")) {
            let _ = git(&main_sub, &["branch", "-D", branch]);
        }
        let _ = git(&main_sub, &["update-ref", "-d", &base_ref(topic)]);
    }
}

fn prune_submodule_worktrees(tree: &Path, depth: usize) {
    if depth >= SUBMODULE_DEPTH || !tree.join(".gitmodules").is_file() {
        return;
    }
    for (rel, _) in gitlinks(tree) {
        let main_sub = tree.join(&rel);
        if !is_worktree(&main_sub) {
            continue;
        }
        prune_submodule_worktrees(&main_sub, depth + 1);
        let _ = git(&main_sub, &["worktree", "prune"]);
    }
}

/// What a final check before dropping a topic found in its worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropCheck {
    /// The worktree is clean and its branch is already in the main line.
    Ready,
    /// The worktree is clean but its branch still has work to merge.
    Unmerged,
    /// The worktree has uncommitted changes that a drop would lose.
    Dirty,
}

/// Whether a worktree has no uncommitted changes of its own. Submodule
/// checkouts are judged separately, each against its own repository.
pub fn is_clean(worktree: &Path) -> bool {
    git(
        worktree,
        &["status", "--porcelain", "--ignore-submodules=all"],
    )
    .map(|out| out.status.success() && text(&out).is_empty())
    .unwrap_or(false)
}

/// Whether `branch` is already reachable from the main line's current HEAD.
pub fn is_merged(repo: &Repository, branch: &str) -> bool {
    branch_merged_in(&repo.root, branch)
}

fn branch_merged_in(dir: &Path, branch: &str) -> bool {
    let Some(main) = head_sha(dir) else {
        return true;
    };
    git(dir, &["merge-base", "--is-ancestor", branch, &main])
        .map(|out| out.status.success())
        .unwrap_or(false)
}

/// The final check before a topic leaves the queue: it may go only when its
/// root worktree and every submodule topic worktree are clean, and every
/// topic branch with work beyond its base is already in its repository's
/// current branch.
pub fn check_drop(repo: &Repository, worktree: &Path, branch: &str) -> DropCheck {
    let topic = branch.strip_prefix("pearl/topic/").unwrap_or(branch);
    let root = drop_state(&repo.root, worktree, branch, topic, 0);
    if root != DropCheck::Ready {
        return root;
    }
    if !branch_merged_in(&repo.root, branch) {
        return DropCheck::Unmerged;
    }
    DropCheck::Ready
}

fn drop_state(main: &Path, worktree: &Path, branch: &str, topic: &str, depth: usize) -> DropCheck {
    if !is_clean(worktree) {
        return DropCheck::Dirty;
    }
    if depth >= SUBMODULE_DEPTH || !worktree.join(".gitmodules").is_file() {
        return DropCheck::Ready;
    }
    let mut unmerged = false;
    for (rel, _) in gitlinks(worktree) {
        let sub = worktree.join(&rel);
        let main_sub = main.join(&rel);
        if !is_worktree(&sub) || !is_worktree(&main_sub) {
            continue;
        }
        match drop_state(&main_sub, &sub, branch, topic, depth + 1) {
            DropCheck::Dirty => return DropCheck::Dirty,
            DropCheck::Unmerged => unmerged = true,
            DropCheck::Ready => {}
        }
        let base = rev_parse(&main_sub, &base_ref(topic));
        let head = rev_parse(&main_sub, &format!("refs/heads/{branch}"));
        let has_work = match (base.as_deref(), head.as_deref()) {
            (Some(base), Some(head)) => base != head,
            (None, Some(_)) => true,
            _ => false,
        };
        if has_work && !branch_merged_in(&main_sub, branch) {
            unmerged = true;
        }
    }
    if unmerged {
        DropCheck::Unmerged
    } else {
        DropCheck::Ready
    }
}
