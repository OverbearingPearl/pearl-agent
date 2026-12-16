//! Stories for what an undo may touch.
//!
//! A revert takes back the human's work, and pearl's own state is not the
//! human's work: the conversation in `pearl-log.jsonl` is the record of
//! everything that happened, including the command being undone. These stories
//! sit at the top because the defect lives in the seam between the log
//! and the workspace baseline -- each crate's own stories were green while an
//! undo ate the conversation.

use pearl_core::{Queue, Settings};
use pearl_log::{Role, Store};
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::Runner;
use pearl_sandbox::Policy;
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

/// A provider that runs one command and then answers.
struct Writer {
    calls: AtomicUsize,
    command: &'static str,
}

impl Provider for Writer {
    async fn complete(&self, _request: CompletionRequest) -> Result<Completion, ProviderError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Ok(Completion {
                content: String::from(
                    "do the work.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "bash".into(),
                        arguments: format!(r#"{{"command":"{}"}}"#, self.command),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

fn runner(dir: &TempDir, command: &'static str) -> Runner<Writer> {
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    Runner::new(
        Queue::new(),
        Writer {
            calls: AtomicUsize::new(0),
            command,
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    // The story is about undoing a write, not about confinement. A host that
    // refuses `sandbox_apply` fails the shell before there is anything to undo.
    .with_tools(dir.path(), Policy::Full)
}

/// A provider that writes one file with the file tool, so the row has a path
/// the conflict check can see. A shell op has no path to check.
struct FileWriter {
    calls: AtomicUsize,
}

impl Provider for FileWriter {
    async fn complete(&self, _request: CompletionRequest) -> Result<Completion, ProviderError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Ok(Completion {
                content: String::from(
                    "do the work.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "write".into(),
                        arguments: r#"{"path":"a.txt","content":"the row wrote this"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

fn file_runner(dir: &TempDir) -> Runner<FileWriter> {
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    Runner::new(
        Queue::new(),
        FileWriter {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::Full)
}

#[rstest]
#[tokio::test]
async fn given_a_refused_undo_when_the_row_is_taken_back_again_then_the_notice_names_one_path() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "older").unwrap();
    let mut a = file_runner(&dir);
    let (row, _) = a.queue.append("write a.txt");
    a.run().await.unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "the row wrote this"
    );

    // A later writer owns the path, so the first undo refuses it.
    std::fs::write(&path, "someone else was here").unwrap();
    assert!(a.take_back(row).is_err(), "the later write was overwritten");

    // Once that path holds what the row left, the row is still takeable back.
    std::fs::write(&path, "the row wrote this").unwrap();
    let said = a.take_back(row).unwrap().expect("the row offered no undo");
    assert!(
        said.contains("taken back: 1 path(s) restored"),
        "the retry did not say what it restored: {said}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "older");
}

#[rstest]
#[tokio::test]
async fn given_a_log_in_the_workspace_when_the_last_shell_op_is_undone_then_the_conversation_is_whole()
 {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, "echo made > made.txt");
    let (row, _) = a.queue.append("make a file");
    a.run().await.unwrap();
    assert!(dir.path().join("made.txt").exists(), "the op did nothing");

    // The human keeps talking after the command ran. Those messages exist only
    // in the log, and the log is a file in the workspace the baseline captured.
    let mut watch = a.log().clone();
    watch
        .append(Role::User, "and what did you find out?")
        .unwrap();

    let undone = a.take_back(row).unwrap().expect("nothing to undo");
    assert!(undone.contains("taken back"), "the undo said nothing");
    assert!(!dir.path().join("made.txt").exists(), "the work stayed");

    let log = std::fs::read_to_string(dir.path().join("pearl-log.jsonl")).unwrap();
    assert!(
        log.contains("and what did you find out?"),
        "the undo rewound the conversation to before the command"
    );
    assert!(
        log.contains("done"),
        "the answer the model gave is gone from the log"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_list_typed_after_a_shell_op_when_that_op_is_undone_then_the_list_still_comes_back()
{
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, "echo made > made.txt");
    let (row, _) = a.queue.append("make a file");
    a.run().await.unwrap();

    // The list the human shapes while the agent works is persisted in the same
    // file (ADR 29). An undo of the command must not take the list with it.
    let mut watch = a.log().clone();
    let later = Queue::new();
    later.append("the next thing I want");
    watch.append_queue(later.snapshot()).unwrap();

    a.take_back(row).unwrap().expect("nothing to undo");
    let back = a
        .log()
        .last_queue()
        .unwrap()
        .expect("the list is gone from the log");
    assert!(
        back.contains("the next thing I want"),
        "the undo took the human's list with it"
    );
}

/// The parent asks for one child; the child writes a file; the parent answers.
struct Lander {
    calls: AtomicUsize,
}

impl Provider for Lander {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        let is_child = request
            .messages
            .iter()
            .any(|m| m.role == pearl_provider::Role::User && m.content == "paint");
        if is_child {
            let wrote = request
                .messages
                .iter()
                .any(|m| m.role == pearl_provider::Role::Tool);
            if wrote {
                return Ok(Completion::text("PAINTED", "mock"));
            }
            return Ok(Completion {
                content: String::from(
                    "do the work.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "w1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "write".into(),
                        arguments: r#"{"path":"painted.txt","content":"child was here"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Ok(Completion {
                content: String::from(
                    "do the work.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "f1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "subagent".into(),
                        arguments: r#"{"titles":["paint"]}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("the child painted it", "mock"))
    }
}

#[rstest]
#[tokio::test]
async fn given_a_child_whose_file_landed_when_the_human_undoes_then_the_trunk_is_back_and_the_log_is_whole()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Lander {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (row, _) = a.queue.append("ask for paint");
    a.run().await.unwrap();

    let painted = dir.path().join("painted.txt");
    assert_eq!(
        std::fs::read_to_string(&painted).unwrap_or_default(),
        "child was here",
        "the child's work never reached the trunk"
    );

    let mut watch = a.log().clone();
    watch.append(Role::User, "what did it paint?").unwrap();

    let undone = a.take_back(row).unwrap().expect("nothing to undo");
    assert!(
        undone.contains("taken back"),
        "the undo said nothing: {undone}"
    );
    assert!(!painted.exists(), "the landing stayed in the trunk");

    let log = std::fs::read_to_string(dir.path().join("pearl-log.jsonl")).unwrap();
    assert!(
        log.contains("what did it paint?"),
        "the undo rewound the conversation past the landing"
    );
}
