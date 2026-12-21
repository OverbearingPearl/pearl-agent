//! Stories for the stable prefix: one small prompt, and every tool result
//! bounded once so the next request shares the bytes of the last one.

use pearl_context::OUTPUT_LIMIT;
use pearl_core::{NodeState, Queue};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner, ground};
use rstest::rstest;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

struct Reader {
    rounds: AtomicUsize,
    asked: Mutex<Vec<CompletionRequest>>,
}

impl Provider for Reader {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let round = self.rounds.fetch_add(1, Ordering::SeqCst);
        if round < 3 {
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: format!("c{round}"),
                    kind: "function".into(),
                    function: Function {
                        name: "read".into(),
                        arguments: r#"{"path":"big.txt"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

#[rstest]
fn given_a_runtime_statement_when_it_is_written_then_it_is_short_and_has_no_flow_script() {
    let words = ground::words(
        std::path::Path::new("/tmp/tree"),
        Policy::WorkspaceWrite,
        Network::Loopback,
    );
    assert!(words.starts_with("You are a coding agent"));
    assert!(words.contains("/tmp/tree"));
    assert!(words.contains("calls no tool"));
    // The statement now carries the plan, the next block's whole contract
    // (the gap it names and the kinds a move can be) and the worktree rule,
    // which grew it past the bound written when the block was one sentence.
    // It is still a short system prompt, not a script, and this is the
    // ceiling that says so: the statement is 859
    // estimated tokens today, and the ceiling leaves room for a paragraph
    // without becoming a second prompt.
    let estimate = pearl_context::estimate_text(&words);
    assert!(estimate < 900, "runtime statement estimate: {estimate}");
    assert!(words.contains("```plan"));
    for forbidden in ["subagent", "still owed"] {
        assert!(
            !words.contains(forbidden),
            "flow script remained: {forbidden}"
        );
    }
}

#[rstest]
#[tokio::test]
async fn given_repeated_large_reads_when_the_requests_are_compared_then_every_prefix_is_stable() {
    let dir = TempDir::new().unwrap();
    std::fs::write(
        dir.path().join("big.txt"),
        format!("{}\n", "x".repeat(100)).repeat(OUTPUT_LIMIT / 30),
    )
    .unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let provider = Reader {
        rounds: AtomicUsize::new(0),
        asked: Mutex::new(Vec::new()),
    };
    let asked = {
        // The runner owns the provider; read through it after the run.
        let mut runner = Runner::new(Queue::new(), provider, store, "mock")
            .with_settings(Settings::new("mock"))
            .with_tools(dir.path(), Policy::WorkspaceWrite);
        let (id, _) = runner.queue.append("read big.txt repeatedly");
        runner.run().await.unwrap();
        assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
        std::mem::take(&mut *runner.provider().asked.lock().unwrap())
    };
    assert!(asked.len() >= 4);
    let truncated = asked[1]
        .messages
        .iter()
        .find(|m| m.content.contains("chars truncated"))
        .expect("the large tool result was not bounded");
    assert!(truncated.content.chars().count() < OUTPUT_LIMIT + 100);
    for (round, pair) in asked.windows(2).enumerate() {
        let before: Vec<_> = pair[0].messages.iter().map(|m| format!("{m:?}")).collect();
        let after: Vec<_> = pair[1].messages.iter().map(|m| format!("{m:?}")).collect();
        let stable = &before[..before.len().saturating_sub(1)];
        assert!(
            after.len() >= stable.len(),
            "round {round} lost its inherited messages"
        );
        assert_eq!(
            &after[..stable.len()],
            stable,
            "round {round} moved the cached prefix"
        );
        assert!(
            pair[0]
                .messages
                .last()
                .unwrap()
                .content
                .starts_with("[harness] turn"),
            "the status line does not sit at the tail"
        );
    }
}

use pearl_sandbox::Network;
