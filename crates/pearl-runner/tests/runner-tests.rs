//! Stories for the loop: a task across the wire, steering at the boundary.

use pearl_core::{NodeState, Queue};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError, RefusalKind, Role};
use pearl_runner::Runner;
use rstest::rstest;
use tempfile::TempDir;

/// A provider that answers with a fixed string, no network.
struct FixedProvider(&'static str);

impl Provider for FixedProvider {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        Ok(Completion {
            content: self.0.to_string(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![],
            usage: Default::default(),
        })
    }
}

fn runner(dir: &TempDir, answer: &'static str) -> Runner<FixedProvider> {
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    Runner::new(Queue::new(), FixedProvider(answer), store, "mock")
}

#[rstest]
#[tokio::test]
async fn given_a_queued_task_when_run_then_it_completes_and_persists() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, "the answer");
    let (id, _) = a.queue.append("do the thing");
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
    assert_eq!(
        a.queue.get(id).unwrap().result.as_deref(),
        Some("the answer")
    );
    let entries = a.log().read().unwrap();
    assert!(entries.len() >= 2);
}

#[rstest]
#[tokio::test]
async fn given_an_empty_queue_when_step_then_nothing_runs() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, "x");
    assert!(a.step().await.unwrap().is_none());
}

#[rstest]
#[tokio::test]
async fn given_steering_before_a_round_when_run_then_it_reaches_the_log() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, "done");
    let (id, _) = a.queue.append("task");
    a.queue.steer(id, "also consider X").unwrap();
    a.run().await.unwrap();
    let entries = a.log().read().unwrap();
    assert!(entries.iter().any(|e| e.content == "also consider X"));
    assert!(a.queue.get(id).unwrap().steering.is_empty());
}

#[rstest]
#[tokio::test]
async fn given_two_tasks_when_run_then_both_complete_in_order() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, "ok");
    let (first, _) = a.queue.append("first");
    let (second, _) = a.queue.append("second");
    let count = a.run().await.unwrap();
    assert_eq!(a.queue.get(first).unwrap().state, NodeState::Done);
    assert_eq!(a.queue.get(second).unwrap().state, NodeState::Done);
    assert_eq!(count, 2);
}

use pearl_provider::{Function, ToolCall};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A provider that asks for two reads in one round, then answers finally.
struct TwoReadsThenFinal {
    calls: AtomicUsize,
}

impl Provider for TwoReadsThenFinal {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let tool_calls = if n == 0 {
            vec![
                ToolCall {
                    id: "call_1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "read".into(),
                        arguments: r#"{"path":"a.txt"}"#.into(),
                    },
                },
                ToolCall {
                    id: "call_2".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "read".into(),
                        arguments: r#"{"path":"b.txt"}"#.into(),
                    },
                },
            ]
        } else {
            vec![]
        };
        Ok(Completion {
            content: if n == 0 {
                String::from("pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```")
            } else {
                "finished".into()
            },
            reasoning: None,
            model: "mock".into(),
            tool_calls,
            usage: Default::default(),
        })
    }
}

/// A provider that asks for one tool call, then answers finally. It records
/// how many times it was asked, so the story can prove the loop ran twice.
struct ToolThenFinal {
    calls: AtomicUsize,
    tool: &'static str,
    args: &'static str,
}

impl Provider for ToolThenFinal {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "call_1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: self.tool.into(),
                        arguments: self.args.into(),
                    },
                }],
                usage: Default::default(),
            })
        } else {
            Ok(Completion {
                content: "finished".into(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![],
                usage: Default::default(),
            })
        }
    }
}

/// A first round that asks for two tools at once, then an answer.
struct TwoThenFinal {
    calls: AtomicUsize,
}

