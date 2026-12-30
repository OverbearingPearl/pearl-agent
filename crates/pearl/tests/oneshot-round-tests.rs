//! Stories for a oneshot row's rounds reading like a normal row's: the same
//! `round N` line with its work named beside the bill, the same failure mark,
//! and the same blocks under `T`. The oneshot row's own ceilings decide how
//! far it runs, not what its rounds look like.

use pearl_core::node::Oneshot;
use pearl_core::{NodeState, Position, Queue, Request};
use pearl_gwt::gwt;
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall, Usage,
};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

/// A provider that runs one failing shell command and then submits its answer
/// through mini-swe-agent's sentinel.
struct FailsThenSubmits {
    calls: AtomicUsize,
}

impl Provider for FailsThenSubmits {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let at = self.calls.fetch_add(1, Ordering::SeqCst);
        let command = match at {
            0 => "printf 'boom\\n'; exit 101",
            _ => "printf 'COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT\\nthe answer\\n'",
        };
        Ok(Completion {
            content: String::from("checking the build"),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: format!("call-{at}"),
                kind: "function".into(),
                function: Function {
                    name: String::from("bash"),
                    arguments: serde_json::json!({ "command": command }).to_string(),
                },
            }],
            usage: Usage::default(),
        })
    }
}

/// A oneshot row that has run its two rounds, and the queue it ran in.
async fn ran_oneshot() -> Queue {
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(
        queue.clone(),
        FailsThenSubmits {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = queue
        .place(
            Request::task("solve it in one row").with_oneshot(Oneshot::default()),
            Position::Last,
        )
        .unwrap();
    queue.focus_on(id).unwrap();
    runner.run().await.unwrap();
    assert_eq!(
        queue.get(id).unwrap().state,
        NodeState::Done,
        "the oneshot row did not finish"
    );
    queue
}

/// The report's rows as the pane reads them.
fn report_text(app: &pearl_ui::App, width: usize) -> String {
    pearl_ui::report_lines(app, width)
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<String>>()
        .join("\n")
}

gwt! {
    #[tokio::test]
    async
    given "a oneshot row whose first round ran a command that exited 101"
    when "the human reads its report"
    then "the round's line names the command beside its bill and marks the failure at its head" {
        let queue = ran_oneshot().await;
        let app = pearl_ui::App::new(queue)
            .with_settings(Settings::new("mock"));
        let laid = report_text(&app, 100);
        let line = laid
            .lines()
            .find(|row| row.starts_with("round 1"))
            .unwrap_or_else(|| panic!("no round line for the oneshot row:\n{laid}"));
        assert!(
            line.contains("✗ 101"),
            "the failed round was not marked: {line:?}"
        );
        assert!(
            line.contains("bash printf"),
            "the round's line did not name the command it ran: {line:?}"
        );
    }
}

gwt! {
    #[tokio::test]
    async
    given "a oneshot row whose rounds are folded away"
    when "the human presses T"
    then "each round opens into the said, call and result blocks a normal round opens into" {
        let queue = ran_oneshot().await;
        let mut app = pearl_ui::App::new(queue)
            .with_settings(Settings::new("mock"));
        app.handle_key(pearl_ui::key(crossterm::event::KeyCode::Char('T')));
        let open = report_text(&app, 100);
        for block in ["said", "call", "result"] {
            assert!(
                open.lines().any(|row| row.trim_start().starts_with(block)),
                "the round opened without its {block} block:\n{open}"
            );
        }
        assert!(
            open.contains("checking the build"),
            "the round did not keep what the model said:\n{open}"
        );
    }
}
