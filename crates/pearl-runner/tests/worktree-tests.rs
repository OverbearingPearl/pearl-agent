//! Stories for per-topic worktrees: each topic commits its rows in a tree of
//! its own, syncs with the user's current branch before a row starts, queues
//! its merges for the main line, and opens resolve rows for conflicts.

#![cfg(not(windows))]

use pearl_core::{NodeState, Queue};
use pearl_settings::{Settings};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use rstest::rstest;
use std::collections::VecDeque;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

fn git_command(dir: &Path, args: &[&str]) -> std::process::Output {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "tester")
        .env("GIT_AUTHOR_EMAIL", "tester@example.com")
        .env("GIT_COMMITTER_NAME", "tester")
        .env("GIT_COMMITTER_EMAIL", "tester@example.com");
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
    ] {
        command.env_remove(key);
    }
    command.output().expect("git")
}

fn git(dir: &Path, args: &[&str]) {
    let out = git_command(dir, args);
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn git_has(dir: &Path, spec: &str) -> bool {
    git_command(dir, &["cat-file", "-e", spec]).status.success()
}

fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("a.txt"), "base").unwrap();
    git(dir.path(), &["add", "a.txt"]);
    git(dir.path(), &["commit", "-qm", "base"]);
    dir
}

fn super_with_submodule() -> TempDir {
    let child = TempDir::new().unwrap();
    git(child.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(child.path().join("a.txt"), "agent base").unwrap();
    git(child.path(), &["add", "a.txt"]);
    git(child.path(), &["commit", "-qm", "agent base"]);

    let main = TempDir::new().unwrap();
    git(main.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(main.path().join("root.txt"), "root").unwrap();
    git(main.path(), &["add", "root.txt"]);
    git(main.path(), &["commit", "-qm", "root base"]);
    git(
        main.path(),
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            child.path().to_str().unwrap(),
            "agent",
        ],
    );
    git(main.path(), &["commit", "-qm", "add agent"]);
    main
}

fn commit_file(dir: &Path, path: &str, content: &str, message: &str) {
    std::fs::write(dir.join(path), content).unwrap();
    git(dir, &["add", path]);
    git(dir, &["commit", "-qm", message]);
}

fn write_call(id: &str, path: &str, content: &str) -> Completion {
    let args = serde_json::json!({"path": path, "content": content}).to_string();
    Completion {
        content: String::new(),
        reasoning: None,
        model: "mock".into(),
        tool_calls: vec![ToolCall {
            id: id.to_string(),
            kind: "function".into(),
            function: Function {
                name: "write".into(),
                arguments: args,
            },
        }],
        usage: Default::default(),
    }
}

fn bash_call(id: &str, command: &str) -> Completion {
    let args = serde_json::json!({"command": command}).to_string();
    Completion {
        content: String::new(),
        reasoning: None,
        model: "mock".into(),
        tool_calls: vec![ToolCall {
            id: id.to_string(),
            kind: "function".into(),
            function: Function {
                name: "bash".into(),
                arguments: args,
            },
        }],
        usage: Default::default(),
    }
}

fn answer(text: &str) -> Completion {
    Completion::text(text, "mock")
}

enum Shot {
    Reply(Completion),
    Fail,
}

struct Scripted {
    shots: Mutex<VecDeque<Shot>>,
}

impl Scripted {
    fn new(shots: Vec<Shot>) -> Self {
        Self {
            shots: Mutex::new(shots.into()),
        }
    }
}

impl Provider for Scripted {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        match self.shots.lock().unwrap().pop_front() {
            Some(Shot::Reply(completion)) => Ok(completion),
            Some(Shot::Fail) => Err(ProviderError::Transport(String::from("endpoint gone"))),
            None => Ok(answer("done")),
        }
    }
}

fn runner(dir: &TempDir, provider: Scripted) -> Runner<Scripted> {
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    Runner::new(Queue::new(), provider, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite)
}

