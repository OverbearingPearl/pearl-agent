//! Stories for a model that asks a human for a picture.
//!
//! Asking is not capturing. The host stops the row, says why a picture is
//! needed, and carries whatever the human attaches into the next request.

use std::sync::{Arc, Mutex};

use pearl_core::{NodeId, NodeState, Queue};
use pearl_gwt::gwt;
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, Role, ToolCall,
};
use pearl_runner::Runner;
use tempfile::TempDir;

/// A provider that asks for a picture once, then answers, keeping each request
/// it was handed so the story can read what went on the wire.
struct Asker {
    calls: Mutex<usize>,
    seen: Arc<Mutex<Vec<CompletionRequest>>>,
}

impl Provider for Asker {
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
                content: String::from(
                    "checking the screenshot.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "call_picture".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "request_image".into(),
                        arguments: r#"{"reason":"I need the screenshot of the error dialog"}"#
                            .into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion {
            content: "the dialog says the key expired".into(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: Vec::new(),
            usage: Default::default(),
        })
    }
}

/// Wait for the row to ask, then attach one picture and answer it as a human.
async fn hand_over(watching: Queue, id: NodeId, path: std::path::PathBuf) {
    for _ in 0..100 {
        if watching.get(id).map(|n| n.state) == Some(NodeState::AwaitingInput) {
            let asked = watching
                .get(id)
                .unwrap()
                .question
                .clone()
                .unwrap_or_default();
            assert!(
                asked.contains("error dialog"),
                "the row does not say why a picture is needed: {asked}"
            );
            let bytes = std::fs::read(&path).unwrap();
            let reference = pearl_image::ImageRef::new("1", &path, &bytes).unwrap();
            watching.attach_images(id, vec![reference]).unwrap();
            watching.answer(id, "图1 是这张").unwrap();
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the runner never asked for a picture");
}

gwt! {
    #[tokio::test]
    async
    given "a task that needs a screenshot it does not have"
    when "the model asks for one and the human attaches it"
    then "the next request carries the picture and the reason the model gave" {
        let dir = TempDir::new().unwrap();
        let shot = dir.path().join("error.png");
        std::fs::write(&shot, b"picture bytes").unwrap();
        let store = Store::open(dir.path().join("log.jsonl")).unwrap();
        let queue = Queue::new();
        let (id, _) = queue.append("what does the dialog say?");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut runner = Runner::new(
            queue.clone(),
            Asker {
                calls: Mutex::new(0),
                seen: seen.clone(),
            },
            store,
            "mock",
        );
        let handing = tokio::spawn(hand_over(queue.clone(), id, shot.clone()));

        runner.run().await.unwrap();
        handing.await.unwrap();

        let seen = seen.lock().unwrap();
        let next = seen.last().expect("the round after the picture");
        let with_picture: Vec<_> = next
            .messages
            .iter()
            .filter(|m| m.role == Role::User && !m.image_parts.is_empty())
            .collect();
        assert_eq!(with_picture.len(), 1, "the picture never reached the model");
        assert_eq!(with_picture[0].image_parts.len(), 1);
        assert_eq!(with_picture[0].image_parts[0].label, "1");
        assert!(
            with_picture[0].content.contains("error dialog"),
            "the model was not told why the picture was wanted: {}",
            with_picture[0].content
        );
    }
}

#[test]
fn given_a_runner_when_its_tools_are_listed_then_request_image_is_on_offer() {
    let queue = Queue::new();
    let runner = Runner::new(
        queue,
        Asker {
            calls: Mutex::new(0),
            seen: Arc::new(Mutex::new(Vec::new())),
        },
        Store::open(TempDir::new().unwrap().path().join("log.jsonl")).unwrap(),
        "mock",
    );
    assert!(
        runner
            .tool_names()
            .iter()
            .any(|name| name == "request_image"),
        "the model has no way to ask for a picture"
    );
}
