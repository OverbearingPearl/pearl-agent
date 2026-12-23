//! Stories for a git run whose launcher exported overrides: the tree and rules
//! the story names still decide, never the hook or editor that started it.

#![cfg(not(windows))]

use pearl_git::ignore::{RULES, ignored, missing};
use pearl_git::testkit::repo;
use pearl_gwt::gwt;

gwt! {
    effects(env);
    given "a launcher whose git exported literal pathspecs and another repository"
    when "the ignore rules are read"
    then "the tree's own .gitignore decides what is ignored" {
        let dir = repo();
        let other = repo();
        let rule = RULES[0];
        std::fs::write(dir.path().join(".gitignore"), format!("{}\n", rule.line)).unwrap();
        story.env("GIT_LITERAL_PATHSPECS", "1");
        story.env("GIT_DIR", other.path().join(".git"));
        assert!(
            ignored(dir.path(), rule.probe),
            "the tree's own .gitignore was not read while the launcher's overrides were set"
        );
        assert!(
            missing(dir.path())
                .iter()
                .all(|gap| !gap.lines.contains(&rule.line)),
            "a rule already written in .gitignore was reported missing"
        );
    }
}
