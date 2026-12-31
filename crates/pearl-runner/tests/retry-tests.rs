//! Stories for the loop's patience with a lost network: how many times it asks
//! again before it gives up, and how long it waits in between.

use pearl_core::{NodeState, Queue};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError};
use pearl_runner::Runner;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

/// A provider whose requests all fail with a lost socket, counting them. No
/// request ever reaches a first delta, so every one is eligible to be retried.
struct NeverConnects {
    calls: AtomicUsize,
}

impl Provider for NeverConnects {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(ProviderError::Transport(String::from(
            "connection reset by peer",
        )))
    }
}

/// A provider that loses the first socket and answers on the next request.
struct FailsOnceThenAnswers {
    calls: AtomicUsize,
}

impl Provider for FailsOnceThenAnswers {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Err(ProviderError::Transport(String::from(
                "connection reset by peer",
            )));
        }
        Ok(Completion::text("received", "mock"))
    }
}

#[tokio::test]
async fn given_a_network_that_is_down_when_a_row_asks_the_model_then_it_asks_seven_more_times_and_fails()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(
        Queue::new(),
        NeverConnects {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_retry_delays([0, 0, 0, 0, 0, 0, 0]);
    let (id, _) = runner.queue.append("answer it");

    runner.run().await.unwrap();

    let row = runner.queue.get(id).unwrap();
    assert_eq!(
        runner.provider().calls.load(Ordering::SeqCst),
        8,
        "the loop did not ask once and then seven more times"
    );
    assert_eq!(
        row.state,
        NodeState::Failed,
        "a row whose network never came back settled as anything but failed"
    );
    assert_eq!(
        row.notices
            .iter()
            .filter(|notice| notice.contains("asking again"))
            .count(),
        7,
        "the report did not name all seven retries: {:?}",
        row.notices
    );
    assert!(
        row.notices
            .iter()
            .any(|notice| notice.contains("retry 7/7 in 0ms")),
        "the last retry was not named with its count and wait: {:?}",
        row.notices
    );
}

#[tokio::test]
async fn given_a_network_down_for_one_request_when_a_row_asks_then_the_answer_lands_after_one_retry()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(
        Queue::new(),
        FailsOnceThenAnswers {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_retry_delays([0]);
    let (id, _) = runner.queue.append("answer it");

    runner.run().await.unwrap();

    let row = runner.queue.get(id).unwrap();
    assert_eq!(
        row.state,
        NodeState::Done,
        "one lost socket failed the row instead of being waited out"
    );
    assert!(
        row.notices
            .iter()
            .any(|notice| notice.contains("asking again, retry 1/1")),
        "the report did not say the answer came after a retry: {:?}",
        row.notices
    );
}

#[test]
fn given_the_default_patience_when_a_real_launch_is_built_then_it_outlasts_an_ordinary_outage() {
    let delays = pearl_runner::runner::RETRY_DELAYS_MS;
    let total: u64 = delays.iter().sum();
    assert!(
        delays.len() >= 6,
        "too few retries to outlast a network that takes a minute to come back"
    );
    assert!(
        total >= 60_000,
        "the whole backoff is only {total}ms, shorter than a real outage"
    );
    assert_eq!(
        delays[0], 500,
        "the first retry is no longer quick enough to hide a reset socket"
    );
}

/// A provider that builds one tool round, loses the socket on the next
/// request, and answers once the row goes on. It keeps every request so a
/// story can compare the resumed one with the one that failed.
struct LosesSocketMidConversation {
    calls: AtomicUsize,
    asked: std::sync::Mutex<Vec<CompletionRequest>>,
}

impl Provider for LosesSocketMidConversation {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        match n {
            0 => Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![pearl_provider::ToolCall {
                    id: "kept-call".into(),
                    kind: "function".into(),
                    function: pearl_provider::Function {
                        name: "read".into(),
                        arguments: r#"{"path":"kept.txt"}"#.into(),
                    },
                }],
                usage: Default::default(),
            }),
            1 => Err(ProviderError::Transport(String::from(
                "connection reset by peer",
            ))),
            _ => Ok(Completion::text("continued", "mock")),
        }
    }
}

