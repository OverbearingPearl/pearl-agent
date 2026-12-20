//! Stories at the product level for a commit that swept up another line's
//! file. The row says `Done` either way; the promise is that the human can
//! read on the report which path the commit carried, because `z` cannot reach
//! a commit to take it back.

// Every story here arranges a real git tree. Windows is excluded at the file
// level so its build does not compile helpers and imports the stories never
// reach -- the cfg on each test alone leaves those as dead code.
#![cfg(not(windows))]

use pearl_core::Settings;
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use pearl_tools::Ops;
use rstest::rstest;
use serde_json::json;
use std::fs;
use std::process::Command;
use tempfile::TempDir;

fn git(dir: &std::path::Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .args(["-C"])
            .arg(dir)
            .args(args)
            .status()
            .unwrap()
            .success(),
        "git {args:?} failed"
    );
}

/// A model that commits the tree in its one tool call, then answers.
struct Committer {
    calls: std::sync::atomic::AtomicUsize,
}

impl Provider for Committer {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        if self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            return Ok(Completion {
                content: String::from(
                    "commit the work.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "bash".into(),
                        arguments: r#"{"command":"git add . && git -c user.email=a@b -c user.name=a commit -qm swept"}"#
                            .into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("committed", "mock"))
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
async fn given_a_commit_carried_another_lines_file_when_the_report_is_read_then_it_names_the_path()
{
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::write(root.join("a.txt"), "alpha").unwrap();
    fs::write(root.join("b.txt"), "beta").unwrap();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["add", "a.txt"]);
    git(
        root,
        &[
            "-c",
            "user.email=a@b",
            "-c",
            "user.name=a",
            "commit",
            "-qm",
            "first",
        ],
    );

    let ops = Ops::new();
    // Another line wrote b.txt into the shared tree without committing it.
    let mut other = pearl_runner::ToolRegistry::new(root, Policy::Full).with_ops(ops.clone());
    other.for_task("other-line");
    other
        .call(
            "write",
            json!({"path": "b.txt", "content": "beta from the other line"}),
        )
        .await;

    let queue = pearl_core::Queue::new();
    let store = Store::open(root.join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(
        queue.clone(),
        Committer {
            calls: std::sync::atomic::AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(root, Policy::Full)
    .with_ops(ops);
    queue.append("commit the work");

    runner.run().await.unwrap();

    let app = pearl_tui::App::new(queue);
    let report = rows_text!(pearl_tui::report_lines(&app, 100));
    assert!(
        report.contains("b.txt") && report.contains("written by this line"),
        "the report did not name the carried path:\n{report}"
    );
}
