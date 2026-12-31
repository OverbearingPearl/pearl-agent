//! Stories for what discovery hides: Pearl's own runtime files, exact hidden
//! paths, and the cache of git's ignore answer.

use pearl_git::testkit::git;
use pearl_tools::scope::{Scope, pearl_runtime, skip_name};
use std::path::Path;

#[test]
fn pearl_runtime_names_are_hidden_even_without_git_rules() {
    let work = tempfile::tempdir().unwrap();
    let scope = Scope::new(work.path());

    for name in [
        ".pearl-out",
        "pearl-log.jsonl",
        "pearl-log.lock",
        "pearl-log.jsonl.idx",
        "pearl-state.jsonl",
        "pearl-round-failures.jsonl",
        "pearl-log.before-fresh.20260101T000000.jsonl",
        "pearl-custom.jsonl.idx",
        "pearl-custom.jsonl.state",
    ] {
        assert!(pearl_runtime(name), "not named as runtime state: {name}");
        assert!(skip_name(name), "not skipped by discovery: {name}");
    }
    assert!(
        !pearl_runtime("pearl-notes.txt"),
        "a human's file was mistaken for runtime state"
    );

    for rel in [
        ".pearl-out/x",
        "nested/.pearl-out/x",
        "pearl-log.jsonl",
        "sub/pearl-state.jsonl",
        "pearl-round-failures.jsonl",
    ] {
        assert!(scope.hidden(Path::new(rel)), "{rel} was left in discovery");
    }
    assert!(!scope.hidden(Path::new("notes.txt")));
    assert!(!scope.hidden(Path::new("src/pearl-log.txt")));
}

#[test]
fn runtime_paths_cannot_be_named_as_scope_exceptions() {
    let work = tempfile::tempdir().unwrap();
    let scope = Scope::new(work.path());

    for path in [
        ".git",
        ".pearl-out",
        ".pearl-out/cmp.py",
        "pearl-log.jsonl",
        "sub/pearl-state.jsonl",
    ] {
        assert!(
            scope.include(path).is_err(),
            "an exception was accepted for {path}"
        );
    }
    assert!(scope.include("notes.txt").is_ok());
    assert_eq!(scope.exceptions(), vec!["notes.txt".to_string()]);
}

#[test]
fn an_exact_hidden_file_hides_itself_and_its_children_only() {
    let work = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(work.path().join("sub")).unwrap();
    std::fs::write(work.path().join("sub/pearl-own.log"), "state").unwrap();
    std::fs::write(work.path().join("sub/notes.txt"), "work").unwrap();
    let scope = Scope::new(work.path());

    assert!(!scope.hidden(Path::new("sub/pearl-own.log")));
    scope.hide("sub/pearl-own.log");
    assert!(scope.hidden(Path::new("sub/pearl-own.log")));
    assert!(
        !scope.hidden(Path::new("sub")),
        "hiding one file hid its whole directory"
    );
    assert!(!scope.hidden(Path::new("sub/notes.txt")));

    assert!(
        scope.include("sub/pearl-own.log").is_err(),
        "a hidden exact path was put back into discovery"
    );
    assert!(
        scope.include("sub").is_ok(),
        "a parent directory could not be included around a hidden file"
    );
    assert!(
        scope.hidden(Path::new("sub/pearl-own.log")),
        "including the parent reopened the hidden file"
    );
}

#[test]
fn an_exact_hidden_directory_hides_everything_under_it() {
    let work = tempfile::tempdir().unwrap();
    let scope = Scope::new(work.path());
    scope.hide(work.path().join("scratch-state"));

    assert!(scope.hidden(Path::new("scratch-state")));
    assert!(scope.hidden(Path::new("scratch-state/one")));
    assert!(scope.include("scratch-state/one").is_err());
    assert!(scope.include("scratch-state").is_err());
}

