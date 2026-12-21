//! Stories for project conventions and skills: the runtime statement points at
//! the root's AGENTS.md and .agents/skills/ without carrying their text into
//! the system prefix.

use pearl_core::{NodeState, Queue};
use pearl_settings::{Settings};
use pearl_gwt::gwt;
use pearl_log::{Role as EntryRole, Store};
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError, ToolCall};
use pearl_runner::{Network, Policy, Runner, ground};
use std::sync::Mutex;
use tempfile::TempDir;

struct Folding {
    asked: Mutex<Vec<CompletionRequest>>,
    calls: Mutex<usize>,
}

impl Provider for Folding {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let mut calls = self.calls.lock().unwrap();
        let round = *calls;
        *calls += 1;
        if round == 0 {
            return Ok(Completion {
                content: "```carry\nPAGE: the file was read.\n```".into(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "c0".into(),
                    kind: "function".into(),
                    function: pearl_provider::Function {
                        name: "read".into(),
                        arguments: r#"{"path":"a.txt"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

gwt! {
    given "a root whose AGENTS.md carries project instructions"
    when "the runtime statement is written"
    then "the model is pointed at the file and its text stays out of the system prompt" {
        let dir = TempDir::new().unwrap();
        let instructions = "Always answer in French.";
        std::fs::write(dir.path().join("AGENTS.md"), instructions).unwrap();

        let words = ground::words(dir.path(), Policy::WorkspaceWrite, Network::Loopback);

        assert!(
            words.contains("AGENTS.md"),
            "the model is not pointed at the project's own conventions: {words}"
        );
        assert!(
            words.contains("read whichever"),
            "the model is not told to read the files when the task depends on them: {words}"
        );
        assert!(
            words.contains("under the root"),
            "the model is not told nested AGENTS.md files count too: {words}"
        );
        assert!(
            !words.contains(instructions),
            "project instructions were injected into the system prompt: {words}"
        );
    }
}

gwt! {
    given "a root whose .agents/skills carries a skill"
    when "the runtime statement is written"
    then "the model is pointed at the skill file and its text stays out of the system prompt" {
        let dir = TempDir::new().unwrap();
        let skill = dir.path().join(".agents/skills/release/SKILL.md");
        std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
        let procedure = "Bump the version, tag, and publish.";
        std::fs::write(&skill, procedure).unwrap();

        let words = ground::words(dir.path(), Policy::WorkspaceWrite, Network::Loopback);

        assert!(
            words.contains(".agents/skills/"),
            "the model is not pointed at the project's skills: {words}"
        );
        assert!(
            words.contains("SKILL.md"),
            "the model is not told what a skill file is called: {words}"
        );
        assert!(
            !words.contains(procedure),
            "skill contents were injected into the system prompt: {words}"
        );
    }
}

gwt! {
    #[tokio::test]
    async
    given "a row whose long history folds into a page"
    when "the request after the fold is sent"
    then "the system statement with the AGENTS.md and skill pointer is still on the wire" {
        let dir = TempDir::new().unwrap();
        let settings = Settings::new("mock");
        settings.apply("window 40000").unwrap();
        let mut store = Store::open(dir.path().join("log.jsonl")).unwrap();
        store.append_launch("").unwrap();
        let words = ground::words(dir.path(), Policy::WorkspaceWrite, Network::Loopback);
        store.append(EntryRole::System, words.clone()).unwrap();
        for n in 0..40 {
            store
                .append(EntryRole::User, format!("round {n} {}", "x".repeat(1600)))
                .unwrap();
            store.append(EntryRole::Assistant, "y".repeat(1600)).unwrap();
        }
        std::fs::write(dir.path().join("a.txt"), "alpha\n").unwrap();
        let mut runner = Runner::new(
            Queue::new(),
            Folding {
                asked: Mutex::new(Vec::new()),
                calls: Mutex::new(0),
            },
            store,
            "mock",
        )
        .with_settings(settings)
        .with_tools(dir.path(), Policy::WorkspaceWrite);
        let (id, _) = runner.queue.append("work");

        runner.run().await.unwrap();

        assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
        let asked = runner.provider().asked.lock().unwrap();
        assert!(asked.len() >= 2, "the row never folded");
        let last = asked.last().expect("a request was sent");
        let system = last
            .messages
            .first()
            .filter(|m| m.role == pearl_provider::Role::System)
            .unwrap_or_else(|| {
                panic!(
                    "the folded request has no system statement: {:?}",
                    last.messages
                        .iter()
                        .take(3)
                        .map(|m| (m.role, m.content.chars().take(60).collect::<String>()))
                        .collect::<Vec<_>>()
                )
            });
        assert_eq!(system.content, words);
        assert!(
            system.content.contains("AGENTS.md")
                && system.content.contains(".agents/skills/*/SKILL.md"),
            "the folded request lost the project pointer: {}",
            system.content
        );
    }
}
