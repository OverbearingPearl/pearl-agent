//! Stories for the lightweight row estimate: parsed once when a row says it,
//! never a gate, and visible above the bills without leaking into the answer.

use pearl_core::{NodeState, Plan, Queue};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

struct Planned {
    calls: AtomicUsize,
    asked: Arc<Mutex<Vec<CompletionRequest>>>,
}

impl Provider for Planned {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            return Ok(Completion {
                content: String::from(
                    "I will read the file.\n\n```plan\nrounds: 3\ntokens: 25k\nminutes: 2\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: String::from("c0"),
                    kind: String::from("function"),
                    function: Function {
                        name: String::from("read"),
                        arguments: r#"{"path":"a.txt"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("The answer.", "mock"))
    }
}

#[tokio::test]
async fn given_a_plan_beside_the_first_tool_call_when_the_row_settles_then_the_plan_is_stored_and_not_in_the_answer()
 {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha\n").unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let mut runner = Runner::new(
        Queue::new(),
        Planned {
            calls: AtomicUsize::new(0),
            asked: asked.clone(),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = runner.queue.append("read a.txt and answer");
    runner.run().await.unwrap();
    let node = runner.queue.get(id).unwrap();
    assert_eq!(node.state, NodeState::Done);
    assert_eq!(node.plan, Some(Plan::new(3, 25_000, 2)));
    assert_eq!(node.result.as_deref(), Some("The answer."));
    assert_eq!(
        asked.lock().unwrap().len(),
        2,
        "the plan must not add a retry round"
    );
}

struct Unplanned {
    calls: AtomicUsize,
}

impl Provider for Unplanned {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Completion::text("plain answer", "mock"))
    }
}

#[tokio::test]
async fn given_an_unpriced_answer_when_the_row_settles_then_it_is_not_retried() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(
        Queue::new(),
        Unplanned {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"));
    let (id, _) = runner.queue.append("answer without a plan");
    runner.run().await.unwrap();
    let node = runner.queue.get(id).unwrap();
    assert_eq!(node.state, NodeState::Done);
    assert_eq!(node.plan, None);
    assert_eq!(runner.provider().calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn given_a_settled_priced_row_when_the_next_row_starts_then_its_status_carries_the_price_anchor()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(
        Queue::new(),
        Planned {
            calls: AtomicUsize::new(0),
            asked: Arc::new(Mutex::new(Vec::new())),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"));
    let (first, _) = runner.queue.append("first row");
    runner.run().await.unwrap();
    assert_eq!(runner.queue.get(first).unwrap().state, NodeState::Done);
    // The mock provider is not stateful between rows in this test: a fresh
    // queue row with the same provider would get a plan-only tool call. Use a
    // simple answer provider instead and let the runner build the request.
    let asked = runner.provider().asked.clone();
    let (second, _) = runner.queue.append("second row");
    // Flip the provider's call counter so the second row gets a final answer
    // rather than trying to read the absent file.
    runner.provider().calls.store(1, Ordering::SeqCst);
    runner.run().await.unwrap();
    let reqs = asked.lock().unwrap();
    let last = reqs.last().expect("a request");
    let status = last.messages.last().expect("a status line").content.clone();
    assert!(
        status.contains("price anchor"),
        "the next row was not told what earlier rows cost: {status}"
    );
    let _ = second;
}
