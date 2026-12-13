//! Stories for the price a child writes before it works.
//!
//! A child is a row the human reads too. It is told to price its work in its
//! first message, just as a parent is, and the promise is drawn above its
//! rounds in the report. A child whose first message is taken for its answer
//! leaves the human reading the estimate as the result: the promise line says
//! nothing, the price sits on the page as a fenced block, and the work was
//! never done.

use pearl_core::{Plan, Queue, Settings};
use pearl_gwt::gwt;
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall, Usage,
};
use pearl_runner::{Policy, Runner};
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

/// The parent hands off once and then answers. The child prices its work in
/// its first message, as its ground tells it to, and only reports in the
/// second. Both share one endpoint, so the title names which is which.
struct PricedChild {
    parent: std::sync::atomic::AtomicUsize,
    child: std::sync::atomic::AtomicUsize,
}

impl Provider for PricedChild {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        let is_child = request.messages.iter().any(|m| {
            m.role == pearl_provider::Role::User && m.content.trim() == "price and report"
        });
        let usage = Usage {
            prompt_tokens: 1_000,
            completion_tokens: 40,
            cached_tokens: 0,
            ..Usage::default()
        };
        if is_child {
            let round = self.child.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let said = if round == 0 {
                "I will read the file and report.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 3\n```"
            } else {
                "CHILD-REPORT: the answer lives in src/lib.rs:12"
            };
            return Ok(Completion {
                usage,
                ..Completion::text(String::from(said), "mock")
            });
        }
        let round = self
            .parent
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if round == 0 {
            return Ok(Completion {
                usage,
                tool_calls: vec![ToolCall {
                    id: String::from("f1"),
                    kind: String::from("function"),
                    function: Function {
                        name: String::from("subagent"),
                        arguments: r#"{"titles":["price and report"]}"#.into(),
                    },
                }],
                ..Completion::text(
                    String::from(
                        "the reading is wide, so this goes to a child.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 3\n```",
                    ),
                    "mock",
                )
            });
        }
        Ok(Completion {
            usage,
            ..Completion::text(String::from("PARENT-DONE"), "mock")
        })
    }
}

gwt! {
    #[tokio::test]
    async
    given "a child that prices its work in its first message"
    when "the human reads the child's report"
    then "the promise and the work done after it are both on the page" {
        let dir = TempDir::new().unwrap();
        let queue = Queue::new();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let mut runner = Runner::new(
            queue.clone(),
            PricedChild {
                parent: std::sync::atomic::AtomicUsize::new(0),
                child: std::sync::atomic::AtomicUsize::new(0),
            },
            store,
            "mock",
        )
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::Full);
        queue.append("split the work");
        runner.run().await.unwrap();

        let parent = queue.view().first().expect("nothing was placed").id;
        let child = queue
            .get(parent)
            .and_then(|n| n.children.first().copied())
            .expect("the parent never asked for a child");
        let row = queue.get(child).expect("the child's row is gone");
        assert_eq!(
            row.plan,
            Some(Plan::new(2, 12_000, 3)),
            "the child's price was never recorded"
        );
        assert_eq!(
            row.bills.len(),
            2,
            "the child settled on its price instead of doing the work"
        );
        let result = row.result.unwrap_or_default();
        assert!(
            result.contains("CHILD-REPORT"),
            "the answer written after the price is not the child's result:\n{result}"
        );
        assert!(
            !result.contains("I will read the file"),
            "the price was left in the child's answer:\n{result}"
        );

        queue.focus_on(child).unwrap();
        let app = pearl_tui::App::new(queue.clone());
        let report = rows_text!(pearl_tui::report_lines(&app, 120));
        assert!(
            report.contains("promised ~2 rounds, ~12.0k tokens, ~3 min"),
            "the report does not show what the child promised:\n{report}"
        );
        assert!(
            report.contains("CHILD-REPORT"),
            "the child's work never reached the eye:\n{report}"
        );
        assert!(
            !report.contains("I will read the file"),
            "the estimate is printed as if it were the answer:\n{report}"
        );
    }
}
