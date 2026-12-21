//! Stories for what a row's spend looks like to the eye: a row that has paid
//! a whole window of upstream without settling carries the fact and what to
//! do about it, on the report beside the queue, while a row that stayed under
//! the window carries nothing.
//!
//! The runner's stories prove the notice is written; these prove a person
//! reading the screen can act on it.

use std::sync::Mutex;

use pearl_core::{NodeState, Queue};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError, Usage};
use pearl_runner::{Policy, Runner};
use rstest::rstest;
use tempfile::TempDir;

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

/// A provider that reads `rounds` tool calls one at a time, answers when the
/// plan runs out, and bills 600 upstream a round -- a conversation that
/// climbs past a 1000-token window on the second round.
struct Billed {
    rounds: usize,
    asked: Mutex<Vec<CompletionRequest>>,
}

impl Billed {
    fn new(rounds: usize) -> Self {
        Self {
            rounds,
            asked: Mutex::new(Vec::new()),
        }
    }
}

impl Provider for Billed {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let n = self.asked.lock().unwrap().len() - 1;
        let mut done = if n < self.rounds {
            Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![pearl_provider::ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: pearl_provider::Function {
                        name: "read".into(),
                        arguments: r#"{"path":"a.txt"}"#.into(),
                    },
                }],
                usage: Usage::default(),
            }
        } else {
            Completion::text("answered", "mock")
        };
        if n < self.rounds {
            done.usage = Usage {
                prompt_tokens: 600,
                completion_tokens: 20,
                cached_tokens: 0,
                ..Usage::default()
            };
        }
        Ok(done)
    }
}

fn setup(dir: &TempDir, rounds: usize) -> (Runner<Billed>, Queue) {
    std::fs::write(dir.path().join("a.txt"), "alpha\n").unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let settings = Settings::new("mock");
    settings.apply("window 1000").unwrap();
    let runner = Runner::new(queue.clone(), Billed::new(rounds), store, "mock")
        .with_settings(settings)
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    (runner, queue)
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_paid_a_whole_window_while_it_ran_when_the_report_is_read_then_the_screen_carries_the_spend_and_what_to_do_about_it()
 {
    let dir = TempDir::new().unwrap();
    let (mut runner, queue) = setup(&dir, 2);
    let (id, _) = queue.append("read it over and over");
    runner.run().await.unwrap();
    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);

    let app = pearl_tui::App::new(queue);
    let wrapped = rows_text!(pearl_tui::report_lines(&app, 100));
    // The report wraps at the pane's width, and a wrap breaks a word rather
    // than moving it: the same words with a line break dropped in.
    let report = wrapped.replace('\n', "");
    let line = report
        .lines()
        .find(|line| line.contains("spend:"))
        .expect("the report never says what the row paid:\n{report}");
    assert!(
        line.contains("spend: 2 rounds have billed 1.2k up, 600 of it new")
            && line.contains("re-sent every round"),
        "the screen says a number but not what it means:\n{report}"
    );
    assert!(
        report.contains("split it into rows"),
        "the screen names a split but not what to do:\n{report}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_stayed_under_the_window_when_the_report_is_read_then_no_spend_line_stands()
 {
    let dir = TempDir::new().unwrap();
    let (mut runner, queue) = setup(&dir, 1);
    let (id, _) = queue.append("read it once");
    runner.run().await.unwrap();
    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);

    let app = pearl_tui::App::new(queue);
    let report = rows_text!(pearl_tui::report_lines(&app, 100));
    assert!(
        !report.contains("spend:"),
        "a row under the window was told it had crossed one:\n{report}"
    );
}
