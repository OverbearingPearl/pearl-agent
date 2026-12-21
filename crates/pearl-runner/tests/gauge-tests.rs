//! Stories for the runner reporting what the window holds.

use pearl_core::{Queue};
use pearl_gauge::{Gauge};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError, Usage};
use pearl_runner::Runner;
use rstest::rstest;
use std::sync::atomic::Ordering;
use tempfile::TempDir;

/// A row that reads one file and writes the page that replaces the round: a
/// fold costs no request now, so the gauge has to be told about one the row
/// wrote rather than one the loop bought.
struct Costly {
    round: std::sync::atomic::AtomicUsize,
}

impl Costly {
    fn new() -> Self {
        Self {
            round: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}

impl Provider for Costly {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.round.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let page = if n == 0 {
            "```carry\nPAGE: the file was read.\nstill owed: none.\n```\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```"
        } else {
            ""
        };
        let calls = if n == 0 {
            vec![pearl_provider::ToolCall {
                id: String::from("c0"),
                kind: String::from("function"),
                function: pearl_provider::Function {
                    name: String::from("read"),
                    arguments: String::from(r#"{"path":"a.txt"}"#),
                },
            }]
        } else {
            vec![]
        };
        Ok(Completion {
            content: format!("{page}ok"),
            reasoning: None,
            model: "mock".into(),
            tool_calls: calls,
            usage: Usage {
                prompt_tokens: 30_000,
                completion_tokens: 5,
                cached_tokens: 0,
                ..Usage::default()
            },
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_a_request_that_cost_tokens_when_it_returns_then_the_gauge_shows_the_cost() {
    let dir = TempDir::new().unwrap();
    let gauge = Gauge::new();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(Queue::new(), Costly::new(), store, "mock").with_gauge(gauge.clone());
    a.queue.append("work");
    a.run().await.unwrap();
    assert_eq!(gauge.prompt_tokens(), 30_000);
}

#[rstest]
#[tokio::test]
async fn given_a_history_over_the_window_when_it_folds_then_the_gauge_counts_the_fold() {
    let dir = TempDir::new().unwrap();
    let gauge = Gauge::new();
    let settings = Settings::new("mock");
    settings.apply("window 40000").unwrap();
    let mut store = Store::open(dir.path().join("s.jsonl")).unwrap();
    for n in 0..40 {
        store
            .append(
                pearl_log::Role::User,
                format!("round {n} {}", "x".repeat(1600)),
            )
            .unwrap();
        store
            .append(pearl_log::Role::Assistant, "y".repeat(1600))
            .unwrap();
    }
    std::fs::write(dir.path().join("a.txt"), "alpha\n").unwrap();
    let mut a = Runner::new(Queue::new(), Costly::new(), store, "mock")
        .with_settings(settings)
        .with_gauge(gauge.clone())
        .with_tools(dir.path(), pearl_runner::Policy::WorkspaceWrite);
    let (id, _) = a.queue.append("work");
    a.run().await.unwrap();
    assert!(
        gauge.folds(id) >= 1,
        "a page was written and nothing counted the fold"
    );
}

/// A provider whose prompt came back from the endpoint's own cache.
struct Cached;

impl Provider for Cached {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        // The runner asks once on its own to price a row that answered without
        // one. That retry is a turn of the runner's, not a round the human's
        // cache was charged for twice: it says the same `ok` with no spend, so
        // the gauge reads the one cached round the story is about.
        let price_retry = request
            .messages
            .iter()
            .any(|m| m.content.contains("has not priced itself"));
        Ok(Completion {
            content: "ok".into(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![],
            usage: if price_retry {
                Usage::default()
            } else {
                Usage {
                    prompt_tokens: 1_000,
                    completion_tokens: 5,
                    cached_tokens: 900,
                    ..Usage::default()
                }
            },
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_a_prompt_served_from_cache_when_it_returns_then_the_gauge_shows_the_saving() {
    let dir = TempDir::new().unwrap();
    let gauge = Gauge::new();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(Queue::new(), Cached, store, "mock").with_gauge(gauge.clone());
    a.queue.append("work");
    a.run().await.unwrap();
    assert_eq!(gauge.cache_rate(), Some(90));
    // What the cache saved is said on the money: the prompt the runner was
    // billed for splits into what was new and what came back, and the row does
    // not repeat it as a rate of its own.
    let money = gauge.cost().describe();
    assert!(
        money.contains("↑100+900"),
        "the saving left the money: {money}"
    );
    assert!(
        !gauge.describe(128_000, None).contains("cache"),
        "the row still carries a rate of its own: {}",
        gauge.describe(128_000, None)
    );
}

#[rstest]
#[tokio::test]
async fn given_a_task_that_ran_when_its_cost_is_read_then_the_bill_is_on_the_task_and_the_log() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let gauge = pearl_gauge::Gauge::new();
    let mut a = Runner::new(Queue::new(), Costly::new(), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_gauge(gauge.clone());
    let (id, _) = a.queue.append("work");
    a.run().await.unwrap();
    let cost = a.queue.get(id).unwrap().cost;
    assert!(
        cost.up > 0 && cost.rounds >= 1,
        "the task carried no bill: {cost:?}"
    );
    assert_eq!(gauge.cost().up, cost.up, "the log and the task disagree");
    assert!(gauge.cost().ms > 0 || cost.ms == 0, "no time was measured");
}
