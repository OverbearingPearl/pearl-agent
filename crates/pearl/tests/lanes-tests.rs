//! Stories for work lines at the product level: work in two topics runs
//! together, while rows on one line still go one at a time.

use pearl_core::{Queue, Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError};
use pearl_runner::{Runner, WriteLane};
use pearl_sandbox::Policy;
use rstest::rstest;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tempfile::TempDir;

/// A provider that stays in the round long enough for another line to start,
/// and remembers how many rows were being answered at once.
#[derive(Clone, Default)]
struct Slow {
    active: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
}

impl Provider for Slow {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(80)).await;
        self.active.fetch_sub(1, Ordering::SeqCst);
        Ok(Completion::text("done", "mock"))
    }
}

fn runner(dir: &TempDir, slow: Slow) -> Runner<Arc<Slow>> {
    let store = Store::open(dir.path().join("lanes.jsonl")).unwrap();
    Runner::new(Queue::new(), Arc::new(slow), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_lane(WriteLane::new())
        .with_tools(dir.path(), Policy::WorkspaceWrite)
}

#[rstest]
#[tokio::test]
async fn given_two_topics_when_the_lines_are_driven_then_their_parts_run_together() {
    let dir = TempDir::new().unwrap();
    let slow = Slow::default();
    let mut runner = runner(&dir, slow.clone());
    let (a, _) = runner.queue.topic("topic a").unwrap();
    let (b, _) = runner.queue.topic("topic b").unwrap();
    runner.queue.add_child(a, "part a").unwrap();
    runner.queue.add_child(b, "part b").unwrap();

    let ran = runner.run_lanes(2).await.unwrap();

    assert_eq!(ran, 2, "one of the two lines never ran");
    assert!(
        slow.most.load(Ordering::SeqCst) >= 2,
        "two topics were answered one after another"
    );
}

#[rstest]
#[tokio::test]
async fn given_two_loose_rows_when_the_lines_are_driven_then_they_run_one_after_another() {
    let dir = TempDir::new().unwrap();
    let slow = Slow::default();
    let mut runner = runner(&dir, slow.clone());
    runner.queue.append("first loose row");
    runner.queue.append("second loose row");

    let ran = runner.run_lanes(2).await.unwrap();

    assert_eq!(ran, 2);
    assert_eq!(
        slow.most.load(Ordering::SeqCst),
        1,
        "the default line ran two rows at once"
    );
}

#[rstest]
#[tokio::test]
async fn given_two_topics_and_one_lane_when_the_lines_are_driven_then_they_run_one_after_another() {
    let dir = TempDir::new().unwrap();
    let slow = Slow::default();
    let mut runner = runner(&dir, slow.clone());
    let (a, _) = runner.queue.topic("topic a").unwrap();
    let (b, _) = runner.queue.topic("topic b").unwrap();
    runner.queue.add_child(a, "part a").unwrap();
    runner.queue.add_child(b, "part b").unwrap();

    let ran = runner.run_lanes(1).await.unwrap();

    assert_eq!(ran, 2);
    assert_eq!(
        slow.most.load(Ordering::SeqCst),
        1,
        "one lane let two topics run at once"
    );
}
