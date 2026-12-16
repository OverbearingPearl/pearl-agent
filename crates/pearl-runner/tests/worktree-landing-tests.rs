//! A worktree comes home through one visible row. The files move only after
//! each path is checked against the base, and the move is one undo.

use pearl_core::{NodeState, Queue};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::Runner;
use pearl_sandbox::Policy;
use pearl_tools::{Ops, worktree};
use rstest::rstest;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

struct Never;

impl Provider for Never {
    async fn complete(&self, _: CompletionRequest) -> Result<Completion, ProviderError> {
        Err(ProviderError::Transport(
            "the landing row asked the model".into(),
        ))
    }
}

/// Git refuses the verbatim prefix `canonicalize` puts on Windows paths.
fn for_git(path: &std::path::Path) -> String {
    let text = path.to_string_lossy().into_owned();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text
    }
}

/// A git call for the story's own repository, not the hook's repository.
fn git_command() -> std::process::Command {
    let mut command = std::process::Command::new("git");
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
    ] {
        command.env_remove(key);
    }
    for (key, _) in std::env::vars() {
        if key.starts_with("GIT_CONFIG_KEY_") || key.starts_with("GIT_CONFIG_VALUE_") {
            command.env_remove(key);
        }
    }
    command
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let out = git_command()
        .arg("-C")
        .arg(for_git(dir))
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[rstest]
#[tokio::test]
async fn given_a_topic_with_work_in_its_tree_when_the_landing_row_runs_then_the_trunk_takes_it_as_one_undo()
 {
    let dir = TempDir::new().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.name", "Pearl Test"]);
    git(&root, &["config", "user.email", "pearl@example.test"]);
    std::fs::write(root.join("a.txt"), "before").unwrap();
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-qm", "first"]);
    let made = worktree::create(&root, "landing-1").unwrap();
    std::fs::write(made.path.join("a.txt"), "from the worktree").unwrap();

    let queue = Queue::new();
    let store = Store::open(root.join("log.jsonl")).unwrap();
    let ops = Ops::new();
    let mut runner = Runner::new(queue.clone(), Never, store, "mock")
        .with_tools(&root, Policy::WorkspaceWrite)
        .with_ops(ops.clone());
    let (topic, _) = queue.topic("in its own tree").unwrap();
    queue
        .bind_worktree(topic, made.path.to_string_lossy(), root.to_string_lossy())
        .unwrap();
    let (row, _) = queue
        .continue_after(topic, format!("land worktree: in its own tree {topic}"))
        .unwrap();

    runner.run().await.unwrap();

    assert_eq!(queue.get(row).unwrap().state, NodeState::Done);
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "from the worktree",
        "the landing did not move the work into the trunk"
    );
    assert!(queue.worktree_of(topic).is_none(), "the topic stayed bound");
    assert!(!made.path.exists(), "the landed worktree was left behind");
    ops.take_back(&row.to_string())
        .expect("the landing cannot be taken back");
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "before",
        "one undo did not restore the trunk"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_path_moved_in_the_trunk_when_the_worktree_lands_then_nothing_is_overwritten() {
    let dir = TempDir::new().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.name", "Pearl Test"]);
    git(&root, &["config", "user.email", "pearl@example.test"]);
    std::fs::write(root.join("a.txt"), "before").unwrap();
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-qm", "first"]);
    let made = worktree::create(&root, "landing-2").unwrap();
    std::fs::write(made.path.join("a.txt"), "from the worktree").unwrap();
    std::fs::write(root.join("a.txt"), "from the trunk").unwrap();

    let queue = Queue::new();
    let store = Store::open(root.join("log.jsonl")).unwrap();
    let mut runner =
        Runner::new(queue.clone(), Never, store, "mock").with_tools(&root, Policy::WorkspaceWrite);
    let (topic, _) = queue.topic("in its own tree").unwrap();
    queue
        .bind_worktree(topic, made.path.to_string_lossy(), root.to_string_lossy())
        .unwrap();
    let (row, _) = queue
        .continue_after(topic, format!("land worktree: in its own tree {topic}"))
        .unwrap();

    runner.run().await.unwrap();

    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "from the trunk",
        "a landing overwrote a write that came after the base"
    );
    assert!(
        queue.worktree_of(topic).is_some(),
        "a refused landing lost its tree"
    );
    let report = queue.get(row).unwrap().result.unwrap_or_default();
    assert!(
        report.contains("not landed") && report.contains("a.txt"),
        "the refusal does not say what happened: {report}"
    );
    assert!(
        queue
            .view()
            .iter()
            .any(|n| n.title.starts_with("resolve the worktree landing:")),
        "a conflict opened no row for the human to read"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_clean_path_beside_a_conflict_when_the_worktree_lands_then_the_clean_path_crosses_and_the_conflict_stays()
 {
    let dir = TempDir::new().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.name", "Pearl Test"]);
    git(&root, &["config", "user.email", "pearl@example.test"]);
    std::fs::write(root.join("a.txt"), "before").unwrap();
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-qm", "first"]);
    let made = worktree::create(&root, "landing-3").unwrap();
    std::fs::write(made.path.join("a.txt"), "from the worktree").unwrap();
    std::fs::write(made.path.join("b.txt"), "a clean addition").unwrap();
    std::fs::write(root.join("a.txt"), "from the trunk").unwrap();

    let queue = Queue::new();
    let store = Store::open(root.join("log.jsonl")).unwrap();
    let ops = Ops::new();
    let mut runner = Runner::new(queue.clone(), Never, store, "mock")
        .with_tools(&root, Policy::WorkspaceWrite)
        .with_ops(ops.clone());
    let (topic, _) = queue.topic("in its own tree").unwrap();
    queue
        .bind_worktree(topic, made.path.to_string_lossy(), root.to_string_lossy())
        .unwrap();
    let (row, _) = queue
        .continue_after(topic, format!("land worktree: in its own tree {topic}"))
        .unwrap();

    runner.run().await.unwrap();

    assert_eq!(
        std::fs::read_to_string(root.join("b.txt")).unwrap(),
        "a clean addition",
        "a path nobody else touched stayed in the worktree"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "from the trunk",
        "the conflicted path was overwritten"
    );
    assert!(
        queue.worktree_of(topic).is_some(),
        "a refused landing lost its tree"
    );
    let report = queue.get(row).unwrap().result.unwrap_or_default();
    assert!(
        report.contains("not landed") && report.contains("a.txt"),
        "the refusal does not name the path it kept: {report}"
    );
    assert!(
        queue
            .view()
            .iter()
            .any(|n| n.title.starts_with("resolve the worktree landing:")),
        "a conflict opened no row for the human to read"
    );
    ops.take_back(&row.to_string())
        .expect("the clean half of a refused landing cannot be taken back");
    assert!(
        !root.join("b.txt").exists(),
        "one undo left the clean addition behind"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "from the trunk",
        "one undo reached a path the landing never wrote"
    );
}

/// A provider that writes the resolved file in whichever tree the row runs
/// in, then answers. It only runs for a resolve row; landing rows are
/// mechanical and never call the model.
struct Resolver {
    calls: AtomicUsize,
}

impl Resolver {
    fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
        }
    }
}