impl Provider for TwoThenFinal {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let tool_calls = if n == 0 {
            vec![
                ToolCall {
                    id: "call_1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "read".into(),
                        arguments: r#"{"path":"a.txt"}"#.into(),
                    },
                },
                ToolCall {
                    id: "call_2".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "bash".into(),
                        arguments: r#"{"command":"echo hi"}"#.into(),
                    },
                },
            ]
        } else {
            vec![]
        };
        Ok(Completion {
            content: if n == 0 {
                String::from("pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```")
            } else {
                "finished".into()
            },
            reasoning: None,
            model: "mock".into(),
            tool_calls,
            usage: Default::default(),
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_a_tool_request_when_run_then_the_tool_runs_and_the_loop_finishes() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let provider = ToolThenFinal {
        calls: AtomicUsize::new(0),
        tool: "write",
        args: r#"{"path":"a.txt","content":"hello"}"#,
    };
    let mut a = Runner::new(Queue::new(), provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    let (id, _) = a.queue.append("make a file");
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "hello"
    );
    let entries = a.log().read().unwrap();
    assert!(entries.iter().any(|e| e.content == "wrote a.txt"));
    assert!(entries.iter().any(|e| e.content == "finished"));
    let bills = &a.queue.get(id).unwrap().bills;
    assert_eq!(
        bills.len(),
        2,
        "the loop took two rounds, not {}",
        bills.len()
    );
    assert_eq!(
        bills[0].note, "write a.txt",
        "the tool round did not name its work"
    );
    assert_eq!(
        bills.last().unwrap().note,
        "answer finished",
        "the last round did not say what it answered"
    );
}

#[tokio::test]
async fn given_a_turn_with_two_calls_when_it_is_costed_then_the_note_says_what_each_one_asked_for()
{
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let provider = TwoThenFinal {
        calls: AtomicUsize::new(0),
    };
    let mut a = Runner::new(Queue::new(), provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    let (id, _) = a.queue.append("read it and say so");
    a.run().await.unwrap();
    let bill = &a.queue.get(id).unwrap().bills[0];
    let note = bill.note.clone();
    assert!(
        note.contains("read a.txt"),
        "the read call lost its path: {note}"
    );
    assert!(
        note.contains("Ran 1 shell command"),
        "the shell call was not counted as a command: {note}"
    );
    assert!(
        note.ends_with("Ran 1 shell command"),
        "the counted command did not close the note: {note}"
    );
    assert!(
        bill.turns[1].call.contains("bash echo hi"),
        "the shell call lost its command: {:?}",
        bill.turns[1].call
    );
}

#[tokio::test]
async fn given_a_command_longer_than_a_glance_when_it_is_billed_then_the_call_keeps_the_whole_of_it()
 {
    let dir = TempDir::new().unwrap();
    const SAID: &str = "echo alpha bravo charlie delta echo foxtrot golf hotel india juliet";
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let provider = ToolThenFinal {
        calls: AtomicUsize::new(0),
        tool: "bash",
        args: r#"{"command":"echo alpha bravo charlie delta echo foxtrot golf hotel india juliet"}"#,
    };
    let mut a = Runner::new(Queue::new(), provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    let (id, _) = a.queue.append("say the words");
    a.run().await.unwrap();
    let bill = &a.queue.get(id).unwrap().bills[0];
    assert_eq!(
        bill.note, "Ran 1 shell command",
        "the round's line spelled out the command instead of counting it: {SAID}"
    );
    assert_eq!(
        bill.turns[0].call,
        format!("bash {SAID}"),
        "the round's call lost the command it ran"
    );
}

/// A command the platform's own shell cannot read. `)` is nothing to `cmd`,
/// and a bare `if` is nothing to `sh`: the story is about the complaint, so it
/// asks each shell for one in its own language.
fn unreadable() -> &'static str {
    #[cfg(windows)]
    return r#"{"command":"if"}"#;
    #[allow(unreachable_code)]
    r#"{"command":"echo )"}"#
}

#[tokio::test]
async fn given_a_command_the_shell_cannot_read_when_it_runs_then_its_complaint_is_the_report() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let provider = ToolThenFinal {
        calls: AtomicUsize::new(0),
        tool: "bash",
        args: unreadable(),
    };
    let mut a = Runner::new(Queue::new(), provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    a.queue.append("break a command");
    a.run().await.unwrap();
    let entries = a.log().read().unwrap();
    assert!(
        entries
            .iter()
            .any(|e| e.content.to_lowercase().contains("syntax")),
        "the shell's complaint never reached the report: {:?}",
        entries
            .iter()
            .map(|e| e.content.clone())
            .collect::<Vec<_>>()
    );
}

#[rstest]
#[tokio::test]
async fn given_a_file_edit_when_the_row_answers_then_the_edit_lands() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "original").unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let provider = ToolThenFinal {
        calls: AtomicUsize::new(0),
        tool: "edit",
        args: r#"{"path":"a.txt","anchor":"original","replacement":"changed"}"#,
    };
    let mut a = Runner::new(Queue::new(), provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    a.queue.append("edit the file");
    a.run().await.unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "changed"
    );
}

