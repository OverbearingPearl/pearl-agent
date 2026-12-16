//! What a shell command is owed while it runs: a bound on how long, and a way
//! for the human's cancel to reach it before it ends on its own.
//!
//! The wait used to be `Child::wait`: a blocking syscall inside an async
//! function with no deadline, and the human's cancel was read between rounds
//! and nowhere else. So a `cargo test` blocked on a lock held the run for as
//! long as the lock lived, and pressing on the row did nothing at all.

use pearl_core::{Queue, Settings};
use pearl_runner::ToolRegistry;
use pearl_sandbox::Policy;
use rstest::rstest;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// A command that sleeps, in the one shape every machine this runs on has.
fn sleeps(seconds: u32) -> String {
    if cfg!(windows) {
        format!("ping -n {seconds} 127.0.0.1 > NUL")
    } else {
        format!("sleep {seconds}")
    }
}

fn registry(dir: &TempDir, limit: Option<Duration>) -> ToolRegistry {
    ToolRegistry::new(dir.path(), Policy::Full).with_limit(limit)
}

/// A command with no end was the one thing a round could not walk away from.
/// It is now a setting, and when it runs out the command is stopped and the
/// model is told why -- because a command that hit a wall and a command that
/// failed are different news.
#[rstest]
#[tokio::test]
async fn given_a_command_that_never_ends_when_it_runs_past_the_bound_then_it_is_stopped_and_says_so()
 {
    let dir = TempDir::new().unwrap();
    let mut tools = registry(&dir, Some(Duration::from_millis(300)));
    let began = Instant::now();

    let out = tools
        .call("bash", serde_json::json!({ "command": sleeps(30) }))
        .await;

    assert!(
        out.is_error,
        "a command that was cut short is not a success"
    );
    assert!(
        out.content.contains("ran past") && out.content.contains("0s"),
        "the model is not told the command hit a bound: {}",
        out.content
    );
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "the bound was reported, but only after the command ended on its own"
    );
}

/// The bound is the human's, and a launch that asked for none gets none: a
/// build started on purpose is the human's patience to spend.
#[rstest]
#[tokio::test]
async fn given_a_command_with_no_bound_when_it_ends_then_its_exit_code_is_reported() {
    let dir = TempDir::new().unwrap();
    let mut tools = registry(&dir, None);

    let out = tools
        .call("bash", serde_json::json!({ "command": "exit 3" }))
        .await;

    assert!(
        out.content.ends_with("exit 3"),
        "the command's own answer was lost: {}",
        out.content
    );
}

/// The human presses on the row while its command is running. The cancel
/// walks the queue, so the wait has to ask the row, and this is the only
/// place inside a command where anything is asked at all.
#[rstest]
#[tokio::test]
async fn given_a_command_running_when_the_human_takes_the_row_away_then_it_stops_at_once() {
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let (id, _) = queue.append("the task");
    queue.start(id).unwrap();
    let mut tools = registry(&dir, None);
    tools.for_row(queue.clone(), id);
    let began = Instant::now();

    // The press lands a moment after the command starts, as it does in life.
    let pressed = queue.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        pressed.cancel(id).unwrap();
    });
    let out = tools
        .call("bash", serde_json::json!({ "command": sleeps(30) }))
        .await;

    assert!(
        out.content.contains("the human took this task away"),
        "a called-off command said something else: {}",
        out.content
    );
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "the command ran on after the row was taken away"
    );
}

/// A bound and a cancel are not the same news, and a row that was called off
/// while its command ran must not be reported as a command that timed out --
/// the human would go looking for a slow command that never existed.
#[rstest]
#[tokio::test]
async fn given_a_bound_and_a_cancel_at_once_when_the_command_is_stopped_then_the_cancel_is_what_it_says()
 {
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let (id, _) = queue.append("the task");
    queue.start(id).unwrap();
    let mut tools = registry(&dir, Some(Duration::from_secs(30)));
    tools.for_row(queue.clone(), id);

    let pressed = queue.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        pressed.cancel(id).unwrap();
    });
    let out = tools
        .call("bash", serde_json::json!({ "command": sleeps(30) }))
        .await;

    assert!(
        out.content.contains("took this task away") && !out.content.contains("ran past"),
        "the human's cancel was reported as a timeout: {}",
        out.content
    );
}

