//! Stories for project conventions and skills: AGENTS.md words ride in the
//! runtime statement, while a skill is only named until the `skill` tool is
//! asked for its body.

use pearl_core::{Line, NodeState, Position, Queue, Request};
use pearl_gwt::gwt;
use pearl_log::{Role as EntryRole, Store};
use pearl_provider::{Completion, CompletionRequest, Provider, ProviderError, ToolCall};
use pearl_runner::{Network, Policy, Runner, ground};
use pearl_settings::Settings;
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
    then "the instructions ride in the statement under the file they came from" {
        let dir = TempDir::new().unwrap();
        let instructions = "Always answer in French.";
        std::fs::write(dir.path().join("AGENTS.md"), instructions).unwrap();

        let words = ground::words(dir.path(), Policy::WorkspaceWrite, Network::Loopback);

        assert!(
            words.contains("AGENTS.md"),
            "the model is not told which file the instructions came from: {words}"
        );
        assert!(
            words.contains(instructions),
            "the project's instructions never reached the model: {words}"
        );
        assert!(
            words.contains("Instructions this tree carries"),
            "the carried instructions are not introduced as the tree's: {words}"
        );
    }
}

gwt! {
    given "a task whose human wrote in another language"
    when "the runtime statement is written"
    then "the answer is told to speak the language the human wrote in" {
        let dir = TempDir::new().unwrap();

        let words = ground::words(dir.path(), Policy::WorkspaceWrite, Network::Loopback);

        assert!(
            words.contains("language the human wrote in"),
            "the model is not told which language to answer in: {words}"
        );
        assert!(
            words.contains("calls no tool"),
            "the language rule replaced the answer ending: {words}"
        );
        assert!(
            words.contains("The fence tag, `left:`, `need:` and the kinds stay as written there"),
            "the language rule can translate the words a reader matches: {words}"
        );
        assert!(
            words.contains("Keep that reply to a few sentences"),
            "the answer is given no length rule: {words}"
        );
        assert!(
            !words.contains("ASD-STE100"),
            "the statement cites a standard the model may not know: {words}"
        );
        assert!(
            words.contains("the last thing in the answer is a ```next block"),
            "the answer is not told the block comes after the reply: {words}"
        );
        assert!(
            words.contains("Nothing follows the block but blank lines"),
            "the answer is not told that prose after the block loses its keys: {words}"
        );
        let reply = words.find("Write a reply that calls no tool").unwrap();
        let block = words.find("the last thing in the answer is a ```next block").unwrap();
        assert!(
            reply < block,
            "the reply rule still follows the block rule, so both read as last: {words}"
        );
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

        assert!(
            words.contains("release: cut a release"),
            "the model is not told which skills are on offer: {words}"
        );
        assert!(
            words.contains("`skill` tool"),
            "the model is not told how to ask for the skill's words: {words}"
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
    then "the system statement naming AGENTS.md and the skill tool is still on the wire" {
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
                && system.content.contains("`skill`"),
            "the folded request lost the project conventions pointer: {}",
            system.content
        );
    }
}

/// A provider that asks for the same read twice, or reads then writes then
/// reads, so the harness's repeat handling can be observed on the wire.
struct Repeats {
    asked: Mutex<Vec<CompletionRequest>>,
    calls: Mutex<usize>,
    mutate: bool,
    /// A bash command to run between the two reads, instead of the write.
    between: Option<&'static str>,
}

impl Provider for Repeats {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let mut calls = self.calls.lock().unwrap();
        let round = *calls;
        *calls += 1;
        let call = |id: &str, name: &str, arguments: &str| ToolCall {
            id: id.into(),
            kind: "function".into(),
            function: pearl_provider::Function {
                name: name.into(),
                arguments: arguments.into(),
            },
        };
        if round == 0 {
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![call(
                    "call_00_round0_read_the_whole_file",
                    "read",
                    r#"{"path":"a.txt"}"#,
                )],
                usage: Default::default(),
            });
        }
        if let Some(command) = self.between {
            if round == 1 {
                let arguments = format!(
                    r#"{{"command":{}}}"#,
                    serde_json::to_string(command).unwrap()
                );
                return Ok(Completion {
                    content: String::new(),
                    reasoning: None,
                    model: "mock".into(),
                    tool_calls: vec![call(
                        "call_01_round1_shell_between_reads",
                        "bash",
                        &arguments,
                    )],
                    usage: Default::default(),
                });
            }
            if round == 2 {
                return Ok(Completion {
                    content: String::new(),
                    reasoning: None,
                    model: "mock".into(),
                    tool_calls: vec![call(
                        "call_02_round2_read_the_whole_file",
                        "read",
                        r#"{"path":"a.txt"}"#,
                    )],
                    usage: Default::default(),
                });
            }
            return Ok(Completion::text("done", "mock"));
        }
        if self.mutate && round == 1 {
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![call(
                    "call_01_round1_write_the_new_file",
                    "write",
                    r#"{"path":"a.txt","content":"beta\n"}"#,
                )],
                usage: Default::default(),
            });
        }
        let second = if self.mutate { 2 } else { 1 };
        if round == second {
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![call(
                    "call_02_round2_read_the_whole_file",
                    "read",
                    r#"{"path":"a.txt"}"#,
                )],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

fn repeat_runner(dir: &TempDir, mutate: bool) -> Runner<Repeats> {
    repeat_runner_with(dir, mutate, None)
}

fn repeat_runner_with(
    dir: &TempDir,
    mutate: bool,
    between: Option<&'static str>,
) -> Runner<Repeats> {
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    Runner::new(
        Queue::new(),
        Repeats {
            asked: Mutex::new(Vec::new()),
            calls: Mutex::new(0),
            mutate,
            between,
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite)
}

#[tokio::test]
async fn given_the_same_read_asked_again_the_second_answer_points_at_the_first_seq() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha\nbeta\n").unwrap();
    let mut runner = repeat_runner(&dir, false);
    let (id, _) = runner.queue.append("read twice");

    runner.run().await.unwrap();

    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
    let asked = runner.provider().asked.lock().unwrap();
    let last = asked.last().expect("a final request was sent");
    let pointed: Vec<String> = last
        .messages
        .iter()
        .filter(|m| m.role == pearl_provider::Role::Tool)
        .map(|m| m.content.clone())
        .collect();
    assert!(
        pointed
            .iter()
            .any(|m| m.contains("already in this conversation at seq")),
        "the repeated read sent its whole output again: {pointed:?}"
    );
}

#[tokio::test]
async fn given_a_write_between_two_reads_the_second_read_is_not_deduplicated() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha\nbeta\n").unwrap();
    let mut runner = repeat_runner(&dir, true);
    let (id, _) = runner.queue.append("read, write, read");

    runner.run().await.unwrap();

    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
    let asked = runner.provider().asked.lock().unwrap();
    let last = asked.last().expect("a final request was sent");
    let tool_results: Vec<String> = last
        .messages
        .iter()
        .filter(|m| m.role == pearl_provider::Role::Tool)
        .map(|m| m.content.clone())
        .collect();
    assert!(
        !tool_results
            .iter()
            .any(|m| m.contains("already in this conversation at seq")),
        "a read after a write was treated as already current: {tool_results:?}"
    );
    assert!(
        tool_results.iter().any(|m| m.contains("beta")),
        "the read after the write did not show the new file: {tool_results:?}"
    );
}