#[rstest]
#[tokio::test]
async fn given_two_changes_to_one_file_when_edited_in_one_call_then_both_land_in_that_round() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "fee fie foe fum").unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let provider = ToolThenFinal {
        calls: AtomicUsize::new(0),
        tool: "edit",
        args: r#"{"path":"a.txt","edits":[{"anchor":"fee","replacement":"FEA"},{"anchor":"fum","replacement":"FUM"}]}"#,
    };
    let mut a = Runner::new(Queue::new(), provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    a.queue.append("edit the file twice at once");
    a.run().await.unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "FEA fie foe FUM"
    );
}

use pearl_core::NodeId;
use std::sync::Mutex;

/// A provider that corrects the task while a round is being answered, which is
/// the moment the human is really in: `s` on a row that is running. The words
/// have nowhere to go mid-token, so the next boundary is the only place they
/// can be read -- and the story says they are read there, not left for a resume
/// that most tasks never get.
struct CorrectedWhileAsking {
    calls: AtomicUsize,
    queue: Queue,
    id: NodeId,
    seen: Mutex<Vec<String>>,
}

impl Provider for CorrectedWhileAsking {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            self.queue.steer(self.id, "use serde instead").unwrap();
            Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "call_1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "write".into(),
                        arguments: r#"{"path":"a.txt","content":"hello"}"#.into(),
                    },
                }],
                usage: Default::default(),
            })
        } else {
            *self.seen.lock().unwrap() =
                request.messages.iter().map(|m| m.content.clone()).collect();
            Ok(Completion {
                content: "finished".into(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![],
                usage: Default::default(),
            })
        }
    }
}

#[tokio::test]
async fn given_a_correction_while_a_round_runs_when_the_next_round_asks_then_the_wire_carries_it() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let queue = Queue::new();
    let (id, _) = queue.append("parse the config");
    let provider = CorrectedWhileAsking {
        calls: AtomicUsize::new(0),
        queue: queue.clone(),
        id,
        seen: Mutex::new(Vec::new()),
    };
    let mut a = Runner::new(queue, provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    a.run().await.unwrap();

    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
    let seen = a.provider().seen.lock().unwrap().clone();
    assert!(
        seen.iter().any(|m| m == "use serde instead"),
        "the correction never reached the next request: {seen:?}"
    );
    assert!(a.queue.get(id).unwrap().steering.is_empty());
    let entries = a.log().read().unwrap();
    assert_eq!(
        entries
            .iter()
            .filter(|e| e.content == "use serde instead")
            .count(),
        1
    );
}

/// A provider that prices the row, asks the human one question, then answers.
/// The price belongs to the first message with the call: without it the runner
/// asks for one before running the `ask`, and the human is never asked at all.
/// The round after the question is where the answer has to be, because that is
/// what the tool result told the model to expect.
struct AsksFirst {
    calls: AtomicUsize,
    seen: Mutex<Vec<String>>,
}

impl Provider for AsksFirst {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            Ok(Completion {
                content: String::from(
                    "I will ask which serialiser.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "call_1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "ask".into(),
                        arguments: r#"{"question":"which serialiser?"}"#.into(),
                    },
                }],
                usage: Default::default(),
            })
        } else {
            *self.seen.lock().unwrap() =
                request.messages.iter().map(|m| m.content.clone()).collect();
            Ok(Completion {
                content: "finished".into(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![],
                usage: Default::default(),
            })
        }
    }
}

#[tokio::test]
async fn given_a_question_when_the_human_answers_then_that_answer_is_the_message_they_were_promised()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let queue = Queue::new();
    let (id, _) = queue.append("pick a serialiser");
    let theirs = queue.clone();
    let mut a = Runner::new(
        queue,
        AsksFirst {
            calls: AtomicUsize::new(0),
            seen: Mutex::new(Vec::new()),
        },
        store,
        "mock",
    )
    .with_settings({
        let settings = pearl_settings::Settings::new("mock");
        settings.set_flow(pearl_settings::Flow::Cautious);
        settings
    });
    let answering = async move {
        loop {
            if theirs.get(id).map(|n| n.state) == Some(NodeState::AwaitingInput) {
                theirs.answer(id, "use serde").unwrap();
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    let (ran, ()) = tokio::join!(a.run(), answering);
    ran.unwrap();

    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
    let seen = a.provider().seen.lock().unwrap().clone();
    assert!(
        seen.iter().any(|m| m.starts_with("use serde")),
        "the answer the model was promised never arrived: {seen:?}"
    );
}

/// A provider that reads a long file in the first row, then answers, then
/// answers the second row -- recording what each request was handed.
///
/// The cost being pinned is not one row's: it is that a row's rounds stay in
/// the window and are billed again by every request of every row after it. So
/// the story reads the second row's request, which is the only place the first
/// row's working would show up as money.
struct ReadsThenAnswers {
    calls: AtomicUsize,
    seen: Mutex<Vec<String>>,
}

impl Provider for ReadsThenAnswers {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        *self.seen.lock().unwrap() = request.messages.iter().map(|m| m.content.clone()).collect();
        Ok(match n {
            0 => Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "call_1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "read".into(),
                        arguments: r#"{"path":"long.txt"}"#.into(),
                    },
                }],
                usage: Default::default(),
            },
            1 => Completion {
                content: "the file is long".into(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![],
                usage: Default::default(),
            },
            _ => Completion {
                content: "noted".into(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![],
                usage: Default::default(),
            },
        })
    }
}

