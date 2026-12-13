//! Stories for the runner reporting what the window holds.

use pearl_core::{Gauge, Queue, Settings};
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, Role, ToolCall, Usage,
};
use pearl_runner::Runner;
use rstest::rstest;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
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
    async fn complete(&self, _request: CompletionRequest) -> Result<Completion, ProviderError> {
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
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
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
    let gauge = pearl_core::Gauge::new();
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

/// A parent holding a thirty-thousand-token window, children holding five
/// thousand each. The parent reads the gauge when it resumes, before its own
/// next `learn` writes over the reading again.
struct FanSpend {
    calls: AtomicUsize,
    gauge: Gauge,
    seen: Arc<AtomicU32>,
}

impl Provider for FanSpend {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        let is_child = request
            .messages
            .iter()
            .any(|m| m.role == Role::User && m.content.starts_with("look at"))
            && !request.messages.iter().any(|m| m.role == Role::Tool);
        if is_child {
            return Ok(Completion {
                content: String::from("CHILD-DONE"),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![],
                usage: Usage {
                    prompt_tokens: 5_000,
                    completion_tokens: 3,
                    cached_tokens: 4_000,
                    ..Usage::default()
                },
            });
        }
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            return Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "f1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "subagent".into(),
                        arguments: r#"{"titles":["look at a","look at b"]}"#.into(),
                    },
                }],
                usage: Usage {
                    prompt_tokens: 30_000,
                    completion_tokens: 5,
                    cached_tokens: 0,
                    ..Usage::default()
                },
            });
        }
        self.seen
            .store(self.gauge.prompt_tokens(), Ordering::SeqCst);
        Ok(Completion {
            content: String::from("done"),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![],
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
async fn given_children_that_spend_when_the_parent_resumes_then_the_window_still_shows_the_parent()
{
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let gauge = Gauge::new();
    let seen = Arc::new(AtomicU32::new(0));
    let mut a = Runner::new(
        Queue::new(),
        FanSpend {
            calls: AtomicUsize::new(0),
            gauge: gauge.clone(),
            seen: seen.clone(),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_gauge(gauge.clone())
    .with_tools(dir.path(), pearl_runner::Policy::WorkspaceWrite);
    a.queue.append("split the work");
    a.run().await.unwrap();

    assert_eq!(
        seen.load(Ordering::SeqCst),
        30_000,
        "a child's window took over the parent's reading on screen"
    );
    assert_eq!(
        gauge.cache_rate(),
        Some(11),
        "the children's spend left the log: {} cached of {} prompt",
        8_000,
        70_000
    );
}
