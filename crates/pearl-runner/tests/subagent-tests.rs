//! Stories for subagents: a node fans out into derived runs that settle
//! back as queue events while the human keeps one focus. Each story fails
//! without the fan-out it names.

use pearl_core::{Gauge, NodeState, Queue, Settings};
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, Role, ToolCall, Usage,
};
use pearl_runner::{Runner, ToolRegistry};
use pearl_tools::sandbox::Policy;
use rstest::rstest;
use std::sync::Mutex;
use tempfile::TempDir;

/// A provider that answers with a fixed string, so the loop is testable
/// offline and every subagent settles deterministically.
struct Fixed(&'static str);

impl Provider for Fixed {
    async fn complete(&self, _request: CompletionRequest) -> Result<Completion, ProviderError> {
        Ok(Completion {
            content: self.0.to_string(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![],
            usage: Default::default(),
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_running_parent_when_spawn_then_children_have_their_own_logs() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("parent.jsonl")).unwrap();
    let mut a = Runner::new(Queue::new(), Fixed("ok"), store, "mock");
    let (parent, _) = a.queue.append("the big task");
    a.queue.start(parent).unwrap();
    let spawned = a.spawn(parent, &["part A", "part B"]).unwrap();
    assert_eq!(spawned.len(), 2);
    // Each child is a node under the parent, with a distinct log file.
    for s in &spawned {
        assert_eq!(a.queue.get(s.child).unwrap().parent, Some(parent));
        assert!(s.log.exists());
        assert_ne!(s.log, dir.path().join("parent.jsonl"));
    }
    assert_ne!(spawned[0].log, spawned[1].log);
}

#[rstest]
#[tokio::test]
async fn given_fanned_out_parent_when_children_settle_then_parent_finishes() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("parent.jsonl")).unwrap();
    let mut a = Runner::new(Queue::new(), Fixed("done"), store, "mock");
    let (parent, _) = a.queue.append("the big task");
    a.queue.start(parent).unwrap();
    let spawned = a.spawn(parent, &["part A", "part B"]).unwrap();
    // The parent records its result but cannot finish while children run.
    a.queue.complete(parent, "orchestrated").unwrap();
    assert_eq!(a.queue.get(parent).unwrap().state, NodeState::Running);
    // The children run the way a fan-out runs them, and settle.
    assert_eq!(a.run_children(&spawned, parent).await.unwrap(), 2);
    for s in &spawned {
        assert_eq!(a.queue.get(s.child).unwrap().state, NodeState::Done);
    }
    // The last child settling lets the waiting parent finish.
    assert_eq!(a.queue.get(parent).unwrap().state, NodeState::Done);
}

#[rstest]
#[tokio::test]
async fn given_fan_out_when_children_run_then_human_focus_stays_on_parent() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("parent.jsonl")).unwrap();
    let mut a = Runner::new(Queue::new(), Fixed("done"), store, "mock");
    let (parent, _) = a.queue.append("the big task");
    a.queue.start(parent).unwrap();
    a.queue.focus_on(parent).unwrap();
    let spawned = a.spawn(parent, &["part A", "part B"]).unwrap();
    a.run_children(&spawned, parent).await.unwrap();
    // Execution fanned out; attention did not. One focus, on the parent.
    assert_eq!(a.queue.focus(), Some(parent));
}

#[rstest]
#[tokio::test]
async fn given_subagent_when_it_runs_then_its_log_is_separate_from_parent() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("parent.jsonl")).unwrap();
    let mut a = Runner::new(Queue::new(), Fixed("child answer"), store, "mock");
    let (parent, _) = a.queue.append("parent task");
    a.queue.start(parent).unwrap();
    let spawned = a.spawn(parent, &["child task"]).unwrap();
    let s = &spawned[0];
    a.run_children(&spawned, parent).await.unwrap();
    // The child's answer is in the child's log, not the parent's.
    let child_entries = Store::open(&s.log).unwrap().read().unwrap();
    assert!(child_entries.iter().any(|e| e.content == "child answer"));
    let parent_entries = a.log().read().unwrap();
    assert!(!parent_entries.iter().any(|e| e.content == "child answer"));
}

