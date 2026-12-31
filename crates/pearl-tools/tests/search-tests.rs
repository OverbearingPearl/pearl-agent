//! Stories for what search tells the model when the scope hid something.

use pearl_git::testkit::repo_with;
use pearl_tools::search::lines_with_scope;
use pearl_tools::{Scope, SearchTool, Tool, ToolError, Workspace};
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

#[test]
fn a_path_glob_matches_the_relative_path_with_double_star() {
    let work = tempfile::tempdir().unwrap();
    write(
        &work.path().join("crates/pearl-ui/src/app/mod.rs"),
        "needle\n",
    );
    write(
        &work.path().join("crates/pearl-core/src/lib.rs"),
        "needle\n",
    );
    write(
        &work.path().join("crates/pearl-core/src/dialect_en.rs"),
        "needle\n",
    );
    write(&work.path().join("crates/pearl-ui/README.md"), "needle\n");
    write(&work.path().join("top.rs"), "needle\n");
    let scope = Scope::new(work.path());

    let nested = lines_with_scope(
        work.path(),
        None,
        "needle",
        false,
        Some("crates/**/*.rs"),
        &scope,
    )
    .unwrap();
    assert_eq!(nested.total, 3, "crates/**/*.rs did not reach nested files");

    let all_rs =
        lines_with_scope(work.path(), None, "needle", false, Some("**/*.rs"), &scope).unwrap();
    assert_eq!(all_rs.total, 4, "**/*.rs did not reach every .rs file");

    let by_name =
        lines_with_scope(work.path(), None, "needle", false, Some("*.rs"), &scope).unwrap();
    assert_eq!(by_name.total, 4, "*.rs stopped matching by file name");

    let under = lines_with_scope(
        work.path(),
        None,
        "needle",
        false,
        Some("crates/pearl-ui/**"),
        &scope,
    )
    .unwrap();
    assert_eq!(
        under.total, 2,
        "a trailing ** did not match the whole subtree"
    );

    let dialect = lines_with_scope(
        work.path(),
        None,
        "needle",
        false,
        Some("**/dialect*.rs"),
        &scope,
    )
    .unwrap();
    assert_eq!(dialect.total, 1, "**/dialect*.rs missed the file");
}

#[tokio::test]
async fn the_pattern_alias_asks_the_same_question_as_text() {
    let work = tempfile::tempdir().unwrap();
    write(&work.path().join("a.txt"), "needle\n");
    let scope = Scope::new(work.path());
    let workspace = Workspace::new(work.path());
    let mut tool = SearchTool {
        workspace: &workspace,
        scope,
    };

    let out = tool.call(json!({"pattern": "needle"})).await.unwrap();

    assert!(!out.is_error, "{}", out.content);
    assert!(
        out.content.contains("a.txt:1:needle"),
        "the pattern alias did not find the line: {}",
        out.content
    );
}

#[tokio::test]
async fn a_glob_that_matches_no_file_says_so() {
    let work = tempfile::tempdir().unwrap();
    write(&work.path().join("src/main.rs"), "nothing here\n");
    let scope = Scope::new(work.path());
    let workspace = Workspace::new(work.path());
    let mut tool = SearchTool {
        workspace: &workspace,
        scope,
    };

    let out = tool
        .call(json!({"text": "needle", "glob": "crates/**/*.rs"}))
        .await
        .unwrap();

    assert!(!out.is_error);
    assert!(
        out.content.contains("in files matching \"crates/**/*.rs\""),
        "the answer did not name the glob as a path pattern: {}",
        out.content
    );
    assert!(
        out.content.contains("the glob matched no files"),
        "the answer did not say the glob filtered everything: {}",
        out.content
    );
}

#[tokio::test]
async fn regex_search_finds_alternation_and_a_literal_search_points_at_regex() {
    let work = tempfile::tempdir().unwrap();
    write(&work.path().join("a.txt"), "alpha\nbeta\ngamma\n");
    let scope = Scope::new(work.path());
    let workspace = Workspace::new(work.path());
    let mut tool = SearchTool {
        workspace: &workspace,
        scope,
    };

    let out = tool
        .call(json!({"pattern": "alpha|gamma", "regex": true}))
        .await
        .unwrap();
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("a.txt:1:alpha"), "{}", out.content);
    assert!(out.content.contains("a.txt:3:gamma"), "{}", out.content);
    assert!(
        !out.content.contains("beta"),
        "regex matched an unrelated line: {}",
        out.content
    );

    let literal = tool.call(json!({"text": "alpha|gamma"})).await.unwrap();
    assert!(
        literal.content.contains("pass `regex: true`"),
        "a literal miss did not point at the regex option: {}",
        literal.content
    );

    let bad = tool
        .call(json!({"pattern": "(", "regex": true}))
        .await
        .unwrap_err();
    assert!(
        matches!(&bad, ToolError::Rejected(why) if why.contains("invalid regular expression")),
        "an invalid regex was not refused clearly: {bad:?}"
    );
}

