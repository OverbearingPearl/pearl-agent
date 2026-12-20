//! Stories for the log as a request: what a log puts back on the wire.
//! A resumed log is the same conversation, so the messages it replays have to
//! be the messages the model saw. A tool result with no call id is not a
//! message the model can answer, and an endpoint says so out loud: DeepSeek
//! answered a replayed request with `messages[84]: missing field
//! 'tool_call_id'`.

use std::sync::Mutex;

use pearl_core::Queue;
use pearl_log::{Role, Store};
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::Runner;
use rstest::rstest;
use tempfile::TempDir;

/// A provider that asks for one tool call and then answers, and keeps every
/// request it was handed so a story can read what went on the wire.
struct Recorder {
    seen: Mutex<Vec<CompletionRequest>>,
    calls: Mutex<usize>,
}

impl Recorder {
    fn new() -> Self {
        Self {
            seen: Mutex::new(Vec::new()),
            calls: Mutex::new(0),
        }
    }
}

impl Provider for Recorder {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.seen.lock().unwrap().push(request);
        let mut calls = self.calls.lock().unwrap();
        let round = *calls;
        *calls += 1;
        // The first round of a task asks for the file; every later one answers,
        // so a second queued task replays the first one's tool call.
        if round.is_multiple_of(4) {
            return Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: format!("call_{round}"),
                    kind: "function".into(),
                    function: Function {
                        name: "read".into(),
                        arguments: r#"{"path":"notes.txt"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion {
            content: "done".into(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![],
            usage: Default::default(),
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_called_a_tool_when_the_next_round_is_asked_then_the_tool_turn_carries_the_id_it_answers()
 {
    // The conversation a round is asked in is the log, replayed: a tool result
    // is a message answering a call by id, and a request whose tool turn names
    // no call, or a call no id, is one an endpoint refuses -- so the round
    // after the tool reads both halves of the pair. These are the row's own
    // rounds; a settled row is read through the line it left, see the
    // `given_a_settled_row_...` story in `round-tests.rs`.
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("notes.txt"), "the notes").unwrap();
    let provider = Recorder::new();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(Queue::new(), provider, store, "mock")
        .with_tools(dir.path(), pearl_runner::Policy::WorkspaceWrite);

    runner.queue.append("read the notes");
    runner.run().await.unwrap();

    let seen = runner.provider().seen.lock().unwrap().clone();
    let after = seen.last().expect("the round after the tool").clone();
    let asked = after
        .messages
        .iter()
        .find(|m| m.role == pearl_provider::Role::Assistant && !m.tool_calls.is_empty())
        .expect("the assistant message that asked for the file is replayed");
    let answered = after
        .messages
        .iter()
        .find(|m| m.role == pearl_provider::Role::Tool)
        .expect("the tool's output is replayed");
    assert_eq!(
        answered.tool_call_id.as_deref(),
        Some(asked.tool_calls[0].id.as_str())
    );
    assert_eq!(asked.tool_calls[0].function.name, "read");
    // The tool turn carries the call id the endpoint answers.
    assert!(after.messages.iter().any(|m| {
        m.role == pearl_provider::Role::Tool && m.tool_call_id.as_deref() == Some("call_0")
    }));
    assert!(
        after
            .messages
            .iter()
            .any(|m| { m.role == pearl_provider::Role::Assistant && !m.tool_calls.is_empty() })
    );
}

#[rstest]
#[tokio::test]
async fn given_a_log_written_before_calls_were_recorded_when_it_is_replayed_then_no_tool_turn_goes_out_bare()
 {
    let dir = TempDir::new().unwrap();
    {
        let mut store = Store::open(dir.path().join("log.jsonl")).unwrap();
        // The shape every log written before this fix has: an announcement
        // with no calls behind it, and a tool result with no id to answer.
        store
            .append(Role::Assistant, "[calling 1 tool(s)]")
            .unwrap();
        store.append(Role::Tool, "the notes").unwrap();
    }

    let runner = Runner::new(
        Queue::new(),
        Recorder::new(),
        Store::open(dir.path().join("log.jsonl")).unwrap(),
        "mock",
    );
    let replayed = pearl_runner::replay(&runner.log().read().unwrap());
    assert!(
        replayed
            .iter()
            .all(|m| m.role != pearl_provider::Role::Tool),
        "a tool message with no id cannot be answered, so it is not sent"
    );
    assert!(
        replayed
            .iter()
            .any(|m| m.content.contains("[calling 1 tool(s)]"))
    );
}
