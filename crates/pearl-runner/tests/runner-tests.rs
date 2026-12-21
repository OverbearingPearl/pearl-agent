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
    // The exchange is on disk: a user message and an assistant message at
    // least.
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
    // Steering is drained, not left pending.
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

// --- M7: the tool-calling loop ---------------------------------------------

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
    // The tool actually wrote the file inside the workspace.
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "hello"
    );
    // The log recorded the tool result and the final answer.
    let entries = a.log().read().unwrap();
    assert!(entries.iter().any(|e| e.content == "wrote a.txt"));
    assert!(entries.iter().any(|e| e.content == "finished"));
    // Each round says what it was doing, so the bill cannot be read as a bare
    // number that no round owns.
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
    let note = a.queue.get(id).unwrap().bills[0].note.clone();
    // Two calls in one round are two facts, and "read, bash" is neither: it
    // says which tools ran without saying what any of them was asked to do.
    assert!(
        note.contains("read a.txt"),
        "the read call lost its path: {note}"
    );
    assert!(
        note.contains("bash echo hi"),
        "the bash call lost its command: {note}"
    );
}

#[tokio::test]
async fn given_a_command_longer_than_a_glance_when_it_is_billed_then_the_line_keeps_the_whole_of_it()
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
    // The bill is fitted to the pane by the surface, which knows its width;
    // the note itself is not cut by the loop, because the loop would have to
    // guess that width and a guess is what dropped the command the round ran.
    assert_eq!(
        a.queue.get(id).unwrap().bills[0].note,
        format!("bash {SAID}"),
        "the round's line lost the command it ran"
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
    // The shell's own complaint about a command it cannot read is a report the
    // model has to see. It used to be printed on the human's screen instead,
    // because the redirect lived inside the command the shell could not parse.
    let entries = a.log().read().unwrap();
    assert!(
        // The words are the shell's own, and each shell spells them its own
        // way: dash says "Syntax error", cmd says the syntax is incorrect.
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
    // One round for both changes: a round per change re-sends the whole
    // conversation to learn what one read of the file already knew.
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

// --- the correction arrives at the boundary, not only at the start ----------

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
    /// What the second round was handed: the record can hold a correction the
    /// wire never carried, and it is the wire the model reads.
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
            // The human, mid-round. Steering a running task is legal, and it
            // used to be a promise kept only if the task were resumed.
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
    // Taken off the row and written down once, so a resumed task reads it from
    // the record instead of being told it twice.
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
    );
    // The human is the only one who can end the wait, and the queue is shared,
    // so the answer lands while the loop is inside it -- exactly as it does
    // from the surface.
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
    // The tool result told the model the answer would be the next message. A
    // model told to look for a message that never comes answers from a guess
    // and never says so.
    // The words are the message's own words; the question they answer rides
    // after them, so "use serde" is where the human put it.
    assert!(
        seen.iter().any(|m| m.starts_with("use serde")),
        "the answer the model was promised never arrived: {seen:?}"
    );
}

// --- a settled row leaves one line, not its rounds ---------------------------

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
    // Ten lines of working, which the read tool shows whole.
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
    // What the next row still needs: the question it was asked, the answer it
    // was given, and the fact that there is a working behind that answer.
    assert!(
        seen.iter().any(|m| m == "say what you found"),
        "the second request is not the second row's: {seen:?}"
    );
    assert!(
        seen.iter().any(|m| m == "the file is long"),
        "the answer of the row before was dropped, not counted: {seen:?}"
    );
    assert!(
        seen.iter()
            .any(|m| m.starts_with("handed on: read the file")),
        "the first row's working is still on the wire: {seen:?}"
    );
    // And what it must not: the twelve thousand characters of the read, billed
    // again for every round of every row that comes after.
    assert!(
        !seen.iter().any(|m| m.contains("WORKINGWORKING")),
        "the first row's output came back on the next row's request"
    );
    // The record keeps every round (ADR 7): the conversation got shorter, the
    // log did not.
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
            // The human takes the row away between the call and the answer.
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
    // A cancelled row has no answer to stand for it, so its working becomes the
    // line -- which says it was stopped, and by whom -- and the output it had
    // already read stops being billed to the row that comes next.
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
                // The read has landed; the human takes the row away here.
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
        // A summarizer opens with the rules; a working request has no system
        // message at all. Only the second kind is refused for length here,
        // because answering the summarizer is how the loop gets out.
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
                        // A different window each round: the same file read
                        // again is answered with a line, and this story is
                        // about a conversation that grows.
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
    // A thousand characters a round: the conversation crosses a small window
    // after a dozen rounds, which is the shape that has something to fold. A
    // window too small to leave three entries behind it is one the fold cannot
    // reach, and a row that asks at that size fails -- which is what the loop
    // did before this, on every row that ever met the edge.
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
    // Twenty rounds of one read each is the survey the loop holds at a
    // dozen; this story is about the length refusal and the fold under it,
    // so the wall is down.
    a.run().await.unwrap();

    let seen = a.provider().seen.lock().unwrap().clone();
    let longest = *seen.iter().max().unwrap();
    // The first refusal is the endpoint teaching the loop where its window is,
    // and it costs one request. What must not happen is the second: the fold
    // point is drawn under the refused size, so the conversation is folded
    // before it is asked again.
    assert_eq!(
        a.provider().refused.load(Ordering::SeqCst),
        1,
        "the loop paid for the same refusal twice: {seen:?}"
    );
    assert!(
        longest > 6_000,
        "the story never reached the edge, so it proves nothing: {seen:?}"
    );
    // And the row still answered, which is the point of folding instead of
    // failing: the prompt was paid for once, and the work came back.
    assert!(
        a.log()
            .read()
            .unwrap()
            .iter()
            .any(|e| e.content.contains("the log says little"))
    );
}

/// A provider that never answers: the endpoint is gone, which is the commonest
/// way a row fails without the model having said anything.
struct Gone;

impl Provider for Gone {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        Err(ProviderError::Transport(String::from("connection refused")))
    }
}

#[tokio::test]
async fn given_a_row_whose_endpoint_was_gone_when_the_next_row_asks_then_the_line_says_it_stopped()
{
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let queue = Queue::new();
    let (id, _) = queue.append("say something");
    queue.append("and now say something else");
    let mut a = Runner::new(queue.clone(), Gone, store, "mock");
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Failed);

    // A row that failed is not a row that said nothing: the next one reads
    // where it stopped and what it had spent, and does not inherit its rounds.
    let line = a
        .queue
        .get(id)
        .unwrap()
        .handover
        .expect("the row left no line");
    assert!(line.starts_with("handed on: say something"), "{line}");
    assert!(line.contains("stopped: provider:"), "{line}");
    assert!(line.contains("connection refused"), "{line}");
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
