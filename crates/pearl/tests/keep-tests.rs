//! Stories for what a one-shot run leaves behind in the directory.
//!
//! `pearl run "..."` works in a tree and writes its log there. The list it
//! worked through was never written down: the surface keeps the snapshot in
//! step with the list it is editing, and the one-shot command has no surface.
//! So a person who ran one task and then opened pearl found `no tasks yet`
//! over a log holding thirty-two entries and a finished row -- the work was
//! done, paid for, and not on the list.

use pearl_core::Queue;
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError, Usage};
use pearl_runner::{Policy, Runner};
use tempfile::TempDir;

/// A model that answers in words without touching anything.
struct Sayer;

impl Provider for Sayer {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        Ok(Completion {
            content: String::from("ninety lines of the same sentence"),
            reasoning: None,
            model: String::from("mock"),
            tool_calls: Vec::new(),
            usage: Usage::default(),
        })
    }
}

#[tokio::test]
async fn given_a_finished_one_shot_run_when_the_surface_opens_the_tree_then_the_row_is_on_the_list()
{
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("pearl-log.jsonl");
    let queue = Queue::new();
    let store = Store::open(&path).unwrap();
    let mut runner = Runner::new(queue.clone(), Sayer, store.clone(), "mock")
        .with_settings(pearl_settings::Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = queue.append("say what work.txt is");

    runner.run().await.unwrap();
    pearl_agent::keep(&queue, store.clone());

    // The launch that ran and the launch that reads are two processes: the
    // one that held the log has to let go of it before the next one opens it.
    drop(runner);
    drop(store);

    // The next launch is the surface, which resumes: it replays the log and
    // puts the list back. `no tasks yet` over a finished row is the defect.
    let reopened = Store::open(&path).unwrap();
    let list = Queue::new();
    pearl_agent::restore_queue(&reopened, &list).unwrap();

    let row = list
        .get(id)
        .expect("the row the run worked through is not on the list");
    assert_eq!(row.state, pearl_core::NodeState::Done);
    // The words are read back from the log rather than the snapshot, so the
    // list carries the row without carrying its answer twice.
    assert_eq!(
        pearl_agent::spoken(&list, id).as_deref(),
        Some("ninety lines of the same sentence")
    );
}