#[tokio::test]
async fn given_a_row_that_read_a_long_file_when_the_next_row_asks_then_its_rounds_are_one_line() {
    let dir = TempDir::new().unwrap();
    let lines: Vec<String> = (0..10).map(|_| "WORKING".repeat(200)).collect();
    std::fs::write(dir.path().join("long.txt"), lines.join("\n")).unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let queue = Queue::new();
    queue.append("read the file");
    queue.append("say what you found");
    let mut a = Runner::new(
        queue,
        ReadsThenAnswers {
            calls: AtomicUsize::new(0),
            seen: Mutex::new(Vec::new()),
        },
        store,
        "mock",
    )
    .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    a.run().await.unwrap();

    let seen = a.provider().seen.lock().unwrap().clone();
    assert!(
        seen.iter().any(|m| m == "say what you found"),
        "the second request is not the second row's: {seen:?}"
    );
    assert!(
        seen.iter().any(|m| m == "the file is long"),
        "the answer of the row before was dropped, not counted: {seen:?}"
    );
    let handover = seen
        .iter()
        .find(|m| m.starts_with("handed on: read the file"))
        .unwrap_or_else(|| panic!("the first row's working is still on the wire: {seen:?}"));
    assert!(
        handover.contains("established: the file is long"),
        "the next row cannot read what the first row established: {handover}"
    );
    assert!(
        !seen.iter().any(|m| m.contains("WORKINGWORKING")),
        "the first row's output came back on the next row's request"
    );
    let entries = a.log().read().unwrap();
    assert!(
        entries.iter().any(|e| e.content.contains("WORKINGWORKING")),
        "the fold reached the log, where it must not"
    );
}

/// Every call an assistant message asks for has to be answered by a tool
/// message before the conversation goes on.
///
/// An endpoint refuses a request whose `tool_calls` have no `tool_call_id`
/// after them, and the row that comes next is the one that pays for the row
/// that was stopped: the stop is a line in this row's record, and the record
/// is what the next row reads.
fn unanswered_calls(messages: &[pearl_provider::ChatMessage]) -> Vec<String> {
    use pearl_provider::Role;
    let mut owed: Vec<String> = Vec::new();
    let mut left = Vec::new();
    for message in messages {
        if !owed.is_empty() && message.role != Role::Tool {
            left.append(&mut owed);
        }
        if let Some(id) = &message.tool_call_id {
            owed.retain(|o| o != id);
        }
        for call in &message.tool_calls {
            owed.push(call.id.clone());
        }
    }
    left.append(&mut owed);
    left
}

/// The mirror of the same rule: a result that answers a call the conversation
/// no longer carries is a message with nobody to answer.
fn unasked_results(messages: &[pearl_provider::ChatMessage]) -> Vec<String> {
    let asked: std::collections::HashSet<&str> = messages
        .iter()
        .flat_map(|m| m.tool_calls.iter())
        .map(|call| call.id.as_str())
        .collect();
    messages
        .iter()
        .filter_map(|m| m.tool_call_id.as_deref())
        .filter(|id| !asked.contains(id))
        .map(str::to_string)
        .collect()
}

/// A provider that reads, then cancels the row it is serving, then answers the
/// next row -- which is the case where a row settles without a round ending it.
struct CancelledWhileReading {
    queue: Queue,
    id: std::sync::Mutex<Option<NodeId>>,
    calls: AtomicUsize,
    seen: Mutex<Vec<String>>,
    wire: Mutex<Vec<pearl_provider::ChatMessage>>,
}

