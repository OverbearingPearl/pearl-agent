//! Stories for configuration that lands while the runner is working.
//!
//! The human notices mid-task that the model is wrong or the thinking is too
//! shallow. Turning a knob must reach the next request, not the next process.

use pearl_core::{Dialect, Effort, Queue, Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError, RefusalKind};
use pearl_runner::Runner;
use rstest::rstest;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

/// A provider that records what it was asked for.
struct Recorder {
    seen: Arc<Mutex<Vec<CompletionRequest>>>,
}

type Seen = Arc<Mutex<Vec<CompletionRequest>>>;

impl Recorder {
    fn new() -> (Self, Seen) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        (Self { seen: seen.clone() }, seen)
    }
}

impl Provider for Recorder {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        // A fold asks for a summary; anything else is a round of work.
        let folding = request
            .messages
            .iter()
            .any(|m| m.content.contains("folding"));
        // The runner asks once for a price before a tool runs. That retry is
        // the runner's own turn, not a request the human's knob reached; the
        // story counts the real requests, so leave the retry out of `seen`.
        let price_retry = request
            .messages
            .iter()
            .any(|m| m.content.contains("has not priced itself"));
        if !price_retry {
            self.seen.lock().unwrap().push(request);
        }
        Ok(Completion::text(
            if folding { "THE SUMMARY" } else { "ok" },
            "mock",
        ))
    }
}

fn runner(dir: &TempDir, settings: &Settings) -> (Runner<Recorder>, Seen) {
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let (provider, seen) = Recorder::new();
    (
        Runner::new(Queue::new(), provider, store, "mock").with_settings(settings.clone()),
        seen,
    )
}

#[rstest]
#[tokio::test]
async fn given_a_shared_settings_when_the_model_is_changed_then_the_next_request_uses_it() {
    let dir = TempDir::new().unwrap();
    let settings = Settings::new("first-model");
    let (mut a, seen) = runner(&dir, &settings);
    a.queue.append("one");
    a.run().await.unwrap();

    // What the human does at the surface, between two tasks.
    settings.apply("model second-model").unwrap();
    a.queue.append("two");
    a.run().await.unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].model, "first-model");
    assert_eq!(seen[1].model, "second-model");
}

#[rstest]
#[tokio::test]
async fn given_a_shared_settings_when_the_effort_is_raised_then_the_next_request_carries_it() {
    let dir = TempDir::new().unwrap();
    let settings = Settings::new("m");
    settings.apply("dialect openai").unwrap();
    let (mut a, seen) = runner(&dir, &settings);
    a.queue.append("one");
    a.run().await.unwrap();
    settings.apply("effort high").unwrap();
    a.queue.append("two");
    a.run().await.unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].effort, None);
    assert_eq!(seen[1].effort, Some(Effort::High));
}

#[rstest]
#[tokio::test]
async fn given_a_long_history_when_the_window_is_lowered_then_the_next_task_is_told_the_room_is_small()
 {
    let dir = TempDir::new().unwrap();
    let settings = Settings::new("m");
    let mut store = Store::open(dir.path().join("s.jsonl")).unwrap();
    for n in 0..30 {
        store
            .append(
                pearl_log::Role::User,
                format!("round {n} {}", "x".repeat(200)),
            )
            .unwrap();
        store
            .append(pearl_log::Role::Assistant, "y".repeat(200))
            .unwrap();
    }
    let (provider, seen) = Recorder::new();
    let mut a = Runner::new(Queue::new(), provider, store, "m").with_settings(settings.clone());
    a.queue.append("work");
    a.run().await.unwrap();
    let before = seen.lock().unwrap().len();

    // The human decides the window is smaller than they thought.
    settings.apply("window 2000").unwrap();
    a.queue.append("more work");
    a.run().await.unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(
        seen.len(),
        before + 1,
        "a smaller window folded the history without the row writing a page"
    );
    let last = seen.last().unwrap();
    // The room is the row's to see: a window lowered under a history that is
    // already longer than it puts the share at its highest, and the words that
    // follow are the ask for the page.
    let room = last
        .messages
        .iter()
        .find(|m| m.content.starts_with("[the room:"))
        .map(|m| m.content.clone())
        .unwrap_or_default();
    assert!(
        room.contains("Fold now: write the carry block"),
        "the round was not told how little room was left: {room:?}"
    );
}

/// A provider that refuses the first request with the endpoint's own words.
struct Refuses {
    seen: Seen,
    words: String,
}

impl Provider for Refuses {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        // A correction the runner writes to price a row is its own turn, not
        // a request the endpoint refused. Answer it without counting it, so
        // the story still sees only the refusal and its retry.
        let price_retry = request
            .messages
            .iter()
            .any(|m| m.content.contains("has not priced itself"));
        if price_retry {
            return Ok(Completion::text("ok", "mock"));
        }
        let first = self.seen.lock().unwrap().is_empty();
        self.seen.lock().unwrap().push(request);
        if first {
            let kind = if self.words.contains("Unsupported parameter") {
                RefusalKind::ThinkingField
            } else if self.words.contains("Invalid value for 'reasoning_effort'") {
                RefusalKind::ThinkingRung
            } else {
                RefusalKind::Other
            };
            return Err(ProviderError::Refused {
                status: 400,
                message: self.words.clone(),
                kind,
            });
        }
        Ok(Completion::text("ok", "mock"))
    }
}

