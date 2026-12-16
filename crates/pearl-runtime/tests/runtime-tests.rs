//! Stories for the runtime primitives: shared handles share one value, and
//! line claims hand each line to one worker at a time.

use pearl_runtime::{LineClaims, LineQueue, Shared};
use rstest::rstest;
use std::sync::Mutex;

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

    fn next_queued_except(&self, busy: &[Option<u64>]) -> Option<u64> {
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
