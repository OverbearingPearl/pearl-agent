//! Stories for pointing a tool registry at a topic's own worktree: the
//! workspace root follows the line, and each line reports its own paths.

use pearl_runner::{Policy, ToolRegistry};
use rstest::rstest;
use serde_json::json;
use tempfile::TempDir;

#[rstest]
#[tokio::test]
async fn given_a_fork_of_one_registry_when_the_fork_writes_then_its_paths_are_its_own() {
    let dir = TempDir::new().unwrap();
    let parent = ToolRegistry::new(dir.path(), Policy::Full);
    let mut forked = parent.fork();
    forked.for_task("row-a");
    let out = forked
        .call("write", json!({"path":"a.txt","content":"hello"}))
        .await;
    assert!(!out.is_error, "the fork could not write: {}", out.content);
    assert_eq!(forked.paths_of("row-a"), vec![String::from("a.txt")]);
    assert!(parent.paths_of("row-a").is_empty());
}

#[rstest]
#[tokio::test]
async fn given_a_registry_when_it_is_pointed_at_another_tree_then_writes_land_there() {
    let dir = TempDir::new().unwrap();
    let first = dir.path().join("first");
    let second = dir.path().join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let mut tools = ToolRegistry::new(&first, Policy::Full);
    tools.for_root(&second);
    let out = tools
        .call(
            "write",
            json!({"path":"b.txt","content":"in the second tree"}),
        )
        .await;
    assert!(!out.is_error, "the write failed: {}", out.content);
    assert!(second.join("b.txt").exists());
    assert!(!first.join("b.txt").exists());
}
