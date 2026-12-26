//! Stories for the tools' registry across work lines.

use pearl_log::{Role, Store};
use pearl_runner::{Policy, ToolRegistry};
use pearl_tools::Scope;
use rstest::rstest;
use serde_json::json;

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

    launch.exclude("later.txt").unwrap();
    tools.for_root(work.path());
    assert!(
        !tools
            .scope()
            .exceptions()
            .contains(&String::from("later.txt")),
        "a worktree kept an exception the launch scope had taken back"
    );
    assert!(
        tools
            .scope()
            .exceptions()
            .contains(&String::from("notes.txt"))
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

    // cmd has no `printf`, and an MSYS printf cannot start inside the
    // AppContainer; the shell's own `echo` works on both platforms.
    let command = if cfg!(windows) {
        "echo hello-from-shell"
    } else {
        "printf 'hello-from-shell\\n'"
    };
    let output = tools
        .call("bash", serde_json::json!({"command": command}))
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

#[cfg(not(windows))]
#[tokio::test]
async fn given_a_heredoc_when_bash_runs_then_the_command_reaches_the_shell_verbatim() {
    let work = tempfile::tempdir().unwrap();
    let mut tools = ToolRegistry::new(work.path(), Policy::WorkspaceWrite);

    let output = tools
        .call(
            "bash",
            serde_json::json!({
                "command": "cat <<'EOF'\nhello-from-heredoc\nEOF\n"
            }),
        )
        .await;

    assert!(!output.is_error, "bash failed: {}", output.content);
    assert!(
        output.content.contains("hello-from-heredoc"),
        "the heredoc output was not captured: {}",
        output.content
    );
}

#[cfg(not(windows))]
#[tokio::test]
async fn given_a_trailing_semicolon_when_bash_runs_then_it_is_not_doubled() {
    let work = tempfile::tempdir().unwrap();
    let mut tools = ToolRegistry::new(work.path(), Policy::WorkspaceWrite);

    let output = tools
        .call(
            "bash",
            serde_json::json!({"command": "printf 'after-semicolon\\n';"}),
        )
        .await;

    assert!(!output.is_error, "bash failed: {}", output.content);
    assert!(
        output.content.contains("after-semicolon"),
        "the command output was not captured: {}",
        output.content
    );
}

#[cfg(not(windows))]
#[tokio::test]
async fn given_an_unparseable_command_when_bash_runs_then_the_shell_complaint_is_captured() {
    let work = tempfile::tempdir().unwrap();
    let mut tools = ToolRegistry::new(work.path(), Policy::WorkspaceWrite);

    let output = tools
        .call("bash", serde_json::json!({"command": "if then"}))
        .await;

    assert!(
        output.is_error,
        "a parse error was not reported: {}",
        output.content
    );
    assert!(
        output.content.to_lowercase().contains("syntax error"),
        "the shell complaint did not reach the capture: {}",
        output.content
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

#[tokio::test]
async fn given_a_log_entry_when_read_by_seq_then_the_whole_entry_comes_back() {
    let work = tempfile::tempdir().unwrap();
    let mut store = Store::open(work.path().join("pearl-log.jsonl")).unwrap();
    let body: String = (1..=120)
        .map(|n| format!("line {n:03} of the original output"))
        .collect::<Vec<_>>()
        .join("\n");
    let seq = store.append(Role::Tool, body).unwrap();
    let mut tools = ToolRegistry::new(work.path(), Policy::ReadOnly).with_store(store);

    let out = tools.call("read", json!({"seq": seq})).await;

    assert!(!out.is_error, "read seq failed: {}", out.content);
    assert!(out.content.contains("line 001 of the original output"));
    assert!(out.content.contains("line 120 of the original output"));
    assert!(!out.content.contains("more lines"));
}

#[tokio::test]
async fn given_a_large_log_entry_when_read_by_seq_with_paging_then_the_cut_names_the_next_offset() {
    let work = tempfile::tempdir().unwrap();
    let mut store = Store::open(work.path().join("pearl-log.jsonl")).unwrap();
    let body: String = (1..=400)
        .map(|n| format!("line {n:03} of the original output"))
        .collect::<Vec<_>>()
        .join("\n");
    let seq = store.append(Role::Tool, body).unwrap();
    let mut tools = ToolRegistry::new(work.path(), Policy::ReadOnly).with_store(store);

    let out = tools
        .call("read", json!({"seq": seq, "offset": 2, "limit": 2}))
        .await;

    assert!(!out.is_error, "paged read seq failed: {}", out.content);
    assert!(out.content.contains("     2\tline 002"));
    assert!(out.content.contains("     3\tline 003"));
    assert!(out.content.contains("397 more lines of 400"));
    assert!(out.content.contains("read again with offset 4"));
}

#[tokio::test]
async fn given_a_missing_entry_number_when_read_then_it_is_answered_as_not_found() {
    let work = tempfile::tempdir().unwrap();
    let store = Store::open(work.path().join("pearl-log.jsonl")).unwrap();
    let mut tools = ToolRegistry::new(work.path(), Policy::ReadOnly).with_store(store);

    let out = tools.call("read", json!({"seq": 9999})).await;

    assert!(out.is_error);
    assert_eq!(
        out.content,
        "not-found: no entry 9999 in this directory's log"
    );
}

#[tokio::test]
async fn given_seq_and_path_together_when_read_then_it_asks_for_one_or_the_other() {
    let work = tempfile::tempdir().unwrap();
    let mut store = Store::open(work.path().join("pearl-log.jsonl")).unwrap();
    let seq = store.append(Role::Tool, "some output".repeat(40)).unwrap();
    let mut tools = ToolRegistry::new(work.path(), Policy::ReadOnly).with_store(store);

    let out = tools
        .call("read", json!({"seq": seq, "path": "x.txt"}))
        .await;

    assert!(out.is_error);
    assert!(
        out.content.contains("say one or the other"),
        "{}",
        out.content
    );
}

#[tokio::test]
async fn given_many_large_files_when_read_together_then_the_answer_stays_under_the_wire_bound() {
    let work = tempfile::tempdir().unwrap();
    let mut paths = Vec::new();
    for n in 0..5 {
        let name = format!("big-{n}.txt");
        let body: String = (0..300)
            .map(|line| format!("file {n} line {line:03} {}", "x".repeat(60)))
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(work.path().join(&name), body).unwrap();
        paths.push(name);
    }
    let mut tools = ToolRegistry::new(work.path(), Policy::ReadOnly);

    let out = tools.call("read", json!({"paths": paths})).await;

    assert!(!out.is_error, "multi-file read failed: {}", out.content);
    assert!(
        out.content.chars().count() < 8_000,
        "multi-file read escaped the wire bound: {} chars",
        out.content.chars().count()
    );
    assert!(
        out.content.contains("more file(s) did not fit"),
        "the files that did not fit were not named"
    );
}

#[tokio::test]
async fn given_a_commit_that_repeats_the_subject_on_top_when_it_is_called_then_it_is_refused() {
    let work = tempfile::tempdir().unwrap();
    // The commit tool runs git without the story's environment, so the
    // identity has to be in the throwaway repository's own config.
    pearl_git::testkit::git(work.path(), &["init", "-q", "-b", "main"]);
    pearl_git::testkit::git(work.path(), &["config", "user.name", "tester"]);
    pearl_git::testkit::git(work.path(), &["config", "user.email", "tester@example.com"]);
    let mut tools = ToolRegistry::new(work.path(), Policy::WorkspaceWrite);
    tools.for_task("1");
    let first = tools
        .call("write", json!({"path":"one.txt","content":"one"}))
        .await;
    assert!(!first.is_error, "{}", first.content);
    let committed = tools
        .call("commit", json!({"message":"Add the owned file"}))
        .await;
    assert!(!committed.is_error, "{}", committed.content);
    let second = tools
        .call("write", json!({"path":"two.txt","content":"two"}))
        .await;
    assert!(!second.is_error, "{}", second.content);

    let again = tools
        .call("commit", json!({"message":"Add the owned file"}))
        .await;

    assert!(
        again.is_error,
        "a repeated subject landed: {}",
        again.content
    );
    assert!(
        again.content.contains("already says"),
        "the refusal did not name the repeated subject: {}",
        again.content
    );
    assert_eq!(
        pearl_git::testkit::commit_count(work.path()),
        1,
        "the repeated commit landed anyway"
    );
}
