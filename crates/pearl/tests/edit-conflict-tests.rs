//! A refused write is a promise to the human, not only to the model. The row
//! says `Done` either way, so the report has to say that the file stayed as
//! the other line left it and that a worktree is how the lines come apart.

use pearl_core::Queue;
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner, ToolRegistry};
use pearl_tools::Ops;
use rstest::rstest;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

/// A model that writes the file another line owns, then says it is done.
struct Overwriter {
    calls: AtomicUsize,
}

impl Provider for Overwriter {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Ok(Completion {
                content: String::from(
                    "change shared.txt.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "write".into(),
                        arguments: r#"{"path":"shared.txt","content":"overwritten"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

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

#[rstest]
#[tokio::test]
async fn given_another_line_wrote_a_file_when_the_report_is_read_then_it_says_the_write_was_refused()
 {
    let dir = TempDir::new().unwrap();
    let ops = Ops::new();
    let mut other = ToolRegistry::new(dir.path(), Policy::Full).with_ops(ops.clone());
    other.for_task("other-line");
    other
        .call(
            "write",
            json!({"path": "shared.txt", "content": "the other line's work"}),
        )
        .await;

    let queue = Queue::new();
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(
        queue.clone(),
        Overwriter {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_tools(dir.path(), Policy::Full)
    .with_ops(ops);
    queue.append("change shared.txt");

    runner.run().await.unwrap();

    assert_eq!(
        std::fs::read_to_string(dir.path().join("shared.txt")).unwrap(),
        "the other line's work",
        "the report's row said Done but the file was overwritten"
    );
    let app = pearl_tui::App::new(queue);
    let report = rows_text!(pearl_tui::report_lines(&app, 100));
    assert!(
        report.contains("shared.txt") && report.contains("another line"),
        "the report did not say why the write was refused:\n{report}"
    );
}
