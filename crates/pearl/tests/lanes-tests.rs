//! Stories for work lines at the product level: work in two topics runs
//! together, while rows on one line still go one at a time.

use pearl_core::{Queue};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError};
use pearl_runner::{Policy, Runner};
use rstest::rstest;
use std::path::Path;
use std::process::Command;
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

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "tester")
        .env("GIT_AUTHOR_EMAIL", "tester@example.com")
        .env("GIT_COMMITTER_NAME", "tester")
        .env("GIT_COMMITTER_EMAIL", "tester@example.com")
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("a.txt"), "base").unwrap();
    git(dir.path(), &["add", "a.txt"]);
    git(dir.path(), &["commit", "-qm", "base"]);
    dir
}

fn runner(dir: &TempDir, slow: Slow) -> Runner<Arc<Slow>> {
    let store = Store::open(dir.path().join("lanes.jsonl")).unwrap();
    Runner::new(Queue::new(), Arc::new(slow), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite)
}

#[rstest]
#[tokio::test]
async fn given_two_loose_rows_when_the_lines_are_driven_then_they_run_one_after_another() {
    let dir = repo();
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

