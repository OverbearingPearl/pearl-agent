//! Stories for the `skill` tool: the ground lists a skill by name, and the
//! body comes back when the work asks for it by name.

use std::sync::{Arc, Mutex};

use pearl_core::Queue;
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, Role, ToolCall,
};
use pearl_runner::Runner;
use tempfile::TempDir;

/// A provider that asks for a skill by name once, then answers, keeping each
/// request it was handed so the story can read what went on the wire.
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
                content: String::from(
                    "I will read the commit skill.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "call_skill".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "skill".into(),
                        arguments: r#"{"name":"commit"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion {
            content: "the paths are named".into(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: Vec::new(),
            usage: Default::default(),
        })
    }
}

#[tokio::test]
async fn given_a_task_that_asks_for_a_skill_when_the_round_answers_then_the_body_comes_back() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(root.join(".agents/skills/commit")).unwrap();
    std::fs::write(
        root.join(".agents/skills/commit/SKILL.md"),
        "---\nname: commit\ndescription: commit with named paths\n---\nnever use git commit -a\n",
    )
    .unwrap();

    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let queue = Queue::new();
    queue.append("commit the change");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut runner = Runner::new(
        queue.clone(),
        Reader {
            calls: Mutex::new(0),
            seen: seen.clone(),
        },
        store,
        "mock",
    )
    .with_tools(&root, pearl_runner::Policy::WorkspaceWrite);

    runner.run().await.unwrap();

    let seen = seen.lock().unwrap();
    let after = seen
        .iter()
        .find(|request| {
            request
                .messages
                .iter()
                .any(|m| m.role == Role::Tool && m.content.contains("never use git commit -a"))
        })
        .unwrap_or_else(|| {
            panic!(
                "the skill's body never reached the model; {} requests were made",
                seen.len()
            )
        });
    let result = after
        .messages
        .iter()
        .find(|m| m.role == Role::Tool && m.content.contains("never use git commit -a"))
        .unwrap();
    assert!(
        result.content.contains("# skill: commit"),
        "the answer is not the named skill's: {}",
        result.content
    );
}

#[test]
fn given_a_runner_when_its_tools_are_listed_then_skill_is_on_offer() {
    let queue = Queue::new();
    let runner = Runner::new(
        queue,
        Reader {
            calls: Mutex::new(0),
            seen: Arc::new(Mutex::new(Vec::new())),
        },
        Store::open(TempDir::new().unwrap().path().join("log.jsonl")).unwrap(),
        "mock",
    );
    assert!(
        runner.tool_names().iter().any(|name| name == "skill"),
        "the model has no way to read a skill the ground named"
    );
}