impl Provider for CancelledWhileReading {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        *self.seen.lock().unwrap() = request.messages.iter().map(|m| m.content.clone()).collect();
        *self.wire.lock().unwrap() = request.messages.clone();
        if n == 1 {
            self.queue.cancel(self.id.lock().unwrap().unwrap()).unwrap();
        }
        Ok(match n {
            0 => Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "call_1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "read".into(),
                        arguments: r#"{"path":"long.txt"}"#.into(),
                    },
                }],
                usage: Default::default(),
            },
            1 => Completion {
                content: "I was stopped".into(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![],
                usage: Default::default(),
            },
            _ => Completion {
                content: "noted".into(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![],
                usage: Default::default(),
            },
        })
    }
}

#[tokio::test]
async fn given_a_row_the_human_cancelled_when_the_next_row_asks_then_it_is_a_line_too() {
    let dir = TempDir::new().unwrap();
    let lines: Vec<String> = (0..10).map(|_| "WORKING".repeat(200)).collect();
    std::fs::write(dir.path().join("long.txt"), lines.join("\n")).unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let queue = Queue::new();
    let (id, _) = queue.append("read the file");
    queue.append("say what you found");
    let mut a = Runner::new(
        queue.clone(),
        CancelledWhileReading {
            queue,
            id: std::sync::Mutex::new(Some(id)),
            calls: AtomicUsize::new(0),
            seen: Mutex::new(Vec::new()),
            wire: Mutex::new(Vec::new()),
        },
        store,
        "mock",
    )
    .with_tools(dir.path(), pearl_sandbox::Policy::ReadOnly);
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Cancelled);

    let wire = a.provider().wire.lock().unwrap().clone();
    assert!(
        unanswered_calls(&wire).is_empty() && unasked_results(&wire).is_empty(),
        "the next row's request is not a conversation: calls without answers {:?}, answers without calls {:?}",
        unanswered_calls(&wire),
        unasked_results(&wire)
    );
    let seen = a.provider().seen.lock().unwrap().clone();
    assert!(
        seen.iter()
            .any(|m| m.starts_with("handed on: read the file")
                && m.contains("stopped: the human stopped it")),
        "a cancelled row's rounds are still on the next row's request: {seen:?}"
    );
    assert!(
        !seen.iter().any(|m| m.contains("WORKINGWORKING")),
        "the cancelled row's output came back on the next row's request"
    );
}

/// An endpoint with a window it never states: it refuses anything over `limit`
/// characters of conversation, and answers everything else.
/// A provider that reads, then cancels the row once the reading has come back.
///
/// The row's last round is a call the tools answered, so the line that stands
/// in for it has to carry both halves: an assistant message with a call and no
/// answer after it is a request the endpoint refuses, and the row after this
/// one is who sends it.
struct CancelledAfterTheRead {
    queue: Queue,
    id: std::sync::Mutex<Option<NodeId>>,
    calls: AtomicUsize,
    wire: Mutex<Vec<pearl_provider::ChatMessage>>,
}

impl Provider for CancelledAfterTheRead {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        *self.wire.lock().unwrap() = request.messages.clone();
        Ok(match n {
            0 => Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "call_1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "read".into(),
                        arguments: r#"{"path":"long.txt"}"#.into(),
                    },
                }],
                usage: Default::default(),
            },
            _ => {
                if n == 1 {
                    self.queue.cancel(self.id.lock().unwrap().unwrap()).unwrap();
                }
                Completion {
                    content: "I was stopped".into(),
                    reasoning: None,
                    model: "mock".into(),
                    tool_calls: vec![],
                    usage: Default::default(),
                }
            }
        })
    }
}

#[tokio::test]
async fn given_a_row_cancelled_after_its_read_when_the_next_row_asks_then_the_call_is_answered_or_gone()
 {
    let dir = TempDir::new().unwrap();
    let lines: Vec<String> = (0..10).map(|_| "WORKING".repeat(200)).collect();
    std::fs::write(dir.path().join("long.txt"), lines.join("\n")).unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let queue = Queue::new();
    let (id, _) = queue.append("read the file");
    queue.append("say what you found");
    let mut a = Runner::new(
        queue.clone(),
        CancelledAfterTheRead {
            queue,
            id: std::sync::Mutex::new(Some(id)),
            calls: AtomicUsize::new(0),
            wire: Mutex::new(Vec::new()),
        },
        store,
        "mock",
    )
    .with_tools(dir.path(), pearl_sandbox::Policy::ReadOnly);
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Cancelled);

    let wire = a.provider().wire.lock().unwrap().clone();
    assert!(
        unanswered_calls(&wire).is_empty() && unasked_results(&wire).is_empty(),
        "the next row's request is not a conversation: calls without answers {:?}, answers without calls {:?}",
        unanswered_calls(&wire),
        unasked_results(&wire)
    );
    assert!(
        wire.iter()
            .any(|m| m.content.starts_with("handed on: read the file")),
        "the cancelled row left no line: {:?}",
        wire.iter().map(|m| m.content.clone()).collect::<Vec<_>>()
    );
}

