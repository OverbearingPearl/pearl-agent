//! Stories for fanning out from inside a round.
//!
//! The pool, the copies and the concurrent runner existed and nothing could
//! reach them: no tool offered fan-out, so a subagent was a library capability.
//! These stories are about the reach -- the model asks for children and gets
//! their answers back in the same round.

use pearl_core::{NodeId, NodeState, Queue, Settings};
use pearl_gwt::gwt;
use pearl_log::Store;
use pearl_provider::{
    Completion, CompletionRequest, Function, Provider, ProviderError, Role, ToolCall, Usage,
};
use pearl_runner::Runner;
use pearl_tools::sandbox::{Network, Policy};
use rstest::rstest;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tempfile::TempDir;

/// First round: ask for two children. Later: answer, naming what came back.
struct Fan {
    calls: AtomicUsize,
}

impl Provider for Fan {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        // A child's own round: its fresh log holds only its title, and no
        // tool result yet. Children use the same endpoint as the parent.
        let is_child = request
            .messages
            .iter()
            .any(|m| m.role == pearl_provider::Role::User && m.content.starts_with("look at"))
            && !request
                .messages
                .iter()
                .any(|m| m.role == pearl_provider::Role::Tool);
        if is_child {
            return Ok(Completion::text("CHILD-DONE", "mock"));
        }
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let asked_fan = request
            .messages
            .iter()
            .any(|m| m.role == pearl_provider::Role::Tool && m.content.contains("CHILD-DONE"));
        if n == 0 {
            return Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "f1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "subagent".into(),
                        arguments: r#"{"titles":["look at a","look at b"]}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text(
            if asked_fan {
                "SAW-CHILDREN"
            } else {
                "SAW-NOTHING"
            },
            "mock",
        ))
    }
}

/// Children whose answer takes long enough to be visible on a bill. Their
/// waits overlap; the parent's own completion is immediate.
struct SlowFan {
    calls: AtomicUsize,
}

