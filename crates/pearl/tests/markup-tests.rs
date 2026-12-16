//! Stories for what the human reads when a model answers in call markup.
//!
//! The runner's own story says the row is failed and why. This one is about
//! the screen: the report for the row carries the reason in words, so the
//! human reads a sentence about the model instead of the dump of a call that
//! never ran.

use pearl_core::Queue;
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError};
use pearl_runner::Runner;
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

/// What a leaked call looks like once the provider has put it in `content`.
const LEAK: &str = r#"<｜｜DSML｜｜ invoke name="bash">
<｜｜DSML｜｜ parameter name="command" string="true">ls</｜｜DSML｜｜ parameter>
</｜｜DSML｜｜ invoke>
<｜｜DSML｜｜ calls>"#;

/// A model that never manages a word: every round is the same call, written
/// where the words belong.
struct Mute {
    round: AtomicUsize,
}

impl Provider for Mute {
    async fn complete(&self, _request: CompletionRequest) -> Result<Completion, ProviderError> {
        if self.round.fetch_add(1, Ordering::SeqCst) == 0 {
            return Ok(Completion::text(
                "I will write it.\n\n```plan\nrounds: 4\ntokens: 24k\nminutes: 2\n```",
                "mock",
            ));
        }
        Ok(Completion::text(LEAK, "mock"))
    }
}

/// What the report window shows for the focused row, as one string.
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
async fn given_a_model_that_answers_in_call_markup_when_the_row_stops_then_the_report_says_why() {
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(
        queue.clone(),
        Mute {
            round: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite);
    queue.append("write the file");

    runner.run().await.unwrap();

    let app = pearl_tui::App::new(queue.clone());
    let report = rows_text!(pearl_tui::report_lines(&app, 100));
    assert!(
        !report.contains('✓'),
        "a row that never answered wears the settled mark:\n{report}"
    );
    assert!(
        report.contains("call markup"),
        "the report does not say the model never answered in words:\n{report}"
    );
    let explanation = report.split("handed on:").nth(1).unwrap_or("");
    assert!(
        !explanation.contains("DSML"),
        "the explanation is the leaked call, not a sentence about it:\n{report}"
    );
}
