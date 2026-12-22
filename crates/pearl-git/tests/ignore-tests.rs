//! Stories for the ignore rules that keep Pearl's runtime files out of git:
//! what is missing, how it is added, and how the separate commit lands.

#![cfg(not(windows))]

use pearl_git::ignore::{COMMIT_MESSAGE, Kind, RULES, add, commit, ignored, missing, offer};
use pearl_git::worktree::CommitOutcome;
use rstest::rstest;
use std::io::Cursor;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "protocol.file.allow=always"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "tester")
        .env("GIT_AUTHOR_EMAIL", "tester@example.com")
        .env("GIT_COMMITTER_NAME", "tester")
        .env("GIT_COMMITTER_EMAIL", "tester@example.com")
        .output()
        .expect("git");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("a.txt"), "base").unwrap();
    git(dir.path(), &["add", "a.txt"]);
    git(dir.path(), &["commit", "-qm", "base"]);
    dir
}

fn commit_count(dir: &Path) -> usize {
    git(dir, &["rev-list", "--count", "HEAD"]).parse().unwrap()
}

fn all_lines() -> Vec<&'static str> {
    RULES.iter().map(|rule| rule.line).collect()
}

#[rstest]
fn given_a_new_repository_when_checked_then_every_runtime_line_is_reported_missing() {
    let dir = repo();
    let gaps = missing(dir.path());
    assert_eq!(gaps.len(), 1, "a new repository should report its missing rules");
    for line in all_lines() {
        assert!(gaps[0].lines.contains(&line), "{line} was not reported missing");
    }
    assert_eq!(gaps[0].gitignore, std::fs::canonicalize(dir.path()).unwrap().join(".gitignore"));
}

#[rstest]
fn given_missing_rules_when_added_then_each_probe_is_ignored_and_a_second_add_changes_nothing() {
    let dir = repo();
    let gaps = missing(dir.path());
    let lines = gaps[0].lines.clone();
    assert_eq!(add(dir.path(), &lines).unwrap(), lines.len());
    for rule in RULES {
        assert!(ignored(dir.path(), rule.probe), "{} was not ignored after add", rule.probe);
    }
    assert!(missing(dir.path()).is_empty(), "a fixed repository still reports missing rules");
    let before = std::fs::read_to_string(dir.path().join(".gitignore")).unwrap();
    assert_eq!(add(dir.path(), &lines).unwrap(), 0, "a second add wrote lines again");
    assert_eq!(std::fs::read_to_string(dir.path().join(".gitignore")).unwrap(), before);
    for line in all_lines() {
        assert!(before.lines().any(|have| have == line), "{line} missing from .gitignore:\n{before}");
    }
}

#[rstest]
fn given_an_existing_ignore_file_when_updated_then_its_text_kept_and_only_missing_lines_are_added() {
    let dir = repo();
    let original = "target/\n.pearl-*\npearl-log.jsonl";
    std::fs::write(dir.path().join(".gitignore"), original).unwrap();
    let gaps = missing(dir.path());
    assert_eq!(gaps.len(), 1);
    assert!(!gaps[0].lines.contains(&".pearl-*"), "an existing scratch rule was reported missing");
    assert!(!gaps[0].lines.contains(&"pearl-log.jsonl"), "an existing log rule was reported missing");
    assert!(gaps[0].lines.contains(&"pearl-state.jsonl"), "the state rule was not reported missing");
    add(dir.path(), &gaps[0].lines).unwrap();
    let after = std::fs::read_to_string(dir.path().join(".gitignore")).unwrap();
    assert!(after.starts_with(original), "the existing .gitignore text was not kept:\n{after}");
    for line in gaps[0].lines.clone() {
        assert!(after.lines().any(|have| have == line), "{line} was not appended:\n{after}");
    }
    assert!(missing(dir.path()).is_empty());
}

#[rstest]
fn given_a_runtime_ruleset_when_checked_then_scratch_is_hidden_and_logs_stay_visible() {
    let dir = repo();
    let lines = all_lines();
    add(dir.path(), &lines).unwrap();
    for rule in RULES {
        assert!(rule.line.starts_with(".pearl-") || rule.line.starts_with("pearl-"), "ignore line is not Pearl-prefixed: {}", rule.line);
        match rule.kind {
            Kind::Scratch => assert!(rule.line.starts_with(".pearl-"), "scratch line is not hidden: {}", rule.line),
            Kind::Record => assert!(!rule.line.starts_with('.'), "growing record line is hidden: {}", rule.line),
        }
    }
    assert!(!ignored(dir.path(), "pearl-config.toml"), "configuration was swept into the ignore rules");
    assert!(!ignored(dir.path(), "config/pearl.toml"), "configuration was swept into the ignore rules");
}