#[tokio::test]
async fn given_a_lost_socket_when_a_row_is_retried_then_it_goes_on_with_its_own_rounds() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("kept.txt"), "KEPT-ROUND-MARKER").unwrap();
    let store = Store::open(dir.path().join("resume.jsonl")).unwrap();
    let provider = LosesSocketMidConversation {
        calls: AtomicUsize::new(0),
        asked: std::sync::Mutex::new(Vec::new()),
    };
    let mut a = Runner::new(Queue::new(), provider, store, "mock")
        .with_tools(dir.path(), pearl_sandbox::Policy::WorkspaceWrite)
        .with_retry_delays([]);
    let (id, _) = a.queue.append("finish the work");
    a.run().await.unwrap();

    let failed = a.queue.get(id).unwrap();
    assert_eq!(
        failed.state,
        NodeState::Failed,
        "a lost socket did not fail the row"
    );
    assert_eq!(failed.attempt, 0, "a first run already counted as a retry");

    a.queue.retry(id).unwrap();
    let resumed = a.queue.get(id).unwrap();
    assert_eq!(
        resumed.attempt, 0,
        "a retry of a lost socket started a fresh attempt instead of going on"
    );
    assert!(
        resumed
            .notices
            .iter()
            .any(|notice| notice.contains("earlier rounds are kept")),
        "the report did not say the retry went on: {:?}",
        resumed.notices
    );
    a.run().await.unwrap();
    assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);

    let asked = a.provider().asked.lock().unwrap();
    assert_eq!(
        asked.len(),
        3,
        "the resumed row did not ask the provider once more"
    );
    let resumed_request = &asked[2];
    // The rounds the failed request carried are the rounds the resumed one
    // carries. The one thing it does not have is the trailing live progress
    // reminder, which the loop rewrites for every round and is not the
    // conversation.
    let carried: Vec<_> = resumed_request
        .messages
        .iter()
        .map(|message| (message.role, message.content.as_str()))
        .collect();
    assert_eq!(
        carried[0].0,
        pearl_provider::Role::System,
        "the resumed request lost its system prompt"
    );
    assert_eq!(
        carried[1],
        (pearl_provider::Role::User, "finish the work"),
        "the resumed request did not start at the task it was given"
    );
    assert!(
        carried
            .iter()
            .any(|(role, content)| *role == pearl_provider::Role::Tool
                && content.contains("KEPT-ROUND-MARKER")),
        "the resumed request lost the tool round it had already run: {carried:?}"
    );
    assert!(
        carried
            .iter()
            .all(|(_, content)| !content.contains("was started over")
                && !content.contains("are not replayed")),
        "a fresh-attempt note was put in front of a row that went on: {carried:?}"
    );
}

/// A provider that starts answering, loses the wire in the middle of the
/// answer, and answers on the next request. `breaks` says how many requests
/// break after their first delta; the ones after it answer whole.
struct BreaksMidAnswer {
    breaks: usize,
    calls: AtomicUsize,
}

impl Provider for BreaksMidAnswer {
    async fn stream(
        &self,
        _request: CompletionRequest,
        on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n < self.breaks {
            on_delta(pearl_provider::Delta::Text(String::from("half an answer")));
            return Err(ProviderError::Transport(String::from(
                "error decoding response body",
            )));
        }
        Ok(Completion::text("the whole answer", "mock"))
    }
}

#[tokio::test]
async fn given_an_answer_cut_mid_stream_when_the_row_asks_then_it_asks_again_once_and_the_answer_lands()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("midstream.jsonl")).unwrap();
    let provider = BreaksMidAnswer {
        breaks: 1,
        calls: AtomicUsize::new(0),
    };
    let mut runner = Runner::new(Queue::new(), provider, store, "mock").with_retry_delays([0, 0]);
    let (id, _) = runner.queue.append("answer it");

    runner.run().await.unwrap();

    let row = runner.queue.get(id).unwrap();
    assert_eq!(
        row.state,
        NodeState::Done,
        "a wire that broke after the first delta failed the row instead of being asked again"
    );
    assert_eq!(
        runner.provider().calls.load(Ordering::SeqCst),
        2,
        "the loop did not ask exactly once more after the break"
    );
    assert!(
        row.notices
            .iter()
            .any(|notice| notice.contains("the stream broke after the answer had started")),
        "the report did not say the answer was asked again after it started: {:?}",
        row.notices
    );
    assert!(
        row.notices
            .iter()
            .all(|notice| !notice.contains("asking again, retry")),
        "a break after the first delta took the whole pre-delta ladder: {:?}",
        row.notices
    );
    let lost = row
        .bills
        .iter()
        .find(|bill| bill.note.contains("cut mid-stream"))
        .expect("the round the break lost left no bill");
    assert!(
        lost.cost.up > 0,
        "the lost round's prompt was not counted at the loop's estimate: {:?}",
        lost.cost
    );
    assert_eq!(
        lost.cost.down, 0,
        "the lost round counted an answer the endpoint never finished"
    );
    assert_eq!(
        row.bills.len(),
        2,
        "the row billed anything but the lost round and the one that answered"
    );
}

#[tokio::test]
async fn given_two_answers_cut_mid_stream_when_the_row_asks_then_it_asks_again_only_once_and_fails()
{
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("twice.jsonl")).unwrap();
    let provider = BreaksMidAnswer {
        breaks: 2,
        calls: AtomicUsize::new(0),
    };
    let mut runner = Runner::new(Queue::new(), provider, store, "mock").with_retry_delays([0, 0]);
    let (id, _) = runner.queue.append("answer it");

    runner.run().await.unwrap();

    let row = runner.queue.get(id).unwrap();
    assert_eq!(
        row.state,
        NodeState::Failed,
        "two breaks in a row settled as anything but failed"
    );
    assert_eq!(
        runner.provider().calls.load(Ordering::SeqCst),
        2,
        "the loop did not stop after one extra request past the first delta"
    );
    assert_eq!(
        row.bills.len(),
        2,
        "both lost rounds did not reach the bill"
    );
    assert_eq!(
        row.fail_kind,
        Some(pearl_core::FailKind::Environment),
        "a broken wire was recorded as the task's own failure, so R would start the rest of the row over"
    );
}
