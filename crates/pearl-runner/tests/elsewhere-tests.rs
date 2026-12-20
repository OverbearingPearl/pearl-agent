//! Stories for what a running row is told about another line's writes. A
//! long row can span many rounds while a second topic changes the trunk. The
//! reader must hear about that write in the round after it lands, not only in
//! the note it was given when the row began.

use pearl_core::{NodeState, Queue, Settings};
use pearl_log::{Role, Store};
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use pearl_tools::Ops;
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

/// A provider that writes through a second task after the first round, then
/// lets the row answer. Every request it was asked is kept so a story can read
/// what the model would have read on each round.
struct MidRowWriter {
    ops: Ops,
    dir: std::path::PathBuf,
    round: AtomicUsize,
    asked: Arc<Mutex<Vec<CompletionRequest>>>,
}

impl Provider for MidRowWriter {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let n = self.round.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            // The other line writes while the first round is being answered.
            // The next round is the first chance to say so.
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
        }
        if n == 2 {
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

fn said(request: &CompletionRequest) -> String {
    request
        .messages
        .iter()
        .map(|m| m.content.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[rstest]
#[tokio::test]
async fn given_a_line_wrote_mid_row_when_the_next_round_is_asked_then_the_reader_hears_about_it() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha\n").unwrap();
    let ops = Ops::new();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let provider = MidRowWriter {
        ops: ops.clone(),
        dir: dir.path().to_path_buf(),
        round: AtomicUsize::new(0),
        asked: asked.clone(),
    };
    let mut runner = Runner::new(Queue::new(), provider, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite)
        .with_ops(ops);
    let (topic, _) = runner.queue.topic("a topic").unwrap();
    let (id, _) = runner
        .queue
        .add_child(topic, "read a.txt and answer")
        .unwrap();
    runner.run().await.unwrap();
    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);

    let asked = asked.lock().unwrap();
    let second = said(&asked[1]);
    assert!(
        second.contains("elsewhere in this workspace, other work changed")
            && second.contains("theirs.txt"),
        "the round after another line wrote did not name the path: {second}"
    );
    // The note enters the log once, at the round the write arrived, not once
    // per round after: a writer that never stops must not make the reader pay
    // for the same sentence again and again. The wire carries it forward in
    // every later request -- that is the history, not a new injection.
    let log = runner.log().read().unwrap();
    let notes: Vec<_> = log
        .iter()
        .filter(|entry| entry.content.contains("elsewhere in this workspace"))
        .collect();
    assert_eq!(notes.len(), 1, "the write was reported more than once");
    assert_eq!(
        notes[0].role,
        Role::Note,
        "a harness note was stored as the human's turn: {:?}",
        notes[0].role
    );
}
