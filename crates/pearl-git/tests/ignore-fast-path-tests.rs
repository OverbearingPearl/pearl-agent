//! Stories for the ignore check reading `.gitignore` itself: a repository
//! whose rules are already written pays no git process at launch, and one
//! that is not set up still asks git.

#![cfg(not(windows))]

use pearl_git::ignore::{RULES, add, missing};
use pearl_git::testkit::repo;
use pearl_gwt::gwt;
use tempfile::TempDir;

gwt! {
    effects(env);
    given "a repository whose .gitignore already names every Pearl runtime line"
    when "the ignore rules are checked without git on PATH"
    then "no line is reported missing" {
        let dir = repo();
        let lines: Vec<&'static str> = RULES.iter().map(|rule| rule.line).collect();
        add(dir.path(), &lines).unwrap();
        let empty = TempDir::new().unwrap();
        story.env("PATH", empty.path());
        assert!(
            missing(dir.path()).is_empty(),
            "a repository with every rule written was still reported missing"
        );
    }
}

gwt! {
    effects(env);
    given "a repository whose .gitignore negates a Pearl rule"
    when "the ignore rules are checked without git on PATH"
    then "git is asked and the uncovered lines are reported" {
        let dir = repo();
        let lines: Vec<&'static str> = RULES.iter().map(|rule| rule.line).collect();
        add(dir.path(), &lines).unwrap();
        let mut text = std::fs::read_to_string(dir.path().join(".gitignore")).unwrap();
        text.push_str("!pearl-log.jsonl\n");
        std::fs::write(dir.path().join(".gitignore"), text).unwrap();
        let empty = TempDir::new().unwrap();
        story.env("PATH", empty.path());
        let gaps = missing(dir.path());
        assert_eq!(
            gaps.len(),
            1,
            "a negated rule file was not reported: {gaps:?}"
        );
        assert!(
            !gaps[0].lines.is_empty(),
            "a repository with a negation reported nothing missing"
        );
    }
}