#[test]
fn a_gitignore_change_invalidates_the_ignored_cache() {
    let work = tempfile::tempdir().unwrap();
    git(work.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(work.path().join("notes.txt"), "work").unwrap();
    let scope = Scope::new(work.path());

    // First discovery reads git and caches an empty ignored set.
    assert!(!scope.hidden(Path::new("ignored/file.txt")));

    std::fs::write(work.path().join(".gitignore"), "ignored/\n").unwrap();
    std::fs::create_dir_all(work.path().join("ignored")).unwrap();
    std::fs::write(work.path().join("ignored/file.txt"), "build output").unwrap();

    assert!(
        scope.hidden(Path::new("ignored/file.txt")),
        "the edited .gitignore did not invalidate git's cached answer"
    );
}

#[test]
fn a_new_ignored_file_is_seen_after_the_tree_changes() {
    let work = tempfile::tempdir().unwrap();
    git(work.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(work.path().join(".gitignore"), "*.tmp\n").unwrap();
    std::fs::create_dir_all(work.path().join("sub")).unwrap();
    let scope = Scope::new(work.path());

    assert!(!scope.hidden(Path::new("sub/later.tmp")));
    std::fs::write(work.path().join("sub/later.tmp"), "scratch").unwrap();
    scope.invalidate();
    assert!(
        scope.hidden(Path::new("sub/later.tmp")),
        "a newly created ignored file was still in discovery"
    );
}

#[test]
fn a_gitignored_directory_can_be_put_back_into_discovery() {
    let work = tempfile::tempdir().unwrap();
    git(work.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(work.path().join(".gitignore"), "ignored/\n").unwrap();
    std::fs::create_dir_all(work.path().join("ignored")).unwrap();
    std::fs::write(work.path().join("ignored/file.txt"), "kept").unwrap();
    let scope = Scope::new(work.path());

    assert!(scope.hidden(Path::new("ignored/file.txt")));
    scope.include("ignored").unwrap();
    assert!(
        !scope.hidden(Path::new("ignored/file.txt")),
        "the human's exception did not reach the git-ignored file"
    );
}

#[test]
fn a_scope_exception_can_be_taken_back_out() {
    let work = tempfile::tempdir().unwrap();
    git(work.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(work.path().join(".gitignore"), "ignored/\n").unwrap();
    std::fs::create_dir_all(work.path().join("ignored")).unwrap();
    std::fs::write(work.path().join("ignored/file.txt"), "kept").unwrap();
    let scope = Scope::new(work.path());

    scope.include("ignored").unwrap();
    assert!(!scope.hidden(Path::new("ignored/file.txt")));
    assert_eq!(scope.label(), "scope:gitignore+1");

    let said = scope.exclude("ignored").unwrap();
    assert!(said.contains("out of scope"), "unexpected notice: {said}");
    assert!(
        scope.hidden(Path::new("ignored/file.txt")),
        "taking an exception back did not restore git's ignore rule"
    );
    assert_eq!(scope.label(), "scope:gitignore");
}

#[test]
fn taking_back_a_parent_removes_every_exception_below_it() {
    let work = tempfile::tempdir().unwrap();
    let scope = Scope::new(work.path());
    scope.include("ignored/a.txt").unwrap();
    scope.include("ignored/b.txt").unwrap();
    scope.include("notes.txt").unwrap();

    scope.exclude("ignored").unwrap();
    assert_eq!(scope.exceptions(), vec!["notes.txt".to_string()]);
}

#[test]
fn a_refused_scope_exclusion_names_the_standing_exception() {
    let work = tempfile::tempdir().unwrap();
    let scope = Scope::new(work.path());
    scope.include("ignored").unwrap();

    let why = scope.exclude("ignored/file.txt").unwrap_err();
    assert!(
        why.contains("ignored") && why.contains("name that path"),
        "the refusal did not point at the standing exception: {why}"
    );
    assert!(
        scope.exclude("../outside").is_err(),
        "an exclusion outside the workspace was accepted"
    );
    assert!(
        scope.exclude("never-named").is_err(),
        "excluding a path that was never in scope was accepted"
    );
}

#[test]
fn discovery_applies_the_platforms_case_rule_to_machinery_names() {
    // The directory names the walk skips, and PEARL's own runtime names, are
    // case-insensitive on Windows and case-exact on Unix.
    #[cfg(windows)]
    {
        assert!(skip_name("Target"), "Windows did not skip Target");
        assert!(
            skip_name("NODE_MODULES"),
            "Windows did not skip NODE_MODULES"
        );
        assert!(skip_name("Thumbs.DB"), "Windows did not skip Thumbs.DB");
        assert!(
            pearl_runtime(".PEARL-OUT"),
            "Windows did not fold runtime names"
        );
        assert!(
            pearl_runtime("PEARL-LOG.JSONL"),
            "Windows did not fold runtime names"
        );
    }
    #[cfg(not(windows))]
    {
        assert!(
            !skip_name("Target"),
            "Unix skipped a differently-cased directory"
        );
        assert!(
            !skip_name("NODE_MODULES"),
            "Unix skipped a differently-cased directory"
        );
        assert!(
            !skip_name("Thumbs.DB"),
            "Unix skipped a differently-cased OS file"
        );
        assert!(!pearl_runtime(".PEARL-OUT"), "Unix folded a runtime name");
        assert!(
            !pearl_runtime("PEARL-LOG.JSONL"),
            "Unix folded a runtime name"
        );
    }
}