/// An endpoint with a window it never states: it refuses anything over `limit`
/// characters of conversation, and answers everything else.
///
/// The point of it is that the window the human set has nothing to do with the
/// one this will take, which is the ordinary case -- a model says 1M and the
/// bill is refused at 92k.
struct WillNotTakeMore {
    limit: usize,
    calls: AtomicUsize,
    seen: Mutex<Vec<usize>>,
    refused: AtomicUsize,
}

impl Provider for WillNotTakeMore {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if request.messages.first().map(|m| m.role) == Some(Role::System) {
            return Ok(Completion {
                content: "the row read the file and found little".into(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![],
                usage: Default::default(),
            });
        }
        let size: usize = request.messages.iter().map(|m| m.content.len()).sum();
        self.seen.lock().unwrap().push(size);
        if size > self.limit {
            self.refused.fetch_add(1, Ordering::SeqCst);
            return Err(ProviderError::Refused {
                status: 400,
                message: "this model's maximum context length is exceeded".into(),
                kind: RefusalKind::ContextOverflow,
            });
        }
        Ok(if n < 14 {
            Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: format!("call_{n}"),
                    kind: "function".into(),
                    function: Function {
                        name: "read".into(),
                        arguments: format!(r#"{{"path":"log.txt","offset":{},"limit":10}}"#, n + 1),
                    },
                }],
                usage: Default::default(),
            }
        } else {
            Completion {
                content: "the log says little".into(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![],
                usage: Default::default(),
            }
        })
    }
}

#[tokio::test]
async fn given_an_endpoint_that_refuses_for_length_when_the_row_goes_on_then_it_asks_nothing_that_long_again()
 {
    let dir = TempDir::new().unwrap();
    let lines: Vec<String> = (0..20).map(|_| "LOGENTRY".repeat(10)).collect();
    std::fs::write(dir.path().join("log.txt"), lines.join("\n")).unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let queue = Queue::new();
    queue.append("read the log");
    let provider = WillNotTakeMore {
        limit: 12_000,
        calls: AtomicUsize::new(0),
        seen: Mutex::new(Vec::new()),
        refused: AtomicUsize::new(0),
    };
    let mut a = Runner::new(queue, provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::ReadOnly);
    a.run().await.unwrap();

    let seen = a.provider().seen.lock().unwrap().clone();
    let longest = *seen.iter().max().unwrap();
    assert_eq!(
        a.provider().refused.load(Ordering::SeqCst),
        1,
        "the loop paid for the same refusal twice: {seen:?}"
    );
    assert!(
        longest > 6_000,
        "the story never reached the edge, so it proves nothing: {seen:?}"
    );
    assert!(
        a.log()
            .read()
            .unwrap()
            .iter()
            .any(|e| e.content.contains("the log says little"))
    );
}

#[rstest]
#[tokio::test]
async fn given_two_reads_in_one_round_when_it_is_billed_then_the_note_says_they_ran_together() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "a").unwrap();
    std::fs::write(dir.path().join("b.txt"), "b").unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let provider = TwoReadsThenFinal {
        calls: AtomicUsize::new(0),
    };
    let mut a = Runner::new(Queue::new(), provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    let (id, _) = a.queue.append("read both");
    a.run().await.unwrap();
    let note = a.queue.get(id).unwrap().bills[0].note.clone();
    assert!(
        note.contains("(together)"),
        "the bill did not say the reads ran together: {note}"
    );
    assert!(
        note.contains("read a.txt") && note.contains("read b.txt"),
        "the note lost a path: {note}"
    );
}

/// A provider that asks for two different kinds of tool in one round, in an
/// order the loop does not run them in: the workspace tool runs after the
/// surface read. The next request must still answer them in call order.
struct BashAndSurfaceThenFinal {
    calls: AtomicUsize,
    wire: std::sync::Mutex<Vec<pearl_provider::ChatMessage>>,
}

impl Provider for BashAndSurfaceThenFinal {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![
                    ToolCall {
                        id: "call_1".into(),
                        kind: "function".into(),
                        function: Function {
                            name: "bash".into(),
                            arguments: r#"{"command":"echo hi"}"#.into(),
                        },
                    },
                    ToolCall {
                        id: "call_2".into(),
                        kind: "function".into(),
                        function: Function {
                            name: "surface".into(),
                            arguments: r#"{"part":"screen"}"#.into(),
                        },
                    },
                ],
                usage: Default::default(),
            })
        } else {
            *self.wire.lock().unwrap() = request.messages.clone();
            Ok(Completion {
                content: "finished".into(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![],
                usage: Default::default(),
            })
        }
    }
}

