//! Stories for the mark a round carries when its tools did not work.
//!
//! A row that ends `✓` can hold a round whose command exited 101, and nothing
//! in the record said so: the bill carried the money and the note named the
//! work, and the exit code died in the model's context. The promise here is
//! that the round says which of its tools failed, on its own bill, in the
//! words the shell used -- and that a round that worked says nothing at all.

use pearl_core::{Queue};
use pearl_cost::{RoundOutcome};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::Runner;
use pearl_sandbox::Policy;
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

/// A provider that runs one shell command and then answers.
struct Shell {
    calls: AtomicUsize,
    command: &'static str,
}

impl Provider for Shell {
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

fn runner(dir: &TempDir, command: &'static str) -> Runner<Shell> {
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    Runner::new(
        Queue::new(),
        Shell {
            calls: AtomicUsize::new(0),
            command,
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite)
}

/// A command that fails with a diagnostic on stderr and exit code 2, in the
/// shell the tool runs on this platform.
#[cfg(not(windows))]
const FAILING: &str = "echo 'error: cannot find value' >&2; exit 2";
#[cfg(windows)]
const FAILING: &str = "echo error: cannot find value 1>&2 & exit /b 2";

#[rstest]
#[tokio::test]
async fn given_a_round_whose_command_exited_nonzero_when_the_row_is_read_then_the_exit_is_on_its_bill()
 {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, FAILING);
    let (row, _) = a.queue.append("run the tests");

    a.run().await.unwrap();

    let bills = &a.queue.get(row).unwrap().bills;
    let outcome = bills[0]
        .outcome
        .clone()
        .expect("the round's command exited 2 and its bill says nothing of it");
    assert_eq!(outcome, RoundOutcome::Exit(2));
    // The mark the report draws is `✗ 2`, short enough for a line's column.
    assert_eq!(outcome.mark(), "✗ 2");
}

#[rstest]
#[tokio::test]
async fn given_a_round_whose_command_worked_when_the_row_is_read_then_its_bill_says_nothing() {
    let dir = TempDir::new().unwrap();
    // `rem` is `cmd`'s nothing; `true` is not a builtin there.
    #[cfg(windows)]
    let mut a = runner(&dir, "rem");
    #[cfg(not(windows))]
    let mut a = runner(&dir, "true");
    let (row, _) = a.queue.append("do nothing");

    a.run().await.unwrap();

    let bills = &a.queue.get(row).unwrap().bills;
    assert!(
        bills[0].outcome.is_none(),
        "a round that worked was marked {:?}: a mark on every round is no mark at all",
        bills[0].outcome
    );
}

#[rstest]
#[tokio::test]
async fn given_a_round_the_sandbox_refused_when_the_row_is_read_then_the_refusal_is_on_its_bill() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("r.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Writer {
            calls: AtomicUsize::new(0),
            args: serde_json::json!({ "path": "/etc/pearl-not-ours.txt", "content": "no" })
                .to_string(),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (row, _) = a.queue.append("write outside");

    a.run().await.unwrap();

    let bills = &a.queue.get(row).unwrap().bills;
    match bills[0].outcome.clone() {
        Some(RoundOutcome::Refused(why)) => assert!(
            !why.is_empty(),
            "the refusal was marked with nobody's words"
        ),
        other => panic!("a write the sandbox refused was marked {other:?}"),
    }
}

/// A model that writes to the path it was given and then says it is done.
struct Writer {
    calls: AtomicUsize,
    args: String,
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
                        name: "write".into(),
                        arguments: self.args.clone(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("written", "mock"))
    }
}
