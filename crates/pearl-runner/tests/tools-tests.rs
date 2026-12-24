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

#[tokio::test]
async fn given_a_pearl_out_directory_when_bash_runs_then_the_shell_still_starts() {
    let work = tempfile::tempdir().unwrap();
    let obstacle = work.path().join(".pearl-out");
    std::fs::create_dir(&obstacle).unwrap();
    std::fs::write(obstacle.join("model-file"), "not a capture").unwrap();
    let mut tools = ToolRegistry::new(work.path(), Policy::WorkspaceWrite);

    let output = tools
        .call(
            "bash",
            serde_json::json!({"command": "printf 'hello-from-shell\\n'"}),
        )
        .await;

    assert!(!output.is_error, "bash failed: {}", output.content);
    assert!(
        output.content.contains("hello-from-shell"),
        "the shell did not capture its output: {}",
        output.content
    );
    assert!(
        work.path().join(".pearl-out").join("model-file").exists(),
        "the command or the capture touched the pre-existing directory"
    );
    let leftovers: Vec<String> = std::fs::read_dir(work.path())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".pearl-out-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "a shell capture was left in the worktree: {leftovers:?}"
    );
}

#[tokio::test]
async fn given_a_pearl_scratch_path_when_a_file_tool_writes_then_it_is_refused() {
    let work = tempfile::tempdir().unwrap();
    let mut tools = ToolRegistry::new(work.path(), Policy::WorkspaceWrite);

    let refused = tools
        .call(
            "write",
            serde_json::json!({"path": ".pearl-out/cmp.py", "content": "print(1)"}),
        )
        .await;
    assert!(refused.is_error, "write into .pearl-* was allowed");
    assert!(
        refused.content.contains("namespace"),
        "the refusal did not name the reserved namespace: {}",
        refused.content
    );
    assert!(
        !work.path().join(".pearl-out").exists(),
        "the refusal still created the directory"
    );

    let allowed = tools
        .call(
            "write",
            serde_json::json!({"path": "notes.txt", "content": "ok"}),
        )
        .await;
    assert!(
        !allowed.is_error,
        "a normal write failed: {}",
        allowed.content
    );
    assert_eq!(
        std::fs::read_to_string(work.path().join("notes.txt")).unwrap(),
        "ok"
    );
}

#[tokio::test]
async fn given_a_registered_runtime_file_when_a_file_tool_writes_then_it_is_refused() {
    let work = tempfile::tempdir().unwrap();
    let log = work.path().join("pearl-log.jsonl");
    std::fs::write(&log, "existing log\n").unwrap();
    let mut tools =
        ToolRegistry::new(work.path(), Policy::WorkspaceWrite).with_ignored([log.clone()]);

    let refused = tools
        .call(
            "write",
            serde_json::json!({"path": "pearl-log.jsonl", "content": "clobbered"}),
        )
        .await;
    assert!(
        refused.is_error,
        "a runtime record was writable through a file tool"
    );
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "existing log\n",
        "the runtime record changed"
    );
}

#[rstest]
fn given_a_repository_commit_prompt_when_specs_are_built_then_the_prompt_body_stays_out_of_the_wire()
 {
    let work = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(work.path().join("ci")).unwrap();
    let body = "THE HOUSE COMMIT PROSE THAT MUST NOT RIDE IN EVERY REQUEST";
    std::fs::write(work.path().join("ci/commit-message-prompt.md"), body).unwrap();
    let tools = ToolRegistry::new(work.path(), Policy::WorkspaceWrite);

    let commit = tools
        .specs()
        .into_iter()
        .find(|spec| spec.name == "commit")
        .expect("the commit tool is offered");
    assert!(
        !commit.description.contains(body),
        "the commit prompt was copied into the tool schema: {}",
        commit.description
    );
    assert!(
        commit.description.contains("ci/commit-message-prompt.md"),
        "the schema does not name where the style lives: {}",
        commit.description
    );
}
