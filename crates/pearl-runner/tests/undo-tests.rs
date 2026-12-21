//! Stories for taking a write back.
//!
//! The headline promise is that every write can be taken back. A promise the
//! human cannot reach from the product is not kept: the op id was printed in a
//! tool result and nothing could act on it.

use pearl_core::{Queue};
use pearl_settings::{Settings};
use pearl_log::Store;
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
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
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
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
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
    .with_tools(dir.path(), Policy::WorkspaceWrite)
}

/// Read text with the line ending the human sees. cmd.exe writes CRLF and a
/// POSIX shell writes LF; the story is about the text that comes back, not
/// about which shell wrote it. A revert still restores exact bytes.
fn text(path: std::path::PathBuf) -> String {
    std::fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

#[rstest]
#[tokio::test]
async fn given_a_file_the_agent_created_when_the_row_is_taken_back_then_the_file_is_gone() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, "echo made > made.txt");
    let (row, _) = a.queue.append("make a file");
    a.run().await.unwrap();
    assert!(
        dir.path().join("made.txt").exists(),
        "the fixture wrote nothing"
    );

    let undone = a
        .take_back(row)
        .unwrap()
        .expect("nothing was offered to undo");
    assert!(
        !dir.path().join("made.txt").exists(),
        "the write was not taken back"
    );
    assert!(
        undone.contains("1 path(s) restored"),
        "the undo did not say what it undid: {undone}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_file_the_agent_changed_when_the_last_op_is_undone_then_the_old_text_returns() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("kept.txt"), "before\n").unwrap();
    let mut a = runner(&dir, "echo after > kept.txt");
    let (row, _) = a.queue.append("change a file");
    a.run().await.unwrap();
    // What the shell writes is its own: `cmd` puts a space before the
    // redirect. The promise is that the bytes the human had come back.
    let written = text(dir.path().join("kept.txt"));
    assert!(
        written.contains("after"),
        "the op did not write: {written:?}"
    );
    assert_ne!(written, "before\n", "the op changed nothing");

    a.take_back(row).unwrap().expect("nothing to undo");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("kept.txt")).unwrap(),
        "before\n"
    );
}

#[rstest]
#[tokio::test]
async fn given_no_write_when_an_undo_is_asked_for_then_it_says_there_is_nothing() {
    let dir = TempDir::new().unwrap();
    // `rem` is `cmd`'s nothing; `true` is not a builtin there.
    #[cfg(windows)]
    let mut a = runner(&dir, "rem");
    #[cfg(not(windows))]
    let mut a = runner(&dir, "true");
    let (row, _) = a.queue.append("do nothing");
    let said = a.take_back(row).unwrap().expect("the row offered an undo");
    assert!(
        said.contains("0 path(s) restored"),
        "a row that wrote nothing was not said to have nothing: {said}"
    );
}

#[rstest]
#[tokio::test]
async fn given_two_rows_when_each_is_taken_back_then_each_goes_back_in_turn() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, "echo one > one.txt");
    let (first, _) = a.queue.append("first");
    a.run().await.unwrap();
    // A second row through the same registry, over the same ledger.
    let (second, _) = a.queue.append("second");
    a.run().await.unwrap();
    assert!(a.take_back(first).unwrap().is_some());
    assert!(a.take_back(second).unwrap().is_some());
}

#[rstest]
fn given_the_tool_list_when_it_is_read_then_taking_a_write_back_is_offered() {
    let dir = TempDir::new().unwrap();
    let registry = pearl_runner::ToolRegistry::new(dir.path(), Policy::WorkspaceWrite);
    let names: Vec<String> = registry.specs().iter().map(|s| s.name.clone()).collect();
    assert!(
        names.iter().any(|n| n.contains("revert")),
        "the model cannot take its own write back: {names:?}"
    );
}
