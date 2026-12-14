//! Stories for reverting a shell op: the command runs confined, and its effect
//! on the workspace can be taken back. Each fails without the revert it names.

use pearl_runner::{Policy, ToolRegistry};
use rstest::rstest;
use serde_json::json;
use std::fs;
use tempfile::TempDir;

/// Read text with the line ending the human sees. cmd.exe writes CRLF and a
/// POSIX shell writes LF; the story is about the text that comes back, not
/// about which shell wrote it. A revert still restores exact bytes.
fn text(path: std::path::PathBuf) -> String {
    fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

/// A command that fails with a diagnostic on stderr and exit code 2, in the
/// shell the tool runs on this platform.
#[cfg(not(windows))]
const FAILING: &str = "echo 'error: cannot find value' >&2; exit 2";
#[cfg(windows)]
const FAILING: &str = "echo error: cannot find value 1>&2 & exit /b 2";

#[rstest]
#[tokio::test]
async fn given_a_row_that_created_a_file_when_it_is_taken_back_then_the_file_is_gone() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("keep.txt"), "original").unwrap();
    let mut tools = ToolRegistry::new(dir.path(), Policy::Full);
    let out = tools
        .call("bash", json!({"command": "echo made > made.txt"}))
        .await;
    assert!(!out.is_error);
    assert!(out.content.contains("[op 0]"));
    assert!(dir.path().join("made.txt").exists());
    let touched = tools.take_back().unwrap();
    assert!(touched.paths >= 1);
    assert!(!dir.path().join("made.txt").exists());
    assert_eq!(
        fs::read_to_string(dir.path().join("keep.txt")).unwrap(),
        "original"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_edited_a_file_when_it_is_taken_back_then_the_original_returns() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("a.txt"), "before").unwrap();
    let mut tools = ToolRegistry::new(dir.path(), Policy::Full);
    tools
        .call("bash", json!({"command": "echo after > a.txt"}))
        .await;
    // What the shell writes is the shell's own: `cmd` puts a space before the
    // redirect and a carriage return after the word. The promise is that the
    // bytes the human had come back, whatever the op put there.
    let written = text(dir.path().join("a.txt"));
    assert!(
        written.contains("after"),
        "the op did not write: {written:?}"
    );
    assert_ne!(written, "before", "the op changed nothing");
    tools.take_back().unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "before"
    );
}

#[rstest]
#[tokio::test]
async fn given_two_shell_ops_in_one_row_when_it_is_taken_back_then_both_are_undone() {
    let dir = TempDir::new().unwrap();
    let mut tools = ToolRegistry::new(dir.path(), Policy::Full);
    tools
        .call("bash", json!({"command": "echo one > first.txt"}))
        .await;
    tools
        .call("bash", json!({"command": "echo two > second.txt"}))
        .await;
    assert!(dir.path().join("first.txt").exists());
    assert!(dir.path().join("second.txt").exists());
    // One undo, both files: an op is a line in the log, not a unit of undo.
    tools.take_back().unwrap();
    assert!(!dir.path().join("second.txt").exists());
    assert!(!dir.path().join("first.txt").exists());
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_wrote_nothing_when_it_is_taken_back_then_nothing_happens() {
    let dir = TempDir::new().unwrap();
    let mut tools = ToolRegistry::new(dir.path(), Policy::Full);
    let touched = tools.take_back().unwrap();
    assert_eq!(touched.paths, 0);
}

#[rstest]
#[tokio::test]
async fn given_a_failing_command_when_it_runs_then_its_diagnostics_reach_the_model() {
    let dir = TempDir::new().unwrap();
    let mut tools = ToolRegistry::new(dir.path(), Policy::Full);
    let out = tools.call("bash", json!({ "command": FAILING })).await;
    assert!(out.is_error);
    assert!(out.content.contains("exit 2"));
    assert!(out.content.contains("error: cannot find value"));
    // The capture file is gone; only the baseline remains.
    assert!(!dir.path().join(".pearl-out-0").exists());
}

#[rstest]
#[tokio::test]
async fn given_a_successful_command_when_it_runs_then_its_output_reaches_the_model() {
    let dir = TempDir::new().unwrap();
    let mut tools = ToolRegistry::new(dir.path(), Policy::Full);
    let out = tools
        .call("bash", json!({"command": "echo hello-from-shell"}))
        .await;
    assert!(!out.is_error);
    assert!(out.content.contains("hello-from-shell"));
    assert!(!dir.path().join(".pearl-out-0").exists());
}

#[rstest]
#[tokio::test]
async fn given_a_command_the_sandbox_refuses_when_it_runs_then_the_output_says_the_sandbox_did_it()
{
    let dir = TempDir::new().unwrap();
    let mut tools = ToolRegistry::new(dir.path(), Policy::ReadOnly);
    let out = tools
        .call("bash", json!({"command": writing("inside.txt")}))
        .await;
    assert!(
        out.is_error,
        "a write outside the workspace was allowed: {}",
        out.content
    );
    let notice = out.notice.clone().unwrap_or_else(|| {
        panic!(
            "a refused write said nothing to the human; the words were {:?}",
            out.content
        )
    });
    assert!(
        notice.starts_with("sandbox:"),
        "the notice did not name the sandbox: {notice}"
    );
}

/// A command that writes into the workspace, in the shell this platform has.
fn writing(path: &str) -> String {
    format!("echo x > {path}")
}

/// A command that prints these words and succeeds, in the shell this platform
/// actually has: `printf` is not a `cmd` builtin, and a story that names it
/// tests the absence of a program rather than the reading of a refusal.
fn printing(words: &str) -> String {
    #[cfg(windows)]
    {
        format!("echo {words}")
    }
    #[cfg(not(windows))]
    {
        format!("printf '{words}\\n'")
    }
}

#[rstest]
#[tokio::test]
async fn given_a_command_that_prints_the_words_and_succeeds_then_no_refusal_is_named() {
    // Reading a file about the sandbox prints the same words a refusal does.
    // The feature's first version announced a refused write for this command,
    // on a task that had written nothing: the words are evidence only when
    // the command came back failed.
    let dir = TempDir::new().unwrap();
    let mut tools = ToolRegistry::new(dir.path(), Policy::WorkspaceWrite);
    let out = tools
        .call(
            "bash",
            json!({"command": printing("Operation not permitted")}),
        )
        .await;
    assert!(!out.is_error);
    assert_eq!(
        out.notice, None,
        "a command that succeeded was called a refusal"
    );
}

#[rstest]
#[tokio::test]
async fn given_an_edit_tool_call_when_the_human_undoes_it_then_the_file_is_as_it_was() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "keep this").unwrap();
    let mut tools = ToolRegistry::new(dir.path(), Policy::WorkspaceWrite);
    let out = tools
        .call(
            "write",
            json!({"path": "a.txt", "content": "the model's words"}),
        )
        .await;
    assert!(!out.is_error, "the write failed: {}", out.content);
    assert_eq!(
        tools.ops().len(),
        1,
        "the write was not recorded: {:?}",
        tools.ops()
    );

    let undone = tools.take_back().unwrap();

    assert_eq!(undone.paths, 1, "the write was not taken back");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep this");
}

