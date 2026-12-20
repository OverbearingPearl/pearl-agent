//! Stories for the ground the work stands on.
//!
//! Which directory, under which sandbox, on which branch: three facts whose
//! absence is only noticed after the files have already changed.

use pearl_sandbox::{Network, Policy};
use pearl_tools::place::{Place, policy_name};
use rstest::rstest;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

/// Git refuses the verbatim prefix `canonicalize` puts on Windows paths.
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

/// A git call for the story's own repository, not the hook's repository.
fn git_command() -> Command {
    let mut command = Command::new("git");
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

fn git(dir: &Path, args: &[&str]) {
    let out = git_command()
        .arg("-C")
        .arg(for_git(dir))
        .args(args)
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "trunk"]);
    git(dir.path(), &["config", "user.email", "t@t"]);
    git(dir.path(), &["config", "user.name", "t"]);
    std::fs::write(dir.path().join("a.txt"), "a").unwrap();
    git(dir.path(), &["add", "a.txt"]);
    git(dir.path(), &["commit", "-qm", "first"]);
    dir
}

#[rstest]
fn given_a_plain_directory_when_the_place_is_read_then_no_branch_is_claimed() {
    let dir = TempDir::new().unwrap();
    let place = Place::read(dir.path(), Policy::WorkspaceWrite, Network::Loopback, true);
    assert_eq!(place.branch, None);
    assert!(
        place.describe().starts_with("write:"),
        "the sandbox is a directory and must be named as one: {}",
        place.describe()
    );
}

#[rstest]
fn given_a_repository_when_the_place_is_read_then_the_branch_is_named() {
    let dir = repo();
    let place = Place::read(dir.path(), Policy::WorkspaceWrite, Network::Loopback, true);
    assert_eq!(place.branch.as_deref(), Some("trunk"));
    assert_eq!(place.dirty, Some(0));
    assert!(
        place.describe().contains("git:trunk"),
        "{}",
        place.describe()
    );
}

#[rstest]
fn given_a_changed_tree_when_the_place_is_read_then_the_count_is_shown() {
    let dir = repo();
    std::fs::write(dir.path().join("a.txt"), "changed").unwrap();
    std::fs::write(dir.path().join("new.txt"), "new").unwrap();
    let place = Place::read(dir.path(), Policy::WorkspaceWrite, Network::Loopback, true);
    assert_eq!(place.dirty, Some(2), "an untracked file is a change too");
    assert!(
        place.describe().contains("git:trunk*2"),
        "{}",
        place.describe()
    );
}

#[rstest]
fn given_git_was_not_asked_when_the_place_is_read_then_the_count_is_unknown_not_clean() {
    let dir = repo();
    std::fs::write(dir.path().join("a.txt"), "changed").unwrap();
    let place = Place::read(dir.path(), Policy::WorkspaceWrite, Network::Loopback, false);
    assert_eq!(place.dirty, None);
    assert!(
        place.describe().contains("*?"),
        "an unknown count was shown as clean"
    );
}

#[rstest]
fn given_a_worktree_when_the_place_is_read_then_the_branch_is_still_found() {
    let dir = repo();
    let gitdir = dir.path().join("elsewhere");
    std::fs::rename(dir.path().join(".git"), &gitdir).unwrap();
    std::fs::write(
        dir.path().join(".git"),
        format!("gitdir: {}\n", gitdir.display()),
    )
    .unwrap();
    let place = Place::read(dir.path(), Policy::WorkspaceWrite, Network::Loopback, false);
    assert_eq!(
        place.branch.as_deref(),
        Some("trunk"),
        "a .git file was not followed"
    );
}

