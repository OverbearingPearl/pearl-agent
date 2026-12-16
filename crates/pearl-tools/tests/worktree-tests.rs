//! Stories for the worktree a topic stands in: it lives with the repository,
//! keeps the base the landing is checked against, and says so when it is gone.

use pearl_tools::{FileSnapshot, worktree};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tempfile::TempDir;

/// A path git accepts as an argument.
///
/// `canonicalize` returns a verbatim path on Windows. Git turns its
/// backslashes into slashes and then refuses the `//?/` prefix, so the prefix
/// has to be stripped before the path is handed over.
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

/// The shape git prints a worktree path in.
fn git_style(path: &Path) -> String {
    for_git(path).replace('\\', "/")
}

/// A git call for the story's own repository.
///
/// A hook that runs these stories may point `GIT_DIR` at the repository it is
/// checking. A story that built its own repository must not inherit that, or
/// `git init` writes the hook's bare-worktree setting into the wrong config.
fn git_command() -> std::process::Command {
    let mut command = std::process::Command::new("git");
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
    ] {
        command.env_remove(key);
    }
    for (key, _) in std::env::vars() {
        if key.starts_with("GIT_CONFIG_KEY_") || key.starts_with("GIT_CONFIG_VALUE_") {
            command.env_remove(key);
        }
    }
    command
}

/// Only one story may wear another process's git environment at a time.
static ENV_LOCK: Mutex<()> = Mutex::new(());

/// The git variables a hook hands its child, held until the story ends.
struct HookEnv {
    dir: Option<OsString>,
    work_tree: Option<OsString>,
}

impl HookEnv {
    fn pointing_at(git_dir: &Path, work_tree: &Path) -> Self {
        let held = Self {
            dir: std::env::var_os("GIT_DIR"),
            work_tree: std::env::var_os("GIT_WORK_TREE"),
        };
        // Edition 2024 marks process environment changes unsafe. The lock
        // keeps this the only story that touches these two variables.
        unsafe {
            std::env::set_var("GIT_DIR", git_dir.as_os_str());
            std::env::set_var("GIT_WORK_TREE", work_tree.as_os_str());
        }
        held
    }
}

fn restore(key: &str, value: Option<OsString>) {
    unsafe {
        match value {
            Some(value) => std::env::set_var(key, value),
            None => std::env::remove_var(key),
        }
    }
}

impl Drop for HookEnv {
    fn drop(&mut self) {
        restore("GIT_DIR", self.dir.take());
        restore("GIT_WORK_TREE", self.work_tree.take());
    }
}

fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    repo_at(dir.path(), "a.txt");
    dir
}

/// A repository with one commit, at the path the story chooses.
fn repo_at(root: &Path, file: &str) {
    std::fs::create_dir_all(root).unwrap();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Pearl Test"]);
    git(root, &["config", "user.email", "pearl@example.test"]);
    std::fs::write(root.join(file), "before").unwrap();
    git(root, &["add", file]);
    git(root, &["commit", "-qm", "first"]);
}

/// A launch inside a submodule, with the parent repository beside it.
fn submodule_launch(dir: &TempDir) -> (PathBuf, PathBuf) {
    let super_path = dir.path().join("super");
    let sub_source = dir.path().join("sub-source");
    repo_at(&super_path, "super.txt");
    repo_at(&sub_source, "sub.txt");
    let super_root = std::fs::canonicalize(&super_path).unwrap();
    let source = git_style(&std::fs::canonicalize(&sub_source).unwrap());
    git(
        &super_root,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            &source,
            "sub",
        ],
    );
    let sub = std::fs::canonicalize(super_root.join("sub")).unwrap();
    (super_root, sub)
}

