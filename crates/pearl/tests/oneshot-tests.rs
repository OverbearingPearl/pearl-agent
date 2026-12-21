//! Stories for the closing words of the command that runs one task.
//!
//! `pearl run "..."` exists so a person can fire one task from the shell they
//! are already standing in and read the answer there. What it printed was the
//! newest line of the log, and the newest line of a row that has settled is its
//! bill -- so the run ended with `{"cost":{"up":3176,"down":30,...},"note":
//! "answer"}` in the place the answer belonged. The human paid for the question
//! and was handed the price.

use pearl_core::{Queue};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError, RefusalKind, Usage};
use pearl_runner::{Policy, Runner};
use tempfile::TempDir;

/// A model that answers, and bills for having answered.
struct Sayer;

impl Provider for Sayer {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        Ok(Completion {
            content: String::from("ninety lines of the same sentence"),
            reasoning: None,
            model: String::from("mock"),
            tool_calls: Vec::new(),
            usage: Usage {
                prompt_tokens: 3_176,
                completion_tokens: 30,
                cached_tokens: 2_858,
                ..Usage::default()
            },
        })
    }
}

/// A model the endpoint refuses, for a reason that is not the window.
struct Refuser;

impl Provider for Refuser {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        Err(ProviderError::Refused {
            status: 401,
            message: String::from("authentication failed: no key for this model"),
            kind: RefusalKind::Other,
        })
    }
}

#[tokio::test]
async fn given_a_task_the_model_answered_when_the_command_ends_then_its_words_are_what_it_prints() {
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(queue.clone(), Sayer, store.clone(), "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = queue.append("say what work.txt is");

    runner.run().await.unwrap();

    let said = pearl_agent::spoken(&queue, id).expect("the row said something");
    assert_eq!(
        said, "ninety lines of the same sentence",
        "the command printed something other than the answer: {said}"
    );
    // The bill is in the log and stays there; the point is which of the two a
    // person reading the terminal is handed.
    let newest = store
        .newest()
        .unwrap()
        .map(|e| e.content)
        .unwrap_or_default();
    assert!(
        newest.starts_with('{'),
        "the story's premise is gone: the log no longer ends with a bill ({newest})"
    );
}

#[tokio::test]
async fn given_a_task_the_endpoint_refused_when_the_command_ends_then_it_prints_why() {
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(queue.clone(), Refuser, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = queue.append("say what work.txt is");

    runner.run().await.unwrap();

    let said = pearl_agent::spoken(&queue, id).expect("a failed row says why");
    assert!(
        said.contains("authentication failed"),
        "the command did not print the refusal: {said}"
    );
}
