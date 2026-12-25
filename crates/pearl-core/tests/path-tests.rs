//! One directory has one name, however the shell or git spelled it.

use pearl_core::{Line, same_repo};
use rstest::rstest;

#[rstest]
fn a_trailing_separator_does_not_make_a_second_repository() {
    assert!(same_repo("/work/rust", "/work/rust/"));
}

#[rstest]
fn a_different_case_is_a_different_repository_on_unix() {
    #[cfg(not(windows))]
    assert!(!same_repo("/work/Rust", "/work/rust"));
    #[cfg(windows)]
    assert!(same_repo(r"C:\work\Rust", r"c:\work\rust"));
}

#[rstest]
fn a_line_names_its_launch_repository_however_windows_spells_it() {
    let line = Line::baseline("rust", r"C:\Work\Rust", "main");
    #[cfg(windows)]
    assert!(line.is_default(r"c:/work/rust/"));
    #[cfg(not(windows))]
    assert!(!line.is_default("/work/rust"));
}

#[rstest]
fn a_worktree_with_another_separator_is_still_a_linked_worktree() {
    let line = Line::workline(
        "rust-2",
        r"C:\Work\Rust",
        r"c:\work\.pearl-line-rust-rust-2",
        "pearl/rust-2",
        "main",
    );
    assert!(line.has_linked_worktree());
    #[cfg(windows)]
    {
        let same = Line::workline("rust", r"C:\Work\Rust", r"c:/work/rust/", "main", "main");
        assert!(!same.has_linked_worktree());
    }
}
