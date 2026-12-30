//! Stories for the thinking a round streams: the deltas name the round on the
//! screen by their first line, while the whole trail stays in the log and out
//! of every later request.

use pearl_core::{NodeState, Queue};
use pearl_gwt::gwt;
use pearl_log::{Role as EntryRole, Store};
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError};
use pearl_runner::Runner;
use std::sync::Mutex;
use tempfile::TempDir;

/// Streams two thinking deltas, then a tool call with no whole `reasoning`,
/// then an answer: the title can only have come from the deltas.
struct StreamsThinking {
    asked: Mutex<Vec<CompletionRequest>>,
    calls: Mutex<usize>,
}

impl Provider for StreamsThinking {
    async fn stream(
        &self,
        request: CompletionRequest,
        on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let mut calls = self.calls.lock().unwrap();
        let round = *calls;
        *calls += 1;
        if round == 0 {
            on_delta(pearl_provider::Delta::Reasoning(String::from(
                "**Clarifying the   task**\n\nand the second line of the trail",
            )));
            on_delta(pearl_provider::Delta::Reasoning(String::from(
                " still thinking",
            )));
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: String::from("mock"),
                tool_calls: vec![pearl_provider::ToolCall {
                    id: String::from("c0"),
                    kind: String::from("function"),
                    function: pearl_provider::Function {
                        name: String::from("search"),
                        arguments: r#"{"pattern":"nothing-here"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

gwt! {
    #[tokio::test]
    async
    given "a round that streams its thinking in two deltas"
    when "the row runs to its answer"
    then "the node carries the first line pressed to one line and the next request carries no thinking" {
        let dir = TempDir::new().unwrap();
        let store = Store::open(dir.path().join("thinking.jsonl")).unwrap();
        let provider = StreamsThinking {
            asked: Mutex::new(Vec::new()),
            calls: Mutex::new(0),
        };
        let mut runner = Runner::new(Queue::new(), provider, store, "mock")
            .with_tools(dir.path(), pearl_runner::Policy::WorkspaceWrite);
        let (id, _) = runner.queue.append("look at the task");

        runner.run().await.unwrap();

        let row = runner.queue.get(id).unwrap();
        assert_eq!(row.state, NodeState::Done);
        let title = row
            .reasoning
            .as_deref()
            .expect("the streamed thinking named no line on the node");
        assert_eq!(
            title.lines().count(),
            1,
            "the node's title broke across lines: {title:?}"
        );
        assert!(
            title.starts_with("Clarifying the task"),
            "the first line's words were lost: {title:?}"
        );
        assert!(
            !title.contains("  "),
            "the whitespace run survived the press: {title:?}"
        );
        assert!(
            !title.contains('*'),
            "the summary title marks reached the screen: {title:?}"
        );
        let entries = runner.log().read().unwrap();
        let kept: Vec<&String> = entries
            .iter()
            .filter(|entry| entry.role == EntryRole::Reasoning)
            .map(|entry| &entry.content)
            .collect();
        assert_eq!(kept.len(), 1, "the log kept no thinking: {kept:?}");
        assert!(
            kept[0].contains("the second line of the trail")
                && kept[0].contains("still thinking"),
            "the log lost part of the trail: {:?}",
            kept[0]
        );
        let asked = runner.provider().asked.lock().unwrap();
        for request in asked.iter() {
            for message in &request.messages {
                assert!(
                    !message.content.contains("Clarifying the task"),
                    "the thinking was replayed into a request: {}",
                    message.content
                );
            }
        }
    }
}

/// A provider that returns a whole `reasoning` beside a tool call, then an
/// answer. The reasoning is for the log and the human; it must not ride the
/// next request back to the endpoint.
struct WholeReasoningThenFinal {
    asked: Mutex<Vec<CompletionRequest>>,
    calls: std::sync::atomic::AtomicUsize,
}

impl Provider for WholeReasoningThenFinal {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let round = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if round == 0 {
            return Ok(Completion {
                content: String::new(),
                reasoning: Some(String::from("SECRET WHOLE THOUGHT")),
                model: String::from("mock"),
                tool_calls: vec![pearl_provider::ToolCall {
                    id: String::from("c0"),
                    kind: String::from("function"),
                    function: pearl_provider::Function {
                        name: String::from("bash"),
                        arguments: r#"{"command":"true"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

gwt! {
    #[tokio::test]
    async
    given "a tool-call round that returns whole reasoning"
    when "the next round is asked"
    then "the reasoning stays in the log and not on the wire" {
        let dir = TempDir::new().unwrap();
        let store = Store::open(dir.path().join("reasoning.jsonl")).unwrap();
        let provider = WholeReasoningThenFinal {
            asked: Mutex::new(Vec::new()),
            calls: std::sync::atomic::AtomicUsize::new(0),
        };
        let mut runner = Runner::new(Queue::new(), provider, store, "mock")
            .with_tools(dir.path(), pearl_runner::Policy::WorkspaceWrite);
        let (id, _) = runner.queue.append("run a tool");
        runner.run().await.unwrap();

        let row = runner.queue.get(id).unwrap();
        assert_eq!(row.state, NodeState::Done);
        let entries = runner.log().read().unwrap();
        assert!(
            entries
                .iter()
                .any(|entry| entry.role == EntryRole::Reasoning
                    && entry.content.contains("SECRET WHOLE THOUGHT")),
            "the whole reasoning was not kept in the log"
        );
        let asked = runner.provider().asked.lock().unwrap();
        assert!(asked.len() >= 2);
        for request in asked.iter() {
            for message in &request.messages {
                assert!(
                    !message
                        .reasoning_content
                        .as_deref()
                        .is_some_and(|thought| thought.contains("SECRET WHOLE THOUGHT")),
                    "the whole reasoning was replayed on the wire: {message:?}"
                );
            }
        }
    }
}