impl Provider for Resolver {
    async fn complete(&self, _: CompletionRequest) -> Result<Completion, ProviderError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) % 2 == 0 {
            return Ok(Completion {
                content: String::from(
                    "resolving the conflict.\n\n```plan\nrounds: 2\ntokens: 12k\nminutes: 1\n```",
                ),
                reasoning: None,
                model: String::new(),
                tool_calls: vec![ToolCall {
                    id: String::from("1"),
                    kind: String::from("function"),
                    function: Function {
                        name: String::from("write"),
                        arguments: String::from(
                            "{\"path\":\"a.txt\",\"content\":\"resolved in the worktree\"}",
                        ),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("resolved", "mock"))
    }
}

fn landing_title(topic: pearl_core::NodeId, n: usize) -> String {
    format!("land worktree: pass {n} {topic}")
}

#[rstest]
#[tokio::test]
async fn given_a_clean_path_landed_beside_a_conflict_when_it_changes_again_then_the_second_landing_takes_it()
 {
    let dir = TempDir::new().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.name", "Pearl Test"]);
    git(&root, &["config", "user.email", "pearl@example.test"]);
    std::fs::write(root.join("a.txt"), "before").unwrap();
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-qm", "first"]);
    let made = worktree::create(&root, "landing-again").unwrap();
    std::fs::write(made.path.join("a.txt"), "from the worktree").unwrap();
    std::fs::write(made.path.join("b.txt"), "first landing").unwrap();
    std::fs::write(root.join("a.txt"), "from the trunk").unwrap();

    let queue = Queue::new();
    let store = Store::open(root.join("log.jsonl")).unwrap();
    let mut runner =
        Runner::new(queue.clone(), Never, store, "mock").with_tools(&root, Policy::WorkspaceWrite);
    let (topic, _) = queue.topic("in its own tree").unwrap();
    queue
        .bind_worktree(topic, made.path.to_string_lossy(), root.to_string_lossy())
        .unwrap();
    queue
        .continue_after(topic, landing_title(topic, 1))
        .unwrap();
    runner.run().await.unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("b.txt")).unwrap(),
        "first landing"
    );

    std::fs::write(made.path.join("b.txt"), "second landing").unwrap();
    let (second, _) = queue
        .continue_after(topic, landing_title(topic, 2))
        .unwrap();
    runner.run().await.unwrap();

    assert_eq!(
        std::fs::read_to_string(root.join("b.txt")).unwrap(),
        "second landing",
        "the already-landed path was refused as if the trunk had moved"
    );
    let report = queue.get(second).unwrap().result.unwrap_or_default();
    assert!(
        report.contains("not landed") && report.contains("a.txt") && !report.contains("b.txt"),
        "the second landing blamed the wrong path: {report}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_refused_path_when_the_resolve_row_writes_in_the_worktree_then_the_next_landing_carries_it()
 {
    let dir = TempDir::new().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.name", "Pearl Test"]);
    git(&root, &["config", "user.email", "pearl@example.test"]);
    std::fs::write(root.join("a.txt"), "before").unwrap();
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-qm", "first"]);
    let made = worktree::create(&root, "landing-resolve").unwrap();
    std::fs::write(made.path.join("a.txt"), "from the worktree").unwrap();
    std::fs::write(root.join("a.txt"), "from the trunk").unwrap();

    let queue = Queue::new();
    let store = Store::open(root.join("log.jsonl")).unwrap();
    let mut runner = Runner::new(queue.clone(), Resolver::new(), store, "mock")
        .with_tools(&root, Policy::WorkspaceWrite);
    let (topic, _) = queue.topic("in its own tree").unwrap();
    queue
        .bind_worktree(topic, made.path.to_string_lossy(), root.to_string_lossy())
        .unwrap();
    queue
        .continue_after(topic, landing_title(topic, 1))
        .unwrap();
    runner.run().await.unwrap();

    assert_eq!(
        std::fs::read_to_string(made.path.join("a.txt")).unwrap(),
        "resolved in the worktree",
        "the resolve row did not run in the topic's worktree"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "from the trunk",
        "the resolve row wrote the trunk before another landing"
    );

    queue
        .continue_after(topic, landing_title(topic, 2))
        .unwrap();
    runner.run().await.unwrap();

    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "resolved in the worktree",
        "the resolved content did not land on the second landing"
    );
    assert!(
        queue.worktree_of(topic).is_none(),
        "the landed topic stayed bound"
    );
    assert!(!made.path.exists(), "the landed worktree was left behind");
}

#[rstest]
#[tokio::test]
async fn given_a_lost_worktree_when_landing_runs_then_the_row_fails_and_the_next_landing_still_runs()
 {
    let dir = TempDir::new().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.name", "Pearl Test"]);
    git(&root, &["config", "user.email", "pearl@example.test"]);
    std::fs::write(root.join("a.txt"), "before").unwrap();
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-qm", "first"]);
    let made = worktree::create(&root, "landing-lost").unwrap();
    std::fs::remove_dir_all(&made.path).unwrap();

    let queue = Queue::new();
    let store = Store::open(root.join("log.jsonl")).unwrap();
    let mut runner =
        Runner::new(queue.clone(), Never, store, "mock").with_tools(&root, Policy::WorkspaceWrite);
    let (topic, _) = queue.topic("in its own tree").unwrap();
    queue
        .bind_worktree(topic, made.path.to_string_lossy(), root.to_string_lossy())
        .unwrap();
    let (first, _) = queue
        .continue_after(topic, landing_title(topic, 1))
        .unwrap();
    let (second, _) = queue
        .continue_after(topic, landing_title(topic, 2))
        .unwrap();

    let ran = runner
        .run()
        .await
        .expect("one broken tree killed the runner");

    assert_eq!(ran, 2, "the runner stopped after the first broken landing");
    for row in [first, second] {
        let node = queue.get(row).unwrap();
        assert_eq!(
            node.state,
            NodeState::Failed,
            "the broken landing was not failed"
        );
        let said = node.error.unwrap_or_default();
        assert!(
            said.contains("worktree is gone") || said.contains("pearl base"),
            "the failed row does not name why: {said}"
        );
    }
    assert!(
        queue.worktree_of(topic).is_some(),
        "a failed landing silently dropped the binding"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_topic_with_unfinished_work_when_it_is_landed_then_the_landing_is_refused_in_words()
{
    let dir = TempDir::new().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.name", "Pearl Test"]);
    git(&root, &["config", "user.email", "pearl@example.test"]);
    std::fs::write(root.join("a.txt"), "before").unwrap();
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-qm", "first"]);
    let made = worktree::create(&root, "landing-busy").unwrap();
    std::fs::write(made.path.join("a.txt"), "from the worktree").unwrap();

    let queue = Queue::new();
    let store = Store::open(root.join("log.jsonl")).unwrap();
    let mut runner =
        Runner::new(queue.clone(), Never, store, "mock").with_tools(&root, Policy::WorkspaceWrite);
    let (topic, _) = queue.topic("in its own tree").unwrap();
    queue
        .bind_worktree(topic, made.path.to_string_lossy(), root.to_string_lossy())
        .unwrap();
    let (part, _) = queue.add_child(topic, "still reading").unwrap();
    queue.hold(part, "held by hand").unwrap();
    let (landing, _) = queue
        .continue_after(topic, landing_title(topic, 1))
        .unwrap();

    runner.run().await.unwrap();

    let report = queue.get(landing).unwrap().result.unwrap_or_default();
    assert!(
        report.contains("not landed") && report.contains("still reading"),
        "a busy topic's landing did not name the work holding it up: {report}"
    );
    assert!(
        queue.worktree_of(topic).is_some(),
        "the refused landing lost its tree"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "before",
        "the refused landing wrote the trunk"
    );
}