#[rstest]
#[tokio::test]
async fn given_a_topic_row_writes_when_it_settles_then_the_worktree_commits_and_a_merge_waits_for_the_main_line()
 {
    let dir = repo();
    let mut runner = runner(
        &dir,
        Scripted::new(vec![
            Shot::Reply(write_call("c1", "a.txt", "topic work")),
            Shot::Reply(answer("done")),
        ]),
    );
    let (topic, _) = runner.queue.topic("topic").unwrap();
    let (part, _) = runner.queue.add_child(topic, "change a.txt").unwrap();

    let ran = runner.step().await.unwrap().expect("the row did not run");
    assert_eq!(ran, part);
    assert_eq!(runner.queue.get(part).unwrap().state, NodeState::Done);
    let wt = runner
        .queue
        .worktree_of(topic)
        .expect("the topic has no worktree");
    assert_eq!(
        std::fs::read_to_string(Path::new(&wt.path).join("a.txt")).unwrap(),
        "topic work",
        "the row did not write its own worktree"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "base",
        "the row wrote the main line before the merge ran"
    );
    assert!(
        runner.queue.next_merge().is_some(),
        "the settled row did not queue a merge"
    );

    runner.step().await.unwrap();
    assert!(runner.queue.next_merge().is_none());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "topic work",
        "the queued merge never reached the main line"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_topic_row_that_fails_after_writing_when_it_settles_then_its_work_is_committed_and_queued()
 {
    let dir = repo();
    let mut runner = runner(
        &dir,
        Scripted::new(vec![
            Shot::Reply(write_call("c1", "a.txt", "partial work")),
            Shot::Fail,
            Shot::Fail,
            Shot::Fail,
            Shot::Fail,
        ]),
    );
    let (topic, _) = runner.queue.topic("topic").unwrap();
    let (part, _) = runner.queue.add_child(topic, "finish and fail").unwrap();

    runner.step().await.unwrap();

    assert_eq!(runner.queue.get(part).unwrap().state, NodeState::Failed);
    let wt = runner.queue.worktree_of(topic).expect("no worktree");
    assert_eq!(
        std::fs::read_to_string(Path::new(&wt.path).join("a.txt")).unwrap(),
        "partial work",
        "the row's partial work was lost"
    );
    assert!(
        runner.queue.next_merge().is_some(),
        "a failed row with work did not queue a merge"
    );
}

#[rstest]
#[tokio::test]
async fn given_the_main_line_moved_and_conflicts_when_a_topic_row_starts_then_a_resolve_row_settles_it_and_the_row_continues()
 {
    let dir = repo();
    let mut runner = runner(
        &dir,
        Scripted::new(vec![
            Shot::Reply(write_call("c1", "a.txt", "topic work")),
            Shot::Reply(answer("part one done")),
            Shot::Reply(write_call("c2", "a.txt", "resolved by llm")),
            Shot::Reply(answer("resolved")),
            Shot::Reply(answer("part two done")),
        ]),
    );
    let (topic, _) = runner.queue.topic("topic").unwrap();
    let (one, _) = runner.queue.add_child(topic, "part one").unwrap();
    let (two, _) = runner.queue.add_child(topic, "part two").unwrap();

    runner.step().await.unwrap();
    assert_eq!(runner.queue.get(one).unwrap().state, NodeState::Done);
    commit_file(dir.path(), "a.txt", "main work", "main moves");

    let ran = runner.step().await.unwrap().expect("part two did not run");
    assert_eq!(ran, two);
    assert_eq!(runner.queue.get(two).unwrap().state, NodeState::Done);
    let children = runner.queue.get(topic).unwrap().children;
    let resolve = children
        .iter()
        .copied()
        .find(|id| runner.queue.get(*id).unwrap().resolve)
        .expect("no resolve row was opened in the topic");
    assert_eq!(
        children,
        vec![one, resolve, two],
        "the resolve row did not stand just before the row that met the conflict"
    );
    assert_eq!(runner.queue.get(resolve).unwrap().state, NodeState::Done);
    let wt = runner.queue.worktree_of(topic).unwrap();
    assert_eq!(
        std::fs::read_to_string(Path::new(&wt.path).join("a.txt")).unwrap(),
        "resolved by llm"
    );

    runner.step().await.unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "resolved by llm",
        "the synced worktree never merged home"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_merge_conflict_on_the_main_line_when_the_merge_runs_then_a_root_resolve_row_lands_the_work()
 {
    let dir = repo();
    let mut runner = runner(
        &dir,
        Scripted::new(vec![
            Shot::Reply(write_call("c1", "a.txt", "topic work")),
            Shot::Reply(answer("topic done")),
            Shot::Reply(write_call("c2", "a.txt", "resolved in main")),
            Shot::Reply(answer("resolved")),
        ]),
    );
    let (topic, _) = runner.queue.topic("topic").unwrap();
    let (part, _) = runner.queue.add_child(topic, "change a.txt").unwrap();

    runner.step().await.unwrap();
    assert_eq!(runner.queue.get(part).unwrap().state, NodeState::Done);
    commit_file(dir.path(), "a.txt", "main work", "main moves");

    runner.step().await.unwrap();
    assert!(
        runner.queue.next_merge().is_some(),
        "the conflicted merge was dropped instead of kept for its resolve row"
    );
    let resolve = runner
        .queue
        .view()
        .into_iter()
        .find(|node| node.resolve)
        .expect("no resolve row was opened at the root");
    assert_eq!(resolve.state, NodeState::Queued);

    runner.step().await.unwrap();
    assert_eq!(runner.queue.get(resolve.id).unwrap().state, NodeState::Done);
    runner.step().await.unwrap();
    assert!(runner.queue.next_merge().is_none());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "resolved in main",
        "the resolved merge did not land on the main line"
    );
}

#[rstest]
#[tokio::test]
async fn given_the_user_is_on_another_branch_when_a_topic_runs_then_its_worktree_and_merge_follow_that_branch()
 {
    let dir = repo();
    git(dir.path(), &["checkout", "-q", "-b", "feature"]);
    commit_file(dir.path(), "feature.txt", "feature", "feature work");

    let mut runner = runner(
        &dir,
        Scripted::new(vec![
            Shot::Reply(write_call("c1", "topic.txt", "first")),
            Shot::Reply(answer("first done")),
            Shot::Reply(write_call("c2", "second.txt", "second")),
            Shot::Reply(answer("second done")),
        ]),
    );
    let (topic_a, _) = runner.queue.topic("on feature").unwrap();
    runner.queue.add_child(topic_a, "first topic row").unwrap();
    runner.step().await.unwrap();
    let wt_a = runner.queue.worktree_of(topic_a).unwrap();
    assert!(
        Path::new(&wt_a.path).join("feature.txt").exists(),
        "the worktree was not cut from the user's current branch"
    );
    runner.step().await.unwrap();
    assert!(
        git_has(dir.path(), "feature:topic.txt"),
        "the merge did not land on the user's current branch"
    );
    assert!(
        !git_has(dir.path(), "main:topic.txt"),
        "the merge went to a branch the user was not on"
    );

    git(dir.path(), &["checkout", "-q", "main"]);
    let (topic_b, _) = runner.queue.topic("on main").unwrap();
    runner.queue.add_child(topic_b, "second topic row").unwrap();
    runner.step().await.unwrap();
    let wt_b = runner.queue.worktree_of(topic_b).unwrap();
    assert!(
        !Path::new(&wt_b.path).join("feature.txt").exists(),
        "a topic cut after the branch changed still held the old branch's files"
    );
    runner.step().await.unwrap();
    assert!(
        git_has(dir.path(), "main:second.txt"),
        "the worktree did not follow the branch the user switched to"
    );
    assert!(
        !git_has(dir.path(), "feature:second.txt"),
        "the merge landed on the branch the user had left"
    );
}

/// A provider that names its file from the row's own conversation, so two
/// topics can be answered at once without sharing a scripted call order.
#[derive(Clone)]
struct WriterFor;

impl Provider for WriterFor {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let said = request
            .messages
            .iter()
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if said.contains("part a") && !said.contains("wrote a.txt") {
            return Ok(write_call("a", "a.txt", "A"));
        }
        if said.contains("part b") && !said.contains("wrote b.txt") {
            return Ok(write_call("b", "b.txt", "B"));
        }
        Ok(answer("done"))
    }
}

