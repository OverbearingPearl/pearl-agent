//! Stories for a model that reads the live surface.
//!
//! The tool is the host's, like `request_image`: it answers from the feed the
//! running surface publishes, and a launch with no surface does not offer it.

use std::sync::{Arc, Mutex};

use pearl_core::{NodeId, Queue};
use pearl_gwt::gwt;
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, Role, ToolCall,
};
use pearl_runner::{Runner, SurfaceRead};
use tempfile::TempDir;

/// A provider that reads the surface once, then answers, keeping each request
/// it was handed so the story can read what went on the wire.
struct Reader {
    calls: Mutex<usize>,
    seen: Arc<Mutex<Vec<CompletionRequest>>>,
}

impl Provider for Reader {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.seen.lock().unwrap().push(request);
        let mut calls = self.calls.lock().unwrap();
        *calls += 1;
        if *calls == 1 {
            return Ok(Completion {
                content: String::from("looking at the screen."),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "call_surface".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "surface".into(),
                        arguments: r#"{"part":"all"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion {
            content: "the title is cut at the right edge".into(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: Vec::new(),
            usage: Default::default(),
        })
    }
}

fn reader(seen: &Arc<Mutex<Vec<CompletionRequest>>>) -> Reader {
    Reader {
        calls: Mutex::new(0),
        seen: seen.clone(),
    }
}

gwt! {
    #[tokio::test]
    async
    given "a running surface attached to the loop"
    when "the model asks for the live surface"
    then "the next request carries the frame and the report the surface published" {
        let dir = TempDir::new().unwrap();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let queue = Queue::new();
        let _: (NodeId, _) = queue.append("fix the header truncation");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let surface: SurfaceRead = Arc::new(|part| {
            Ok(format!(
                "surface 100x18 view=normal\nlive {part} frame\nanswer line 60"
            ))
        });
        let mut runner = Runner::new(queue, reader(&seen), store, "mock").with_surface(surface);

        runner.run().await.unwrap();

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2, "the loop did not finish in two rounds");
        let listed = &seen[0];
        assert!(
            listed.tools.iter().any(|t| t.name == "surface"),
            "the surface tool was not on offer: {:?}",
            listed.tools.iter().map(|t| &t.name).collect::<Vec<_>>()
        );
        let next = seen.last().unwrap();
        let answer = next
            .messages
            .iter()
            .find(|m| m.role == Role::Tool)
            .expect("the surface answer never reached the model");
        assert!(answer.content.contains("live all frame"), "{}", answer.content);
        assert!(answer.content.contains("answer line 60"), "{}", answer.content);
    }
}

gwt! {
    #[tokio::test]
    async
    given "a loop with no surface attached"
    when "the model tries the surface tool anyway"
    then "the answer says no live surface is attached instead of inventing one" {
        let dir = TempDir::new().unwrap();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let queue = Queue::new();
        let _: (NodeId, _) = queue.append("fix the header truncation");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let surface: SurfaceRead = Arc::new(|_| Err(String::from("no frame has been drawn yet")));
        let mut runner = Runner::new(queue, reader(&seen), store, "mock").with_surface(surface);

        runner.run().await.unwrap();

        let seen = seen.lock().unwrap();
        let next = seen.last().unwrap();
        let answer = next
            .messages
            .iter()
            .find(|m| m.role == Role::Tool)
            .expect("the surface answer never reached the model");
        assert!(
            answer.content.contains("surface: no frame has been drawn yet"),
            "a failed read did not explain itself: {}",
            answer.content
        );
    }
}

#[test]
fn given_a_loop_with_no_surface_when_its_tools_are_listed_then_surface_is_not_on_offer() {
    let queue = Queue::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let runner = Runner::new(
        queue,
        reader(&seen),
        Store::open(TempDir::new().unwrap().path().join("log.jsonl")).unwrap(),
        "mock",
    );
    assert!(
        !runner.tool_names().iter().any(|name| name == "surface"),
        "a one-shot loop offered a tool it cannot answer"
    );
}