fn refusing(dir: &TempDir, settings: &Settings, words: &str) -> (Runner<Refuses>, Seen) {
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let provider = Refuses {
        seen: seen.clone(),
        words: words.to_string(),
    };
    (
        Runner::new(Queue::new(), provider, store, "mock").with_settings(settings.clone()),
        seen,
    )
}

#[rstest]
#[tokio::test]
async fn given_an_endpoint_that_does_not_know_the_field_when_it_refuses_then_every_rung_is_remembered()
 {
    let dir = TempDir::new().unwrap();
    let settings = Settings::new("m");
    settings.apply("dialect openai").unwrap();
    settings.apply("effort high").unwrap();
    let (mut a, seen) = refusing(
        &dir,
        &settings,
        "Unsupported parameter: 'reasoning_effort' is not supported with this model.",
    );
    a.queue.append("one");
    a.run().await.unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2, "the refusal was not retried");
    assert_eq!(seen[0].effort, Some(Effort::High));
    assert_eq!(
        seen[1].effort, None,
        "the retry still carried the refused field"
    );
    assert_eq!(
        settings.effort(),
        None,
        "the surface still shows a rung the endpoint refuses"
    );
    // The sentence names the parameter, not a value: the endpoint does not
    // know the field at all, so every rung this dialect can say is refused and
    // the other four 400s were saved. Filing just `high` would send `medium`
    // next.
    assert_eq!(
        settings.refused(),
        vec![
            Effort::Off,
            Effort::Minimal,
            Effort::Low,
            Effort::Medium,
            Effort::High,
            Effort::XHigh
        ],
        "a field-level refusal did not take the whole ladder"
    );
    assert_eq!(
        settings.dialect(),
        Dialect::OpenAi,
        "one refused rung threw the dialect away"
    );
    let node = a
        .queue
        .view()
        .iter()
        .find(|n| n.title == "one")
        .unwrap()
        .clone();
    assert_eq!(
        node.result.as_deref(),
        Some("ok"),
        "the corrected answer never reached the task"
    );
}

#[rstest]
#[tokio::test]
async fn given_an_endpoint_that_knows_the_field_and_refuses_one_value_when_it_refuses_then_only_that_rung_is_remembered()
 {
    let dir = TempDir::new().unwrap();
    let settings = Settings::new("m");
    settings.apply("dialect openai").unwrap();
    settings.apply("effort high").unwrap();
    let (mut a, seen) = refusing(
        &dir,
        &settings,
        "Invalid value for 'reasoning_effort': 'high' is not supported. Try low, medium.",
    );
    a.queue.append("one");
    a.run().await.unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2, "the refusal was not retried");
    assert_eq!(
        seen[1].effort, None,
        "the retry still carried the refused field"
    );
    assert_eq!(
        settings.refused(),
        vec![Effort::High],
        "a refusal about one value took the whole ladder"
    );
    assert_eq!(
        settings.dialect(),
        Dialect::OpenAi,
        "one refused rung threw the dialect away"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_refusal_about_something_else_when_it_arrives_then_the_task_fails_with_the_servers_words()
 {
    let dir = TempDir::new().unwrap();
    let settings = Settings::new("m");
    settings.apply("dialect openai").unwrap();
    settings.apply("effort high").unwrap();
    let (mut a, seen) = refusing(
        &dir,
        &settings,
        "Invalid 'model': no such model exists on this account.",
    );
    a.queue.append("one");
    a.run().await.unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(
        seen.len(),
        1,
        "a refusal about the model was retried as if it were about thinking"
    );
    assert_eq!(
        settings.effort().map(|e| e.as_str()),
        Some("high"),
        "an unrelated refusal moved a knob"
    );
    let node = a
        .queue
        .view()
        .iter()
        .find(|n| n.title == "one")
        .unwrap()
        .clone();
    let said = node.error.unwrap_or_default();
    assert!(
        said.contains("no such model"),
        "the server's words did not reach the human: {said}"
    );
    assert!(
        said.contains("400"),
        "the status did not reach the human: {said}"
    );
}

#[rstest]
fn given_a_fan_out_limit_when_the_human_sets_it_then_the_next_request_uses_it() {
    let settings = Settings::new("mock");
    assert_eq!(settings.subagents(), 8, "the default is not a modest bound");
    assert_eq!(
        settings.apply("subagents 3").unwrap(),
        "subagents 3",
        "the knob did not say what it set"
    );
    assert_eq!(settings.subagents(), 3, "the knob did not reach the runner");
    assert!(
        settings.apply("subagents 0").is_err(),
        "a fan-out with no children was accepted"
    );
}
