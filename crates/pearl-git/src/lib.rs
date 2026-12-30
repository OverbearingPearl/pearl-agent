//! git --- the git facts Pearl stands on: checkout, line, ignore and commit.
//!
//! Everything here shells out to the `git` on PATH, aimed at an explicit
//! directory and with inherited overrides removed: a `GIT_DIR` in the shell
//! that launched Pearl names someone else's repository, and a
//! `GIT_LITERAL_PATHSPECS` exported by an editor's git hook makes
//! `check-ignore` reject the pathspec magic.

pub mod ignore;
mod paths;
pub mod place;
pub mod submodule;
pub mod testkit;
pub mod worktree;

/// A git call aimed at the directory pearl was given.
///
/// One home for the git environment shape: [`pearl_sandbox::git_command`]
/// drops the repository, config and pathspec overrides inherited from the
/// launcher before git runs.
pub fn command() -> std::process::Command {
    pearl_sandbox::git_command()
}
