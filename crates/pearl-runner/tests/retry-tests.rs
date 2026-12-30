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
