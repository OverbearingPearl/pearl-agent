//! Stories for the whole product: the surface and the runner over one queue.
//!
//! This is the seam the per-module stories cannot see. The surface owns the
//! keys, the runner owns the work, and both are given the same queue.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::{NodeId, NodeState, Queue};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError, Usage};
use pearl_runner::Runner;
use pearl_tui::App;
use rstest::rstest;
use tempfile::TempDir;
use tokio::sync::watch;

/// Answers every request, counting them, after a pause long enough that the
/// surface can be typed into while the first task runs.
struct Talker {
    calls: Arc<AtomicUsize>,
}

impl Talker {
    fn new() -> Self {
        Self {
            calls: Arc::new(AtomicUsize::new(0)),
        }
    }
}

impl Provider for Talker {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(120)).await;
        Ok(Completion {
            content: format!("answer {n}"),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![],
            usage: Usage::default(),
        })
    }
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
}

/// What a user does with a row: type it, confirm it, and let it go.
///
/// The last key is not noise. A row a human writes waits for them, so a story
/// that types and sits back is a story where the queue does nothing.
fn written(app: &mut App, text: &str) {
    typed(app, text);
    app.handle_key(key(KeyCode::Enter));
    app.handle_key(key(KeyCode::Char(' ')));
}

async fn until(queue: &Queue, id: NodeId, want: NodeState) {
    for _ in 0..200 {
        if queue.get(id).map(|n| n.state) == Some(want) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let found = queue.get(id).map(|n| n.state);
    panic!("task never reached {want:?}: found {found:?}");
}

