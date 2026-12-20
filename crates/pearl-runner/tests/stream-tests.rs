//! Stories for the streaming path: timing lands on the bill, and a retry
//! stops once the endpoint has started answering.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use pearl_core::Queue;
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Delta, Provider, ProviderError, Usage};
use pearl_runner::Runner;
use rstest::rstest;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

/// A provider that streams two pieces, sleeps between them so the clock has
/// something to measure, and can be told to fail before or after its first
/// delta.
struct Streaming {
    attempts: AtomicUsize,
    fail_before_delta: bool,
    fail_after_delta: bool,
}

impl Streaming {
    fn new() -> Self {
        Self {
            attempts: AtomicUsize::new(0),
            fail_before_delta: false,
            fail_after_delta: false,
        }
    }
}

impl Provider for Streaming {
    async fn stream(
        &self,
        _request: CompletionRequest,
        on_delta: &mut (dyn FnMut(Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let attempt = self.attempts.fetch_add(1, Ordering::SeqCst);
        if self.fail_before_delta && attempt == 0 {
            return Err(ProviderError::Transport(String::from("lost socket")));
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
        on_delta(Delta::Text(String::from("Hel")));
        if self.fail_after_delta && attempt == 0 {
            return Err(ProviderError::Transport(String::from("dropped mid-stream")));
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
        on_delta(Delta::Text(String::from("lo")));
        tokio::time::sleep(Duration::from_millis(40)).await;
        Ok(Completion {
            content: String::from("Hello"),
            reasoning: None,
            model: String::from("mock"),
            tool_calls: vec![],
            usage: Usage {
                prompt_tokens: 10,
                completion_tokens: 4,
                ..Usage::default()
            },
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_a_provider_that_streams_its_answer_when_one_task_runs_then_the_bill_carries_the_first_token_wait_and_generation_span()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(Queue::new(), Streaming::new(), store, "mock");
    let (id, _) = runner.queue.append("say hello");
    runner.step().await.unwrap();

    let node = runner.queue.get(id).expect("the task vanished");
    assert_eq!(node.state, pearl_core::NodeState::Done);
    let cost = node.cost;
    let ttft = cost.ttft_ms.expect("the bill has no first-token time");
    let decode = cost.gen_ms.expect("the bill has no generation span");
    assert!(
        ttft >= 20,
        "the first-token wait was not measured: {ttft}ms"
    );
    assert!(
        decode >= 50,
        "the generation span was not measured between the first and the last delta: {decode}ms"
    );
    assert_eq!(cost.down, 4, "the output tokens were lost");
    assert_eq!(node.bills.len(), 1);
}

#[rstest]
#[tokio::test]
async fn given_a_provider_that_loses_the_socket_before_its_first_delta_when_one_task_runs_then_the_request_is_retried_once_and_succeeds()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut provider = Streaming::new();
    provider.fail_before_delta = true;
    let mut runner = Runner::new(Queue::new(), provider, store, "mock");
    let (id, _) = runner.queue.append("say hello");
    runner.step().await.unwrap();

    assert_eq!(
        runner.provider().attempts.load(Ordering::SeqCst),
        2,
        "a failure before any delta was not retried"
    );
    let node = runner.queue.get(id).expect("the task vanished");
    assert_eq!(node.state, pearl_core::NodeState::Done);
    assert!(node.cost.ttft_ms.is_some());
}

/// A lost socket must not be silent. The human waits through the backoff, so
/// the row has to say so while it waits -- an eye watching the queue during the
/// run sees a line about the retry, not just "asking the model" and then the
/// endpoint's own error. The eye is another task, like the surface's draw loop.
#[rstest]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn given_a_lost_socket_before_the_first_delta_when_the_round_is_retried_then_the_row_says_it_is_asking_again()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    let mut provider = Streaming::new();
    provider.fail_before_delta = true;
    let mut runner = Runner::new(queue.clone(), provider, store, "mock");
    let (id, _) = runner.queue.append("say hello");

    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let eye = queue.clone();
    let watching = tokio::spawn(async move {
        loop {
            if let Some(node) = eye.get(id) {
                if let Some(act) = node.activity {
                    let mut seen = sink.lock().unwrap();
                    if seen.last() != Some(&act) {
                        seen.push(act);
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    });

    runner.step().await.unwrap();
    watching.abort();

    let acts = seen.lock().unwrap().clone();
    assert!(
        acts.iter().any(|act| act.contains("retry 1/3")),
        "the retry was invisible to the human: {acts:?}"
    );
    assert!(
        acts.iter().any(|act| act.contains("lost socket")),
        "the line did not say what went wrong: {acts:?}"
    );
    let node = runner.queue.get(id).expect("the task vanished");
    assert_eq!(node.state, pearl_core::NodeState::Done);
}

#[rstest]
#[tokio::test]
async fn given_a_provider_that_drops_after_its_first_delta_when_one_task_runs_then_the_round_ends_without_a_second_request()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut provider = Streaming::new();
    provider.fail_after_delta = true;
    let mut runner = Runner::new(Queue::new(), provider, store, "mock");
    let (id, _) = runner.queue.append("say hello");
    runner.step().await.unwrap();

    assert_eq!(
        runner.provider().attempts.load(Ordering::SeqCst),
        1,
        "the request was repeated after content had already arrived"
    );
    let node = runner.queue.get(id).expect("the task vanished");
    assert_eq!(node.state, pearl_core::NodeState::Failed);
}
