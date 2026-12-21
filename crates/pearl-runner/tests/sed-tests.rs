//! Stories for the line the loop writes when a row reads a workspace file
//! with `sed -n 'A,Bp'` instead of `read`: the answer is already new bytes at
//! the tail, so a sentence there costs nothing behind it (ADR 58). The log
//! keeps the answer the tool gave it; the sentence is the loop's, and a replay
//! must not inherit it.

use pearl_core::{NodeState, Queue};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

struct Plan {
    asked: Arc<Mutex<Vec<CompletionRequest>>>,
    round: AtomicUsize,
    plan: Vec<Vec<(&'static str, &'static str)>>,
}

impl Plan {
    fn new(plan: Vec<Vec<(&'static str, &'static str)>>) -> Self {
        Self {
            asked: Arc::new(Mutex::new(Vec::new())),
            round: AtomicUsize::new(0),
            plan,
        }
    }
}

impl Provider for Plan {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let n = self.round.fetch_add(1, Ordering::SeqCst);
        let Some(calls) = self.plan.get(n) else {
            return Ok(Completion::text("answered", "mock"));
        };
        let tool_calls = calls
            .iter()
            .enumerate()
            .map(|(i, (name, args))| ToolCall {
                id: format!("c{n}_{i}"),
                kind: "function".into(),
                function: Function {
                    name: (*name).into(),
                    arguments: (*args).into(),
                },
            })
            .collect();
        Ok(Completion {
            content: String::from(
                "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
            ),
            reasoning: None,
            model: "mock".into(),
            tool_calls,
            usage: Default::default(),
        })
    }
}

fn answers(request: &CompletionRequest) -> Vec<String> {
    request
        .messages
        .iter()
        .filter(|m| m.role == pearl_provider::Role::Tool)
        .map(|m| m.content.clone())
        .collect()
}

fn setup(dir: &TempDir, plan: Plan) -> Runner<Plan> {
    std::fs::write(
        dir.path().join("a.txt"),
        (1..=80).map(|n| format!("line {n}\n")).collect::<String>(),
    )
    .unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    Runner::new(Queue::new(), plan, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::Full)
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_piped_a_stream_through_sed_when_the_answer_is_read_then_no_read_is_offered()
 {
    // The loop only speaks about a file it can name. `git diff | sed` reads a
    // stream the read tool cannot reach; telling the model to use read here
    // would be advice it cannot follow.
    let dir = TempDir::new().unwrap();
    let plan = Plan::new(vec![vec![(
        "bash",
        r#"{"command":"git diff | sed -n '1,20p'"}"#,
    )]]);
    let asked = plan.asked.clone();
    let mut a = setup(&dir, plan);
    let (_id, _) = a.queue.append("read the diff");
    a.run().await.unwrap();

    let asked = asked.lock().unwrap();
    let got = answers(&asked[1]).pop().expect("a tool answer");
    assert!(
        !got.contains("[the loop:") || !got.contains("read"),
        "a stream was offered the read tool: {got}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_read_a_range_with_sed_when_the_answer_is_read_then_read_is_offered() {
    let dir = TempDir::new().unwrap();
    let plan = Plan::new(vec![vec![(
        "bash",
        r#"{"command":"sed -n '10,20p' a.txt"}"#,
    )]]);
    let asked = plan.asked.clone();
    let mut a = setup(&dir, plan);
    let (_id, _) = a.queue.append("read part of a.txt");
    a.run().await.unwrap();

    let asked = asked.lock().unwrap();
    let got = answers(&asked[1]).pop().expect("a tool answer");
    assert!(
        got.contains("[the loop: read this with the read tool: offset 10, limit 11"),
        "the sed range did not receive the read hint: {got}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_read_with_sed_when_the_log_is_read_back_then_the_loop_s_words_are_absent()
{
    let dir = TempDir::new().unwrap();
    let plan = Plan::new(vec![vec![(
        "bash",
        r#"{"command":"sed -n '10,20p' a.txt"}"#,
    )]]);
    let mut a = setup(&dir, plan);
    let (id, _) = a.queue.append("read part of a.txt");
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);

    // The log keeps the answer as the tool gave it: a replay rebuilds the
    // conversation without the loop's sentence, and the next round adds its
    // own (ADR 58).
    let log = std::fs::read_to_string(dir.path().join("log.jsonl")).unwrap();
    let tool_lines: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("\"role\":\"tool\""))
        .collect();
    assert!(!tool_lines.is_empty(), "the log has no tool answer");
    for line in &tool_lines {
        assert!(
            !line.contains("[the loop:"),
            "the log inherited the loop's words: {line}"
        );
    }
}
