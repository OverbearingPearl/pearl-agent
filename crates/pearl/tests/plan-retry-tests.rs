//! Stories for what happens when the first answer does not price the row.
//!
//! The price is written before the work. A model that starts calling tools
//! without one has not promised anything, so the row asks again before a tool
//! runs -- once, because a model that refuses twice has a fault to read rather
//! than a price a third request will produce.

use pearl_core::{Queue, Settings};
use pearl_gwt::gwt;
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall, Usage,
};
use pearl_runner::{Policy, Runner};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

/// The report window shows for the focused row, as one string.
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

/// A model that starts work before pricing it, prices it when asked, then
/// answers. It keeps every request so the story can read the correction.
struct UnpricedFirst {
    round: AtomicUsize,
    asked: Arc<Mutex<Vec<CompletionRequest>>>,
}

impl Provider for UnpricedFirst {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let n = self.round.fetch_add(1, Ordering::SeqCst);
        match n {
            0 => Ok(Completion {
                content: String::from("starting on the work"),
                tool_calls: vec![ToolCall {
                    id: String::from("c0"),
                    kind: String::from("function"),
                    function: Function {
                        name: String::from("bash"),
                        arguments: json!({"command": "echo ran > bad.txt"}).to_string(),
                    },
                }],
                usage: Usage {
                    prompt_tokens: 1_000,
                    completion_tokens: 20,
                    cached_tokens: 0,
                    ..Usage::default()
                },
                ..Completion::text(String::new(), "mock")
            }),
            1 => Ok(Completion {
                usage: Usage {
                    prompt_tokens: 1_200,
                    completion_tokens: 40,
                    cached_tokens: 0,
                    ..Usage::default()
                },
                ..Completion::text(
                    String::from(
                        "one answer in one file.\n\n```plan\nrounds: 3\ntokens: 20k\nminutes: 2\n```",
                    ),
                    "mock",
                )
            }),
            _ => Ok(Completion {
                usage: Usage {
                    prompt_tokens: 1_400,
                    completion_tokens: 60,
                    cached_tokens: 0,
                    ..Usage::default()
                },
                ..Completion::text(String::from("the answer is in good.txt"), "mock")
            }),
        }
    }
}

gwt! {
    #[tokio::test]
    async
    given "a model that starts calling tools before it prices the row"
    when "the runner answers it"
    then "the price is asked for before any tool runs and the report shows what was promised" {
        let dir = TempDir::new().unwrap();
        let queue = Queue::new();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let mut runner = Runner::new(
            queue.clone(),
            UnpricedFirst {
                round: AtomicUsize::new(0),
                asked: asked.clone(),
            },
            store,
            "mock",
        )
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::Full);
        queue.append("write the answer to good.txt");
        runner.run().await.unwrap();

        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 3, "the row did not retry the unpriced answer");
        assert!(
            asked[1].messages.iter().any(|m| m.content.contains("has not priced itself")),
            "the retry did not say what the first answer owed: {asked:?}"
        );
        assert!(
            !dir.path().join("bad.txt").exists(),
            "a tool from the unpriced answer ran before the price was written"
        );

        let app = pearl_tui::App::new(queue);
        let report = rows_text!(pearl_tui::report_lines(&app, 100));
        assert!(
            report.contains("promised ~3 rounds, ~20.0k tokens, ~2 min"),
            "the report does not show the price the retry got: {report}"
        );
    }
}

// The eye reads one price for the row. The promised line already carries all
// three numbers in full; a round that priced the work is still named as a
// price, but saying the numbers again in its note made the same estimate read
// twice, in two shapes, one under the other.
gwt! {
    #[tokio::test]
    async
    given "a row that priced itself in a round of its own"
    when "the report is read"
    then "the full price is on the promise line and the round's note says only that it was a price" {
        let dir = TempDir::new().unwrap();
        let queue = Queue::new();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let mut runner = Runner::new(
            queue.clone(),
            UnpricedFirst {
                round: AtomicUsize::new(0),
                asked: asked.clone(),
            },
            store,
            "mock",
        )
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::Full);
        queue.append("write the answer to good.txt");
        runner.run().await.unwrap();

        let app = pearl_tui::App::new(queue);
        let report = rows_text!(pearl_tui::report_lines(&app, 100));
        assert!(
            report.contains("promised ~3 rounds, ~20.0k tokens, ~2 min"),
            "the full price is not on the promise line: {report}"
        );
        assert!(
            report.contains("plan"),
            "the round that priced the work no longer says so: {report}"
        );
        assert!(
            !report.contains("plan 3r/20.0k"),
            "the estimate was said a second time in the round's note: {report}"
        );
    }
}
