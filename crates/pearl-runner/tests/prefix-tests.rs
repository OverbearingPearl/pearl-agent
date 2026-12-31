//! Stories for the stable prefix: a short normal-row runtime statement, and
//! tool results bounded once so the next request shares the bytes of the last.

use pearl_core::{NodeState, Queue};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Network, Policy, Runner, ground};
use pearl_settings::Settings;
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
fn given_a_runtime_statement_when_it_is_written_then_it_is_the_normal_row_prompt_and_short() {
    let words = ground::words(
        std::path::Path::new("/tmp/tree"),
        Policy::WorkspaceWrite,
        Network::Loopback,
    );
    assert!(words.starts_with("You are a coding agent"));
    assert!(words.contains("Your editable context is stored in"));
    assert!(words.contains(
        "Tools: read, look, search, edit, write, bash, commit, ask, request_image, skill."
    ));
    assert!(words.contains("Use read and search to inspect files"));
    assert!(
        words.contains("Write your user-visible prose (progress updates and the final answer)"),
        "the normal prompt lost the answer-language rule"
    );
    assert!(
        !words.contains("## Progress updates"),
        "a headless normal prompt asked for surface progress"
    );
    let estimate = pearl_context::estimate_text(&words);
    assert!(estimate < 700, "runtime statement estimate: {estimate}");
    for forbidden in [
        "```plan",
        "```next",
        "3/8",
        "aggressive",
        "cautious",
        "folding",
    ] {
        assert!(
            !words.contains(forbidden),
            "old script remained: {forbidden}"
        );
    }
}

#[rstest]
#[tokio::test]
async fn given_repeated_large_reads_when_the_requests_are_compared_then_the_prompt_prefix_is_stable()
 {
    let dir = TempDir::new().unwrap();
    std::fs::write(
        dir.path().join("big.txt"),
        format!("{}\n", "x".repeat(100)).repeat(2_000),
    )
    .unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let provider = Reader {
        rounds: AtomicUsize::new(0),
        asked: Mutex::new(Vec::new()),
    };
    let asked = {
        let mut runner = Runner::new(Queue::new(), provider, store, "mock")
            .with_settings(Settings::new("mock"))
            .with_tools(dir.path(), Policy::WorkspaceWrite);
        let (id, _) = runner.queue.append("read big.txt repeatedly");
        runner.run().await.unwrap();
        assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
        std::mem::take(&mut *runner.provider().asked.lock().unwrap())
    };
    assert!(asked.len() >= 4);
    let bounded = asked[1]
        .messages
        .iter()
        .find(|m| m.content.starts_with("     1\t"))
        .expect("the read result was not on the wire");
    assert!(
        bounded.content.contains("more lines"),
        "the read did not page itself before the wire bound"
    );
    assert!(
        bounded.content.chars().count() < 8_000,
        "the read result escaped its own answer budget: {} chars",
        bounded.content.chars().count()
    );
    let system = asked[0].messages[0].content.clone();
    let task = asked[0].messages[1].content.clone();
    for (round, request) in asked.iter().enumerate() {
        assert_eq!(
            request.messages[0].content, system,
            "round {round} moved the prompt"
        );
        assert_eq!(
            request.messages[1].content, task,
            "round {round} moved the task"
        );
    }
}
