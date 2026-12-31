//! Stories for the language a row answers in: a row PEARL opened reads PEARL's
//! English wording for its task, and starts a conversation of its own, so the
//! person's own words are quoted beside it (ADR 242).

use pearl_core::node::Oneshot;
use pearl_core::{NodeState, Position, Queue, Request};
use pearl_gwt::gwt;
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use std::sync::Mutex;
use tempfile::TempDir;

/// A provider that keeps every request and answers without a tool call.
struct Recording {
    asked: Mutex<Vec<CompletionRequest>>,
}

impl Recording {
    fn new() -> Self {
        Self {
            asked: Mutex::new(Vec::new()),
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
        Ok(Completion::text("完成", "mock"))
    }
}

/// A provider that submits a oneshot row through mini-swe-agent's sentinel,
/// so the row finishes instead of failing on a reply with no tool call.
struct Submits {
    asked: Mutex<Vec<CompletionRequest>>,
}

impl Submits {
    fn new() -> Self {
        Self {
            asked: Mutex::new(Vec::new()),
        }
    }
}

impl Provider for Submits {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![pearl_provider::ToolCall {
                id: String::from("call-0"),
                kind: String::from("function"),
                function: pearl_provider::Function {
                    name: String::from("bash"),
                    arguments: r#"{"command":"echo COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT"}"#.into(),
                },
            }],
            usage: Default::default(),
        })
    }
}

fn runner<P: Provider + Send + Sync + 'static>(dir: &TempDir, provider: P) -> Runner<P> {
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    Runner::new(Queue::new(), provider, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite)
}

/// Every word of every message one request carried, joined, so a story can
/// look for a note wherever in the conversation it landed.
fn words(request: &CompletionRequest) -> String {
    request
        .messages
        .iter()
        .map(|message| message.content.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

gwt! {
    #[tokio::test]
    async
    given "a row a person wrote in Chinese"
    when "its first request is made"
    then "it carries no language note: the person's words are already the task" {
        let dir = TempDir::new().unwrap();
        let mut a = runner(&dir, Recording::new());
        let (id, _) = a.queue.append("修复合并冲突");
        a.run().await.unwrap();
        assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
        let asked = a.provider().asked.lock().unwrap();
        let first = asked.first().expect("no request reached the model");
        let said = words(first);
        assert!(said.contains("修复合并冲突"), "{said}");
        assert!(
            !said.contains("The person wrote this work in the language"),
            "a row the person wrote quoted its own words back:\n{said}"
        );
    }
}

gwt! {
    #[tokio::test]
    async
    given "a commit row PEARL opened after a row a person wrote in Chinese"
    when "the commit row asks the model"
    then "the request quotes the person's own words as the language to write in" {
        let dir = TempDir::new().unwrap();
        let mut a = runner(&dir, Recording::new());
        let (work, _) = a.queue.append("把改动提交到主线");
        let (commit, _) = a
            .queue
            .resolve_after(work, "Commit the 2 path(s) row #1 left uncommitted: a.rs, b.rs")
            .unwrap();
        a.queue.commit_of_to(commit, work).unwrap();
        a.run().await.unwrap();
        let asked = a.provider().asked.lock().unwrap();
        let said = asked
            .iter()
            .map(words)
            .find(|said| said.contains("Commit the 2 path(s) row #1 left uncommitted"))
            .expect("the commit row never asked");
        assert!(
            said.contains("[harness] The person's own words are quoted below."),
            "no language note reached the commit row:\n{said}"
        );
        assert!(
            said.contains("“把改动提交到主线”"),
            "the note did not quote the person's words:\n{said}"
        );
    }
}

gwt! {
    #[tokio::test]
    async
    given "a oneshot row whose task the person wrote in Chinese"
    when "it asks the model"
    then "the instance prompt tells it to write in the language of those words" {
        let dir = TempDir::new().unwrap();
        let mut a = runner(&dir, Submits::new());
        let (id, _) = a
            .queue
            .place(
                Request::task("修复合并冲突").with_oneshot(Oneshot::default()),
                Position::Last,
            )
            .unwrap();
        a.run().await.unwrap();
        assert_eq!(a.queue.get(id).unwrap().state, NodeState::Done);
        let asked = a.provider().asked.lock().unwrap();
        let first = asked.first().expect("the oneshot row never asked");
        let said = words(first);
        assert!(
            said.contains(
                "Write your final answer in the language of the person's words below"
            ),
            "no language clause reached the oneshot row:\n{said}"
        );
        assert!(
            !said.contains("Write your reasoning text"),
            "the language clause constrained the hidden reasoning:\n{said}"
        );
        assert!(
            said.contains("“修复合并冲突”"),
            "the clause did not quote the person's words:\n{said}"
        );
    }
}

#[tokio::test]
async fn given_an_anchor_that_is_only_a_path_then_no_language_note_is_added() {
    let dir = TempDir::new().unwrap();
    let mut a = runner(&dir, Recording::new());
    let (work, _) = a.queue.append("crates/pearl-runner/src/flows.rs");
    let (commit, _) = a
        .queue
        .resolve_after(work, "Commit the 1 path(s) row #1 left uncommitted: a.rs")
        .unwrap();
    a.queue.commit_of_to(commit, work).unwrap();
    a.run().await.unwrap();
    let asked = a.provider().asked.lock().unwrap();
    let said = asked
        .iter()
        .map(words)
        .find(|said| said.contains("Commit the 1 path(s) row #1 left uncommitted"))
        .expect("the commit row never asked");
    assert!(
        !said.contains("The person's own words are quoted below"),
        "a path-only anchor added a language note:\n{said}"
    );
}
