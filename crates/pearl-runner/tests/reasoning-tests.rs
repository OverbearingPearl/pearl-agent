//! Stories for keeping the thinking without sending it back.
//!
//! The effort knob was added and its whole output discarded. Thinking is the
//! human's to read; it is not a message the model had, and an endpoint that
//! returns it rejects it as input on the next request.

use pearl_core::{Queue};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError, Role};
use pearl_runner::Runner;
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

struct Thinker {
    calls: AtomicUsize,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Provider for Thinker {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.seen.lock().unwrap().push(
            request
                .messages
                .iter()
                .map(|m| m.content.clone())
                .collect::<Vec<_>>()
                .join("|"),
        );
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let _ = n;
        let mut c = Completion::text("the answer", "mock");
        c.reasoning = Some(String::from("WEIGHING-THE-OPTIONS"));
        Ok(c)
    }
}

fn runner(dir: &TempDir) -> Runner<Thinker> {
    agent_with_seen(dir, Arc::new(Mutex::new(Vec::new())))
}

fn agent_with_seen(dir: &TempDir, seen: Arc<Mutex<Vec<String>>>) -> Runner<Thinker> {
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    Runner::new(
        Queue::new(),
        Thinker {
            calls: AtomicUsize::new(0),
            seen,
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
}

#[rstest]
#[tokio::test]
async fn given_a_model_that_thinks_when_the_task_settles_then_the_thinking_is_on_the_node() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir);
    let (id, _) = a.queue.append("a question");
    a.run().await.unwrap();
    let node = a.queue.get(id).unwrap();
    assert_eq!(node.reasoning.as_deref(), Some("WEIGHING-THE-OPTIONS"));
    assert_eq!(node.result.as_deref(), Some("the answer"));
}

#[rstest]
#[tokio::test]
async fn given_a_recorded_thought_when_the_next_request_is_built_then_it_is_not_sent_back() {
    let dir = TempDir::new().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut a = agent_with_seen(&dir, seen.clone());
    a.queue.append("first");
    a.run().await.unwrap();
    a.queue.append("second");
    a.run().await.unwrap();
    let seen = seen.lock().unwrap();
    assert!(
        !seen.last().unwrap().contains("WEIGHING-THE-OPTIONS"),
        "the thinking went back to the endpoint: {:?}",
        seen.last()
    );
}

#[rstest]
#[tokio::test]
async fn given_a_model_that_thinks_when_the_log_is_read_then_the_thought_is_recorded() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir);
    a.queue.append("a question");
    a.run().await.unwrap();
    let entries = a.log().read().unwrap();
    assert!(
        entries
            .iter()
            .any(|e| e.role == pearl_log::Role::Reasoning && e.content.contains("WEIGHING")),
        "the thinking was not kept: {:?}",
        entries
            .iter()
            .map(|e| (e.role, e.content.clone()))
            .collect::<Vec<_>>()
    );
    let _ = Role::User;
}