#[tokio::test]
async fn given_mixed_tools_in_one_round_when_the_next_request_is_made_then_results_match_call_order()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let queue = Queue::new();
    let (id, _) = queue.append("run the shell and read the screen");
    let surface: pearl_runner::runner::SurfaceRead =
        std::sync::Arc::new(|_part| Ok(String::from("the screen says hello")));
    let mut a = Runner::new(
        queue,
        BashAndSurfaceThenFinal {
            calls: AtomicUsize::new(0),
            wire: std::sync::Mutex::new(Vec::new()),
        },
        store,
        "mock",
    )
    .with_tools(dir.path(), pearl_sandbox::Policy::ReadOnly)
    .with_surface(surface);
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);

    let wire = a.provider().wire.lock().unwrap().clone();
    assert!(
        unanswered_calls(&wire).is_empty() && unasked_results(&wire).is_empty(),
        "the request is not a conversation: calls without answers {:?}, answers without calls {:?}",
        unanswered_calls(&wire),
        unasked_results(&wire)
    );
    let at = wire
        .iter()
        .position(|message| !message.tool_calls.is_empty())
        .expect("the round's assistant call was not sent");
    let call_ids: Vec<&str> = wire[at]
        .tool_calls
        .iter()
        .map(|call| call.id.as_str())
        .collect();
    assert_eq!(call_ids, vec!["call_1", "call_2"]);
    let result_ids: Vec<&str> = wire[at + 1..at + 3]
        .iter()
        .map(|message| message.tool_call_id.as_deref().unwrap_or(""))
        .collect();
    assert_eq!(
        result_ids,
        vec!["call_1", "call_2"],
        "the tool results did not follow the calls in call order"
    );
    assert!(wire[at + 1].content.contains("hi"));
    assert!(wire[at + 2].content.contains("hello"));
}

/// A round that asks for two failing tools -- a missing read and a non-zero
/// shell -- then answers finally.
struct TwoFailuresThenFinal {
    calls: AtomicUsize,
}

impl Provider for TwoFailuresThenFinal {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let tool_calls = if n == 0 {
            vec![
                ToolCall {
                    id: "call_1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "read".into(),
                        arguments: r#"{"path":"missing.txt"}"#.into(),
                    },
                },
                ToolCall {
                    id: "call_2".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "bash".into(),
                        arguments: r#"{"command":"exit 7"}"#.into(),
                    },
                },
            ]
        } else {
            vec![]
        };
        Ok(Completion {
            content: if n == 0 {
                String::from("pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```")
            } else {
                "finished".into()
            },
            reasoning: None,
            model: "mock".into(),
            tool_calls,
            usage: Default::default(),
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_failed_calls_in_a_round_when_run_then_each_lands_in_the_round_failures_log() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let provider = TwoFailuresThenFinal {
        calls: AtomicUsize::new(0),
    };
    let mut a = Runner::new(Queue::new(), provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    let (id, _) = a.queue.append("try two things");
    a.run().await.unwrap();

    let path = dir.path().join("pearl-round-failures.jsonl");
    let text = std::fs::read_to_string(&path).expect("the round failures log was not written");
    let records: Vec<serde_json::Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        records.len(),
        2,
        "both failed calls belong in the log: {text}"
    );
    assert_eq!(records[0]["tool"], "read");
    assert_eq!(records[0]["input"]["path"], "missing.txt");
    assert_eq!(records[0]["row"], id.to_string());
    assert_eq!(records[0]["round"], 1);
    assert!(
        !records[0]["output"].as_str().unwrap().is_empty(),
        "the read failure lost its answer"
    );
    assert_eq!(records[1]["tool"], "bash");
    assert_eq!(records[1]["input"]["command"], "exit 7");
    assert_eq!(records[1]["row"], id.to_string());
    assert_eq!(records[1]["round"], 1);
    assert_eq!(records[1]["output"], "exit 7");
}

#[rstest]
#[tokio::test]
async fn given_no_failed_call_when_run_then_no_round_failures_log_is_written() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, "the answer");
    a.queue.append("do the thing");
    a.run().await.unwrap();
    assert!(
        !dir.path().join("pearl-round-failures.jsonl").exists(),
        "a run with no failed round wrote a failures log"
    );
}

