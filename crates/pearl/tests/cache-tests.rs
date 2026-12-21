//! The prefix the endpoint's cache matches, and what moves it.
//!
//! A house that caches automatically -- DeepSeek, OpenAI -- matches the request
//! from its first byte and stops at the first difference. Everything before
//! that difference is billed at a tenth; everything after it is billed whole.
//! So the price of a long task is decided less by how much is sent than by how
//! much of what is sent stayed where it was last round.
//!
//! These stories compare consecutive requests as bytes, because that is what
//! the cache compares. A story about message counts cannot fail when a field
//! moves.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use pearl_core::{NodeState, Queue};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError, Usage};
use pearl_runner::{Policy, Runner};
use rstest::rstest;
use tempfile::TempDir;

/// The shell's own way of printing a file. `cat` on Windows is an MSYS
/// program, and the sandbox cannot start one (ADR 19), so a story that asks
/// for it there measures the cage instead of the feature it names.
fn read_work() -> String {
    let verb = if cfg!(windows) { "type" } else { "cat" };
    format!(r#"{{"command":"{verb} work.txt"}}"#)
}

/// A night of shell work: `rounds` rounds of `cat`, then an answer, recording
/// every request it was asked.
struct Printer {
    rounds: usize,
    asked: Mutex<Vec<CompletionRequest>>,
    done: AtomicUsize,
}

impl Printer {
    fn new(rounds: usize) -> Self {
        Self {
            rounds,
            asked: Mutex::new(Vec::new()),
            done: AtomicUsize::new(0),
        }
    }
}

impl Provider for Printer {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let mut done = if self.done.fetch_add(1, Ordering::SeqCst) < self.rounds {
            Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![pearl_provider::ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: pearl_provider::Function {
                        name: "bash".into(),
                        arguments: read_work().into(),
                    },
                }],
                usage: Usage::default(),
            }
        } else {
            Completion::text("the task is done", "mock")
        };
        done.usage = Usage {
            prompt_tokens: 1_000,
            completion_tokens: 20,
            cached_tokens: 0,
            ..Usage::default()
        };
        Ok(done)
    }
}

/// A stable rendering of one message, for comparing inherited history.
fn bytes(m: &pearl_provider::ChatMessage) -> String {
    format!("{m:?}")
}

#[rstest]
#[tokio::test]
async fn given_a_task_of_many_rounds_when_each_request_is_compared_with_the_first_then_the_history_it_inherited_never_moves()
 {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("work.txt"), "x".repeat(400)).unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(Queue::new(), Printer::new(40), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    // The task reads one file thirty times over: a run of looks no longer
    // stops a row, and this story is about the history never moving.

    runner.queue.append("read work.txt until you are sure");

    runner.run().await.unwrap();

    let asked = runner.provider().asked.lock().unwrap();
    assert!(asked.len() > 30, "the task stopped early: {}", asked.len());
    for (round, pair) in asked.windows(2).enumerate() {
        let before: Vec<String> = pair[0].messages.iter().map(bytes).collect();
        let after: Vec<String> = pair[1].messages.iter().map(bytes).collect();
        let stable = &before[..before.len().saturating_sub(1)];
        assert!(
            after.len() >= stable.len(),
            "round {round} sent fewer messages than the inherited prefix"
        );
        for (i, was) in stable.iter().enumerate() {
            assert_eq!(
                &after[i], was,
                "round {round} moved message {i} of the history it inherited"
            );
        }
    }
}

/// The rows as text, the way the pane would read them.
macro_rules! rows_text {
    ($rows:expr) => {
        $rows
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<String>>()
            .join("\n")
    };
}

/// A provider that reads a file one round at a time, answers when the plan
/// runs out, and bills each round from a plan of `(up, cached)`: a row
/// riding its cache until a round where it does not.
struct Trend {
    plan: Mutex<Vec<(u32, u32)>>,
}

impl Provider for Trend {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let next = {
            let mut plan = self.plan.lock().unwrap();
            if plan.is_empty() {
                None
            } else {
                Some(plan.remove(0))
            }
        };
        let (up, cached) = next.unwrap_or((600, 600));
        let tool_calls = if next.is_some() {
            vec![pearl_provider::ToolCall {
                id: "c".into(),
                kind: "function".into(),
                function: pearl_provider::Function {
                    name: "read".into(),
                    arguments: r#"{"path":"a.txt"}"#.into(),
                },
            }]
        } else {
            vec![]
        };
        Ok(Completion {
            content: if next.is_some() {
                String::new()
            } else {
                "answered".into()
            },
            reasoning: None,
            model: "mock".into(),
            tool_calls,
            usage: Usage {
                prompt_tokens: up,
                completion_tokens: 20,
                cached_tokens: cached,
                ..Usage::default()
            },
        })
    }
}

// The byte stories above prove the prefix stays put; this one proves that
// when the cache falls anyway -- a pause past the cache's life, a knob
// changed mid-row, a cache evicted under load -- the bill shows the fall and
// the row says so, because 26 rounds on the log these were measured from
// paid 462k tokens at full price that no line ever explained.
#[rstest]
#[tokio::test]
async fn given_a_row_whose_cache_fell_mid_task_when_the_report_is_read_then_the_screen_carries_the_fall()
 {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha\n").unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let plan = vec![(600, 600), (600, 600), (5_000, 500)];
    let mut runner = Runner::new(
        queue.clone(),
        Trend {
            plan: Mutex::new(plan),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = queue.append("read it while the cache holds");
    runner.run().await.unwrap();
    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);

    let app = pearl_tui::App::new(queue);
    let report = rows_text!(pearl_tui::report_lines(&app, 100));
    let line = report
        .lines()
        .find(|line| line.contains("cache:"))
        .expect("the report never says the cache let go:\n{report}");
    assert!(
        line.contains("the rest was full price"),
        "the screen says a share but not what it cost:\n{report}"
    );
    assert!(
        report.contains("the endpoint's cache let it go"),
        "the screen names a fall but not what could have caused it:\n{report}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_row_whose_cache_held_when_the_report_is_read_then_no_cache_line_stands() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha\n").unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let plan = vec![(600, 600), (600, 600)];
    let mut runner = Runner::new(
        queue.clone(),
        Trend {
            plan: Mutex::new(plan),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = queue.append("read it while the cache holds");
    runner.run().await.unwrap();
    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);

    let app = pearl_tui::App::new(queue);
    let report = rows_text!(pearl_tui::report_lines(&app, 100));
    assert!(
        !report.contains("cache:"),
        "a row whose cache held was told it fell:\n{report}"
    );
}