/// Every round a child buys is a row in the child's own log, owned by the
/// child, exactly as a round the human's row buys is a row in the parent's.
/// The report of a fan-out is read back from there: a child whose rounds were
/// only charged to the queue, never written, reports nothing but its answer.
#[rstest]
#[tokio::test]
async fn given_a_child_when_it_answers_then_its_own_log_carries_what_the_round_cost() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("parent.jsonl")).unwrap();
    let mut a = Runner::new(Queue::new(), Fixed("part done"), store, "mock");
    let (parent, _) = a.queue.append("the big task");
    a.queue.start(parent).unwrap();
    let spawned = a.spawn(parent, &["part A"]).unwrap();
    a.run_children(&spawned, parent).await.unwrap();

    let own = Store::open(&spawned[0].log).unwrap().read().unwrap();
    let bills: Vec<&pearl_log::Entry> = own
        .iter()
        .filter(|e| e.role == pearl_log::Role::Bill)
        .collect();
    assert_eq!(bills.len(), 1, "the round the child bought left no row");
    assert_eq!(
        bills[0].task,
        Some(spawned[0].child.to_string()),
        "the child's bill is not owned by the child, so no report reads it"
    );
    // The parent's log is the parent's conversation. A child's rounds do not
    // appear in it, or the parent pays for two reports of the same work.
    let ours = a.log().read().unwrap();
    assert!(
        !ours.iter().any(|e| e.role == pearl_log::Role::Bill
            && e.task.as_deref() == Some(spawned[0].child.to_string().as_str())),
        "the child's bill was written into the parent's log"
    );
}

/// Every round is billed the same way: what the endpoint served from cache is
/// part of the bill. A child's prompt is charged at the same price as its
/// parent's, so the saving has to reach the child's row and the directory's
/// reading, not stop at the gauge's memory.
struct Serving;

