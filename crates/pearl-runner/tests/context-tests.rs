//! Stories for the working-context budget and the wire-only fold.

use pearl_context::estimate_text;
use pearl_core::{NodeState, Queue};
use pearl_settings::{Settings};
use pearl_log::{Role as LogRole, Store};
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall, Usage,
};
use pearl_runner::{Policy, Runner};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

struct Reader {
    rounds: AtomicUsize,
    asked: Arc<Mutex<Vec<CompletionRequest>>>,
    fail_times: usize,
}

impl Provider for Reader {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let round = self.rounds.fetch_add(1, Ordering::SeqCst);
        if round < self.fail_times {
            return Err(ProviderError::Transport(String::from("connection reset")));
        }
        if round - self.fail_times >= 20 {
            return Ok(Completion::text("done", "mock"));
        }
        let i = round - self.fail_times;
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: format!("c{i}"),
                kind: "function".into(),
                function: Function {
                    name: "read".into(),
                    arguments: r#"{"path":"big.txt"}"#.into(),
                },
            }],
            usage: Usage::default(),
        })
    }
}

fn runner(
    dir: &TempDir,
    fail_times: usize,
) -> (Runner<Reader>, Arc<Mutex<Vec<CompletionRequest>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let settings = Settings::new("mock");
    settings.apply("budget 2000").unwrap();
    let runner = Runner::new(
        Queue::new(),
        Reader {
            rounds: AtomicUsize::new(0),
            asked: asked.clone(),
            fail_times,
        },
        store,
        "mock",
    )
    .with_settings(settings)
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    (runner, asked)
}

#[tokio::test]
async fn given_many_reads_when_context_crosses_budget_then_old_outputs_fold_on_the_wire_and_the_log_keeps_them()
 {
    let dir = TempDir::new().unwrap();
    let body = "x".repeat(100) + "\n";
    std::fs::write(dir.path().join("big.txt"), body.repeat(6)).unwrap();
    let (mut runner, asked) = runner(&dir, 0);
    let (id, _) = runner.queue.append("read big.txt repeatedly");
    runner.run().await.unwrap();
    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
    let asked = asked.lock().unwrap();
    assert!(asked.len() >= 5);
    let folded = asked
        .iter()
        .any(|r| r.messages.iter().any(|m| m.content.contains("[folded:")));
    assert!(
        folded,
        "no request folded an older tool result under the budget"
    );
    let log = runner.log().read().unwrap();
    let tool_texts: Vec<&str> = log
        .iter()
        .filter(|e| e.role == LogRole::Tool)
        .map(|e| e.content.as_str())
        .collect();
    assert!(
        tool_texts
            .iter()
            .any(|t| !t.contains("[folded:") && t.contains("xxxx")),
        "the log lost the whole tool output"
    );
    let last_prompt = asked
        .last()
        .map(|r| {
            r.messages
                .iter()
                .map(|m| estimate_text(&m.content))
                .sum::<u32>()
        })
        .unwrap_or(0);
    assert!(
        last_prompt < 6_000,
        "context did not stay bounded: {last_prompt}"
    );
}

#[tokio::test]
async fn given_a_transient_transport_error_when_the_endpoint_recovers_then_the_row_settles() {
    let dir = TempDir::new().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let runner = Runner::new(
        Queue::new(),
        Reader {
            rounds: AtomicUsize::new(0),
            asked: asked.clone(),
            fail_times: 2,
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"));
    let mut runner = runner;
    let (id, _) = runner.queue.append("answer after a blip");
    runner.run().await.unwrap();
    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
    assert_eq!(
        asked.lock().unwrap().len(),
        3,
        "two retries should precede the answer"
    );
}

#[test]
fn given_outputs_past_the_keep_window_when_one_more_arrives_then_the_seam_waits_for_a_whole_group()
{
    use pearl_context::fold::{Fold, fold_results};
    let make = |n: usize| -> Vec<String> {
        (0..n)
            .map(|i| format!("output-{i} {}", "x".repeat(400)))
            .collect()
    };
    let fold = Fold::new(8, 8, 32_000);
    let mut first = make(16);
    let folded = fold_results(
        &mut first,
        |m: &String| Some((None, m.as_str())),
        |m: &mut String| m,
        &fold,
    );
    assert_eq!(folded.folded, 8);
    let captured = first.clone();
    let mut second = make(17);
    let more = fold_results(
        &mut second,
        |m: &String| Some((None, m.as_str())),
        |m: &mut String| m,
        &fold,
    );
    assert_eq!(more.folded, 8, "one new output moved the seam");
    assert_eq!(&second[..16], &captured[..16]);
}
