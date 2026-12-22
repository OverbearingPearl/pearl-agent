//! git --- the git facts Pearl stands on: checkout, line, ignore and commit.
//!
//! Everything here shells out to the `git` on PATH, aimed at an explicit
//! directory and with inherited repository overrides removed: a `GIT_DIR` in
//! the shell that launched Pearl names someone else's repository.

pub mod ignore;
pub mod place;
pub mod testkit;
pub mod worktree;

/// A git call aimed at the directory pearl was given.
///
/// An inherited `GIT_DIR` or worktree override would name the repository of
/// whoever launched pearl rather than the tree pearl is working in. Every
/// call here passes its own `-C` or directory, so those overrides are dropped.
pub fn command() -> std::process::Command {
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
