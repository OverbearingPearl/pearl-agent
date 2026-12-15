//! Stories for a request the endpoint will not take, and what the row keeps.
//!
//! The window being full is the one reading of the endpoint that is not a
//! guess, and the row survives it by asking again with less in hand. There are
//! two ways to have less in hand: fold the older outputs to a line each, or
//! leave whole rounds out of the request. Folding is the one that keeps the
//! work -- a line still says which command produced it and what it was about --
//! and leaving a round out costs the row the tool call and the answer, which it
//! then has to run again. The retry must therefore fold first, and drop only
//! what folding could not bring under.

use pearl_core::{NodeState, Queue, Settings};
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, RefusalKind, ToolCall,
};
use pearl_runner::{Policy, Runner};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

/// A model that reads a big file five times and then answers, asked through an
/// endpoint that will not take more than thirty thousand characters.
struct Full {
    rounds: AtomicUsize,
    asked: Arc<Mutex<Vec<usize>>>,
}

impl Full {
    fn weigh(request: &CompletionRequest) -> usize {
        request.messages.iter().map(|m| m.content.len()).sum()
    }
}

impl Provider for Full {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        // Read the file in the shell this platform runs. `head` is an MSYS
        // program on Windows and the sandbox cannot start it, so the story
        // would ask for five small errors and never reach the window.
        let verb = if cfg!(windows) {
            "type"
        } else {
            "head -c 9000"
        };
        let size = Self::weigh(&request);
        self.asked.lock().unwrap().push(size);
        if size > 30_000 {
            return Err(ProviderError::Refused {
                status: 400,
                message: String::from(
                    "This model's maximum context length is 128000 tokens. \
                     However, you requested too many tokens.",
                ),
                kind: RefusalKind::ContextOverflow,
            });
        }
        let round = self.rounds.fetch_add(1, Ordering::SeqCst);
        if round >= 5 {
            return Ok(Completion::text(
                "work.txt is the same line a thousand times.",
                "mock",
            ));
        }
        Ok(Completion {
            content: String::from(
                "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
            ),
            reasoning: None,
            model: String::from("mock"),
            tool_calls: vec![ToolCall {
                id: format!("c{round}"),
                kind: String::from("function"),
                function: Function {
                    name: String::from("bash"),
                    arguments: json!({"command": format!("{verb} work.txt")}).to_string(),
                },
            }],
            usage: Default::default(),
        })
    }
}

#[tokio::test]
async fn given_a_request_the_window_will_not_take_when_the_row_tries_again_then_the_lines_carry_it_and_no_round_is_left_out()
 {
    let dir = TempDir::new().unwrap();
    let work = "x".repeat(9_000);
    std::fs::write(dir.path().join("work.txt"), work).unwrap();
    let queue = Queue::new();
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let mut runner = Runner::new(
        queue.clone(),
        Full {
            rounds: AtomicUsize::new(0),
            asked: asked.clone(),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = queue.append("read work.txt and say what it is");

    runner.run().await.unwrap();

    let node = queue.get(id).expect("the row is on the list");
    assert_eq!(node.state, NodeState::Done, "{:?}", node.state);
    // The endpoint refused, and the row read it as a full window rather than
    // as a fault.
    assert!(
        node.cost.window_full >= 1,
        "the refusal was not read as a full window: {:?}",
        node.cost
    );
    // The retry had less in hand, and the less was lines rather than rounds.
    assert!(
        node.cost.folded >= 1,
        "the retry did not fold the older outputs: {:?}",
        node.cost
    );
    assert_eq!(
        node.cost.left_out, 0,
        "the retry threw whole rounds away where a line would have done: {:?}",
        node.cost
    );
    // The request that followed the refusal carried a stub and still carried
    // the newest output whole, so the row could read what it had just found.
    let asked = asked.lock().unwrap();
    let refused = asked
        .iter()
        .position(|size| *size > 30_000)
        .expect("the story's premise is gone: nothing was refused");
    let after = *asked
        .get(refused + 1)
        .expect("the retry never reached the endpoint");
    assert!(
        after <= 30_000,
        "the retry was refused too: {after} characters ({asked:?})"
    );
}