#[rstest]
#[tokio::test]
async fn given_a_read_only_policy_when_the_write_tool_is_asked_for_a_file_then_the_human_is_told_the_ground_refused()
 {
    let dir = TempDir::new().unwrap();
    let mut tools = ToolRegistry::new(dir.path(), Policy::ReadOnly);

    let out = tools
        .call(
            "write",
            serde_json::json!({"path": "notes.txt", "content": "hi"}),
        )
        .await;

    assert!(out.is_error, "a read-only policy let a write through");
    let notice = out
        .notice
        .expect("the report had nothing to say about the refusal");
    assert!(
        notice.starts_with("sandbox: a write was refused"),
        "the notice does not name the sandbox: {notice}"
    );
    assert!(
        notice.contains("read-only"),
        "the notice does not say what the policy allows: {notice}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_path_climbing_out_of_the_workspace_when_it_is_refused_then_the_human_is_told_where_the_limit_is()
 {
    let dir = TempDir::new().unwrap();
    let mut tools = ToolRegistry::new(dir.path(), Policy::WorkspaceWrite);

    let out = tools
        .call(
            "write",
            serde_json::json!({"path": "../escaped.txt", "content": "hi"}),
        )
        .await;

    assert!(out.is_error, "a path out of the root was written");
    let notice = out
        .notice
        .expect("nothing on the report said the path was refused");
    assert!(
        notice.contains("outside the workspace"),
        "the notice does not say what the limit was: {notice}"
    );
    assert!(
        notice.contains("writes land under"),
        "the notice does not say where writes go: {notice}"
    );
}

/// A git that answers without asking about identity or the default branch, so
/// the story is about the undo and not about the machine it runs on.
#[cfg(not(windows))]
const GIT: &str = "git -c user.email=a@b -c user.name=a -c protocol.file.allow=always";

#[rstest]
#[cfg(not(windows))]
#[tokio::test]
async fn given_an_op_that_committed_when_it_is_taken_back_then_the_sentence_says_the_commit_stands()
{
    let dir = TempDir::new().unwrap();
    // A tree with a history already in it, made outside the op: the op's
    // snapshot therefore has a HEAD of its own, which is the thing a commit
    // moves and no file image follows.
    fs::write(dir.path().join("a.txt"), "one").unwrap();
    let setup = format!("{GIT} init -q -b main . && {GIT} add a.txt && {GIT} commit -qm first",);
    assert!(
        std::process::Command::new("sh")
            .arg("-c")
            .arg(&setup)
            .current_dir(dir.path())
            .status()
            .expect("git")
            .success(),
        "git is needed for this story"
    );

    let mut tools = ToolRegistry::new(dir.path(), Policy::Full);
    let out = tools
        .call(
            "bash",
            json!({"command": format!(
                "printf two > a.txt && {GIT} add a.txt && {GIT} commit -qm second"
            )}),
        )
        .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("[op 0]"), "{}", out.content);

    let undone = tools.take_back().unwrap();
    assert!(undone.paths >= 1, "the file came back: {undone:?}");
    assert_eq!(
        undone.commits,
        Some(1),
        "the commit was counted: {undone:?}"
    );
    // The file is back to what it was before the op, and the commit the op
    // made is still in the history: the sentence is the only thing that says
    // so, which is why it has to.
    assert_eq!(text(dir.path().join("a.txt")), "one");
    let kept = std::process::Command::new("sh")
        .arg("-c")
        .arg("git log --format=%s")
        .current_dir(dir.path())
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&kept.stdout);
    assert!(log.contains("second"), "the commit is still there: {log}");
    let said = pearl_runner::ToolRegistry::new(dir.path(), Policy::Full);
    let _ = said;
    assert!(
        undone.note().contains("1 commit landed since")
            && undone.note().contains("does not undo a commit"),
        "the undo did not say what it left standing: {}",
        undone.note()
    );
}
