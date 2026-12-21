//! Stories for the row PEARL opened itself: it goes on until the block it ends
//! with names nothing left to do, rather than handing its gaps back on keys.

use pearl_core::{Queue};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError};
use pearl_runner::Runner;
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

/// A provider whose first answer is plain, its second ends with a `next`
/// block naming one move, and every answer after that is plain again.
struct Two {
    calls: AtomicUsize,
}

const WITH_A_MOVE: &str =
    "went as far as I could.\n\n```next\nleft: the rest of the work\nfix: do the thing\n```";

impl Provider for Two {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let round = self.calls.fetch_add(1, Ordering::SeqCst);
        if round == 1 {
            return Ok(Completion::text(WITH_A_MOVE, "mock"));
        }
        Ok(Completion::text("done", "mock"))
    }
}

#[rstest]
#[tokio::test]
async fn given_a_row_pearl_opened_whose_answer_still_names_a_move_when_it_ends_then_the_move_is_a_row()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Two {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"));

    let (mine, _) = a.queue.append("do the work");
    // The row PEARL opened on the human's row: nothing typed it.
    let (ours, _) = a.queue.continue_after(mine, "the first move").unwrap();
    assert!(a.queue.get(ours).unwrap().opened_after.is_some());

    a.run().await.unwrap();

    let next = a
        .queue
        .all_nodes()
        .into_iter()
        .find(|n| n.title == "do the thing")
        .expect("the move the answer named did not become a row of its own");
    assert_eq!(next.opened_after, Some(ours));
    // The block came out of the answer, so the row that ended it offers no key
    // for work that is already a row.
    let answer = a.queue.get(ours).unwrap().result.unwrap_or_default();
    assert!(!answer.contains("```next"), "the block stayed: {answer}");
}
