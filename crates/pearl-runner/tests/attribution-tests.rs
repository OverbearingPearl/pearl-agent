//! Stories for who owns a change in the report. A topic is a serial line of
//! work, but two topics share one trunk: when one line writes a path while
//! another line is reading, the reader's report must not claim that write.
//! The ledger knows which task made each write; the tree does not.

use pearl_core::{NodeState, Queue};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use pearl_tools::Ops;
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

/// A provider that writes a file through a second task between two rounds,
/// then lets the row answer. The write is real, so a whole-tree comparison
/// sees it; it belongs to another task, so the ledger does not give it to
/// this row. That gap is the defect these stories pin down.
struct Intruder {
    ops: Ops,
    dir: std::path::PathBuf,
    round: AtomicUsize,
    asked: Arc<Mutex<Vec<CompletionRequest>>>,
}

impl Provider for Intruder {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let n = self.round.fetch_add(1, Ordering::SeqCst);
        if n == 1 {
            let path = self.dir.join("theirs.txt");
            std::fs::write(&path, "bravo\n").unwrap();
            let op = self.ops.next_op();
            self.ops.record_file(
                op,
                "other-topic",
                "write theirs.txt",
                path,
                None,
                b"bravo\n".to_vec(),
            );
            return Ok(Completion::text("answered", "mock"));
        }
        let call = ToolCall {
            id: format!("c{n}"),
            kind: "function".into(),
            function: Function {
                name: "read".into(),
                arguments: r#"{"path":"a.txt"}"#.into(),
            },
        };
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![call],
            usage: Default::default(),
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_another_line_wrote_a_file_while_this_row_read_when_the_row_settles_then_its_report_names_only_its_own_paths()
 {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha\n").unwrap();
    let ops = Ops::new();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let provider = Intruder {
        ops: ops.clone(),
        dir: dir.path().to_path_buf(),
        round: AtomicUsize::new(0),
        asked: asked.clone(),
    };
    let mut runner = Runner::new(Queue::new(), provider, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite)
        .with_ops(ops);
    let (id, _) = runner.queue.append("read a.txt and answer");
    runner.run().await.unwrap();

    let row = runner.queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        row.changed,
        Some(0),
        "a row that only read claimed the tree moved: {:?}",
        row.changed_paths
    );
    assert!(
        !row.changed_paths.iter().any(|p| p.contains("theirs.txt")),
        "the report gave this row a write another line made: {:?}",
        row.changed_paths
    );
}