impl Provider for Serving {
    async fn complete(&self, _request: CompletionRequest) -> Result<Completion, ProviderError> {
        Ok(Completion {
            content: "part done".into(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![],
            usage: Usage {
                prompt_tokens: 1000,
                completion_tokens: 5,
                cached_tokens: 900,
                ..Usage::default()
            },
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_a_child_round_the_endpoint_served_from_cache_when_it_is_billed_then_the_row_keeps_the_saving()
 {
    let dir = TempDir::new().unwrap();
    let gauge = Gauge::new();
    let store = Store::open(dir.path().join("parent.jsonl")).unwrap();
    let mut a = Runner::new(Queue::new(), Serving, store, "mock").with_gauge(gauge.clone());
    let (parent, _) = a.queue.append("the big task");
    a.queue.start(parent).unwrap();
    let spawned = a.spawn(parent, &["part A"]).unwrap();
    a.run_children(&spawned, parent).await.unwrap();

    let cost = a.queue.get(spawned[0].child).unwrap().cost;
    assert_eq!(
        cost.cached,
        900,
        "the child's row says its whole prompt was new, so the fan-out \
         reads as the most expensive thing in the window: {}",
        cost.describe()
    );
    assert!(
        cost.describe().contains("↑100+900"),
        "the row does not carry the split it was billed on: {}",
        cost.describe()
    );
    assert!(
        gauge.cost().describe().contains("↑100+900"),
        "the directory's bill counts the child's prompt as all new: {}",
        gauge.cost().describe()
    );
}

/// First round: ask to write a file. Later: answer as if it had.
struct Writer;

impl Provider for Writer {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        let tried = request
            .messages
            .iter()
            .any(|m| m.role == pearl_provider::Role::Tool);
        if !tried {
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "w1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "write".into(),
                        arguments: r#"{"path":"out.txt","content":"child work"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("wrote it", "mock"))
    }
}

#[rstest]
#[tokio::test]
async fn given_a_read_only_launch_when_a_child_tries_to_write_then_the_copy_stays_clean() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("seed.txt"), "seed").unwrap();
    let store = Store::open(dir.path().join("parent.jsonl")).unwrap();
    let mut a = Runner::new(Queue::new(), Writer, store, "mock")
        .with_tools(dir.path(), pearl_tools::sandbox::Policy::ReadOnly);
    let (parent, _) = a.queue.append("the big task");
    a.queue.start(parent).unwrap();
    let spawned = a.spawn(parent, &["part A"]).unwrap();
    a.run_children(&spawned, parent).await.unwrap();
    let copy = spawned[0].workspace.clone();
    assert!(
        !copy.join("out.txt").exists(),
        "a child wrote into a copy that never lands: {}",
        copy.display()
    );
    let log = std::fs::read_to_string(&spawned[0].log).unwrap();
    assert!(
        log.contains("read-only"),
        "the child was not refused; its log says:\n{log}"
    );
}

#[rstest]
fn given_a_read_only_workspace_when_its_tools_are_listed_then_no_writer_is_offered() {
    let dir = TempDir::new().unwrap();
    let tools = ToolRegistry::new(dir.path(), pearl_tools::sandbox::Policy::ReadOnly);
    let names: Vec<String> = tools
        .specs()
        .iter()
        .map(|s| s.function.name.clone())
        .collect();
    assert!(
        !names
            .iter()
            .any(|n| n == "write" || n == "edit" || n == "revert_bash"),
        "a read-only registry offers a writer it can only refuse: {names:?}"
    );
    assert!(
        names.iter().any(|n| n == "read"),
        "a read-only registry is still the reader: {names:?}"
    );
}

/// A child reads the same file thirty times. Its rounds are its own
/// conversation, and the older outputs of that conversation are a line each,
/// exactly as they are on the parent's -- a fan-out exists to spend less, so a
/// child that re-sent all thirty outputs every round spent more than the one
/// row it was meant to save.
struct ReadALot {
    asked: Mutex<Vec<CompletionRequest>>,
}

impl ReadALot {
    fn new() -> Self {
        Self {
            asked: Mutex::new(Vec::new()),
        }
    }
}

impl Provider for ReadALot {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        self.asked.lock().unwrap().push(request.clone());
        let child = request
            .messages
            .iter()
            .any(|m| m.role == Role::User && m.content == "read it");
        if child {
            let seen = request
                .messages
                .iter()
                .filter(|m| m.role == Role::Tool)
                .count();
            if seen < 30 {
                let verb = if cfg!(windows) { "type" } else { "cat" };
                return Ok(Completion {
                    content: String::new(),
                    reasoning: None,
                    model: "mock".into(),
                    tool_calls: vec![ToolCall {
                        id: format!("t{seen}"),
                        kind: "function".into(),
                        function: Function {
                            name: "bash".into(),
                            arguments: format!(r#"{{"command":"{verb} work.txt"}}"#),
                        },
                    }],
                    usage: Default::default(),
                });
            }
            return Ok(Completion::text("read it all", "mock"));
        }
        if request
            .messages
            .iter()
            .any(|m| m.role == Role::Tool && m.content.contains("read it all"))
        {
            return Ok(Completion::text("done", "mock"));
        }
        Ok(Completion {
            content: String::new(),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: "s1".into(),
                kind: "function".into(),
                function: Function {
                    name: "subagent".into(),
                    arguments: r#"{"titles":["read it"]}"#.into(),
                },
            }],
            usage: Default::default(),
        })
    }
}

/// What a notice says once the hour it happened at is behind it.
fn after_the_clock(line: &str) -> &str {
    match line.split_once(' ') {
        Some((when, rest)) if when.len() == 5 && when.as_bytes()[2] == b':' => rest,
        _ => line,
    }
}

#[rstest]
#[tokio::test]
async fn given_a_child_that_reads_the_same_file_when_it_keeps_going_then_its_older_outputs_are_a_line()
 {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("work.txt"), "abcdefghij\n".repeat(60)).unwrap();
    let store = Store::open(dir.path().join("parent.jsonl")).unwrap();
    let mut a = Runner::new(Queue::new(), ReadALot::new(), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("read the file until you know it");
    a.queue.start(parent).unwrap();
    let spawned = a.spawn(parent, &["read it"]).unwrap();
    a.run_children(&spawned, parent).await.unwrap();
    assert_eq!(
        a.queue.get(spawned[0].child).unwrap().state,
        NodeState::Done
    );

    let asked = a.provider().asked.lock().unwrap();
    let last_child = asked
        .iter()
        .filter(|r| {
            r.messages
                .iter()
                .any(|m| m.role == Role::User && m.content == "read it")
        })
        .filter(|r| r.messages.iter().filter(|m| m.role == Role::Tool).count() == 30)
        .next_back()
        .expect("the child never reached its thirtieth round");
    let outputs: Vec<&str> = last_child
        .messages
        .iter()
        .filter(|m| m.role == Role::Tool)
        .map(|m| m.content.as_str())
        .collect();
    assert_eq!(outputs.len(), 30, "the child's outputs went missing");
    assert!(
        outputs[0].starts_with("[folded:"),
        "the child sent its first output whole on its thirtieth round: {}",
        outputs[0]
    );
    let notices = &a.queue.get(spawned[0].child).unwrap().notices;
    let said = notices
        .iter()
        .find(|n| n.contains("results: folded"))
        .expect("the child folded its history and never said so");
    assert!(
        after_the_clock(said).starts_with("round "),
        "the child folded its history and did not say when or in which round: {said}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_child_when_it_asks_then_it_is_told_where_it_works_and_that_it_is_a_child() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("work.txt"), "abcdefghij\n".repeat(60)).unwrap();
    let store = Store::open(dir.path().join("parent.jsonl")).unwrap();
    let mut a = Runner::new(Queue::new(), ReadALot::new(), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("read the file until you know it");
    a.queue.start(parent).unwrap();
    let spawned = a.spawn(parent, &["read it"]).unwrap();
    a.run_children(&spawned, parent).await.unwrap();

    let asked = a.provider().asked.lock().unwrap();
    let first = asked
        .iter()
        .find(|r| {
            r.messages
                .iter()
                .any(|m| m.role == Role::User && m.content == "read it")
        })
        .expect("the child was never asked");
    let ground = first
        .messages
        .first()
        .filter(|m| m.role == Role::System)
        .expect("the child was born without the words a task is born with");
    assert!(
        ground.content.starts_with("You work inside"),
        "the child is not told where it works: {}",
        ground.content
    );
    assert!(
        ground.content.contains("You are a child task"),
        "the child is not told what it is: {}",
        ground.content
    );
    assert!(
        !ground.content.contains("subagent tool"),
        "the child is offered a tool it does not have: {}",
        ground.content
    );
    assert!(
        ground.content.contains("belong in one message"),
        "the child is not told to ask for its reads together: {}",
        ground.content
    );
}

#[rstest]
#[tokio::test]
async fn given_a_child_when_it_is_born_then_it_is_told_which_tool_each_kind_of_work_belongs_to() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("work.txt"), "abcdefghij\n".repeat(60)).unwrap();
    let store = Store::open(dir.path().join("parent.jsonl")).unwrap();
    let mut a = Runner::new(Queue::new(), ReadALot::new(), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("read the file until you know it");
    a.queue.start(parent).unwrap();
    let spawned = a.spawn(parent, &["read it"]).unwrap();
    a.run_children(&spawned, parent).await.unwrap();

    let asked = a.provider().asked.lock().unwrap();
    let first = asked
        .iter()
        .find(|r| {
            r.messages
                .iter()
                .any(|m| m.role == Role::User && m.content == "read it")
        })
        .expect("the child was never asked");
    let ground = first
        .messages
        .first()
        .filter(|m| m.role == Role::System)
        .expect("the child was born without the words a task is born with");
    assert!(
        ground.content.contains("a cd prefix is never needed"),
        "the child is not told the shell already runs in the root, so it pays \
         for a cd prefix on every command: {}",
        ground.content
    );
    assert!(
        ground.content.contains("belong to read and search"),
        "the child is not told the shell is the wrong tool for reading and \
         finding: {}",
        ground.content
    );
    assert!(
        ground.content.contains("not a shell redirect"),
        "the child is not told writing belongs to the write tool: {}",
        ground.content
    );
}