#[tokio::test]
async fn given_a_read_only_shell_between_two_reads_the_second_read_still_points_at_the_first_seq() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha\nbeta\n").unwrap();
    let mut runner = repeat_runner_with(&dir, false, Some("grep -n alpha a.txt | head -5"));
    let (id, _) = runner.queue.append("read, look, read");

    runner.run().await.unwrap();

    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
    let asked = runner.provider().asked.lock().unwrap();
    let last = asked.last().expect("a final request was sent");
    let tool_results: Vec<String> = last
        .messages
        .iter()
        .filter(|m| m.role == pearl_provider::Role::Tool)
        .map(|m| m.content.clone())
        .collect();
    assert!(
        tool_results
            .iter()
            .any(|m| m.contains("already in this conversation at seq")),
        "a read-only shell command cleared the repeat memory: {tool_results:?}"
    );
}

#[tokio::test]
async fn given_a_mutating_shell_between_two_reads_the_second_read_is_not_deduplicated() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha\nbeta\n").unwrap();
    let mut runner = repeat_runner_with(&dir, false, Some("echo gamma > a.txt"));
    let (id, _) = runner.queue.append("read, write by shell, read");

    runner.run().await.unwrap();

    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
    let asked = runner.provider().asked.lock().unwrap();
    let last = asked.last().expect("a final request was sent");
    let tool_results: Vec<String> = last
        .messages
        .iter()
        .filter(|m| m.role == pearl_provider::Role::Tool)
        .map(|m| m.content.clone())
        .collect();
    assert!(
        !tool_results
            .iter()
            .any(|m| m.contains("already in this conversation at seq")),
        "a shell write left the old read current: {tool_results:?}"
    );
    assert!(
        tool_results.iter().any(|m| m.contains("gamma")),
        "the read after the shell write did not show the new file: {tool_results:?}"
    );
}

