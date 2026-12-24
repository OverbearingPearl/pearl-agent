//! Stories for the line model: a line is a repository root, a branch and an
//! optional linked worktree; the launch repository decides which lines are
//! default and which belong to submodules.

use pearl_core::Line;
use rstest::rstest;

#[rstest]
fn given_a_line_without_a_worktree_when_classified_then_it_is_a_baseline() {
    let line = Line::baseline("rust", "/work/rust", "main");
    assert!(line.is_baseline());
    assert!(!line.is_workline());
    assert_eq!(line.worktree_path(), None);
    assert_eq!(line.checkout(), "/work/rust");
    assert!(!line.has_linked_worktree());
}

#[rstest]
fn given_a_line_with_a_worktree_when_classified_then_it_is_a_workline() {
    let line = Line::workline(
        "rust-2",
        "/work/rust",
        "/work/.pearl-line-rust-rust-2",
        "pearl/rust-2",
        "abc",
    );
    assert!(line.is_workline());
    assert!(!line.is_baseline());
    assert_eq!(line.worktree_path(), Some("/work/.pearl-line-rust-rust-2"));
    assert_eq!(line.checkout(), "/work/.pearl-line-rust-rust-2");
    assert!(line.has_linked_worktree());
}

#[rstest]
fn given_the_legacy_constructor_when_path_is_empty_then_the_line_is_a_baseline() {
    let baseline = Line::new("sub", "/work/rust/libs/sub", "", "main", "abc", false);
    assert!(baseline.is_baseline());
    assert!(!baseline.is_workline());

    let workline = Line::new(
        "sub-2",
        "/work/rust/libs/sub",
        "/work/.pearl-line-sub-2",
        "pearl/sub-2",
        "abc",
        true,
    );
    assert!(workline.is_workline());
    assert_eq!(workline.worktree_path(), Some("/work/.pearl-line-sub-2"));
}

#[rstest]
fn given_the_launch_repository_when_classified_then_baseline_and_workline_are_both_default() {
    let root = "/work/rust";
    let default_baseline = Line::baseline("rust", root, "main");
    let default_workline = Line::workline(
        "rust-2",
        root,
        "/work/.pearl-line-rust-rust-2",
        "pearl/rust-2",
        "abc",
    );
    let sub_baseline = Line::baseline("tokenizer", "/work/rust/vendored/tks", "main");
    let sub_workline = Line::workline(
        "tokenizer-2",
        "/work/rust/vendored/tks",
        "/work/.pearl-line-tks-tokenizer-2",
        "pearl/tokenizer-2",
        "abc",
    );

    assert!(default_baseline.is_default(root));
    assert!(default_baseline.is_default_baseline(root));
    assert!(!default_baseline.is_default_workline(root));
    assert!(!default_baseline.is_submodule(root));

    assert!(default_workline.is_default(root));
    assert!(default_workline.is_default_workline(root));
    assert!(!default_workline.is_default_baseline(root));
    assert!(!default_workline.is_submodule(root));

    assert!(!sub_baseline.is_default(root));
    assert!(sub_baseline.is_submodule(root));
    assert!(!sub_baseline.is_default_baseline(root));

    assert!(!sub_workline.is_default(root));
    assert!(sub_workline.is_submodule(root));
    assert!(!sub_workline.is_default_workline(root));
}

#[rstest]
fn given_an_out_of_tree_submodule_when_classified_then_it_is_still_a_submodule_line() {
    let root = "/work/rust";
    let outside = Line::baseline("tokenizer", "/work/vendor/tks", "main");
    assert!(!outside.is_default(root));
    assert!(outside.is_submodule(root));
    assert!(outside.is_baseline());
}

#[rstest]
fn given_a_repository_when_a_planned_worktree_is_named_then_it_is_a_hidden_sibling() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("rust");
    std::fs::create_dir_all(&repo).unwrap();
    let planned = Line::planned_worktree(&repo.to_string_lossy(), "rust-2");
    let expected = std::fs::canonicalize(dir.path())
        .unwrap()
        .join(".pearl-line-rust-rust-2");
    assert_eq!(planned, expected.to_string_lossy());
}
