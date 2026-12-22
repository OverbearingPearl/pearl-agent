//! testkit --- the throwaway repository the stories build their git facts in.
//!
//! One home for the `git`, `repo`, `worktree` and `commit_count` fixtures the
//! test suites used to copy into every file.

use std::path::{Path, PathBuf};

use tempfile::TempDir;

/// Run git in `dir` with a fixed identity, returning its output even when the
/// command exits nonzero (a conflicting merge is a result, not a failure).
pub fn git_out(dir: &Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new("git")
        .args(["-c", "protocol.file.allow=always"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "tester")
        .env("GIT_AUTHOR_EMAIL", "tester@example.com")
        .env("GIT_COMMITTER_NAME", "tester")
        .env("GIT_COMMITTER_EMAIL", "tester@example.com")
        .output()
        .expect("git")
}

/// Run git in `dir` with a fixed identity and return its trimmed stdout.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_out(dir, args);
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A fresh repository on `main` holding one committed file called `name`.
/// `ignore` writes a `.gitignore` beside it before the commit.
pub fn repo_with(name: &str, ignore: Option<&str>) -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join(name), "base").unwrap();
    if let Some(rules) = ignore {
        std::fs::write(dir.path().join(".gitignore"), rules).unwrap();
        git(dir.path(), &["add", name, ".gitignore"]);
    } else {
        git(dir.path(), &["add", name]);
    }
    git(dir.path(), &["commit", "-qm", "base"]);
    dir
}

/// The common repository: `a.txt` committed on `main`.
pub fn repo() -> TempDir {
    repo_with("a.txt", None)
}

/// The runtime-ignoring repository: `.pearl*` and `pearl-log*` already ignored.
pub fn repo_ignoring() -> TempDir {
    repo_with("a.txt", Some(".pearl*\npearl-log*\n"))
}

/// A work line's worktree beside `dir`, on a branch of the line's own name.
pub fn worktree(dir: &TempDir, name: &str) -> PathBuf {
    let path = dir.path().parent().unwrap().join(format!(
        "{}-{name}",
        dir.path().file_name().unwrap().to_string_lossy()
    ));
    git(
        dir.path(),
        &["worktree", "add", "-q", "-b", name, path.to_str().unwrap()],
    );
    path
}

/// How many commits `HEAD` has in `dir`.
pub fn commit_count(dir: &Path) -> usize {
    git(dir, &["rev-list", "--count", "HEAD"]).parse().unwrap()
}