/// A provider that reads once and then answers, reporting the second prompt
/// as smaller than the first with most of it served from cache.
struct CachedThenShrunk {
    calls: AtomicUsize,
}

impl Provider for CachedThenShrunk {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let tool_calls = if n == 0 {
            vec![ToolCall {
                id: "call_1".into(),
                kind: "function".into(),
                function: Function {
                    name: "read".into(),
                    arguments: r#"{"path":"a.txt"}"#.into(),
                },
            }]
        } else {
            vec![]
        };
        let usage = if n == 0 {
            pearl_provider::Usage {
                prompt_tokens: 10_000,
                completion_tokens: 100,
                cached_tokens: 0,
                ..Default::default()
            }
        } else {
            pearl_provider::Usage {
                prompt_tokens: 6_000,
                completion_tokens: 100,
                cached_tokens: 5_000,
                ..Default::default()
            }
        };
        Ok(Completion {
            content: if n == 0 {
                "looking".into()
            } else {
                "finished".into()
            },
            reasoning: None,
            model: "mock".into(),
            tool_calls,
            usage,
        })
    }
}

#[tokio::test]
async fn given_a_cached_prompt_that_shrank_when_billed_then_fresh_is_what_the_cache_did_not_serve()
{
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let provider = CachedThenShrunk {
        calls: AtomicUsize::new(0),
    };
    let settings = pearl_settings::Settings::new("mock");
    settings.apply("window 1000").unwrap();
    let mut a = Runner::new(Queue::new(), provider, store, "mock")
        .with_settings(settings)
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    let (id, _) = a.queue.append("read it and answer");
    a.run().await.unwrap();

    let node = a.queue.get(id).unwrap();
    assert_eq!(node.bills.len(), 2);
    assert_eq!(
        node.bills[0].added,
        Some(10_000),
        "the first prompt was all fresh"
    );
    assert_eq!(
        node.bills[1].added,
        Some(1_000),
        "fresh is the part the cache did not serve, not prompt growth"
    );
    assert!(
        node.bills[1].describe().contains("↑1.0k+5.0k"),
        "the round printed the wrong split: {}",
        node.bills[1].describe()
    );
    let fresh: u32 = node.bills.iter().filter_map(|bill| bill.added).sum();
    assert_eq!(fresh, 11_000);
    assert!(
        node.notices
            .iter()
            .any(|notice| notice.contains("11.0k of it new")),
        "the spend notice counted prompt growth instead of fresh tokens: {:?}",
        node.notices
    );
}

/// A provider that asks for five file reads in one round and then answers.
/// Five outputs cross the four-result keep line, so the next request folds one.
struct FiveReadsThenFinal {
    calls: AtomicUsize,
}

impl Provider for FiveReadsThenFinal {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let tool_calls = if n % 2 == 0 {
            (0..5)
                .map(|i| ToolCall {
                    id: format!("call_{i}"),
                    kind: "function".into(),
                    function: Function {
                        name: "read".into(),
                        arguments: format!(r#"{{"path":"f{i}.txt"}}"#),
                    },
                })
                .collect()
        } else {
            vec![]
        };
        Ok(Completion {
            content: if n % 2 == 0 {
                "reading".into()
            } else {
                "finished".into()
            },
            reasoning: None,
            model: "mock".into(),
            tool_calls,
            usage: Default::default(),
        })
    }
}

#[tokio::test]
async fn given_two_rows_that_each_fold_when_run_then_both_rows_report_their_own_fold() {
    let dir = TempDir::new().unwrap();
    let body = "x".repeat(120);
    for i in 0..5 {
        let text = (0..60)
            .map(|line| format!("{line} {body}"))
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(dir.path().join(format!("f{i}.txt")), text).unwrap();
    }
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let provider = FiveReadsThenFinal {
        calls: AtomicUsize::new(0),
    };
    let settings = pearl_settings::Settings::new("mock");
    settings.apply("window 1000").unwrap();
    let mut a = Runner::new(Queue::new(), provider, store, "mock")
        .with_settings(settings)
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    let (first, _) = a.queue.append("first row");
    let (second, _) = a.queue.append("second row");
    a.run().await.unwrap();

    for id in [first, second] {
        let node = a.queue.get(id).unwrap();
        let folds = node
            .notices
            .iter()
            .filter(|notice| notice.contains("folded 1 older tool outputs"))
            .count();
        assert_eq!(
            folds, 1,
            "a row's fold count leaked into the next row: {:?}",
            node.notices
        );
    }
}
