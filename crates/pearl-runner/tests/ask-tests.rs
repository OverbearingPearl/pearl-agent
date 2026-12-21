//! Stories for a question the runner really waits on.
//!
//! An agent that cannot ask guesses, and guessing is paid for in the human's
//! money and their files.

use std::sync::{Arc, Mutex};

use pearl_core::{NodeId, NodeState, Queue};
use pearl_log::{Role, Store};
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::Runner;
use rstest::rstest;
use tempfile::TempDir;

/// A provider that asks one question through the tool, then answers.
struct Asker {
    calls: Mutex<usize>,
}

impl Provider for Asker {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let mut calls = self.calls.lock().unwrap();
        *calls += 1;
        if *calls == 1 {
            return Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "call_ask".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "ask".into(),
                        arguments: "{\"question\":\"which crate?\"}".into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion {
            content: String::from("the tools one, as you said"),
            reasoning: None,
            model: "mock".into(),
            tool_calls: Vec::new(),
            usage: Default::default(),
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_a_task_that_asks_when_the_human_answers_then_the_runner_carries_on() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let (id, _) = queue.append("which crate should hold this?");
    let runner = Runner::new(
        queue.clone(),
        Asker {
            calls: Mutex::new(0),
        },
        store,
        "mock",
    );
    let mut runner = runner;
    let watching = queue.clone();
    let answered = tokio::spawn(async move {
        // Wait until the row says it is waiting, then answer it like a human.
        for _ in 0..50 {
            if watching.get(id).map(|n| n.state) == Some(NodeState::AwaitingInput) {
                let asked = watching.get(id).unwrap().question.clone();
                assert_eq!(
                    asked.as_deref(),
                    Some("which crate?"),
                    "the question is not on the row"
                );
                watching.answer(id, "the tools one").unwrap();
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the runner never asked");
    });

    let ran = runner.run().await.unwrap();
    answered.await.unwrap();

    assert_eq!(ran, 1, "the runner ran one task");
    assert_eq!(queue.get(id).unwrap().state, NodeState::Done);
    assert_eq!(
        queue.get(id).unwrap().result.as_deref(),
        Some("the tools one, as you said")
    );
}

/// The human is not a machine: they read the question, then answer it. The
/// wait must last as long as the question stands, not as long as one poll.
#[rstest]
#[tokio::test]
async fn given_a_human_who_reads_before_answering_when_they_answer_then_the_round_carries_on() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let (id, _) = queue.append("which crate should hold this?");
    let runner = Runner::new(
        queue.clone(),
        Asker {
            calls: Mutex::new(0),
        },
        store,
        "mock",
    );
    let mut runner = runner;
    let watching = queue.clone();
    let answered = tokio::spawn(async move {
        for _ in 0..200 {
            if watching.get(id).map(|n| n.state) == Some(NodeState::AwaitingInput) {
                // The human takes a second to read what was asked.
                tokio::time::sleep(std::time::Duration::from_millis(900)).await;
                watching.answer(id, "the tools one").unwrap();
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the runner never asked");
    });

    let ran = runner.run().await.unwrap();
    answered.await.unwrap();

    assert_eq!(ran, 1, "the runner ran one task");
    assert_eq!(
        queue.get(id).unwrap().state,
        NodeState::Done,
        "the task was left behind by its own wait"
    );
    assert_eq!(
        queue.get(id).unwrap().result.as_deref(),
        Some("the tools one, as you said")
    );
}

/// A provider that asks once, then remembers every message it was handed.
struct Remembering {
    calls: Mutex<usize>,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Provider for Remembering {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let mut calls = self.calls.lock().unwrap();
        *calls += 1;
        if *calls == 1 {
            return Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "call_ask".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "ask".into(),
                        arguments: "{\"question\":\"which crate?\"}".into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        let mut seen = self.seen.lock().unwrap();
        seen.extend(request.messages.iter().map(|m| m.content.clone()));
        Ok(Completion {
            content: String::from("the tools one, as you said"),
            reasoning: None,
            model: "mock".into(),
            tool_calls: Vec::new(),
            usage: Default::default(),
        })
    }
}

/// Ask, wait, and hand the row to `shape` before answering. What `shape` says
/// on a waiting row must still reach the model that asked.
async fn shaped_while_waiting(
    shape: impl FnOnce(&Queue, NodeId) + Send + 'static,
) -> (Vec<String>, NodeState, Option<String>) {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let (id, _) = queue.append("which crate should hold this?");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut runner = Runner::new(
        queue.clone(),
        Remembering {
            calls: Mutex::new(0),
            seen: seen.clone(),
        },
        store,
        "mock",
    );
    let watching = queue.clone();
    let answered = tokio::spawn(async move {
        for _ in 0..200 {
            if watching.get(id).map(|n| n.state) == Some(NodeState::AwaitingInput) {
                shape(&watching, id);
                // Long enough for the wait's own poll to come round again:
                // a wait that read the change as a cancel has ended by now.
                tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                if watching.get(id).unwrap().state == NodeState::AwaitingInput {
                    watching.answer(id, "the tools one").unwrap();
                }
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the runner never asked");
    });
    runner.run().await.unwrap();
    answered.await.unwrap();
    let node = queue.get(id).unwrap();
    let seen = seen.lock().unwrap().clone();
    (seen, node.state, node.result)
}

#[rstest]
#[tokio::test]
async fn given_a_task_that_waits_when_the_human_rewrites_it_then_the_new_objective_arrives() {
    let (seen, state, result) = shaped_while_waiting(|queue, id| {
        let _ = queue.redirect(id, "collect the parts from the other crate");
    })
    .await;

    assert_eq!(state, NodeState::Done, "the rewrite did not strand the row");
    assert_eq!(result.as_deref(), Some("the tools one, as you said"));
    let objective = seen
        .iter()
        .position(|m| m.contains("New objective: collect the parts from the other crate"));
    let answer = seen.iter().position(|m| m.contains("the tools one"));
    assert!(
        objective.is_some(),
        "the new objective never reached the model"
    );
    assert!(answer.is_some(), "the answer never reached the model");
    assert!(
        objective < answer,
        "the answer was read against the objective it replaced"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_task_that_waits_when_the_human_steers_it_then_the_words_arrive() {
    let (seen, state, _) = shaped_while_waiting(|queue, id| {
        let _ = queue.steer(id, "keep it in pearl-core");
    })
    .await;

    assert_eq!(state, NodeState::Done);
    assert!(
        seen.iter().any(|m| m.contains("keep it in pearl-core")),
        "words given to a waiting row were dropped"
    );
}

/// A provider that asks one question with a numbered list of choices, then
/// answers, and keeps what it was shown.
struct Listed {
    calls: Mutex<usize>,
    asked: Mutex<Vec<CompletionRequest>>,
}

/// The list the human answers by number.
const GLYPHS: &str =
    "which glyph reads as a cursor?\\n\\n1 \u{203a}  2 \u{276f}  3 \u{21a0}  4 \u{21a6}";

impl Provider for Listed {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        // The fold is asked for a page, and a page is not a round.
        let folding = request
            .messages
            .iter()
            .any(|m| m.content.contains("You are folding"));
        self.asked.lock().unwrap().push(request);
        if folding {
            return Ok(Completion::text(
                "SUMMARY: the row read the file and decided things",
                "mock",
            ));
        }
        let mut calls = self.calls.lock().unwrap();
        *calls += 1;
        if *calls == 1 {
            return Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "call_ask".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "ask".into(),
                        arguments: format!("{{\"question\":\"{GLYPHS}\"}}"),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion {
            content: String::from("the second one, as you said"),
            reasoning: None,
            model: "mock".into(),
            tool_calls: Vec::new(),
            usage: Default::default(),
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_answered_a_question_when_its_history_folds_then_the_request_still_names_the_list()
 {
    let dir = TempDir::new().unwrap();
    // A history already over the window, so the round that asked is inside what
    // a fold covers and the answer is nearly all that is left of it.
    let mut store = Store::open(dir.path().join("log.jsonl")).unwrap();
    for i in 0..20 {
        store
            .append(Role::Assistant, format!("round {i}: {}", "x".repeat(400)))
            .unwrap();
    }
    let queue = Queue::new();
    let (id, _) = queue.append("give the topic a glyph that reads as a heading");
    let runner = Runner::new(
        queue.clone(),
        Listed {
            calls: Mutex::new(0),
            asked: Mutex::new(Vec::new()),
        },
        store,
        "mock",
    )
    .with_settings({
        let settings = pearl_settings::Settings::new("mock");
        settings.apply("window 1000").unwrap();
        settings
    });
    let mut runner = runner;
    let watching = queue.clone();
    let answered = tokio::spawn(async move {
        for _ in 0..100 {
            if watching.get(id).map(|n| n.state) == Some(NodeState::AwaitingInput) {
                watching.answer(id, "2").unwrap();
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    });
    runner.run().await.unwrap();
    answered.await.unwrap();

    // The human answered with a number. The list it counts was offered by a
    // round the fold took, so the turn the human answered in has to carry it:
    // otherwise the row reads "2" and re-derives which glyph that was.
    let asked = runner.provider().asked.lock().unwrap();
    let last = asked
        .iter()
        .filter(|r| {
            !r.messages
                .iter()
                .any(|m| m.content.contains("You are folding"))
        })
        .next_back()
        .expect("the run made no request of the task");
    let said = last
        .messages
        .iter()
        .find(|m| m.role == pearl_provider::Role::User && m.content.starts_with('2'))
        .unwrap_or_else(|| panic!("the human's answer is not in the request: {last:?}"));
    assert!(
        said.content.contains('\u{276f}'),
        "the answer came without the list it chose from: {:?}",
        said.content
    );
}