/// A provider that follows a fixed list of tool calls, one per round, then
/// answers. It lets a story observe exactly what the runner put on the wire.
struct ToolScript {
    asked: Mutex<Vec<CompletionRequest>>,
    calls: Mutex<usize>,
    steps: &'static [(&'static str, &'static str)],
}

impl Provider for ToolScript {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request);
        let mut calls = self.calls.lock().unwrap();
        let round = *calls;
        *calls += 1;
        let Some((name, arguments)) = self.steps.get(round) else {
            return Ok(Completion::text("done", "mock"));
        };
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: format!("call_{round}"),
                kind: "function".into(),
                function: pearl_provider::Function {
                    name: (*name).into(),
                    arguments: (*arguments).into(),
                },
            }],
            usage: Default::default(),
        })
    }
}

fn script_runner(
    dir: &TempDir,
    steps: &'static [(&'static str, &'static str)],
) -> Runner<ToolScript> {
    let store = Store::open(dir.path().join("log.jsonl")).unwrap();
    Runner::new(
        Queue::new(),
        ToolScript {
            asked: Mutex::new(Vec::new()),
            calls: Mutex::new(0),
            steps,
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite)
}

fn tool_said(runner: &Runner<ToolScript>) -> Vec<String> {
    let asked = runner.provider().asked.lock().unwrap();
    let last = asked.last().expect("a final request was sent");
    last.messages
        .iter()
        .filter(|m| m.role == pearl_provider::Role::Tool)
        .map(|m| m.content.clone())
        .collect()
}

#[cfg(not(windows))]
#[tokio::test]
async fn given_a_read_then_a_covered_piped_sed_the_sed_answer_points_at_the_read_seq() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha\nbeta\ngamma\n").unwrap();
    let mut runner = script_runner(
        &dir,
        &[
            ("read", r#"{"path":"a.txt"}"#),
            ("bash", r#"{"command":"sed -n '1,2p' a.txt | cat -n"}"#),
        ],
    );
    let (id, _) = runner.queue.append("read then look through sed");
    runner.run().await.unwrap();

    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
    let said = tool_said(&runner);
    assert!(
        said[1].contains("already in this conversation at seq"),
        "a covered piped sed sent the file bytes again: {said:?}"
    );
    assert!(
        !said[1].contains("read this with the read tool"),
        "a pointer and a sed nudge should not both ride on one answer: {said:?}"
    );
}

#[cfg(not(windows))]
#[tokio::test]
async fn given_a_piped_sed_read_then_a_full_read_the_read_points_at_the_sed_seq() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha\nbeta\ngamma\n").unwrap();
    let mut runner = script_runner(
        &dir,
        &[
            ("bash", r#"{"command":"sed -n '1,2p' a.txt | cat -n"}"#),
            ("read", r#"{"path":"a.txt","offset":1,"limit":2}"#),
        ],
    );
    let (id, _) = runner.queue.append("look through sed then read");
    runner.run().await.unwrap();

    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
    let said = tool_said(&runner);
    assert!(
        said[0].contains("read this with the read tool: offset 1, limit 2"),
        "a piped sed read did not get the read-tool nudge: {said:?}"
    );
    assert!(
        said[1].contains("already in this conversation at seq"),
        "the read after a covered sed read sent the same lines again: {said:?}"
    );
}

#[cfg(not(windows))]
#[tokio::test]
async fn given_a_piped_sed_read_then_a_write_then_the_same_sed_is_not_deduplicated() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha\nbeta\ngamma\n").unwrap();
    let mut runner = script_runner(
        &dir,
        &[
            ("bash", r#"{"command":"sed -n '1,2p' a.txt | cat -n"}"#),
            (
                "write",
                r#"{"path":"a.txt","content":"gamma\ndelta\nepsilon\n"}"#,
            ),
            ("bash", r#"{"command":"sed -n '1,2p' a.txt | cat -n"}"#),
        ],
    );
    let (id, _) = runner.queue.append("sed, write, sed");
    runner.run().await.unwrap();

    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
    let said = tool_said(&runner);
    assert!(
        !said[2].contains("already in this conversation at seq"),
        "a write left the old shell read current: {said:?}"
    );
    assert!(
        said[2].contains("gamma") && said[2].contains("delta"),
        "the sed after the write did not show the new file: {said:?}"
    );
}

#[tokio::test]
async fn given_a_sed_range_counted_by_wc_when_the_shell_answers_then_it_points_at_the_read_tool() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha\nbeta\ngamma\n").unwrap();
    let mut runner = script_runner(
        &dir,
        &[("bash", r#"{"command":"sed -n '1,2p' a.txt | wc -l"}"#)],
    );
    let (id, _) = runner.queue.append("count lines with sed and wc");
    runner.run().await.unwrap();

    assert_eq!(runner.queue.get(id).unwrap().state, NodeState::Done);
    let said = tool_said(&runner);
    assert!(
        said[0].contains("read this with the read tool: offset 1, limit 2"),
        "a counted sed range left the shell command looking like the only way to it: {said:?}"
    );
    assert!(
        !said[0].contains("already in this conversation at seq"),
        "a count holds no lines yet it was keyed as a read: {said:?}"
    );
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

        assert!(
            words.contains("superproject words"),
            "the superproject lost its own instructions: {words}"
        );
        assert!(
            !words.contains("submodule words"),
            "a nested checkout's instructions rode in the superproject's statement: {words}"
        );
    }
}

#[tokio::test]
async fn given_a_row_on_a_submodule_line_when_it_asks_the_model_then_its_own_instructions_ride_in_a_note()
 {
    let dir = TempDir::new().unwrap();
    let superproject = dir.path().join("super");
    let submodule = superproject.join("pkg");
    std::fs::create_dir_all(submodule.join(".git")).unwrap();
    std::fs::write(superproject.join("AGENTS.md"), "superproject words").unwrap();
    std::fs::write(submodule.join("AGENTS.md"), "submodule words").unwrap();

    let mut store = Store::open(dir.path().join("log.jsonl")).unwrap();
    store.append_launch("").unwrap();
    store
        .append(
            EntryRole::System,
            ground::words(&superproject, Policy::WorkspaceWrite, Network::Loopback),
        )
        .unwrap();
    let mut runner = Runner::new(
        Queue::new(),
        ToolScript {
            asked: Mutex::new(Vec::new()),
            calls: Mutex::new(0),
            steps: &[],
        },
        store,
        "mock",
    )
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
    let system = first
        .messages
        .iter()
        .find(|m| m.role == pearl_provider::Role::System)
        .expect("the ground is on the wire");
    assert!(
        !system.content.contains("submodule words"),
        "the launch ground carried the submodule's words: {}",
        system.content
    );
    let users: Vec<&str> = first
        .messages
        .iter()
        .filter(|m| m.role == pearl_provider::Role::User)
        .map(|m| m.content.as_str())
        .collect();
    let request_at = users
        .iter()
        .position(|m| *m == "work in the submodule")
        .expect("the request is on the wire");
    let note_at = users
        .iter()
        .position(|m| m.contains("submodule words"))
        .expect("the submodule's own contract is on the wire");
    assert!(
        note_at > request_at,
        "the submodule's contract came before the request: {users:?}"
    );
    assert_eq!(
        users
            .iter()
            .filter(|m| m.contains("submodule words"))
            .count(),
        1,
        "the submodule's contract was said more than once: {users:?}"
    );
}
