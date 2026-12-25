//! Stories for round budgets and PEARL-opened rows: a row stops at the flow's
//! hard limit, and only the hard limit or a one-shot dispatch continuation
//! turns an answer's next move into another row.

use pearl_core::{NodeState, Queue};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use pearl_settings::{Flow, Settings};
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

const WITH_A_MOVE: &str =
    "went as far as I could.\n\n```next\nleft: the rest of the work\nfix: do the thing\n```";

/// A provider that keeps asking for a read until the runner stops it.
struct AlwaysReads {
    calls: AtomicUsize,
}

impl Provider for AlwaysReads {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: format!("call-{n}"),
                kind: "function".into(),
                function: Function {
                    name: "read".into(),
                    arguments: r#"{"path":"a.txt"}"#.into(),
                },
            }],
            usage: Default::default(),
        })
    }
}

/// A provider that answers immediately, always ending with a next move.
struct Moves {
    calls: AtomicUsize,
}

impl Provider for Moves {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Completion::text(WITH_A_MOVE, "mock"))
    }
}

fn runner<P: Provider + Send + Sync + 'static>(
    dir: &TempDir,
    provider: P,
    flow: Flow,
) -> Runner<P> {
    let settings = Settings::new("mock");
    settings.set_flow(flow);
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    Runner::new(Queue::new(), provider, store, "mock")
        .with_settings(settings)
        .with_tools(dir.path(), Policy::WorkspaceWrite)
}

#[rstest]
#[case(Flow::Aggressive, 32)]
#[case(Flow::Cautious, 16)]
#[tokio::test]
async fn given_a_row_that_keeps_calling_tools_when_it_runs_then_it_stops_at_the_flow_hard_limit(
    #[case] flow: Flow,
    #[case] expected: usize,
) {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "hello\n").unwrap();
    let mut a = runner(
        &dir,
        AlwaysReads {
            calls: AtomicUsize::new(0),
        },
        flow,
    );
    let (id, _) = a.queue.append("read forever");
    a.step().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
    let calls = a.queue.get(id).unwrap().bills.len();
    assert_eq!(
        calls, expected,
        "the row used a different number of rounds than the {flow:?} budget"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_row_pearl_opened_when_its_answer_names_a_move_then_the_move_stays_an_offer() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(
        &dir,
        Moves {
            calls: AtomicUsize::new(0),
        },
        Flow::Aggressive,
    );
    let (mine, _) = a.queue.append("do the work");
    a.queue.start(mine).unwrap();
    a.queue.complete(mine, "done").unwrap();
    let (ours, _) = a.queue.continue_after(mine, "the first move").unwrap();

    a.step().await.unwrap();

    let row = a.queue.get(ours).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        a.queue.all_nodes().len(),
        2,
        "a row PEARL opened started another row before the hard limit"
    );
    assert!(
        row.result.unwrap_or_default().contains("```next"),
        "the move was taken out of an answer that still had to offer it"
    );
}
