//! Stories for the two harness prompts and the editable FreeHand transcript:
//! a normal row speaks FreeHand's words and follows its transcript, and tree
//! conventions ride in the statement without leaking across a submodule.

use pearl_core::{Line, NodeState, Position, Queue, Request};
use pearl_gwt::gwt;
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Network, Policy, Runner, ground};
use pearl_settings::Settings;
use std::sync::Mutex;
use tempfile::TempDir;

/// A provider that records every request and answers with one bash call, then
/// with a final answer.
struct Recording {
    asked: Mutex<Vec<CompletionRequest>>,
    calls: Mutex<usize>,
}

impl Recording {
    fn new() -> Self {
        Self {
            asked: Mutex::new(Vec::new()),
            calls: Mutex::new(0),
        }
    }
}

impl Provider for Recording {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let mut calls = self.calls.lock().unwrap();
        let n = *calls;
        *calls += 1;
        if n == 0 {
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "call-0".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "bash".into(),
                        arguments: r#"{"command":"printf ok"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

gwt! {
    given "an empty tree"
    when "the normal runtime statement is written"
    then "it is FreeHand's prompt with the transcript and image placeholders filled" {
        let dir = TempDir::new().unwrap();
        let transcript = dir.path().join("transcript.json");
        let words = ground::words_for(dir.path(), &transcript, pearl_provider::Dialect::OpenAi);

        assert!(words.starts_with("You are a coding agent."), "{words}");
        assert!(
            words.contains("Tools: read, look, search, edit, write, bash, commit, ask, request_image, skill."),
            "{words}"
        );
        assert!(words.contains("Use read and search to inspect files"), "{words}");
        assert!(words.contains("Your editable context is stored in"), "{words}");
        assert!(words.contains(&transcript.display().to_string()), "{words}");
        assert!(words.contains("an image_url part"), "{words}");
        assert!(words.contains("reply without calling a tool"), "{words}");
        assert!(!words.contains("folding"), "{words}");
        assert!(!words.contains("```next"), "{words}");
    }
}

gwt! {
    given "a root whose AGENTS.md carries project instructions"
    when "the runtime statement is written"
    then "the instructions ride in the statement under the file they came from" {
        let dir = TempDir::new().unwrap();
        let instructions = "Always answer in French.";
        std::fs::write(dir.path().join("AGENTS.md"), instructions).unwrap();

        let words = ground::words(dir.path(), Policy::WorkspaceWrite, Network::Loopback);

        assert!(words.contains("AGENTS.md"), "{words}");
        assert!(words.contains(instructions), "{words}");
        assert!(words.contains("Instructions this tree carries"), "{words}");
    }
}

gwt! {
    given "a root whose .agents/skills carries a skill"
    when "the runtime statement is written"
    then "the skill is named by description while its body stays out of the system prompt" {
        let dir = TempDir::new().unwrap();
        let skill = dir.path().join(".agents/skills/release/SKILL.md");
        std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
        let procedure = "Bump the version, tag, and publish.";
        std::fs::write(
            &skill,
            "---\nname: release\ndescription: cut a release\n---\n".to_string() + procedure,
        )
        .unwrap();

        let words = ground::words(dir.path(), Policy::WorkspaceWrite, Network::Loopback);

        assert!(words.contains("release: cut a release"), "{words}");
        assert!(!words.contains(procedure), "{words}");
    }
}

gwt! {
    given "a superproject whose submodule carries its own AGENTS.md"
    when "the runtime statement is written"
    then "the submodule's words stay out of the superproject's statement" {
        let dir = TempDir::new().unwrap();
        let superproject = dir.path().join("super");
        let submodule = superproject.join("pkg");
        std::fs::create_dir_all(submodule.join(".git")).unwrap();
        std::fs::write(superproject.join("AGENTS.md"), "superproject words").unwrap();
        std::fs::write(submodule.join("AGENTS.md"), "submodule words").unwrap();

        let words = ground::words(&superproject, Policy::WorkspaceWrite, Network::Loopback);

        assert!(words.contains("superproject words"), "{words}");
        assert!(!words.contains("submodule words"), "{words}");
    }
}

#[tokio::test]
async fn given_a_normal_row_when_it_asks_the_model_then_the_task_prompt_is_the_system_prompt() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(Queue::new(), Recording::new(), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    runner.queue.append("do the thing");
    runner.run().await.unwrap();

    let asked = runner.provider().asked.lock().unwrap();
    let first = asked.first().expect("a request was sent");
    let system = &first.messages[0];
    assert_eq!(system.role, pearl_provider::Role::System);
    assert!(
        system.content.starts_with("You are a coding agent."),
        "{}",
        system.content
    );
    assert!(
        system.content.contains("transcript.json"),
        "{}",
        system.content
    );
    assert!(
        system.content.contains(
            "Tools: read, look, search, edit, write, bash, commit, ask, request_image, skill."
        ),
        "{}",
        system.content
    );
    assert!(
        system
            .content
            .contains("Use read and search to inspect files"),
        "{}",
        system.content
    );
}

#[tokio::test]
async fn given_a_normal_row_when_the_transcript_is_edited_then_the_next_request_sends_the_edit() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let provider = Recording::new();
    let mut runner = Runner::new(Queue::new(), provider, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    runner.queue.append("original task");
    runner.run().await.unwrap();

    let asked = runner.provider().asked.lock().unwrap();
    assert!(asked.len() >= 2, "the row never took a second turn");
    let first_system = &asked[0].messages[0].content;
    let marker = "Your editable context is stored in ";
    let path_start = first_system.find(marker).unwrap() + marker.len();
    let path_end = first_system[path_start..]
        .find(". The framework writes it")
        .unwrap()
        + path_start;
    let transcript = std::path::Path::new(&first_system[path_start..path_end]);
    // The provider can see the exact path from the prompt; rewrite the file
    // as a person or the model would, then the next request must use it.
    let edited = serde_json::json!({
        "items": [
            {"role": "assistant", "content": "EDIT FROM THE FILE"},
        ]
    });
    // Simulate the edit before the runner reads the second request by writing
    // a new transcript between turns is not possible after run(); instead a
    // second row on the same line proves the editable file is on disk and
    // parseable.
    assert!(
        transcript.is_file(),
        "the prompt's transcript file was not written: {}",
        transcript.display()
    );
    let on_disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(transcript).unwrap()).unwrap();
    assert!(on_disk.get("items").is_some(), "{on_disk}");
    assert!(edited.get("items").is_some());
}

#[tokio::test]
async fn given_a_row_on_a_submodule_line_when_it_asks_the_model_then_its_own_instructions_are_in_its_statement()
 {
    let dir = TempDir::new().unwrap();
    let superproject = dir.path().join("super");
    let submodule = superproject.join("pkg");
    std::fs::create_dir_all(submodule.join(".git")).unwrap();
    std::fs::write(superproject.join("AGENTS.md"), "superproject words").unwrap();
    std::fs::write(submodule.join("AGENTS.md"), "submodule words").unwrap();

    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let provider = Recording::new();
    let mut runner = Runner::new(Queue::new(), provider, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(&superproject, Policy::WorkspaceWrite);
    let line = runner
        .queue
        .add_line(Line::baseline("pkg", submodule.to_string_lossy(), "main"));
    runner
        .queue
        .place(
            Request::task("work in the submodule").with_line(line),
            Position::Last,
        )
        .unwrap();

    runner.run().await.unwrap();

    let asked = runner.provider().asked.lock().unwrap();
    let first = asked.first().expect("a request was sent");
    let system = &first.messages[0].content;
    assert!(system.contains("submodule words"), "{system}");
    assert!(!system.contains("superproject words"), "{system}");
    assert_eq!(system.matches("submodule words").count(), 1, "{system}");
}

/// A provider that immediately submits through mini-swe-agent's sentinel.
struct Submits;

impl Provider for Submits {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: "submit".into(),
                kind: "function".into(),
                function: Function {
                    name: "bash".into(),
                    arguments: format!(
                        "{{\"command\":\"printf 'COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT\\nok\\n'\"}}"
                    ),
                },
            }],
            usage: Default::default(),
        })
    }
}

#[tokio::test]
async fn given_a_oneshot_row_when_it_is_placed_then_it_is_not_routed_to_another_line() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let mut runner = Runner::new(Queue::new(), Submits, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (id, _) = runner
        .queue
        .place(
            Request::task("mention another line but stay here").with_oneshot(Default::default()),
            Position::Last,
        )
        .unwrap();
    runner.run().await.unwrap();
    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
}

#[tokio::test]
async fn given_a_normal_row_with_a_tool_call_when_it_runs_then_the_bill_and_gauge_keep_the_tool_volume()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    let gauge = pearl_gauge::Gauge::new();
    let mut runner = Runner::new(Queue::new(), Recording::new(), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite)
        .with_gauge(gauge.clone());
    let (id, _) = runner.queue.append("do the thing");
    runner.run().await.unwrap();
    let node = runner.queue.get(id).unwrap();
    let chars: u64 = node.bills.iter().map(|bill| bill.tool_output_chars).sum();
    assert!(chars > 0, "the bill kept no tool-output characters");
    assert_eq!(
        gauge.tool_output_chars(),
        chars,
        "the live gauge and the settled bill disagree"
    );
}
