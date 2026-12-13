//! Stories for keeping one line's commit to the files that line wrote. Two
//! topics share a trunk, so a `git commit -a` or a bare `git add .` sweeps the
//! other line's work into this line's commit. The words a task is born with
//! have to say otherwise, and a commit that did carry a foreign path has to be
//! named on the row where the human reads the result.

use pearl_runner::ground;
use pearl_runner::{Network, Policy};
use rstest::rstest;

#[rstest]
fn given_a_row_that_may_commit_when_its_words_are_written_then_it_is_told_to_commit_named_paths() {
    let words = ground::words(
        std::path::Path::new("/tmp/tree"),
        Policy::WorkspaceWrite,
        Network::Loopback,
    );
    assert!(
        words.contains("git commit --"),
        "the model is not told how to scope a commit to its own paths: {words}"
    );
    for broad in ["git commit -a", "git add ."] {
        assert!(
            words.contains(broad),
            "the model is not warned off the commit that sweeps the whole tree: {broad}"
        );
    }
}