/// The `.git` every checkout of the submodule shares.
fn submodule_git_dir(sub: &Path) -> PathBuf {
    let said = git(
        sub,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    );
    std::fs::canonicalize(PathBuf::from(said)).unwrap()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_command()
        .arg("-C")
        .arg(for_git(dir))
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn given_a_git_repository_when_a_topic_gets_a_worktree_then_it_lives_under_dot_git() {
    let dir = repo();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let made = worktree::create(&root, "topic-1").unwrap();

    assert_eq!(
        made.path,
        root.join(".git/pearl-worktrees/topic-1"),
        "the worktree did not live with the repository"
    );
    assert!(made.path.join("a.txt").exists());
    assert!(worktree::base_path(&made.path).is_file());
    assert!(git(&root, &["worktree", "list", "--porcelain"]).contains(&git_style(&made.path)));
}

#[test]
fn given_a_bound_topic_when_the_worktree_is_removed_then_verification_names_the_loss() {
    let dir = repo();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let made = worktree::create(&root, "topic-2").unwrap();
    std::fs::remove_dir_all(&made.path).unwrap();

    let error = worktree::verify(&root, &made.path, &made.repo).unwrap_err();
    assert!(
        error.contains("worktree is gone") || error.contains("not registered"),
        "the refusal does not name the loss: {error}"
    );
}

#[test]
fn given_an_existing_worktree_when_the_topic_enters_again_then_its_base_is_kept() {
    let dir = repo();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let made = worktree::create(&root, "topic-3").unwrap();
    std::fs::write(made.path.join("a.txt"), "changed in the worktree").unwrap();
    let base_before = std::fs::read(worktree::base_path(&made.path)).unwrap();

    let again = worktree::create(&root, "topic-3").unwrap();

    assert_eq!(again.path, made.path);
    assert_eq!(
        std::fs::read(worktree::base_path(&again.path)).unwrap(),
        base_before
    );
    assert_eq!(
        std::fs::read_to_string(again.path.join("a.txt")).unwrap(),
        "changed in the worktree",
        "entering again overwrote work left in the tree"
    );
}

#[test]
fn given_a_launch_in_a_linked_worktree_when_a_topic_gets_a_tree_then_it_lives_with_the_common_repository()
 {
    let dir = repo();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let linked = root
        .parent()
        .unwrap()
        .join(format!("pearl-linked-launch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&linked);
    let linked_for_git = for_git(&linked);
    git(
        &root,
        &["worktree", "add", "-q", "--detach", &linked_for_git, "HEAD"],
    );
    let linked = std::fs::canonicalize(&linked).unwrap();

    let made = worktree::create(&linked, "topic-from-linked").unwrap();

    assert_eq!(
        made.path,
        root.join(".git/pearl-worktrees/topic-from-linked"),
        "the tree was not cut beside the common repository: {}",
        made.path.display()
    );
    assert!(made.path.join("a.txt").exists());
    assert!(worktree::base_path(&made.path).is_file());
    worktree::verify(&linked, &made.path, &made.repo).unwrap();
    worktree::remove(&linked, &made.path).unwrap();
    assert!(!made.path.exists());
}

#[test]
fn given_a_worktree_when_it_is_removed_then_git_and_the_base_go_with_it() {
    let dir = repo();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let made = worktree::create(&root, "topic-4").unwrap();

    worktree::remove(&root, &made.path).unwrap();

    assert!(!made.path.exists());
    assert!(!git(&root, &["worktree", "list", "--porcelain"]).contains(&git_style(&made.path)));
}

#[test]
fn given_a_launch_in_a_submodule_when_a_topic_gets_a_tree_then_it_lives_in_the_submodule() {
    let _lock = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = TempDir::new().unwrap();
    let (super_root, sub) = submodule_launch(&dir);
    let common = submodule_git_dir(&sub);
    assert!(
        common.starts_with(super_root.join(".git").join("modules")),
        "the story did not build a submodule: {}",
        common.display()
    );

    let made = worktree::create(&sub, "topic-sub").unwrap();

    assert_eq!(
        made.path,
        common.join("pearl-worktrees/topic-sub"),
        "the tree was not cut in the submodule's git directory"
    );
    assert!(made.path.join("sub.txt").exists());
    assert!(
        !made.path.join("super.txt").exists(),
        "the tree came from the parent repository"
    );
    assert!(worktree::base_path(&made.path).is_file());
    worktree::verify(&sub, &made.path, &made.repo).unwrap();
    worktree::remove(&sub, &made.path).unwrap();
    assert!(!made.path.exists());
}

#[test]
fn given_a_hook_git_dir_when_a_topic_gets_a_tree_then_it_stays_in_the_launched_repository() {
    let _lock = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let launched = repo();
    let hook = repo();
    let root = std::fs::canonicalize(launched.path()).unwrap();
    let hook_root = std::fs::canonicalize(hook.path()).unwrap();
    let _env = HookEnv::pointing_at(&hook_root.join(".git"), &hook_root);

    let made = worktree::create(&root, "topic-hook").unwrap();

    assert_eq!(
        made.path,
        root.join(".git/pearl-worktrees/topic-hook"),
        "the launcher's GIT_DIR redirected the worktree"
    );
    assert!(
        !hook_root.join(".git/pearl-worktrees/topic-hook").exists(),
        "the worktree landed in the launcher's repository"
    );
    worktree::verify(&root, &made.path, &made.repo).unwrap();
    worktree::remove(&root, &made.path).unwrap();
}

#[test]
fn given_a_hook_git_dir_and_a_submodule_launch_when_a_topic_gets_a_tree_then_it_stays_in_the_submodule()
 {
    let _lock = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = TempDir::new().unwrap();
    let (super_root, sub) = submodule_launch(&dir);
    let common = submodule_git_dir(&sub);
    let _env = HookEnv::pointing_at(&super_root.join(".git"), &super_root);

    let made = worktree::create(&sub, "topic-sub-hook").unwrap();

    assert_eq!(
        made.path,
        common.join("pearl-worktrees/topic-sub-hook"),
        "the parent's GIT_DIR redirected the submodule worktree"
    );
    assert!(made.path.join("sub.txt").exists());
    worktree::verify(&sub, &made.path, &made.repo).unwrap();
    worktree::remove(&sub, &made.path).unwrap();
}

#[test]
fn given_a_dirty_trunk_when_a_topic_gets_a_tree_then_the_tree_starts_from_the_working_files() {
    let dir = repo();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    std::fs::write(root.join("a.txt"), "dirty in the trunk").unwrap();
    std::fs::write(root.join("new.txt"), "untracked in the trunk").unwrap();

    let made = worktree::create(&root, "topic-dirty").unwrap();

    assert_eq!(
        std::fs::read_to_string(made.path.join("a.txt")).unwrap(),
        "dirty in the trunk",
        "the worktree started from HEAD and lost the trunk's edit"
    );
    assert_eq!(
        std::fs::read_to_string(made.path.join("new.txt")).unwrap(),
        "untracked in the trunk",
        "the worktree lost a file the trunk had not committed"
    );
    let base = worktree::read_base(&made.path).unwrap();
    let (_, snapshot) = base
        .iter()
        .find(|(path, _)| path == Path::new("a.txt"))
        .unwrap();
    assert!(
        snapshot.matches(b"dirty in the trunk"),
        "the base recorded HEAD rather than the working file"
    );
}

#[test]
fn given_a_landed_path_when_the_base_is_advanced_then_the_next_read_sees_the_new_promise() {
    let dir = repo();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let made = worktree::create(&root, "topic-advance").unwrap();
    std::fs::write(made.path.join("a.txt"), "landed once").unwrap();

    worktree::advance_base(
        &made.path,
        &[(
            PathBuf::from("a.txt"),
            Some(FileSnapshot::of(b"landed once")),
        )],
    )
    .unwrap();

    let base = worktree::read_base(&made.path).unwrap();
    let (_, snapshot) = base
        .iter()
        .find(|(path, _)| path == Path::new("a.txt"))
        .unwrap();
    assert!(snapshot.matches(b"landed once"), "the base did not advance");
}
