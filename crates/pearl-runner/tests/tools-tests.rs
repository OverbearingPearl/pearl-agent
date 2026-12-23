//! Stories for the tools' registry across work lines.

use pearl_runner::{Policy, ToolRegistry};
use pearl_tools::Scope;
use rstest::rstest;

#[rstest]
fn given_a_worktree_when_the_registry_returns_home_then_the_launch_scope_survives() {
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let launch = Scope::new(home.path());
    launch.include("notes.txt").unwrap();
    let mut tools =
        ToolRegistry::new(home.path(), Policy::WorkspaceWrite).with_scope(launch.clone());

    tools.for_root(work.path());
    assert_eq!(
        tools.scope().root(),
        std::fs::canonicalize(work.path()).unwrap()
    );
    assert!(
        tools
            .scope()
            .exceptions()
            .contains(&String::from("notes.txt"))
    );

    launch.include("later.txt").unwrap();
    tools.for_root(work.path());
    assert!(
        tools
            .scope()
            .exceptions()
            .contains(&String::from("later.txt"))
    );

    tools.for_root(home.path());
    assert_eq!(
        tools.scope().root(),
        std::fs::canonicalize(home.path()).unwrap()
    );
    tools.scope().include("back.txt").unwrap();
    assert!(launch.exceptions().contains(&String::from("back.txt")));
    assert!(
        tools
            .scope()
            .exceptions()
            .contains(&String::from("notes.txt"))
    );
}