/// A child's command is the human's to take away too. Cancelling a fan-out
/// settles the tree, and a child in the middle of a command must stop with
/// it: a child left running its shell is a copy still being written to after
/// the run has said what happened.
#[rstest]
#[tokio::test]
async fn given_a_fan_out_whose_child_is_mid_command_when_the_human_presses_then_the_child_stops() {
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let parent = Arc::new(OnceLock::new());
    let store = pearl_log::Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner = pearl_runner::Runner::new(
        queue.clone(),
        Slowy {
            presses: Some((queue.clone(), parent.clone())),
        },
        store,
        "mock",
    )
    .with_settings(bounded())
    .with_tools(dir.path(), Policy::Full);
    let (id, _) = queue.append("the big thing");
    queue.start(id).unwrap();
    parent.set(id).unwrap();
    let spawned = runner.spawn(id, &["the slow part"]).unwrap();

    let began = Instant::now();
    let _ = runner.run_children(&spawned, id).await;

    assert!(
        began.elapsed() < Duration::from_secs(5),
        "the child's command ran on after the fan-out was taken away"
    );
    assert_eq!(
        queue.get(spawned[0].child).map(|n| n.state),
        Some(pearl_core::NodeState::Cancelled),
        "the child the human took away was reopened"
    );
}

/// The arming the runner does, from the other end: a row the human pressed on
/// while a command runs is a row no further round is spent on, and the command
/// it was in the middle of is stopped rather than run to its end. This is the
/// path a real run takes, not the registry on its own.
#[rstest]
#[tokio::test]
async fn given_a_run_whose_command_is_still_going_when_the_human_presses_then_the_round_ends_at_once()
 {
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let store = pearl_log::Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner =
        pearl_runner::Runner::new(queue.clone(), Slowy { presses: None }, store, "mock")
            .with_settings(bounded())
            .with_tools(dir.path(), Policy::Full);
    let (id, _) = queue.append("run the slow thing");

    let pressed = queue.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(150)).await;
        pressed.cancel(id).unwrap();
    });
    let began = Instant::now();
    // The row was already started, so the step picks it up as the next queued
    // one -- `start` is what the surface does when the human presses Enter.
    let _ = runner.step().await;

    assert!(
        began.elapsed() < Duration::from_secs(5),
        "the round ran on after the row was taken away"
    );
    assert_eq!(
        queue.get(id).map(|n| n.state),
        Some(pearl_core::NodeState::Cancelled),
        "the row the human pressed on was reopened"
    );
}

/// Settings with the command bound taken out of the way, so the only thing
/// that can end this round is the human's press.
fn bounded() -> Settings {
    Settings::new("mock")
}

/// Asks for one shell command that never ends, then answers. With `presses`,
/// the human's key lands while that command is running.
struct Slowy {
    presses: Option<(Queue, Arc<OnceLock<pearl_core::NodeId>>)>,
}

impl pearl_provider::Provider for Slowy {
    async fn complete(
        &self,
        _request: pearl_provider::CompletionRequest,
    ) -> Result<pearl_provider::Completion, pearl_provider::ProviderError> {
        if let Some((queue, parent)) = &self.presses {
            if let Some(parent) = parent.get() {
                let queue = queue.clone();
                let parent = *parent;
                // Pressed from a task of its own, because the press is what
                // the child's wait is asking about and the round it is in is
                // the thing being stopped.
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    queue.cancel(parent).unwrap();
                });
            }
        }
        Ok(pearl_provider::Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![pearl_provider::ToolCall {
                id: "1".into(),
                kind: "function".into(),
                function: pearl_provider::Function {
                    name: "bash".into(),
                    arguments: format!(r#"{{"command":"{}"}}"#, sleeps(30)),
                },
            }],
            usage: pearl_provider::Usage::default(),
        })
    }
}