#[rstest]
fn given_a_detached_head_when_the_place_is_read_then_the_commit_is_named() {
    let dir = repo();
    let sha = String::from_utf8(
        git_command()
            .arg("-C")
            .arg(for_git(dir.path()))
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    std::fs::write(dir.path().join(".git").join("HEAD"), sha.trim()).unwrap();
    let place = Place::read(dir.path(), Policy::WorkspaceWrite, Network::Loopback, false);
    assert_eq!(place.branch.as_deref(), Some(&sha.trim()[..7]));
}

#[rstest]
fn given_each_policy_when_it_is_named_then_the_promise_is_in_the_word() {
    assert_eq!(policy_name(Policy::ReadOnly), "read-only");
    assert_eq!(policy_name(Policy::WorkspaceWrite), "workspace-write");
    assert_eq!(policy_name(Policy::Full), "full-access");
}

#[rstest]
fn given_a_path_under_home_when_it_is_written_then_home_is_a_tilde() {
    let home = std::env::var("HOME").unwrap();
    let place = Place::read(Path::new(&home), Policy::ReadOnly, Network::Loopback, false);
    assert!(place.describe().starts_with('~'), "{}", place.describe());
}

// The scratch roots are writable on every workspace-write launch, so naming
// them is a constant on the row: it says nothing a reader can compare and it
// costs the columns the git branch and the bill need. The boundary the line
// names is the tree; the scratch grant is the sandbox's, not the header's.
#[rstest]
fn given_workspace_write_when_the_boundary_is_named_then_the_scratch_grant_is_not_a_field() {
    let dir = TempDir::new().unwrap();
    let place = Place::read(dir.path(), Policy::WorkspaceWrite, Network::Loopback, false);
    let said = place.describe();
    assert!(
        said.starts_with("write:"),
        "the write boundary is not named: {said}"
    );
    assert!(
        !said.contains("scratch") && !said.contains("+tmp"),
        "a constant scratch field took a column on the row: {said}"
    );
}

// The line names a boundary, and a boundary that moves with the shell that
// started the runner is not one: `write:../../elisp` is the tree beside
// the runner only for as long as nobody changes directory, and two hours later
// the human reading it cannot tell which tree the writes land in. The place is
// read every couple of seconds, so resolving it costs nothing a refresh would
// notice.
#[rstest]
fn given_a_root_named_from_above_when_the_place_is_read_then_the_line_names_the_tree() {
    let dir = TempDir::new().unwrap();
    let tree = dir.path().join("elisp");
    std::fs::create_dir(&tree).unwrap();
    std::fs::create_dir_all(dir.path().join("rust/pearl")).unwrap();
    // Named the way the human named it: from the directory the runner stood
    // in, with the parent steps still in it.
    let from_above = dir.path().join("rust/pearl/../../elisp");

    let place = Place::read(
        &from_above,
        Policy::WorkspaceWrite,
        Network::Loopback,
        false,
    );
    let said = place.describe();
    // What the line promises is a place, not a spelling: `~` may stand for
    // home, and Windows may name the same tree with a verbatim prefix or a
    // different casing. Resolve both sides and compare the trees.
    let mut named = said
        .split("  ")
        .next()
        .unwrap_or(said.as_str())
        .strip_prefix("write:")
        .unwrap_or(said.as_str())
        .to_string();
    if let Some(rest) = named.strip_prefix('~') {
        if let Ok(home) = std::env::var("HOME") {
            named = format!("{home}{rest}");
        }
    }
    let named = std::fs::canonicalize(&named).unwrap_or_else(|_| Path::new(&named).to_path_buf());
    let tree = std::fs::canonicalize(&tree).unwrap_or(tree);
    assert_eq!(
        named, tree,
        "the boundary kept the words it was given: {said}"
    );
    assert!(
        !said.contains(".."),
        "a parent step reached the glass: {said}"
    );
}

// A launch that may reach the world is a different promise from one that may
// not, and the header is where a person reads what this launch was given. The
// line says nothing when the network is shut: the silence is the default, and
// a word on every launch would be a word nobody reads.
#[rstest]
fn given_a_launch_that_may_reach_the_network_when_the_place_is_read_then_it_says_net_on() {
    let dir = TempDir::new().unwrap();
    let place = Place::read(dir.path(), Policy::WorkspaceWrite, Network::Any, false);
    let said = place.describe();
    assert!(
        said.contains("net:on"),
        "the open network is not named: {said}"
    );
    assert!(
        said.contains("write:"),
        "the write boundary went missing beside it: {said}"
    );
}

#[rstest]
fn given_a_launch_that_may_not_when_the_place_is_read_then_it_says_nothing_about_the_network() {
    let dir = TempDir::new().unwrap();
    let place = Place::read(dir.path(), Policy::WorkspaceWrite, Network::Loopback, false);
    let said = place.describe();
    assert!(
        !said.contains("net:"),
        "a launch nobody opened says it may reach the network: {said}"
    );
}