#[rstest]
fn given_a_repository_with_a_submodule_when_checked_then_both_are_reported_and_fixed_separately() {
    let sub = repo();
    let sup = repo();
    let sub_text = sub.path().to_string_lossy().to_string();
    git(sup.path(), &["submodule", "add", "-q", &sub_text, "libs/sub"]);
    git(sup.path(), &["commit", "-qm", "add sub"]);

    let gaps = missing(sup.path());
    assert_eq!(gaps.len(), 2, "the superproject and its submodule should both be reported: {gaps:?}");
    let sub_gap = gaps.iter().find(|gap| gap.name == "sub").expect("submodule gap missing");
    assert_eq!(add(&sub_gap.root, &sub_gap.lines).unwrap(), sub_gap.lines.len());
    assert!(ignored(&sub_gap.root, "pearl-log.jsonl"));
    let remaining = missing(sup.path());
    assert_eq!(remaining.len(), 1, "the superproject should still be missing rules: {remaining:?}");
    assert_ne!(remaining[0].root, sub_gap.root);
}

#[rstest]
fn given_unrelated_staged_work_when_the_ignore_commit_runs_then_only_gitignore_lands() {
    let dir = repo();
    let lines = all_lines();
    add(dir.path(), &lines).unwrap();
    std::fs::write(dir.path().join("staged.txt"), "human staged").unwrap();
    git(dir.path(), &["add", "staged.txt"]);

    let outcome = commit(dir.path()).unwrap();
    let CommitOutcome::Committed { paths, .. } = outcome else { panic!("expected commit, got {outcome:?}") };
    assert_eq!(paths, [".gitignore"]);
    assert_eq!(commit_count(dir.path()), 2);
    assert_eq!(git(dir.path(), &["log", "-1", "--format=%s"]), "Ignore Pearl runtime files");
    assert_eq!(git(dir.path(), &["diff", "--cached", "--name-only"]), "staged.txt");
    assert!(git(dir.path(), &["status", "--porcelain"]).contains("staged.txt"));
    assert!(COMMIT_MESSAGE.starts_with("Ignore Pearl runtime files"));
}

#[rstest]
fn given_missing_rules_when_the_human_declines_then_nothing_changes() {
    let dir = repo();
    let mut input = Cursor::new("n\n");
    let mut out = Vec::new();
    offer(dir.path(), &mut input, &mut out).unwrap();
    let said = String::from_utf8(out).unwrap();
    assert!(said.contains("not ignored in these repositories"), "{said}");
    assert!(!dir.path().join(".gitignore").exists(), "declining still wrote .gitignore");
    assert_eq!(commit_count(dir.path()), 1);
}

#[rstest]
fn given_the_human_adds_rules_and_declines_the_commit_then_only_gitignore_changes() {
    let dir = repo();
    let mut input = Cursor::new("y\nn\n");
    let mut out = Vec::new();
    offer(dir.path(), &mut input, &mut out).unwrap();
    let said = String::from_utf8(out).unwrap();
    assert!(said.contains("updated"), "{said}");
    assert!(dir.path().join(".gitignore").exists(), "accepting the add did not write .gitignore");
    assert_eq!(commit_count(dir.path()), 1, "declining the commit still committed");
    assert!(git(dir.path(), &["status", "--porcelain"]).contains(".gitignore"));
}

#[rstest]
fn given_the_human_accepts_both_questions_then_gitignore_is_added_and_committed() {
    let dir = repo();
    let mut input = Cursor::new("y\ny\n");
    let mut out = Vec::new();
    offer(dir.path(), &mut input, &mut out).unwrap();
    let said = String::from_utf8(out).unwrap();
    assert!(said.contains("committed .gitignore"), "{said}");
    assert_eq!(commit_count(dir.path()), 2);
    assert_eq!(git(dir.path(), &["show", "--name-only", "--pretty=format:", "HEAD"]), ".gitignore");
    assert!(missing(dir.path()).is_empty());
    assert_eq!(git(dir.path(), &["status", "--porcelain"]), "");
}
