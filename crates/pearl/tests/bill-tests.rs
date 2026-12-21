//! Stories for what a round's bill says about the round.
//!
//! Every request a model answers re-reads the whole conversation, so the figure
//! the provider bills as "prompt tokens" is the size of the conversation that
//! round read, not the words that round added. A row of bills that climbs --
//! `↑864`, `↑3.4k`, `↑6.5k`, `↑10.7k` -- is the conversation growing, and a
//! human reading it as "this round used ten thousand tokens" is reading a bill
//! that does not say that. The bill says both: what it added, and what it read.

use pearl_core::{Queue};
use pearl_settings::{Settings};
use pearl_gwt::gwt;
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall, Usage,
};
use pearl_runner::{Policy, Runner};
use pearl_sandbox::Network;
use rstest::rstest;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

/// A model that spends two rounds on tools and then answers, billing a
/// conversation that grows by five hundred tokens a round, with the cache
/// serving everything that was already there.
///
/// The cache is the reason the second figure of a bill exists, so this model
/// reports one: a round that read 1500 tokens and added 500 of them was served
/// the other thousand. A mock that reports `cached: 0` would make every bill
/// print a zero in the place the story is about.
struct Grower {
    asked: AtomicUsize,
}

impl Provider for Grower {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let round = self.asked.fetch_add(1, Ordering::SeqCst);
        // Prompt, completion, and how much of the prompt the cache served:
        // the first round has nothing cached yet, and every round after it was
        // served the conversation as it stood before this round added to it.
        let (prompt, completion, cached) = match round {
            0 => (1_000, 10, 0),
            1 => (1_500, 20, 1_000),
            _ => (2_000, 30, 1_500),
        };
        let call = match round {
            0 => Some("echo one >> work.txt"),
            1 => Some("echo two >> work.txt"),
            _ => None,
        };
        Ok(Completion {
            content: if call.is_some() {
                String::new()
            } else {
                String::from("both lines are in work.txt")
            },
            reasoning: None,
            model: String::from("mock"),
            tool_calls: call
                .map(|command| {
                    vec![pearl_provider::ToolCall {
                        id: String::from("c1"),
                        kind: String::from("function"),
                        function: pearl_provider::Function {
                            name: String::from("bash"),
                            arguments: json!({"command": command}).to_string(),
                        },
                    }]
                })
                .unwrap_or_default(),
            usage: Usage {
                prompt_tokens: prompt,
                completion_tokens: completion,
                cached_tokens: cached,
                ..Usage::default()
            },
        })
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
async fn given_a_round_that_read_more_than_it_added_when_the_report_is_read_then_it_says_both() {
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(
        queue.clone(),
        Grower {
            asked: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = queue.append("write two lines");

    runner.run().await.unwrap();

    let app = pearl_tui::App::new(queue.clone());
    let report = rows_text!(pearl_tui::report_lines(&app, 100));

    // The second round read a conversation of 1.5k tokens and added five
    // hundred of them. Saying `↑1.5k` alone tells the human it added all of
    // them, which is the mistake this story is about. Both halves are spelled
    // in one unit: `↑0.5k+1.0k`, the five hundred that were new and the
    // thousand the cache handed back, never a bare count beside a scaled one.
    assert!(
        report.contains("↑0.5k+1.0k"),
        "the second round does not say what it added:\n{report}"
    );
    assert!(
        report.contains("↑0.5k+1.5k"),
        "the last round does not say what it added:\n{report}"
    );
    // The row still bills what was paid for: three rounds of prompts, summed.
    // What a round added is not money, so it may not be what the row totals.
    let paid = queue.get(id).map(|n| n.cost.up).unwrap_or_default();
    assert_eq!(paid, 4_500, "the row stopped billing the money");
}

#[rstest]
#[tokio::test]
async fn given_a_first_round_when_the_report_is_read_then_it_does_not_say_the_same_number_twice() {
    // The first round of a task adds everything it read, so the half that was
    // already known is a zero -- said as `+0`, not dropped, because a row whose
    // shape changes is a row the eye has to decode before it can compare.
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(
        queue.clone(),
        Grower {
            asked: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (_id, _) = queue.append("write two lines");

    runner.run().await.unwrap();

    let app = pearl_tui::App::new(queue.clone());
    let report = rows_text!(pearl_tui::report_lines(&app, 100));
    assert!(
        !report.contains(" of "),
        "the bill still compares two rounds with `of`:\n{report}"
    );
    assert!(
        report.contains("↑1.0k+0 ↓10"),
        "the first round lost its bill:\n{report}"
    );
}

/// A model whose prompt the cache mostly served: eight thousand of the ten
/// thousand tokens it was billed for came back from the endpoint's cache.
struct Served;

impl Provider for Served {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let mut done = Completion::text("the answer is written", "mock");
        done.usage = Usage {
            prompt_tokens: 10_000,
            completion_tokens: 50,
            cached_tokens: 8_000,
            ..Usage::default()
        };
        Ok(done)
    }
}

// What the cache served is the difference between a bill that looks ruinous
// and one that is not, and it is a number the provider reports. A reading that
// lives only in memory is a reading the next window does not have: the human
// who comes back to a directory has to be able to see what the work cost.
#[rstest]
#[tokio::test]
async fn given_a_round_the_cache_mostly_served_when_the_window_is_reopened_then_the_row_still_says_how_much()
 {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("night.jsonl");
    let queue = Queue::new();
    {
        let store = Store::open(&path).unwrap();
        let mut runner =
            Runner::new(queue.clone(), Served, store, "mock").with_settings(Settings::new("mock"));
        runner.queue.append("write the answer");
        runner.run().await.unwrap();
        runner
            .log()
            .clone()
            .append_queue(runner.queue.snapshot())
            .unwrap();
    }

    let store = pearl_agent::log(&path, true, Network::Loopback).unwrap();
    let back = Queue::new();
    pearl_agent::restore_queue(&store, &back).unwrap();
    let app = pearl_tui::App::new(back);
    let report = rows_text!(pearl_tui::report_lines(&app, 100));
    // Ten thousand tokens billed, eight thousand of them served: `2.0k+8.0k`
    // says which half was new and which came back, and says it in one unit.
    assert!(
        report.contains("↑2.0k+8.0k"),
        "the reopened row does not say what the cache served:\n{report}"
    );
}

/// A model that bills a fold differently from the work, so the two are told
/// apart on the row: nine thousand tokens to write the summary, one thousand
/// to answer the task.
#[rstest]
fn given_a_turn_whose_row_is_narrow_when_the_report_is_read_then_the_note_keeps_its_end() {
    // A row has room for the shape of one command and not for all of it. The
    // end of a command is what it did, so the middle is what a narrow row may
    // drop: a line that keeps only the start keeps the program and loses the
    // work, which is how `bash cd /Users/…/pearl && timeout 900 cargo` came to
    // be a row that named nothing.
    let queue = Queue::new();
    let (id, _) = queue.append("run the long one");
    queue.start(id).unwrap();
    queue.charge(
        id,
        pearl_cost::Bill::doing(
            pearl_cost::Cost::round(1_000, 20, 2_000),
            String::from("bash cargo test --all --quiet --tests -- --exact goes_on_and_on"),
        ),
    );

    let app = pearl_tui::App::new(queue.clone());
    let report = rows_text!(pearl_tui::report_lines(&app, 40));
    let row = report
        .lines()
        .find(|line| line.starts_with("round 1"))
        .unwrap_or_default();
    assert!(
        row.contains("and_on"),
        "the narrow row dropped the end of the command, which is what it did: {row}"
    );
    assert!(
        row.contains('\u{2026}'),
        "the row cut the note without saying it had: {row}"
    );
}

#[rstest]
fn given_a_read_of_a_range_when_the_report_is_read_then_the_row_says_which_range() {
    // `read src/x.rs` and `read src/x.rs:1200-1400` are different acts, and the
    // row is the only place the human sees which part of a file was looked at.
    let queue = Queue::new();
    let (id, _) = queue.append("look at the middle");
    queue.start(id).unwrap();
    queue.charge(
        id,
        pearl_cost::Bill::doing(
            pearl_cost::Cost::round(1_000, 20, 300),
            String::from("read crates/pearl-tui/src/app.rs:1200-1399"),
        ),
    );

    let app = pearl_tui::App::new(queue.clone());
    let report = rows_text!(pearl_tui::report_lines(&app, 100));

    assert!(
        report.contains("app.rs:1200-1399"),
        "the row does not say which part was read:\n{report}"
    );
}

gwt! {
    #[tokio::test]
    async
    given "a row that answered in words"
    when "the report is read"
    then "the answer's round says what it said" {
        let dir = TempDir::new().unwrap();
        let queue = Queue::new();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let mut runner = Runner::new(queue.clone(), Served, store, "mock")
            .with_settings(Settings::new("mock"));
        queue.append("answer the question");
        runner.run().await.unwrap();

        let app = pearl_tui::App::new(queue);
        let report = rows_text!(pearl_tui::report_lines(&app, 100));
        // `answer` alone says a round ended in words, not what the human paid
        // to read. The first sentence belongs on the bill as well as below it.
        assert!(
            report.contains("answer the answer is written"),
            "the answer's round does not say what it answered:\n{report}"
        );
    }
}

/// A model that reads two files in one call, using the `paths` form the tool
/// offers for reading several at once, and then answers.
struct ManyReads {
    calls: AtomicUsize,
}

impl Provider for ManyReads {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            let mut call = Completion::text(
                String::from(
                    "read both files.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                "mock",
            );
            call.tool_calls = vec![ToolCall {
                id: String::from("c1"),
                kind: String::from("function"),
                function: Function {
                    name: String::from("read"),
                    arguments: json!({"paths": ["first.txt", "second.txt"]}).to_string(),
                },
            }];
            return Ok(call);
        }
        Ok(Completion::text("both files were read", "mock"))
    }
}

gwt! {
    #[tokio::test]
    async
    given "a row that read two files in one call"
    when "the report is read"
    then "the round names both files it read" {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("first.txt"), "one").unwrap();
        std::fs::write(dir.path().join("second.txt"), "two").unwrap();
        let queue = Queue::new();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let mut runner = Runner::new(
            queue.clone(),
            ManyReads {
                calls: AtomicUsize::new(0),
            },
            store,
            "mock",
        )
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::Full);
        queue.append("read both files");
        runner.run().await.unwrap();

        let app = pearl_tui::App::new(queue);
        let report = rows_text!(pearl_tui::report_lines(&app, 100));
        // `read` alone is the shape of a call whose arguments were dropped: the
        // human cannot tell which files a round opened, or that it opened two.
        assert!(
            report.contains("read first.txt"),
            "the round does not name the first file:\n{report}"
        );
        assert!(
            report.contains("second.txt"),
            "the round does not name the second file:\n{report}"
        );
    }
}
