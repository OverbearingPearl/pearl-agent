//! Stories for what search tells the model when the scope hid something.

use pearl_git::testkit::repo_with;
use pearl_tools::search::lines_with_scope;
use pearl_tools::{Scope, SearchTool, Tool, Workspace};
use serde_json::json;

fn write(path: &std::path::Path, content: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

#[test]
fn a_walk_counts_the_hidden_directories_and_files_it_skipped() {
    let work = tempfile::tempdir().unwrap();
    write(&work.path().join("visible.txt"), "needle\n");
    write(&work.path().join("target/secret.txt"), "needle\n");
    write(&work.path().join(".pearl-out/x"), "needle\n");
    write(&work.path().join(".DS_Store"), "needle\n");
    let scope = Scope::new(work.path());

    let found = lines_with_scope(work.path(), None, "needle", false, None, &scope).unwrap();
    assert_eq!(found.total, 1, "a hidden file matched");
    assert_eq!(found.files, 1);
    assert_eq!(found.skipped, 3, "the walk did not count every hidden path");
    assert!(!found.within_hidden);
}

#[test]
fn a_named_hidden_directory_is_reported_as_outside_discovery() {
    let work = tempfile::tempdir().unwrap();
    write(&work.path().join("target/secret.txt"), "needle\n");
    let scope = Scope::new(work.path());

    let found =
        lines_with_scope(work.path(), Some("target"), "needle", false, None, &scope).unwrap();
    assert_eq!(found.total, 0);
    assert_eq!(found.skipped, 1);
    assert!(found.within_hidden);
}

#[test]
fn a_directly_named_hidden_file_is_still_read() {
    let work = tempfile::tempdir().unwrap();
    write(&work.path().join("target/secret.txt"), "needle\n");
    let scope = Scope::new(work.path());

    let found = lines_with_scope(
        work.path(),
        Some("target/secret.txt"),
        "needle",
        false,
        None,
        &scope,
    )
    .unwrap();
    assert_eq!(
        found.total, 1,
        "a file the model named directly was refused by the scope"
    );
}

#[tokio::test]
async fn the_no_match_answer_names_the_hidden_paths_it_skipped() {
    let work = tempfile::tempdir().unwrap();
    write(&work.path().join("visible.txt"), "nothing here\n");
    write(&work.path().join("target/secret.txt"), "needle\n");
    let scope = Scope::new(work.path());
    let workspace = Workspace::new(work.path());
    let mut tool = SearchTool {
        workspace: &workspace,
        scope,
    };

    let out = tool.call(json!({"text": "needle"})).await.unwrap();
    assert!(!out.is_error);
    assert!(
        out.content.contains("1 hidden path skipped by the scope"),
        "the answer hid what the scope skipped: {}",
        out.content
    );
    assert!(
        out.content.contains("press X"),
        "the answer did not say how to widen discovery: {}",
        out.content
    );
}

#[tokio::test]
async fn a_named_ignored_directory_says_it_is_outside_discovery() {
    let work = repo_with("notes.txt", Some("ignored/\n"));
    write(&work.path().join("ignored/secret.txt"), "needle\n");
    let scope = Scope::new(work.path());
    let workspace = Workspace::new(work.path());
    let mut tool = SearchTool {
        workspace: &workspace,
        scope,
    };

    let out = tool
        .call(json!({"text": "needle", "path": "ignored"}))
        .await
        .unwrap();
    assert!(!out.is_error);
    assert!(
        out.content.contains("\"ignored\" is outside discovery"),
        "the answer did not name the hidden directory: {}",
        out.content
    );
    assert!(out.content.contains("press X"), "{}", out.content);
}

#[tokio::test]
async fn a_search_many_matches_answers_under_the_wire_bound_and_names_the_rest() {
    let work = tempfile::tempdir().unwrap();
    let line = format!("needle {}\n", "x".repeat(200));
    write(&work.path().join("big.txt"), &line.repeat(300));
    let scope = Scope::new(work.path());
    let workspace = Workspace::new(work.path());
    let mut tool = SearchTool {
        workspace: &workspace,
        scope,
    };

    let out = tool.call(json!({"text": "needle"})).await.unwrap();

    assert!(!out.is_error);
    assert!(
        out.content.len() < 7_500,
        "a search exceeded the tool bound: {} bytes",
        out.content.len()
    );
    assert!(
        out.content.contains("more matches"),
        "the truncated answer did not say matches remain: {}",
        out.content
    );
}