#[tokio::test]
async fn context_lines_surround_a_hit_without_counting_as_matches() {
    let work = tempfile::tempdir().unwrap();
    write(
        &work.path().join("a.txt"),
        "one\ntwo\nthree\nneedle\nfive\nsix\n",
    );
    let scope = Scope::new(work.path());
    let workspace = Workspace::new(work.path());
    let mut tool = SearchTool {
        workspace: &workspace,
        scope,
    };

    let out = tool
        .call(json!({"text": "needle", "before": 1, "after": 2}))
        .await
        .unwrap();
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("a.txt-3-three"), "{}", out.content);
    assert!(out.content.contains("a.txt:4:needle"), "{}", out.content);
    assert!(out.content.contains("a.txt-5-five"), "{}", out.content);
    assert!(out.content.contains("a.txt-6-six"), "{}", out.content);
    assert!(
        !out.content.contains("more matches"),
        "context rows were counted as extra matches: {}",
        out.content
    );

    let context = tool
        .call(json!({"text": "needle", "context": 1}))
        .await
        .unwrap();
    assert!(
        context.content.contains("a.txt-3-three"),
        "{}",
        context.content
    );
    assert!(
        context.content.contains("a.txt-5-five"),
        "{}",
        context.content
    );
}

#[tokio::test]
async fn nearby_hits_do_not_repeat_a_context_line() {
    let work = tempfile::tempdir().unwrap();
    write(
        &work.path().join("a.txt"),
        "one\nneedle\ntwo\nneedle\nthree\n",
    );
    let scope = Scope::new(work.path());
    let workspace = Workspace::new(work.path());
    let mut tool = SearchTool {
        workspace: &workspace,
        scope,
    };

    let out = tool
        .call(json!({"text": "needle", "before": 1, "after": 1}))
        .await
        .unwrap();
    let twos = out.content.matches("a.txt-3-two").count();
    assert_eq!(
        twos, 1,
        "the shared context row was repeated: {}",
        out.content
    );
}

#[tokio::test]
async fn file_lookup_finds_paths_by_glob_or_name_and_respects_scope() {
    let work = tempfile::tempdir().unwrap();
    write(&work.path().join("src/main.rs"), "fn main() {}\n");
    write(&work.path().join("src/lib.rs"), "pub fn lib() {}\n");
    write(&work.path().join("README.md"), "# readme\n");
    write(&work.path().join("target/secret.rs"), "fn secret() {}\n");
    let scope = Scope::new(work.path());
    let workspace = Workspace::new(work.path());
    let mut tool = SearchTool {
        workspace: &workspace,
        scope,
    };

    let rs = tool.call(json!({"name": "*.rs"})).await.unwrap();
    assert!(!rs.is_error, "{}", rs.content);
    assert!(rs.content.contains("src/lib.rs"), "{}", rs.content);
    assert!(rs.content.contains("src/main.rs"), "{}", rs.content);
    assert!(
        !rs.content.contains("target/secret.rs"),
        "the lookup ignored the scope: {}",
        rs.content
    );

    let readme = tool.call(json!({"name": "README"})).await.unwrap();
    assert!(readme.content.contains("README.md"), "{}", readme.content);

    let hidden = tool
        .call(json!({"name": "*.rs", "path": "target"}))
        .await
        .unwrap();
    assert!(
        hidden.content.contains("\"target\" is outside discovery"),
        "{}",
        hidden.content
    );

    let missing = tool.call(json!({})).await.unwrap_err();
    assert!(
        matches!(&missing, ToolError::Rejected(why) if why.contains("`text`/`pattern`")),
        "an empty search was not refused: {missing:?}"
    );
}

#[tokio::test]
async fn a_glob_with_no_matching_file_says_none_were_found() {
    let work = tempfile::tempdir().unwrap();
    write(&work.path().join("src/main.rs"), "fn main() {}\n");
    let scope = Scope::new(work.path());
    let workspace = Workspace::new(work.path());
    let mut tool = SearchTool {
        workspace: &workspace,
        scope,
    };

    let out = tool.call(json!({"name": "*.py"})).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    assert!(
        out.content.contains("no files match \"*.py\""),
        "{}",
        out.content
    );
    assert!(out.content.contains("1 files walked"), "{}", out.content);
}
