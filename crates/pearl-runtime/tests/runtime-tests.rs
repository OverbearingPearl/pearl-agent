//! Stories for the runtime primitives: shared handles share one value, and
//! line claims hand each line to one worker at a time.

use pearl_runtime::{LineClaims, LineQueue, Shared, Worker, serve_lanes};
use rstest::rstest;
use std::collections::HashSet;
use std::convert::Infallible;
use std::future::Future;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[rstest]
fn given_two_clones_of_a_shared_value_when_one_writes_then_the_other_reads_it() {
    let a = Shared::new(1u32);
    let b = a.clone();
    b.transaction(|value| *value += 2);
    assert_eq!(a.read(|value| *value), 3);
}

#[rstest]
fn given_a_panicking_writer_when_the_next_reader_locks_then_the_value_is_still_usable() {
    let shared = Shared::new(String::from("kept"));
    let writer = shared.clone();
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        writer.write(|value| {
            value.push_str("!");
            panic!("writer panicked");
        });
    }));
    assert_eq!(shared.read(|value| value.clone()), "kept!");
}

/// A queue with two lines, used only to exercise claims.
struct Lines {
    rows: Mutex<Vec<(u64, Option<u64>)>>,
}

impl LineQueue for Lines {
    type Id = u64;

    fn next_queued_except(&self, busy: &HashSet<Option<u64>>) -> Option<u64> {
        let rows = self.rows.lock().unwrap();
        rows.iter()
            .find(|(_, line)| !busy.contains(line))
            .map(|(id, _)| *id)
    }

    fn line_of(&self, id: u64) -> Option<u64> {
        self.rows
            .lock()
            .unwrap()
            .iter()
            .find(|(row, _)| *row == id)
            .and_then(|(_, line)| *line)
    }
}

#[rstest]
fn given_one_line_held_when_another_worker_claims_then_it_gets_a_row_from_another_line() {
    let queue = Lines {
        rows: Mutex::new(vec![(1, Some(10)), (2, Some(20))]),
    };
    let claims = LineClaims::default();
    let first = claims.take(&queue).unwrap();
    let second = claims.take(&queue).unwrap();
    assert_ne!(first, second);
    assert!(claims.take(&queue).is_none());
    claims.put(queue.line_of(first));
    assert_eq!(claims.take(&queue).unwrap(), first);
}

/// A worker that always says it has work but never runs any.
struct Stuck {
    asked: Arc<AtomicUsize>,
}

impl Worker for Stuck {
    type Error = Infallible;

    fn ready(&self) -> bool {
        true
    }

    fn advance(&mut self) -> impl Future<Output = Result<bool, Self::Error>> + Send {
        let asked = Arc::clone(&self.asked);
        async move {
            asked.fetch_add(1, Ordering::SeqCst);
            Ok(false)
        }
    }
}

#[rstest]
#[tokio::test]
async fn given_a_worker_that_says_ready_but_runs_nothing_when_served_then_it_waits_instead_of_spinning()
 {
    let asked = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = tokio::sync::watch::channel(false);
    let worker = Stuck {
        asked: Arc::clone(&asked),
    };
    let serving = tokio::spawn(async move { serve_lanes(vec![worker], rx).await });

    tokio::time::sleep(Duration::from_millis(120)).await;
    tx.send(true).unwrap();
    serving.await.unwrap().unwrap();

    let calls = asked.load(Ordering::SeqCst);
    assert!(
        calls <= 4,
        "a worker whose advance ran nothing was asked {calls} times in 120ms"
    );
}

#[rstest]
fn given_a_line_limit_when_claims_are_taken_then_only_that_many_lines_run() {
    let queue = Lines {
        rows: Mutex::new(vec![(1, Some(10)), (2, Some(20)), (3, Some(30))]),
    };
    let claims = LineClaims::default();
    claims.set_limit(1);
    let first = claims.take(&queue).unwrap();
    assert!(
        claims.take(&queue).is_none(),
        "a second line passed the gate"
    );
    claims.set_limit(2);
    let second = claims.take(&queue).unwrap();
    assert_ne!(first, second);
    claims.set_limit(1);
    assert!(
        !claims.has_free(&queue),
        "the lowered limit still let another line in"
    );
}