impl Provider for SlowFan {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        let is_child = request
            .messages
            .iter()
            .any(|m| m.role == pearl_provider::Role::User && m.content.starts_with("look at"))
            && !request
                .messages
                .iter()
                .any(|m| m.role == pearl_provider::Role::Tool);
        if is_child {
            tokio::time::sleep(Duration::from_millis(200)).await;
            return Ok(Completion::text("CHILD-DONE", "mock"));
        }
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "f1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "subagent".into(),
                        arguments: r#"{"titles":["look at a","look at b"]}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

#[rstest]
fn given_the_tool_list_when_it_is_read_then_fanning_out_is_offered() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let a = Runner::new(
        Queue::new(),
        Fan {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let names: Vec<String> = a.tool_names();
    assert!(
        names.iter().any(|n| n == "subagent"),
        "fan-out was not offered: {names:?}"
    );
}

#[rstest]
fn given_a_wide_search_when_the_ground_is_read_then_fan_out_is_offered_for_the_scene() {
    let ground = pearl_runner::ground::words(
        Path::new("/work"),
        Policy::WorkspaceWrite,
        Network::Loopback,
    );
    assert!(
        ground.contains("wide search"),
        "the ground never names the scene the tool is for"
    );
    assert!(
        ground.contains("even when there is only one"),
        "the ground keeps the one-part case out of reach: {ground}"
    );
    assert!(
        !ground.contains("fill this window"),
        "the ground still makes a full window the price of entry: {ground}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_fan_out_past_the_limit_when_it_runs_then_no_children_start_and_the_cap_is_named() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let settings = Settings::new("mock");
    settings.apply("subagents 1").unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    struct Wide {
        calls: Arc<AtomicUsize>,
    }
    impl Provider for Wide {
        async fn complete(&self, _request: CompletionRequest) -> Result<Completion, ProviderError> {
            if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                return Ok(Completion {
                    content: String::from(
                        "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                    ),
                    reasoning: None,
                    model: "mock".into(),
                    tool_calls: vec![ToolCall {
                        id: "f1".into(),
                        kind: "function".into(),
                        function: Function {
                            name: "subagent".into(),
                            arguments: r#"{"titles":["look at a","look at b"]}"#.into(),
                        },
                    }],
                    usage: Default::default(),
                });
            }
            Ok(Completion::text("done", "mock"))
        }
    }
    let mut a = Runner::new(
        Queue::new(),
        Wide {
            calls: calls.clone(),
        },
        store,
        "mock",
    )
    .with_settings(settings)
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("split the work");
    a.run().await.unwrap();

    let node = a.queue.get(parent).unwrap();
    assert_eq!(node.children.len(), 0, "children started past the limit");
    let said = Store::read_view_at(&dir.path().join("s.jsonl"), None, &Default::default())
        .unwrap()
        .into_iter()
        .filter(|e| e.role == pearl_log::Role::Tool)
        .map(|e| e.content)
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        said.contains("limit is 1") && said.contains("2 children"),
        "the tool result did not name the cap: {said}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_task_that_asks_for_children_when_it_runs_then_the_children_settle() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Fan {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("split the work");
    a.run().await.unwrap();

    let node = a.queue.get(parent).unwrap();
    assert_eq!(node.children.len(), 2, "no children were created");
    for child in &node.children {
        let c = a.queue.get(*child).unwrap();
        assert_eq!(
            c.state,
            NodeState::Done,
            "child {child} never ran: {:?}",
            c.state
        );
    }
}

#[rstest]
#[tokio::test]
async fn given_a_round_that_fans_out_into_two_children_when_it_is_billed_then_the_line_names_two() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Fan {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("split the work");
    a.run().await.unwrap();

    let node = a.queue.get(parent).unwrap();
    assert_eq!(
        node.bills[0].note, "subagent +2",
        "the bill names the tool but not how many tasks it sent out"
    );
}

#[rstest]
#[tokio::test]
async fn given_children_that_take_time_when_the_parent_is_billed_then_the_wait_is_on_its_line() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        SlowFan {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("split the work");
    a.run().await.unwrap();

    let node = a.queue.get(parent).unwrap();
    assert!(
        node.bills[0].cost.ms >= 100,
        "the fan-out round billed {}ms, less than the children's wait",
        node.bills[0].cost.ms
    );
}

#[rstest]
#[tokio::test]
async fn given_children_that_answered_when_the_parent_continues_then_it_sees_their_answers() {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Fan {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("split the work");
    a.run().await.unwrap();
    let node = a.queue.get(parent).unwrap();
    assert_eq!(
        node.result.as_deref(),
        Some("SAW-CHILDREN"),
        "the answers never came back"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_fan_out_when_it_settles_then_the_workspace_is_as_the_human_left_it() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("seed.txt"), "seed").unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Fan {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    a.queue.append("split the work");
    a.run().await.unwrap();
    // Nothing of the fan-out is left standing: not a copy inside the tree
    // (which would copy itself and pollute the parent's baseline), and not the
    // shelf beside it either. Where the copies stand while they are needed is
    // the subject of the story below.
    assert!(
        !dir.path().join(".pearl-children").exists(),
        "a copy inside the workspace copies itself and pollutes the parent's baseline"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("seed.txt")).unwrap(),
        "seed",
        "the fan-out changed a file in the human's tree"
    );
    let mut names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    // One directory of the store's own, holding one log per child. The logs
    // are the record and stay -- a child's report is read back from them when
    // the directory is reopened -- but they are the store's, not the human's,
    // and a fan-out of ten must not look like ten files of litter in `ls`.
    assert_eq!(
        names,
        vec![
            "children".to_string(),
            "s.jsonl".to_string(),
            "s.lock".to_string(),
            "seed.txt".to_string()
        ],
        "the fan-out left something in the human's directory"
    );
    let logs: Vec<String> = std::fs::read_dir(dir.path().join("children"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    // A child's log and its before-snapshot: the snapshot is what a child
    // stopped before its rounds ran out is landed against when the human gives
    // it another stretch, so it belongs to the record, not to the human's
    // directory.
    assert_eq!(
        logs.len(),
        4,
        "one log and its before-snapshot per child, and no more: {logs:?}"
    );
    for name in &logs {
        assert!(
            name.ends_with(".jsonl") || name.ends_with(".base.json"),
            "the shelf holds something that is neither a log nor a before-snapshot: {name}"
        );
    }
}

/// Records what each request carried, and answers plainly.
struct Recorder {
    seen: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl Provider for Recorder {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        let text = request
            .messages
            .iter()
            .map(|m| m.content.clone())
            .collect::<Vec<_>>()
            .join("\n");
        self.seen.lock().unwrap().push(text);
        Ok(Completion::text("noted", "mock"))
    }
}

#[rstest]
#[tokio::test]
async fn given_a_nested_child_that_answered_when_the_parent_runs_then_it_reads_what_the_child_found()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut a = Runner::new(Queue::new(), Recorder { seen: seen.clone() }, store, "mock")
        .with_settings(Settings::new("mock"));
    let (parent, _) = a.queue.append("the whole");
    let (child, _) = a.queue.add_child(parent, "inspect the parser").unwrap();
    a.run().await.unwrap();

    assert_eq!(a.queue.get(child).unwrap().state, NodeState::Done);
    assert_eq!(a.queue.get(parent).unwrap().state, NodeState::Done);
    let last = seen.lock().unwrap().last().cloned().unwrap_or_default();
    assert!(
        last.contains("inspect the parser") && last.contains("noted"),
        "the parent never read its child's finding: {last}"
    );
}

// A door is read by a model deciding what to do next. "Split this task into
// child tasks that run at the same time" describes a task that is already
// several, and a model holding one task reads it as not applying -- which is
// why a night of wide searching spends its rounds in the parent, filling the
// conversation the parent has to carry for the rest of the task. The offer has
// to name what a single task saves by using it.
#[rstest]
fn given_the_doors_offered_to_a_model_when_the_fanning_one_is_read_then_it_names_what_the_reading_would_cost_here()
 {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let runner = Runner::new(
        Queue::new(),
        Fan {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_tools(dir.path(), Policy::WorkspaceWrite);

    let specs = runner.all_specs();
    let door = specs
        .iter()
        .find(|s| s.function.name == "subagent")
        .expect("no door offers a subagent");
    let said = door.function.description.to_lowercase();
    assert!(
        said.contains("out of this conversation") || said.contains("not this conversation"),
        "the door does not say where the reading stays: {said}"
    );
    assert!(
        said.contains("search") || said.contains("read"),
        "the door does not name the work it is for: {said}"
    );
}

/// The parent asks for one child; the child writes a file. What the trunk
/// holds afterwards, and what one undo does to it, is the whole story.
struct Painter {
    calls: AtomicUsize,
}

impl Provider for Painter {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        let is_child = request
            .messages
            .iter()
            .any(|m| m.role == pearl_provider::Role::User && m.content == "paint");
        if is_child {
            let wrote = request
                .messages
                .iter()
                .any(|m| m.role == pearl_provider::Role::Tool);
            if wrote {
                return Ok(Completion::text("PAINTED", "mock"));
            }
            return Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "w1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "write".into(),
                        arguments: r#"{"path":"painted.txt","content":"child was here"}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            return Ok(Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: "f1".into(),
                    kind: "function".into(),
                    function: Function {
                        name: "subagent".into(),
                        arguments: r#"{"titles":["paint"]}"#.into(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("PARENT-SAID", "mock"))
    }
}

#[rstest]
#[tokio::test]
async fn given_a_child_that_writes_a_file_when_it_settles_then_the_trunk_holds_it_and_one_undo_takes_it_back()
 {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("seed.txt"), "seed").unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Painter {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("ask for paint");
    a.run().await.unwrap();

    let painted = dir.path().join("painted.txt");
    assert_eq!(
        std::fs::read_to_string(&painted).unwrap_or_default(),
        "child was here",
        "the child's file never landed in the trunk"
    );
    assert_eq!(a.queue.get(parent).unwrap().state, NodeState::Done);

    let said = a
        .take_back(parent)
        .unwrap()
        .expect("there was nothing to undo");
    assert!(
        said.contains("taken back"),
        "the undo did not say what it did: {said}"
    );
    assert!(!painted.exists(), "one undo did not take the landing back");
}

#[rstest]
#[tokio::test]
async fn given_a_child_that_changes_a_file_the_parent_changed_when_it_settles_then_nothing_lands() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("painted.txt"), "the parent's").unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Painter {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("ask for paint");
    let spawned = a.spawn(parent, &["paint"]).unwrap();
    // The parent writes the file while the child works on its copy.
    std::fs::write(dir.path().join("painted.txt"), "the parent's rewrite").unwrap();

    a.run_children(&spawned, parent).await.unwrap();

    assert_eq!(
        std::fs::read_to_string(dir.path().join("painted.txt")).unwrap(),
        "the parent's rewrite",
        "the landing overwrote a file the parent had changed"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_child_whose_landing_is_refused_when_it_settles_then_its_copy_stays_for_recovery() {
    let outer = TempDir::new().unwrap();
    let dir = outer.path().join("work");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("painted.txt"), "the child's starting point").unwrap();
    let store = Store::open(outer.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Painter {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(&dir, Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("ask for paint");
    let spawned = a.spawn(parent, &["paint"]).unwrap();
    let copy = spawned[0].workspace.clone();
    // The trunk moves on while the child works, so its landing is refused.
    std::fs::write(dir.join("painted.txt"), "the parent's rewrite").unwrap();
    a.run_children(&spawned, parent).await.unwrap();

    assert_eq!(
        std::fs::read_to_string(dir.join("painted.txt")).unwrap(),
        "the parent's rewrite",
        "the refused landing changed the trunk"
    );
    assert!(
        copy.exists(),
        "the child's work vanished with its copy after the landing was refused"
    );
    assert_eq!(
        std::fs::read_to_string(copy.join("painted.txt")).unwrap_or_default(),
        "child was here",
        "the copy left behind does not hold what the child wrote"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_refused_landing_when_the_child_is_read_then_its_notice_shows_what_it_wrote() {
    let outer = TempDir::new().unwrap();
    let dir = outer.path().join("work");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("painted.txt"), "the child's starting point").unwrap();
    let store = Store::open(outer.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Painter {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(&dir, Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("ask for paint");
    let spawned = a.spawn(parent, &["paint"]).unwrap();
    std::fs::write(dir.join("painted.txt"), "the parent's rewrite").unwrap();
    a.run_children(&spawned, parent).await.unwrap();

    let child = spawned[0].child;
    let notices = a.queue.get(child).unwrap().notices.join(" ");
    assert!(
        notices.contains("painted.txt"),
        "the notice did not name the conflicted path: {notices}"
    );
    assert!(
        notices.contains("child was here"),
        "the notice did not show what the child wrote: {notices}"
    );
    assert!(
        notices.contains("the parent's rewrite"),
        "the notice did not show what the trunk holds: {notices}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_refused_landing_when_the_fan_out_settles_then_a_row_is_opened_to_resolve_it() {
    let outer = TempDir::new().unwrap();
    let dir = outer.path().join("work");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("painted.txt"), "the child's starting point").unwrap();
    let store = Store::open(outer.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Painter {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(&dir, Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("ask for paint");
    let spawned = a.spawn(parent, &["paint"]).unwrap();
    std::fs::write(dir.join("painted.txt"), "the parent's rewrite").unwrap();
    a.run_children(&spawned, parent).await.unwrap();

    let rows = a.queue.view();
    let resolve_row = rows
        .iter()
        .find(|n| n.title.starts_with("resolve the landing:"))
        .expect("the refused landing did not open a resolve row");
    assert_eq!(
        resolve_row.state,
        NodeState::Queued,
        "the resolve row is not queued"
    );
    assert!(
        resolve_row.title.contains("painted.txt"),
        "the resolve row did not name the conflict: {}",
        resolve_row.title
    );
    let words = resolve_row
        .steering
        .iter()
        .map(|s| s.text.clone())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        words.contains("child was here") && words.contains("the parent's rewrite"),
        "the resolve row carries no versions to decide from: {words}"
    );
}

gwt! {
    #[tokio::test]
    async
    given "desktop metadata in a child's copy that neither side holds any more"
    when "the fan-out settles"
    then "no resolve row asks about the metadata and the child's work lands" {
        let outer = TempDir::new().unwrap();
        let dir = outer.path().join("work");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".DS_Store"), "folder view state").unwrap();
        let store = Store::open(outer.path().join("s.jsonl")).unwrap();
        let mut a = Runner::new(
            Queue::new(),
            Painter { calls: AtomicUsize::new(0) },
            store,
            "mock",
        )
        .with_settings(Settings::new("mock"))
        .with_tools(&dir, Policy::WorkspaceWrite);
        let (parent, _) = a.queue.append("ask for paint");
        let spawned = a.spawn(parent, &["paint"]).unwrap();
        std::fs::remove_file(dir.join(".DS_Store")).unwrap();
        let copy_metadata = spawned[0].workspace.join(".DS_Store");
        if copy_metadata.exists() {
            std::fs::remove_file(copy_metadata).unwrap();
        }
        a.run_children(&spawned, parent).await.unwrap();
        let titles = a.queue.view().iter().map(|n| n.title.clone())
            .collect::<Vec<_>>().join(" | ");
        assert!(!titles.contains(".DS_Store"),
            "the queue asked the human to resolve desktop metadata: {titles}");
        assert_eq!(
            std::fs::read_to_string(dir.join("painted.txt")).unwrap_or_default(),
            "child was here",
            "metadata stopped the child's real work from landing"
        );
    }
}

gwt! {
    #[tokio::test]
    async
    given "a file the child dropped that the trunk dropped too"
    when "the fan-out settles"
    then "no resolve row opens and the file is not brought back" {
        let outer = TempDir::new().unwrap();
        let dir = outer.path().join("work");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old.txt"), "folded away").unwrap();
        let store = Store::open(outer.path().join("s.jsonl")).unwrap();
        let mut a = Runner::new(
            Queue::new(),
            Painter { calls: AtomicUsize::new(0) },
            store,
            "mock",
        )
        .with_settings(Settings::new("mock"))
        .with_tools(&dir, Policy::WorkspaceWrite);
        let (parent, _) = a.queue.append("ask for paint");
        let spawned = a.spawn(parent, &["paint"]).unwrap();
        std::fs::remove_file(dir.join("old.txt")).unwrap();
        std::fs::remove_file(spawned[0].workspace.join("old.txt")).unwrap();
        a.run_children(&spawned, parent).await.unwrap();
        let titles = a.queue.view().iter().map(|n| n.title.clone())
            .collect::<Vec<_>>().join(" | ");
        assert!(!titles.contains("old.txt"),
            "a path neither side held still opened a resolve row: {titles}");
        assert!(!dir.join("old.txt").exists(), "a path both sides dropped was brought back");
        assert_eq!(
            std::fs::read_to_string(dir.join("painted.txt")).unwrap_or_default(),
            "child was here",
            "the false conflict stopped the child's real work from landing"
        );
    }
}

gwt! {
    #[tokio::test]
    async
    given "a file the child wrote that the trunk wrote with the same bytes"
    when "the fan-out settles"
    then "no resolve row opens and the file holds what both sides wrote" {
        let outer = TempDir::new().unwrap();
        let dir = outer.path().join("work");
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(outer.path().join("s.jsonl")).unwrap();
        let mut a = Runner::new(
            Queue::new(),
            Painter { calls: AtomicUsize::new(0) },
            store,
            "mock",
        )
        .with_settings(Settings::new("mock"))
        .with_tools(&dir, Policy::WorkspaceWrite);
        let (parent, _) = a.queue.append("ask for paint");
        let spawned = a.spawn(parent, &["paint"]).unwrap();
        std::fs::write(dir.join("painted.txt"), "child was here").unwrap();
        a.run_children(&spawned, parent).await.unwrap();
        let titles = a.queue.view().iter().map(|n| n.title.clone())
            .collect::<Vec<_>>().join(" | ");
        assert!(!titles.contains("painted.txt"),
            "identical writes still opened a resolve row: {titles}");
        assert_eq!(
            std::fs::read_to_string(dir.join("painted.txt")).unwrap_or_default(),
            "child was here",
            "the agreed path did not hold the agreed bytes"
        );
    }
}

#[rstest]
#[tokio::test]
async fn given_two_conflicts_from_one_parent_when_both_settle_then_one_resolve_row_opens() {
    let outer = TempDir::new().unwrap();
    let dir = outer.path().join("work");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("painted.txt"), "starting point").unwrap();
    let store = Store::open(outer.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Painter {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(&dir, Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("ask for paint");
    let a_spawn = a.spawn(parent, &["paint"]).unwrap();
    std::fs::write(dir.join("painted.txt"), "the parent's rewrite").unwrap();
    a.run_children(&a_spawn, parent).await.unwrap();
    let b_spawn = a.spawn(parent, &["paint again"]).unwrap();
    std::fs::write(dir.join("painted.txt"), "the parent's second rewrite").unwrap();
    a.run_children(&b_spawn, parent).await.unwrap();

    let resolves = a
        .queue
        .view()
        .iter()
        .filter(|n| n.title.starts_with("resolve the landing:"))
        .count();
    assert_eq!(
        resolves, 1,
        "two conflicts opened {resolves} resolve rows for one parent"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_suite_that_refuses_the_change_when_a_child_settles_then_nothing_lands() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("seed.txt"), "seed").unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let settings = Settings::new("mock");
    settings
        .apply("tests echo 'test the painting failed' && exit 1")
        .unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Painter {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(settings)
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("ask for paint");
    a.run().await.unwrap();

    assert!(
        !dir.path().join("painted.txt").exists(),
        "a red suite did not stop the file landing"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("seed.txt")).unwrap(),
        "seed",
        "the refusal changed the trunk"
    );
    let child = a.queue.get(parent).unwrap().children[0];
    let notices = a.queue.get(child).unwrap().notices.join(" ");
    assert!(
        notices.contains("test the painting failed"),
        "the refusal did not name what the suite said: {notices:?}"
    );
    // The row itself may have other writes, but the landing that was refused
    // is not one of them: what it would have put back is not in the ledger.
    let undone = a.take_back(parent).unwrap().unwrap_or_default();
    assert!(
        undone.contains("0 path(s)") || undone.contains("nothing to restore"),
        "a refused landing left something to undo: {undone}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_suite_that_passes_when_a_child_settles_then_the_change_lands() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("seed.txt"), "seed").unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let settings = Settings::new("mock");
    settings.apply("tests true").unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Painter {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(settings)
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    a.queue.append("ask for paint");
    a.run().await.unwrap();

    assert_eq!(
        std::fs::read_to_string(dir.path().join("painted.txt")).unwrap_or_default(),
        "child was here",
        "a green suite still refused the landing"
    );
}

/// Writes one file, then answers: the smallest child whose work can land.
struct Writes {
    calls: AtomicUsize,
}

impl Provider for Writes {
    async fn complete(&self, request: CompletionRequest) -> Result<Completion, ProviderError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        // A summarizer opens with the rules; a child opens with the ground
        // that says where it works, which is not the summary's rules.
        let opened = request.messages.first();
        if opened.map(|m| m.role) == Some(Role::System)
            && !opened.is_some_and(|m| m.content.starts_with("You work inside"))
        {
            return Ok(Completion::text("it wrote a file", "mock"));
        }
        Ok(if n == 0 {
            Completion {
                content: String::from(
                    "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![pearl_provider::ToolCall {
                    id: "1".into(),
                    kind: "function".into(),
                    function: pearl_provider::Function {
                        name: "write".into(),
                        arguments: r#"{"path":"part.txt","content":"a part"}"#.into(),
                    },
                }],
                usage: Usage::default(),
            }
        } else {
            Completion::text("wrote part.txt", "mock")
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_a_child_that_landed_when_it_settles_then_its_copy_is_thrown_away() {
    let outer = TempDir::new().unwrap();
    let dir = outer.path().join("work");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("readme.txt"), "the human's file").unwrap();
    let store = Store::open(outer.path().join("s.jsonl")).unwrap();
    let mut a = Runner::new(
        Queue::new(),
        Writes {
            calls: AtomicUsize::new(0),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(&dir, Policy::WorkspaceWrite);
    let (parent, _) = a.queue.append("split the work");
    a.queue.start(parent).unwrap();
    let spawned = a.spawn(parent, &["write the part"]).unwrap();

    // While it is being prepared, the copy stands beside the workspace -- a
    // copy inside the workspace would copy itself and pollute the baseline.
    let copy = spawned[0].workspace.clone();
    assert!(
        copy.starts_with(outer.path().join(".pearl-children")),
        "the copy is not beside the workspace: {}",
        copy.display()
    );
    assert!(copy.join("readme.txt").exists(), "the child got no copy");

    a.run_children(&spawned, parent).await.unwrap();

    // Its work landed in the trunk, so the copy is a second workspace that
    // belongs to nobody, and the shelf it stood on goes with it.
    assert!(
        !copy.exists(),
        "the copy is still there after the child landed: {}",
        copy.display()
    );
    assert!(
        !outer.path().join(".pearl-children").exists(),
        "an empty shelf is still standing after the last copy went"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("part.txt")).unwrap(),
        "a part",
        "the copy was thrown away before its work landed in the trunk"
    );
}

/// Asks for a tool, and — the first time it is asked — takes the whole
/// fan-out away, which is a human pressing the key while the children run.
struct CancelledMidFlight {
    calls: Arc<AtomicUsize>,
    queue: Queue,
    parent: Arc<OnceLock<NodeId>>,
}

impl Provider for CancelledMidFlight {
    async fn complete(&self, _request: CompletionRequest) -> Result<Completion, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(parent) = self.parent.get() {
            // The press lands while the round is in flight; the tree walks
            // itself, so every child is settled before the next one starts.
            self.queue.cancel(*parent).unwrap();
        }
        Ok(Completion {
            content: String::from(
                "pricing the row.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
            ),
            reasoning: None,
            model: "mock".into(),
            tool_calls: vec![ToolCall {
                id: "1".into(),
                kind: "function".into(),
                function: Function {
                    name: "read".into(),
                    arguments: r#"{"path":"seed.txt"}"#.into(),
                },
            }],
            usage: Usage::default(),
        })
    }
}

#[rstest]
#[tokio::test]
async fn given_a_fan_out_taken_away_mid_round_when_its_child_would_ask_again_then_it_asks_no_more()
{
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("seed.txt"), "seed").unwrap();
    let store = Store::open(dir.path().join("s.jsonl")).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let queue = Queue::new();
    let parent = Arc::new(OnceLock::new());
    let mut a = Runner::new(
        queue.clone(),
        CancelledMidFlight {
            calls: calls.clone(),
            queue: queue.clone(),
            parent: parent.clone(),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::ReadOnly);
    let (root, _) = a.queue.append("split the work");
    a.queue.start(root).unwrap();
    parent.set(root).unwrap();
    let spawned = a.spawn(root, &["work that will not finish"]).unwrap();

    // A fan-out called off is not a failure of the fan-out: the rows already
    // say what happened, so the round it was called from carries on.
    let settled = a.run_children(&spawned, root).await.unwrap();
    assert_eq!(settled, 1, "the child never came back");

    // One request and no more. Without the check the child asked, and paid,
    // until its round budget ran out: the most expensive thing a cancel could
    // be pressed on.
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "a child taken away kept asking the model"
    );
    let child = a.queue.get(spawned[0].child).unwrap();
    assert_eq!(child.state, NodeState::Cancelled, "the row was reopened");
    // The rounds it did are kept in its own log, and the log says why they
    // stop: a row that ends on a tool call with no word after it reads as work
    // still going on.
    let own = std::fs::read_to_string(&spawned[0].log).unwrap();
    assert!(
        own.contains("took this task away"),
        "the child's log does not say it was called off: {own}"
    );
    // A cancelled child's work does not land, and its copy -- the whole tree --
    // is not left behind for a task nobody wants any more.
    assert!(
        !spawned[0].workspace.exists(),
        "the copy of a cancelled child was left on the machine"
    );
}