#[rstest]
#[tokio::test]
async fn given_two_topics_with_work_when_both_lines_drain_then_both_merges_land_on_the_main_line() {
    let dir = repo();
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(Queue::new(), WriterFor, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    let (a, _) = runner.queue.topic("topic a").unwrap();
    let (b, _) = runner.queue.topic("topic b").unwrap();
    runner.queue.add_child(a, "part a").unwrap();
    runner.queue.add_child(b, "part b").unwrap();

    runner.run_lanes(2).await.unwrap();

    assert!(!runner.queue.has_merges(), "a queued merge was left behind");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "A"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("b.txt")).unwrap(),
        "B"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_topic_row_is_about_to_run_when_the_model_is_asked_then_its_worktree_already_exists()
 {
    let dir = repo();
    let queue = Queue::new();
    let (topic, _) = queue.topic("topic").unwrap();
    queue.add_child(topic, "first row").unwrap();
    let checked = Arc::new(AtomicBool::new(false));
    struct WatchFirst {
        queue: Queue,
        topic: pearl_core::NodeId,
        checked: Arc<AtomicBool>,
    }
    impl Provider for WatchFirst {
        async fn stream(
            &self,
            _request: CompletionRequest,
            _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
        ) -> Result<Completion, ProviderError> {
            let wt = self
                .queue
                .worktree_of(self.topic)
                .expect("the first row ran before the worktree existed");
            assert!(
                Path::new(&wt.path).is_dir(),
                "the binding exists but the worktree was not cut"
            );
            let child = self.queue.get(self.topic).unwrap().children[0];
            assert_eq!(
                self.queue.get(child).unwrap().state,
                NodeState::Running,
                "the worktree was not ready before the row entered Running"
            );
            self.checked.store(true, Ordering::SeqCst);
            Ok(answer("done"))
        }
    }
    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(
        queue.clone(),
        WatchFirst {
            queue: queue.clone(),
            topic,
            checked: checked.clone(),
        },
        store,
        "mock",
    )
    .with_settings(Settings::new("mock"))
    .with_tools(dir.path(), Policy::WorkspaceWrite);
    runner.step().await.unwrap();
    assert!(
        checked.load(Ordering::SeqCst),
        "the row never asked the model"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_finished_topic_when_it_is_dropped_then_it_leaves_only_after_the_final_merge_lands()
{
    let dir = repo();
    let mut runner = runner(
        &dir,
        Scripted::new(vec![
            Shot::Reply(write_call("c1", "a.txt", "topic work")),
            Shot::Reply(answer("done")),
        ]),
    );
    let (topic, _) = runner.queue.topic("topic").unwrap();
    runner.queue.add_child(topic, "change a.txt").unwrap();
    runner.step().await.unwrap();
    assert_eq!(runner.queue.get(topic).unwrap().state, NodeState::Done);
    let wt = runner.queue.worktree_of(topic).unwrap();

    runner.queue.withdraw(topic).unwrap();
    assert!(
        runner.queue.get(topic).is_some(),
        "the topic left the queue before its final merge"
    );
    assert!(
        runner.queue.get(topic).unwrap().dropping,
        "the topic is not marked as waiting for its final merge"
    );
    assert!(
        runner.queue.next_merge().is_some(),
        "no final merge was queued"
    );

    runner.step().await.unwrap();
    assert!(
        runner.queue.get(topic).is_none(),
        "the topic stayed after its final merge landed"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "topic work"
    );
    assert!(
        !Path::new(&wt.path).exists(),
        "the dropped topic's worktree was left behind"
    );
    assert!(
        !git_command(
            dir.path(),
            &[
                "show-ref",
                "--verify",
                "--quiet",
                &format!("refs/heads/{}", wt.branch)
            ]
        )
        .status
        .success(),
        "the dropped topic's branch was left behind"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_dirty_worktree_when_the_final_merge_lands_then_the_topic_stays_and_the_dirty_tree_is_named()
 {
    let dir = repo();
    let mut runner = runner(
        &dir,
        Scripted::new(vec![
            Shot::Reply(write_call("c1", "a.txt", "topic work")),
            Shot::Reply(answer("done")),
        ]),
    );
    let (topic, _) = runner.queue.topic("topic").unwrap();
    runner.queue.add_child(topic, "change a.txt").unwrap();
    runner.step().await.unwrap();
    let wt = runner.queue.worktree_of(topic).unwrap();
    std::fs::write(Path::new(&wt.path).join("a.txt"), "uncommitted").unwrap();
    runner.queue.withdraw(topic).unwrap();

    runner.step().await.unwrap();

    let node = runner
        .queue
        .get(topic)
        .expect("the topic was removed with dirty work");
    assert!(!node.dropping, "the topic is stuck marked as dropping");
    assert!(
        node.notices.iter().any(|n| n.contains("uncommitted")),
        "the human was not told why the topic stayed: {:?}",
        node.notices
    );
    assert!(
        Path::new(&wt.path).exists(),
        "the dirty worktree was removed"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_topic_row_changes_a_submodule_when_it_settles_then_the_merge_lands_in_the_submodule_not_the_superproject()
 {
    let dir = super_with_submodule();
    let before = git_command(dir.path(), &["rev-parse", "HEAD"]);
    let before = String::from_utf8_lossy(&before.stdout).trim().to_string();
    let mut runner = runner(
        &dir,
        Scripted::new(vec![
            Shot::Reply(write_call("c1", "agent/a.txt", "topic work")),
            Shot::Reply(answer("done")),
        ]),
    );
    let (topic, _) = runner.queue.topic("topic").unwrap();
    let (part, _) = runner.queue.add_child(topic, "change agent").unwrap();

    let ran = runner.step().await.unwrap().expect("the row did not run");
    assert_eq!(ran, part);
    assert_eq!(runner.queue.get(part).unwrap().state, NodeState::Done);
    let wt = runner
        .queue
        .worktree_of(topic)
        .expect("the topic has no worktree");
    assert_eq!(
        std::fs::read_to_string(Path::new(&wt.path).join("agent/a.txt")).unwrap(),
        "topic work"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("agent/a.txt")).unwrap(),
        "agent base",
        "the row wrote the submodule's main checkout before the merge ran"
    );

    runner.step().await.unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("agent/a.txt")).unwrap(),
        "topic work",
        "the queued merge never reached the submodule's main checkout"
    );
    let after = git_command(dir.path(), &["rev-parse", "HEAD"]);
    let after = String::from_utf8_lossy(&after.stdout).trim().to_string();
    assert_eq!(
        before, after,
        "the superproject's branch moved for work done inside a submodule"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_settled_topic_with_a_hand_made_submodule_commit_when_the_runner_starts_then_it_recovers_the_merge()
 {
    let dir = super_with_submodule();
    let queue = Queue::new();
    let (topic, _) = queue.topic("topic").unwrap();
    let repo = pearl_tools::worktree::require(dir.path()).unwrap();
    let wt = pearl_tools::worktree::ensure_worktree(
        &repo,
        &topic.to_string(),
        repo.current_head().as_deref(),
    )
    .unwrap();
    queue
        .bind_worktree(
            topic,
            pearl_core::Worktree {
                repo: repo.root.to_string_lossy().into_owned(),
                path: wt.root.to_string_lossy().into_owned(),
                branch: wt.branch.clone(),
            },
        )
        .unwrap();
    std::fs::write(wt.root.join("agent/a.txt"), "two").unwrap();
    git(&wt.root.join("agent"), &["add", "a.txt"]);
    git(&wt.root.join("agent"), &["commit", "-qm", "Manual change"]);

    let store = Store::open(dir.path().join("pearl-log.jsonl")).unwrap();
    let mut runner = Runner::new(queue, Scripted::new(vec![]), store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir.path(), Policy::WorkspaceWrite);
    runner.step().await.unwrap();

    assert_eq!(
        std::fs::read_to_string(dir.path().join("agent/a.txt")).unwrap(),
        "two",
        "a hand-made topic commit did not recover into its submodule's main checkout"
    );
    assert!(
        !runner.queue.has_merges(),
        "the recovered merge was left waiting"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_repository_hook_rejects_the_commit_message_when_a_topic_settles_then_the_model_corrects_it_and_merges()
 {
    let dir = repo();
    let hook = dir.path().join(".git/hooks/commit-msg");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(
        &hook,
        "#!/bin/sh\nsubject=$(sed -n '1p' \"$1\")\ncase \"$subject\" in 'Good '*) ;; *) echo 'commit message: must start Good' >&2; exit 1;; esac\n",
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut runner = runner(
        &dir,
        Scripted::new(vec![
            Shot::Reply(write_call("c1", "a.txt", "topic work")),
            Shot::Reply(answer("done")),
            Shot::Reply(bash_call("c2", "git commit -m 'Good change a.txt'")),
            Shot::Reply(answer("fixed the message")),
        ]),
    );
    let (topic, _) = runner.queue.topic("topic").unwrap();
    let (part, _) = runner.queue.add_child(topic, "change a.txt").unwrap();

    runner.step().await.unwrap();
    assert_eq!(runner.queue.get(part).unwrap().state, NodeState::Done);
    let resolve = runner
        .queue
        .get(topic)
        .unwrap()
        .children
        .iter()
        .copied()
        .find(|id| runner.queue.get(*id).unwrap().resolve)
        .expect("a rejected commit message did not open a correcting row");
    assert_eq!(
        runner.queue.get(topic).unwrap().children,
        vec![part, resolve],
        "the correcting row stood at the front instead of after the row it followed"
    );
    assert_eq!(runner.queue.get(resolve).unwrap().state, NodeState::Queued);

    runner.step().await.unwrap();
    assert_eq!(runner.queue.get(resolve).unwrap().state, NodeState::Done);
    runner.step().await.unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "topic work",
        "the corrected commit never merged home"
    );
}
