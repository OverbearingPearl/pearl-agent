//! Git safety: Pearl's commit tool commits only the row's own paths, never
//! unrelated work already in the tree; a pending line gets its own linked
//! worktree when its first row runs; submodule work lands on its own line and
//! conflicts queue a resolve row.

#![cfg(not(windows))]

use pearl_core::{Line, NodeState, Position, Queue, Request};
use pearl_git::testkit::{git, git_out, repo_with, worktree};
use pearl_log::Store;
use pearl_provider::{Completion, CompletionRequest, Function, Provider, ProviderError, ToolCall};
use pearl_runner::{Policy, Runner};
use pearl_settings::Settings;
use rstest::rstest;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

fn repo() -> TempDir {
    repo_with("base.txt", None)
}

struct Scripted {
    calls: AtomicUsize,
    plan: Vec<(&'static str, String)>,
}

impl Scripted {
    fn text() -> Self {
        Self {
            calls: AtomicUsize::new(0),
            plan: Vec::new(),
        }
    }

    fn doing(plan: Vec<(&'static str, String)>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            plan,
        }
    }
}

impl Provider for Scripted {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let at = self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some((name, arguments)) = self.plan.get(at) {
            // An empty tool name answers without calling a tool, so a row
            // can finish while its scripted plan moves on to the next row.
            if name.is_empty() {
                return Ok(Completion::text("done", "mock"));
            }
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: format!("call-{at}"),
                    kind: "function".into(),
                    function: Function {
                        name: (*name).into(),
                        arguments: arguments.clone(),
                    },
                }],
                usage: Default::default(),
            });
        }
        Ok(Completion::text("done", "mock"))
    }
}

/// A provider that holds the row the way a human's `␠` does when the model
/// is asked its next round: the row has written a file and not committed it.
struct Pauses {
    queue: Queue,
    row: std::sync::Arc<std::sync::OnceLock<pearl_core::NodeId>>,
    calls: AtomicUsize,
}

impl Provider for Pauses {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        let at = self.calls.fetch_add(1, Ordering::SeqCst);
        if at == 0 {
            return Ok(Completion {
                content: String::new(),
                reasoning: None,
                model: "mock".into(),
                tool_calls: vec![ToolCall {
                    id: String::from("call-0"),
                    kind: "function".into(),
                    function: Function {
                        name: String::from("write"),
                        arguments: write_args("left.txt"),
                    },
                }],
                usage: Default::default(),
            });
        }
        if at == 1 {
            let id = self.row.get().copied().expect("the row id");
            self.queue.hold(id, "").unwrap();
        }
        Ok(Completion::text("done", "mock"))
    }
}

/// A row stuck on a task it cannot finish: every answer names the same
/// multi-submodule move again, the shape a dispatch continuation took in
/// the log.
struct Repeats {
    calls: AtomicUsize,
}

impl Provider for Repeats {
    async fn stream(
        &self,
        _request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Completion::text(
            "blocked outside the sandbox: the parent repo config still names tokenizer and parser",
            "mock",
        ))
    }
}

fn write_args(path: &str) -> String {
    format!(r#"{{"path":"{path}","content":"row work"}}"#)
}

fn commit_args(message: &str) -> String {
    serde_json::json!({ "message": message }).to_string()
}

fn bash_args(command: &str) -> String {
    serde_json::json!({ "command": command }).to_string()
}

fn worktree_status(dir: &Path) -> String {
    git(dir, &["status", "--porcelain"])
        .lines()
        .filter(|line| !line.contains("pearl-log"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn runner<P: Provider + Send + Sync + 'static>(
    queue: &Queue,
    dir: &Path,
    scripted: P,
) -> Runner<P> {
    let store = Store::open(dir.join("pearl-log.jsonl")).unwrap();
    Runner::new(queue.clone(), scripted, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir, Policy::WorkspaceWrite)
}

/// A provider that keeps every request, so a story can read what the model was
/// actually sent rather than what the code meant to send it.
struct Recording(std::sync::Arc<std::sync::Mutex<Vec<CompletionRequest>>>);

impl Recording {
    fn new() -> Self {
        Self(std::sync::Arc::new(std::sync::Mutex::new(Vec::new())))
    }

    fn handle(&self) -> Self {
        Self(self.0.clone())
    }

    /// Every message of every request, in the order the model read them.
    fn said(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .flat_map(|request| request.messages.iter().map(|m| m.content.clone()))
            .collect()
    }
}

impl Provider for Recording {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        self.0.lock().unwrap().push(request);
        Ok(Completion::text("done", "mock"))
    }
}

/// The same runner with a live surface attached: this is the launch a human is
/// sitting at, the one that asks before dispatching.
fn runner_at_surface<P: Provider + Send + Sync + 'static>(
    queue: &Queue,
    dir: &Path,
    scripted: P,
) -> Runner<P> {
    let store = Store::open(dir.join("pearl-log.jsonl")).unwrap();
    let surface: pearl_runner::SurfaceRead =
        std::sync::Arc::new(|_part| Ok(String::from("the screen is up")));
    Runner::new(queue.clone(), scripted, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir, Policy::WorkspaceWrite)
        .with_surface(surface)
}

#[rstest]
#[tokio::test]
async fn given_unrelated_dirty_work_when_a_row_changes_nothing_then_no_commit_is_made() {
    let dir = repo();
    std::fs::write(dir.path().join("base.txt"), "human work in progress").unwrap();
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    let queue = Queue::new();
    let mut runner = runner(&queue, dir.path(), Scripted::text());
    let (id, _) = queue.append("hello");
    runner.run().await.unwrap();
    assert_eq!(
        git(dir.path(), &["rev-parse", "HEAD"]),
        head,
        "an empty row committed the human's work"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("base.txt")).unwrap(),
        "human work in progress"
    );
    assert_eq!(queue.get(id).unwrap().changed, Some(0));
}

#[rstest]
#[tokio::test]
async fn given_unrelated_dirty_work_when_a_row_writes_one_file_then_only_that_file_commits() {
    let dir = repo();
    std::fs::write(dir.path().join("base.txt"), "human work in progress").unwrap();
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("write", write_args("owned.txt")),
            ("commit", commit_args("Add owned file")),
        ]),
    );
    let (id, _) = queue.append("write owned.txt");
    runner.run().await.unwrap();
    let files = git(
        dir.path(),
        &["show", "--name-only", "--pretty=format:", "HEAD"],
    );
    assert_eq!(files, "owned.txt");
    assert_eq!(
        git(dir.path(), &["log", "-1", "--format=%s"]),
        "Add owned file",
        "the commit tool did not use the model's message"
    );
    let status = worktree_status(dir.path());
    assert!(
        status.contains("base.txt"),
        "the human's dirty file was staged or committed: {status}"
    );
    assert_eq!(queue.get(id).unwrap().state, pearl_core::NodeState::Done);
}

#[rstest]
#[tokio::test]
async fn given_unrelated_staged_work_when_a_row_writes_one_file_then_the_staged_file_stays_staged()
{
    let dir = repo();
    std::fs::write(dir.path().join("base.txt"), "human staged work").unwrap();
    git(dir.path(), &["add", "base.txt"]);
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("write", write_args("owned.txt")),
            ("commit", commit_args("Add owned file")),
        ]),
    );
    queue.append("write owned.txt");
    runner.run().await.unwrap();
    let files = git(
        dir.path(),
        &["show", "--name-only", "--pretty=format:", "HEAD"],
    );
    assert_eq!(
        files, "owned.txt",
        "a staged file outside the row entered the row commit"
    );
    assert_eq!(
        git(dir.path(), &["diff", "--cached", "--name-only"]),
        "base.txt"
    );
    assert!(worktree_status(dir.path()).starts_with("M  base.txt"));
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_writes_more_than_eight_files_when_it_commits_then_every_file_commits() {
    let dir = repo();
    let command = "for i in 1 2 3 4 5 6 7 8 9 10 11 12; do echo x > f$i.txt; done";
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("bash", bash_args(command)),
            ("commit", commit_args("Write twelve files")),
        ]),
    );
    let (id, _) = queue.append("write twelve files");
    runner.run().await.unwrap();
    let files = git(
        dir.path(),
        &["show", "--name-only", "--pretty=format:", "HEAD"],
    );
    let mut names: Vec<&str> = files.lines().filter(|l| !l.is_empty()).collect();
    names.sort();
    let mut expected: Vec<String> = (1..=12).map(|i| format!("f{i}.txt")).collect();
    expected.sort();
    assert_eq!(
        names,
        expected.iter().map(String::as_str).collect::<Vec<_>>(),
        "a row commit stopped at the display cap"
    );
    assert_eq!(worktree_status(dir.path()), "");
    assert_eq!(queue.get(id).unwrap().changed, Some(12));
}

#[rstest]
#[tokio::test]
async fn given_a_pre_dirty_file_when_bash_changes_it_then_that_file_commits_and_other_dirty_files_stay()
 {
    let dir = repo();
    std::fs::write(dir.path().join("base.txt"), "human line\n").unwrap();
    std::fs::write(dir.path().join("other.txt"), "unrelated\n").unwrap();
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("bash", bash_args("echo row line >> base.txt")),
            ("commit", commit_args("Append to base")),
        ]),
    );
    queue.append("append to base");
    runner.run().await.unwrap();
    let files = git(
        dir.path(),
        &["show", "--name-only", "--pretty=format:", "HEAD"],
    );
    assert_eq!(files, "base.txt");
    let status = worktree_status(dir.path());
    assert!(
        status.contains("other.txt"),
        "an unrelated file was swept into the commit: {status}"
    );
    assert!(
        !status.contains("base.txt"),
        "the row's change to the pre-dirty file was left behind: {status}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_failing_command_that_wrote_a_file_when_the_row_ends_then_the_file_stays_uncommitted()
 {
    let dir = repo();
    let before = git(dir.path(), &["rev-parse", "HEAD"]);
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![(
            "bash",
            bash_args("echo partial > partial.txt; exit 3"),
        )]),
    );
    let (id, _) = queue.append("write then fail");
    runner.run().await.unwrap();
    assert_eq!(
        git(dir.path(), &["rev-parse", "HEAD"]),
        before,
        "the row committed on its own after the command failed"
    );
    assert!(
        dir.path().join("partial.txt").exists(),
        "the failed command's partial work was lost"
    );
    assert!(
        worktree_status(dir.path()).contains("partial.txt"),
        "the partial work was not left for the commit tool"
    );
    let row = queue.get(id).unwrap();
    assert!(
        row.notices
            .iter()
            .any(|notice| notice.contains("left uncommitted")),
        "no notice said the work was left uncommitted: {:?}",
        row.notices
    );
}

#[rstest]
#[tokio::test]
async fn given_a_write_after_a_row_commits_when_it_ends_then_the_late_file_is_reported_uncommitted()
{
    let dir = repo();
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("write", write_args("owned.txt")),
            ("commit", commit_args("Add owned file")),
            ("write", write_args("late.txt")),
        ]),
    );
    let (id, _) = queue.append("write after commit");
    runner.run().await.unwrap();
    assert!(
        worktree_status(dir.path()).contains("late.txt"),
        "the write after the commit did not stay in the tree"
    );
    let row = queue.get(id).unwrap();
    assert!(
        row.notices
            .iter()
            .any(|notice| notice.contains("left uncommitted")),
        "a write after the commit was treated as clean: {:?}",
        row.notices
    );
}

#[rstest]
#[tokio::test]
async fn given_a_push_rejected_by_the_remote_when_the_row_settles_then_a_retry_row_is_queued_after_it()
 {
    let dir = repo();
    let rejected = "echo '! [rejected] main -> main (fetch first)' >&2; echo \"error: failed to push some refs to 'origin'\" >&2; exit 1";
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("bash", bash_args(rejected)),
            ("", String::new()),
            ("", String::new()),
        ]),
    );
    let (id, _) = queue.append("push then lose the race");
    runner.run().await.unwrap();

    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert!(
        row.notices.iter().any(|notice| {
            notice.contains("push was rejected") && notice.contains("queued retry row")
        }),
        "the row did not queue a retry for the rejected push: {:?}",
        row.notices
    );
    let retry = queue
        .view()
        .into_iter()
        .find(|node| node.opened_after == Some(id))
        .expect("no retry row was queued after the rejected push");
    assert!(retry.resolve, "the retry row is not a Pearl resolve row");
    assert!(
        retry.title.contains("Retry the rejected push") && retry.title.contains("fetch first"),
        "the retry row does not carry the rejection: {}",
        retry.title
    );
    assert_eq!(retry.state, NodeState::Done, "{retry:?}");
}

#[rstest]
#[tokio::test]
async fn given_a_retry_row_whose_push_is_rejected_again_when_it_settles_then_no_further_retry_is_queued()
 {
    let dir = repo();
    let rejected = "echo '! [rejected] main -> main (fetch first)' >&2; exit 1";
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("bash", bash_args(rejected)),
            ("", String::new()),
            ("bash", bash_args(rejected)),
            ("", String::new()),
        ]),
    );
    let (id, _) = queue.append("push then lose the race twice");
    runner.run().await.unwrap();

    let retry = queue
        .view()
        .into_iter()
        .find(|node| node.opened_after == Some(id))
        .expect("no retry row was queued");
    assert!(
        retry.notices.iter().any(|notice| {
            notice.contains("push was rejected") && notice.contains("no retry row is opened")
        }),
        "the retry row did not say why it queued no further retry: {:?}",
        retry.notices
    );
    let further = queue
        .view()
        .into_iter()
        .filter(|node| node.opened_after == Some(retry.id))
        .count();
    assert_eq!(further, 0, "a retry row chained another retry");
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_leaves_work_uncommitted_when_the_next_row_is_chosen_then_a_commit_row_runs_first()
 {
    let dir = repo();
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("write", write_args("left.txt")),
            ("", String::new()),
            ("commit", commit_args("Commit left work")),
            ("", String::new()),
            ("", String::new()),
        ]),
    );
    let (first, _) = queue.append("leave work uncommitted");
    let (second, _) = queue.append("next row on the line");
    runner.run().await.unwrap();

    let first_row = queue.get(first).unwrap();
    assert_eq!(first_row.state, NodeState::Done);
    assert!(
        first_row.notices.iter().any(|notice| {
            notice.contains("left uncommitted") && notice.contains("queued commit row #")
        }),
        "the row did not say it queued a commit row for the uncommitted work: {:?}",
        first_row.notices
    );
    assert!(
        first_row.uncommitted.is_empty(),
        "the blocker's uncommitted paths were not cleared after the commit row ran: {:?}",
        first_row.uncommitted
    );
    let commit_row = queue
        .view()
        .into_iter()
        .find(|node| node.commit_of == Some(first))
        .expect("no commit row was opened for the uncommitted paths");
    assert!(
        commit_row.resolve,
        "the commit row is not a Pearl resolve row"
    );
    assert!(
        commit_row.title.contains("left uncommitted") && commit_row.title.contains("left.txt"),
        "the commit row does not name what it must commit: {}",
        commit_row.title
    );
    assert_eq!(commit_row.state, NodeState::Done, "{commit_row:?}");
    assert_eq!(
        git(dir.path(), &["log", "-1", "--format=%s"]),
        "Commit left work",
        "the commit row did not land the uncommitted work"
    );
    let second_row = queue.get(second).unwrap();
    assert_eq!(second_row.state, NodeState::Done);
    // The commit row was queued when the first row settled, so the next row
    // never had to be blocked behind one and carries no notice saying it was.
    assert!(
        !second_row.notices.iter().any(|notice| {
            notice.contains("left 1 path(s) uncommitted") && notice.contains("commit row")
        }),
        "the next row was blocked behind a commit row opened too late: {:?}",
        second_row.notices
    );
}

#[rstest]
#[tokio::test]
async fn given_a_row_that_leaves_work_uncommitted_on_an_idle_queue_then_a_commit_row_still_runs() {
    let dir = repo();
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("write", write_args("left.txt")),
            ("", String::new()),
            ("commit", commit_args("Commit left work")),
            ("", String::new()),
        ]),
    );
    let (first, _) = queue.append("leave work uncommitted with nothing queued behind it");
    runner.run().await.unwrap();

    let first_row = queue.get(first).unwrap();
    assert_eq!(first_row.state, NodeState::Done);
    assert!(
        first_row.notices.iter().any(|notice| {
            notice.contains("left uncommitted") && notice.contains("queued commit row #")
        }),
        "the row did not say it queued a commit row for the uncommitted work: {:?}",
        first_row.notices
    );
    let commit_row = queue
        .view()
        .into_iter()
        .find(|node| node.commit_of == Some(first))
        .expect("no commit row was opened although the row left work uncommitted");
    assert_eq!(commit_row.state, NodeState::Done, "{commit_row:?}");
    assert_eq!(
        git(dir.path(), &["log", "-1", "--format=%s"]),
        "Commit left work",
        "the commit row did not land the uncommitted work"
    );
    assert!(
        first_row.uncommitted.is_empty(),
        "the blocker's uncommitted paths were not cleared after the commit row ran: {:?}",
        first_row.uncommitted
    );
}

#[rstest]
#[tokio::test]
async fn given_unrelated_dirty_work_when_the_commit_tool_is_called_then_only_the_row_paths_commit()
{
    let dir = repo();
    std::fs::write(dir.path().join("base.txt"), "human work in progress").unwrap();
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("write", write_args("owned.txt")),
            ("commit", commit_args("Commit the owned file")),
        ]),
    );
    queue.append("write and commit");
    runner.run().await.unwrap();
    let files = git(
        dir.path(),
        &["show", "--name-only", "--pretty=format:", "HEAD"],
    );
    assert_eq!(files, "owned.txt", "the commit tool swept unrelated work");
    let status = worktree_status(dir.path());
    assert!(
        status.contains("base.txt"),
        "the human's dirty file was committed by the commit tool: {status}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_commit_without_a_message_when_called_then_the_model_retries_with_one() {
    let dir = repo();
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("write", write_args("owned.txt")),
            ("commit", String::from("{}")),
            ("commit", commit_args("Add the file the row wrote")),
            ("", String::new()),
        ]),
    );
    let (id, _) = queue.append("write without a message");
    runner.run().await.unwrap();
    assert_eq!(
        git(dir.path(), &["log", "-1", "--format=%s"]),
        "Add the file the row wrote",
        "the retry's commit message did not land"
    );
    assert_eq!(
        git(
            dir.path(),
            &["show", "--name-only", "--pretty=format:", "HEAD"]
        ),
        "owned.txt"
    );
    assert_eq!(queue.get(id).unwrap().state, NodeState::Done);
    assert!(
        !worktree_status(dir.path()).contains("owned.txt"),
        "the row's file was left uncommitted"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_planned_workline_when_its_first_row_runs_then_its_worktree_is_created() {
    let dir = repo();
    let repo_path = dir.path().to_string_lossy().to_string();
    let planned = Line::planned_worktree(&repo_path, "auth");
    let queue = Queue::new();
    let pending = queue.add_line(
        Line::workline("auth", &repo_path, &planned, "pearl/auth", "")
            .owned()
            .planned(),
    );
    let mut runner = runner(&queue, dir.path(), Scripted::text());
    let (id, _) = queue
        .place(
            Request::task("inspect auth").with_line(pending),
            Position::Last,
        )
        .unwrap();
    runner.run().await.unwrap();
    let line = queue.line(pending).unwrap();
    assert_eq!(
        line.worktree_path(),
        Some(planned.as_str()),
        "the planned workline path was not bound"
    );
    assert!(
        Path::new(&planned).is_dir(),
        "line worktree missing: {planned}"
    );
    assert_eq!(line.branch, "pearl/auth");
    assert_eq!(
        git(Path::new(&planned), &["branch", "--show-current"]),
        "pearl/auth"
    );
    assert_eq!(queue.get(id).unwrap().state, pearl_core::NodeState::Done);
    std::fs::remove_dir_all(&planned).ok();
}

#[rstest]
#[tokio::test]
async fn given_an_existing_row_moved_to_a_planned_workline_when_it_runs_then_it_lands_on_that_line()
{
    let dir = repo();
    let repo_path = dir.path().to_string_lossy().to_string();
    let planned = Line::planned_worktree(&repo_path, "moved");
    let queue = Queue::new();
    let default = queue.default_line();
    let (row, _) = queue
        .place(Request::task("move then run"), Position::Last)
        .unwrap();
    let moved = queue.add_line(
        Line::workline("moved", &repo_path, &planned, "pearl/moved", "main")
            .owned()
            .planned(),
    );
    // A row written on the old line and moved onto the freshly forked empty
    // line: the destination stays planned until this row actually runs.
    queue.assign_line(row, moved).unwrap();
    assert_eq!(queue.line_of(row), Some(moved));

    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("write", write_args("moved.txt")),
            ("commit", commit_args("Moved work")),
        ]),
    );
    runner.run().await.unwrap();

    assert_ne!(moved, default);
    assert_eq!(queue.line_of(row), Some(moved));
    assert_eq!(queue.get(row).unwrap().state, NodeState::Done);
    assert!(
        Path::new(&planned).is_dir(),
        "the moved row never materialized its planned worktree: {planned}"
    );
    assert_eq!(
        git(dir.path(), &["log", "-1", "--format=%s"]),
        "Moved work",
        "the moved row's commit was not merged into the repository baseline"
    );
    let merge = queue
        .view()
        .into_iter()
        .find(|node| node.merge_of == Some(moved))
        .expect("no merge row was queued for the moved workline");
    assert_eq!(
        queue.line_of(merge.id),
        Some(default),
        "the moved row's merge was hosted on the wrong line"
    );
    assert_eq!(merge.state, NodeState::Done, "{merge:?}");
    std::fs::remove_dir_all(&planned).ok();
}

#[rstest]
#[tokio::test]
async fn given_a_moved_row_on_a_planned_submodule_workline_when_it_runs_then_it_merges_to_the_submodule_baseline()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks")]);
    let sub = std::fs::canonicalize(sup.root.path().join("vendored/tks")).unwrap();
    let sub_text = sub.to_string_lossy().to_string();
    let planned = Line::planned_worktree(&sub_text, "tokenizer-2");
    let queue = Queue::new();
    let baseline = queue.add_line(
        Line::baseline("tokenizer", &sub_text, "main")
            .owned()
            .submodule(),
    );
    let (row, _) = queue
        .place(
            Request::task("add inner2.txt").with_line(baseline),
            Position::Last,
        )
        .unwrap();
    let moved = queue.add_line(
        Line::workline(
            "tokenizer-2",
            &sub_text,
            &planned,
            "pearl/tokenizer-2",
            "main",
        )
        .owned()
        .planned()
        .submodule(),
    );
    queue.assign_line(row, moved).unwrap();
    let super_head = git(sup.root.path(), &["rev-parse", "HEAD"]);
    let mut runner = runner(
        &queue,
        sup.root.path(),
        Scripted::doing(vec![
            ("write", write_args("inner2.txt")),
            ("commit", commit_args("Moved inner work")),
        ]),
    );
    runner.run().await.unwrap();

    assert_eq!(queue.line_of(row), Some(moved));
    assert_eq!(queue.get(row).unwrap().state, NodeState::Done);
    assert!(
        Path::new(&planned).is_dir(),
        "the moved submodule row never materialized its planned worktree: {planned}"
    );
    assert_eq!(
        git(&sub, &["log", "-1", "--format=%s"]),
        "Moved inner work",
        "the moved submodule row was not merged into its own baseline"
    );
    let merge = queue
        .view()
        .into_iter()
        .find(|node| node.merge_of == Some(moved))
        .expect("no merge row was queued for the moved submodule workline");
    assert_eq!(
        queue.line_of(merge.id),
        Some(baseline),
        "the moved submodule merge was hosted on the superproject default line"
    );
    assert_eq!(merge.state, NodeState::Done, "{merge:?}");
    assert_eq!(
        git(sup.root.path(), &["rev-parse", "HEAD"]),
        super_head,
        "the moved submodule merge changed the superproject checkout"
    );
    std::fs::remove_dir_all(&planned).ok();
}

struct Superproject {
    root: TempDir,
    _sources: Vec<TempDir>,
}

/// A superproject with real gitlink submodules and named `.gitmodules`
/// sections, so routing and the gitlink write guard see the real layout.
fn superproject_with(submodules: &[(&str, &str)]) -> Superproject {
    let dir = repo();
    let mut sources = Vec::new();
    for (name, relpath) in submodules {
        let source = TempDir::new().unwrap();
        git(source.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(source.path().join("inner.txt"), "inner").unwrap();
        git(source.path(), &["add", "inner.txt"]);
        git(source.path(), &["commit", "-qm", "inner"]);
        let source_text = source.path().to_string_lossy().to_string();
        git(
            dir.path(),
            &["submodule", "add", "-q", &source_text, relpath],
        );
        let _ = name;
        sources.push(source);
    }
    let mut modules = String::new();
    for (name, relpath) in submodules {
        modules.push_str(&format!(
            "[submodule \"{name}\"]\n\tpath = {relpath}\n\turl = ../{name}\n"
        ));
    }
    std::fs::write(dir.path().join(".gitmodules"), modules).unwrap();
    git(dir.path(), &["add", ".gitmodules"]);
    git(dir.path(), &["commit", "-qm", "add submodules"]);
    Superproject {
        root: dir,
        _sources: sources,
    }
}

/// A superproject whose repository basename is fixed, so its default baseline
/// line carries a name a task can mention.
fn superproject_named(
    name: &str,
    submodules: &[(&str, &str)],
) -> (TempDir, std::path::PathBuf, Vec<TempDir>) {
    let outer = TempDir::new().unwrap();
    let root = outer.path().join(name);
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    std::fs::write(root.join("base.txt"), "base").unwrap();
    git(&root, &["add", "base.txt"]);
    git(&root, &["commit", "-qm", "base"]);
    let mut sources = Vec::new();
    for (_name, relpath) in submodules {
        let source = TempDir::new().unwrap();
        git(source.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(source.path().join("inner.txt"), "inner").unwrap();
        git(source.path(), &["add", "inner.txt"]);
        git(source.path(), &["commit", "-qm", "inner"]);
        let source_text = source.path().to_string_lossy().to_string();
        git(&root, &["submodule", "add", "-q", &source_text, relpath]);
        sources.push(source);
    }
    let mut modules = String::new();
    for (name, relpath) in submodules {
        modules.push_str(&format!(
            "[submodule \"{name}\"]\n\tpath = {relpath}\n\turl = ../{name}\n"
        ));
    }
    std::fs::write(root.join(".gitmodules"), modules).unwrap();
    git(&root, &["add", ".gitmodules"]);
    git(&root, &["commit", "-qm", "add submodules"]);
    (outer, root, sources)
}

#[rstest]
#[tokio::test]
async fn given_a_task_naming_a_submodule_path_when_it_runs_then_the_row_moves_to_that_submodule_line()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks")]);
    let queue = Queue::new();
    let mut runner = runner(&queue, sup.root.path(), Scripted::text());
    let (id, _) = queue.append("fix vendored/tks/src/lib.rs");
    runner.run().await.unwrap();
    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    let line = queue.line(row.line.unwrap()).expect("row has no line");
    assert_eq!(line.name, "tokenizer");
    assert_eq!(
        line.branch, "main",
        "the submodule baseline must track the repository's checked-out branch"
    );
    let expected = std::fs::canonicalize(sup.root.path().join("vendored/tks")).unwrap();
    assert_eq!(line.repo, expected.to_string_lossy());
    assert!(
        line.is_baseline(),
        "the submodule line must be a baseline, not a workline"
    );
    assert!(line.worktree_path().is_none());
    assert!(line.submodule);
    assert!(
        row.notices
            .iter()
            .any(|n| n.contains("moved row to line:tokenizer")),
        "the move was not announced: {:?}",
        row.notices
    );
}

#[rstest]
#[tokio::test]
async fn given_a_task_naming_two_submodules_on_the_default_line_when_it_runs_then_it_splits_onto_both_submodule_baselines()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks"), ("parser", "deps/parser")]);
    let queue = Queue::new();
    let mut runner = runner(&queue, sup.root.path(), Scripted::text());
    let (id, _) = queue.append("sync tokenizer with parser");
    runner.run().await.unwrap();
    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    let result = row.result.clone().unwrap_or_default();
    assert!(
        result.contains("split into 2 lines"),
        "the split was not reported: {result}"
    );
    assert_eq!(
        queue.line_of(id),
        Some(queue.default_line()),
        "the parent row left the default line"
    );
    let children: Vec<_> = queue
        .view()
        .into_iter()
        .filter(|node| node.split_from == Some(id))
        .collect();
    assert_eq!(
        children.len(),
        2,
        "expected one split row per submodule: {children:?}"
    );
    let mut names = Vec::new();
    for child in &children {
        assert_eq!(child.title, "sync tokenizer with parser");
        assert_eq!(child.state, NodeState::Done, "{child:?}");
        let line = queue
            .line(child.line.unwrap())
            .expect("split row has no line");
        assert!(line.is_baseline(), "{} must be a baseline", line.name);
        assert!(line.worktree_path().is_none());
        assert_eq!(line.branch, "main");
        assert!(line.submodule);
        names.push(line.name.clone());
    }
    names.sort();
    assert_eq!(names, vec!["parser".to_string(), "tokenizer".to_string()]);
}

#[rstest]
#[tokio::test]
async fn given_a_human_at_the_surface_when_a_row_names_two_submodules_then_nothing_moves_until_they_say_yes()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks"), ("parser", "deps/parser")]);
    let queue = Queue::new();
    let mut runner = runner_at_surface(&queue, sup.root.path(), Scripted::text());
    let (id, _) = queue.append("sync tokenizer with parser");
    // The human is sitting at the surface, and the runner holds the row for as
    // long as the question stands -- exactly as it does while the row waits on
    // the `ask` tool. So the story answers from beside the loop, the way a
    // person at the keyboard does.
    let watching = queue.clone();
    let asked = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let said = std::sync::Arc::clone(&asked);
    let answerer = tokio::spawn(async move {
        for _ in 0..400 {
            if watching.get(id).map(|n| n.state) == Some(NodeState::AwaitingInput) {
                let question = watching
                    .get(id)
                    .and_then(|n| n.question.clone())
                    .unwrap_or_default();
                assert!(
                    question.contains("line:tokenizer") && question.contains("line:parser"),
                    "the question did not name the lines it would dispatch to: {question:?}"
                );
                assert!(
                    watching
                        .view()
                        .into_iter()
                        .all(|node| node.split_from.is_none()),
                    "a child row was placed before the human answered"
                );
                *said.lock().unwrap() = question;
                watching.answer(id, "y").unwrap();
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the runner never asked about the dispatch");
    });
    for _ in 0..20 {
        if queue.get(id).map(|n| n.state) == Some(NodeState::Done) {
            break;
        }
        runner.step().await.unwrap();
    }
    answerer.await.unwrap();
    let asked = asked.lock().unwrap().clone();
    assert!(
        asked.contains("dispatch this row to 2 lines"),
        "the question did not say the row would be split: {asked:?}"
    );
    let children: Vec<_> = queue
        .view()
        .into_iter()
        .filter(|node| node.split_from == Some(id))
        .collect();
    assert_eq!(
        children.len(),
        2,
        "the yes did not place one row per line: {children:?}"
    );
    assert!(
        queue
            .get(id)
            .unwrap()
            .result
            .clone()
            .unwrap_or_default()
            .contains("split into 2 lines"),
        "the parent did not report the split"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_fanned_out_child_when_its_model_is_asked_then_it_is_told_which_line_it_owns() {
    let sup = superproject_with(&[("tokenizer", "vendored/tks"), ("parser", "deps/parser")]);
    let queue = Queue::new();
    let recorded = Recording::new();
    let mut runner = runner_at_surface(&queue, sup.root.path(), recorded.handle());
    let (id, _) = queue.append("sync tokenizer with parser");
    let watching = queue.clone();
    let answerer = tokio::spawn(async move {
        for _ in 0..400 {
            if watching.get(id).map(|n| n.state) == Some(NodeState::AwaitingInput) {
                watching.answer(id, "y").unwrap();
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the runner never asked about the dispatch");
    });
    for _ in 0..40 {
        if queue.get(id).map(|n| n.state) == Some(NodeState::Done) {
            let settled = queue
                .view()
                .into_iter()
                .filter(|node| node.split_from == Some(id))
                .all(|child| child.state == NodeState::Done);
            if settled {
                break;
            }
        }
        runner.step().await.unwrap();
    }
    answerer.await.unwrap();
    let said = recorded.said();
    let at_note = said
        .iter()
        .position(|text| text.contains("This row owns line:tokenizer"))
        .unwrap_or_else(|| {
            panic!("the tokenizer child was never told which line it owns: {said:#?}")
        });
    let note = &said[at_note];
    assert!(
        note.contains("the whole original draft"),
        "the note did not say the draft was copied to every line: {note}"
    );
    let at_draft = said
        .iter()
        .position(|text| text.contains("sync tokenizer with parser"))
        .unwrap_or_else(|| panic!("the child never read the draft itself: {said:#?}"));
    assert!(
        at_note < at_draft,
        "the note came after the draft it explains: {said:#?}"
    );
    assert!(
        said.iter()
            .any(|text| text.contains("This row owns line:parser")),
        "the parser child was never told which line it owns: {said:#?}"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_human_at_the_surface_when_they_refuse_a_dispatch_then_the_row_runs_on_its_own_line()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks"), ("parser", "deps/parser")]);
    let queue = Queue::new();
    let mut runner = runner_at_surface(&queue, sup.root.path(), Scripted::text());
    let (id, _) = queue.append("sync tokenizer with parser");
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watching = queue.clone();
    let seen = std::sync::Arc::clone(&asked);
    let answerer = tokio::spawn(async move {
        for _ in 0..400 {
            if watching.get(id).map(|n| n.state) == Some(NodeState::AwaitingInput) {
                seen.store(true, Ordering::Relaxed);
                watching.answer(id, "n").unwrap();
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the runner never asked about the dispatch");
    });
    for _ in 0..20 {
        if queue.get(id).map(|n| n.state) == Some(NodeState::Done) {
            break;
        }
        runner.step().await.unwrap();
    }
    answerer.await.unwrap();
    assert!(
        asked.load(Ordering::Relaxed),
        "the runner never asked about the dispatch"
    );
    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        queue.line_of(id),
        Some(queue.default_line()),
        "a refused dispatch moved the row off its line"
    );
    assert_eq!(
        queue
            .view()
            .into_iter()
            .filter(|node| node.split_from == Some(id))
            .count(),
        0,
        "a refused dispatch still opened child rows"
    );
    assert!(
        row.notices
            .iter()
            .any(|notice| notice.contains("kept this row on its line")),
        "the row did not say the human refused the dispatch: {:?}",
        row.notices
    );
}

#[rstest]
#[tokio::test]
async fn given_a_human_at_the_surface_when_a_row_stops_on_a_dispatch_question_then_the_rows_behind_it_wait()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks"), ("parser", "deps/parser")]);
    let queue = Queue::new();
    let mut runner = runner_at_surface(&queue, sup.root.path(), Scripted::text());
    let (id, _) = queue.append("sync tokenizer with parser");
    // A second row on the same line, queued behind the one that asks. The
    // question has to hold that line: a row that ran on past an unanswered
    // question would be working on the line the answer is about to move work
    // off, and the human would read "settled" over a question still standing.
    let (behind, _) = queue.append("read the notes on this line");
    let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watching = queue.clone();
    let seen = std::sync::Arc::clone(&ran);
    let answerer = tokio::spawn(async move {
        for _ in 0..500 {
            if watching
                .get(behind)
                .is_some_and(|n| matches!(n.state, NodeState::Running | NodeState::Done))
            {
                seen.store(true, Ordering::Relaxed);
            }
            if watching
                .get(id)
                .is_some_and(|n| n.state == NodeState::AwaitingInput)
            {
                // Give the line's next row every chance to start while the
                // question stands, then answer.
                tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                if watching
                    .get(behind)
                    .is_some_and(|n| matches!(n.state, NodeState::Running | NodeState::Done))
                {
                    seen.store(true, Ordering::Relaxed);
                }
                watching.answer(id, "n").unwrap();
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the runner never asked about the dispatch");
    });
    for _ in 0..20 {
        if queue.get(behind).map(|n| n.state) == Some(NodeState::Done) {
            break;
        }
        runner.step().await.unwrap();
    }
    answerer.await.unwrap();
    assert!(
        !ran.load(Ordering::Relaxed),
        "a row behind the question ran while the question stood"
    );
    assert_eq!(queue.get(behind).map(|n| n.state), Some(NodeState::Done));
}

#[rstest]
#[tokio::test]
async fn given_a_row_pearl_opened_to_commit_a_submodule_path_when_it_runs_then_it_never_asks_to_be_dispatched()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks"), ("parser", "deps/parser")]);
    let queue = Queue::new();
    // The row PEARL opens after another row leaves a submodule path behind
    // carries that path in its title -- exactly the text a dispatch reads.
    let (origin, _) = queue.append("commit nothing here");
    let (commit, _) = queue.append("Commit the 1 path(s) row #1 left uncommitted: vendored/tks; use the commit tool so the next row on this line can run");
    queue.commit_of_to(commit, origin).unwrap();
    let mut runner = runner_at_surface(&queue, sup.root.path(), Scripted::text());
    for _ in 0..10 {
        if queue.get(commit).map(|n| n.state) == Some(NodeState::Done) {
            break;
        }
        runner.step().await.unwrap();
    }
    let row = queue.get(commit).unwrap();
    assert_eq!(
        row.state,
        NodeState::Done,
        "a commit row stopped instead of running: {row:?}"
    );
    assert!(
        row.question.is_none(),
        "a commit row asked to be dispatched: {:?}",
        row.question
    );
    assert_eq!(
        queue.line_of(commit),
        Some(queue.default_line()),
        "a commit row was moved off its line by its own title"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_parent_release_script_naming_two_submodules_when_it_runs_then_the_row_stays_on_the_parent_line()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks"), ("parser", "deps/parser")]);
    std::fs::write(sup.root.path().join("release_one.sh"), "#!/bin/sh\n").unwrap();
    git(sup.root.path(), &["add", "release_one.sh"]);
    git(sup.root.path(), &["commit", "-qm", "add release script"]);
    let queue = Queue::new();
    let mut runner = runner(&queue, sup.root.path(), Scripted::text());
    let (id, _) = queue.append("在父仓库跑 `./release_one.sh tokenizer 0.1.5`，再发 parser 0.2.0");
    runner.run().await.unwrap();
    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        queue.line_of(id),
        Some(queue.default_line()),
        "the parent release row left the parent line"
    );
    assert!(
        !row.result
            .clone()
            .unwrap_or_default()
            .contains("split into"),
        "the parent release row was fanned out: {:?}",
        row.result
    );
    let children = queue
        .view()
        .into_iter()
        .filter(|node| node.split_from == Some(id))
        .count();
    assert_eq!(children, 0, "the parent release row opened submodule rows");
    assert!(
        row.notices
            .iter()
            .any(|notice| notice.contains("origin path ./release_one.sh")
                && notice.contains("stays on its line")),
        "the row did not say why it stayed: {:?}",
        row.notices
    );
}

#[rstest]
#[tokio::test]
async fn given_a_parent_script_naming_one_submodule_when_it_runs_then_the_row_is_not_moved_off_the_parent_line()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks")]);
    std::fs::write(sup.root.path().join("release_one.sh"), "#!/bin/sh\n").unwrap();
    git(sup.root.path(), &["add", "release_one.sh"]);
    git(sup.root.path(), &["commit", "-qm", "add release script"]);
    let queue = Queue::new();
    let mut runner = runner(&queue, sup.root.path(), Scripted::text());
    let (id, _) = queue.append("在父仓库跑 `./release_one.sh tokenizer 0.1.5`");
    runner.run().await.unwrap();
    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        queue.line_of(id),
        Some(queue.default_line()),
        "the parent release row moved to the submodule line"
    );
    assert!(
        !row.notices
            .iter()
            .any(|notice| notice.contains("moved row to line")),
        "the row was moved: {:?}",
        row.notices
    );
}
#[rstest]
#[tokio::test]
async fn given_a_split_child_whose_answer_names_both_submodules_when_it_settles_then_no_row_opens_after_it()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks"), ("parser", "deps/parser")]);
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        sup.root.path(),
        Repeats {
            calls: AtomicUsize::new(0),
        },
    );
    let (id, _) = queue.append("sync tokenizer with parser");
    runner.step().await.unwrap();
    let children: Vec<_> = queue
        .all_nodes()
        .into_iter()
        .filter(|n| n.split_from == Some(id))
        .collect();
    assert_eq!(children.len(), 2, "the fan-out did not happen");
    let child = children[0].id;
    let before = queue.all_nodes().len();

    let ran = runner.step().await.unwrap();
    assert_eq!(
        ran,
        Some(child),
        "the step ran a different row than the member"
    );

    let row = queue.get(child).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        queue.all_nodes().len(),
        before,
        "a dispatch member's next move opened another row instead of leaving the round to the default baseline"
    );
    assert!(
        queue
            .all_nodes()
            .iter()
            .all(|n| n.opened_after != Some(child)),
        "a row was opened after a dispatch member"
    );
    assert!(
        row.result
            .as_deref()
            .is_some_and(|said| said.contains("tokenizer and parser")),
        "the member's answer was lost while the coordinator still has to read it"
    );
}
#[rstest]
#[tokio::test]
async fn given_a_superproject_row_when_a_file_tool_writes_into_a_submodule_then_the_write_is_refused()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks")]);
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        sup.root.path(),
        Scripted::doing(vec![("write", write_args("vendored/tks/owned.txt"))]),
    );
    let (id, _) = queue.append("write a note");
    runner.run().await.unwrap();
    assert_eq!(queue.get(id).unwrap().state, NodeState::Done);
    assert!(
        !sup.root.path().join("vendored/tks/owned.txt").exists(),
        "a superproject row wrote into the submodule worktree"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_conflicted_merge_when_a_row_changes_nothing_then_a_resolve_row_queues_after_it() {
    let dir = repo();
    git(dir.path(), &["checkout", "-q", "-b", "other"]);
    std::fs::write(dir.path().join("base.txt"), "other side").unwrap();
    git(dir.path(), &["commit", "-qam", "other"]);
    git(dir.path(), &["checkout", "-q", "main"]);
    std::fs::write(dir.path().join("base.txt"), "main side").unwrap();
    git(dir.path(), &["commit", "-qam", "main"]);
    let merge = git_out(dir.path(), &["merge", "other"]);
    assert!(!merge.status.success(), "the merge did not conflict");
    let queue = Queue::new();
    let mut runner = runner(&queue, dir.path(), Scripted::text());
    let (id, _) = queue.append("hello");
    runner.step().await.unwrap();
    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert!(
        row.notices
            .iter()
            .any(|n| n.contains("queued row #") && n.contains("base.txt")),
        "{:?}",
        row.notices
    );
    let resolve = queue
        .view()
        .into_iter()
        .find(|n| n.title.starts_with("Resolve merge conflicts"))
        .expect("no resolve row queued");
    assert!(resolve.title.contains("base.txt"), "{}", resolve.title);
    assert_eq!(resolve.state, NodeState::Queued);
    assert_eq!(queue.line_of(resolve.id), Some(queue.default_line()));
    assert_eq!(queue.view_ids(), vec![id, resolve.id]);
}

#[rstest]
#[tokio::test]
async fn given_a_sync_conflict_when_the_resolve_row_runs_then_a_commit_row_finishes_the_rebase() {
    let dir = repo();
    let base = git(dir.path(), &["rev-parse", "HEAD"]);
    let wt = dir.path().parent().unwrap().join(format!(
        "{}-line",
        dir.path().file_name().unwrap().to_string_lossy()
    ));
    git(
        dir.path(),
        &["worktree", "add", "-q", "-b", "line", wt.to_str().unwrap()],
    );
    std::fs::write(wt.join("base.txt"), "line side").unwrap();
    git(&wt, &["commit", "-qam", "line work"]);
    std::fs::write(dir.path().join("base.txt"), "main side").unwrap();
    git(dir.path(), &["commit", "-qam", "main work"]);

    let queue = Queue::new();
    let line = queue.add_line(Line::new(
        "line",
        dir.path().to_string_lossy(),
        wt.to_string_lossy(),
        "line",
        &base,
        true,
    ));
    // The resolve row writes the resolution; a second row commits it through
    // Pearl's commit tool so the repository's commit-msg hook decides.
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("write", write_args("base.txt")),
            ("", String::new()),
            ("commit", commit_args("Resolve the line rebase")),
            ("", String::new()),
        ]),
    );
    let (id, _) = queue
        .place(
            Request::task("continue on the line").with_line(line),
            Position::Last,
        )
        .unwrap();

    let mut steps = 0;
    while runner.step().await.unwrap().is_some() {
        steps += 1;
        assert!(
            steps < 12,
            "the runner kept opening resolve rows instead of settling the sync"
        );
    }

    let rows = queue.view();
    let resolves: Vec<_> = rows
        .iter()
        .filter(|n| n.title.starts_with("Resolve merge conflicts"))
        .collect();
    assert_eq!(
        resolves.len(),
        1,
        "sync opened {} conflict resolve rows: {resolves:?}",
        resolves.len()
    );
    assert_eq!(resolves[0].state, NodeState::Done, "{:?}", resolves[0]);
    let commits: Vec<_> = rows
        .iter()
        .filter(|n| n.title.starts_with("Commit the resolved merge"))
        .collect();
    assert_eq!(
        commits.len(),
        1,
        "sync did not open one commit row: {commits:?}"
    );
    assert_eq!(commits[0].state, NodeState::Done, "{:?}", commits[0]);
    assert_eq!(queue.get(id).unwrap().state, NodeState::Done);
    assert!(
        !pearl_git::worktree::in_merge(&wt),
        "the rebase was left in progress"
    );
    assert_eq!(
        git(&wt, &["log", "-1", "--format=%s"]),
        "Resolve the line rebase",
        "the commit tool's message did not land on the line"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("base.txt")).unwrap(),
        "row work"
    );
    std::fs::remove_dir_all(&wt).ok();
}

#[rstest]
#[tokio::test]
async fn given_a_non_fast_forward_line_merge_when_it_drains_then_the_commit_tool_and_hook_decide() {
    use std::os::unix::fs::PermissionsExt;

    let dir = repo();
    let base = git(dir.path(), &["rev-parse", "HEAD"]);
    let wt = worktree(&dir, "line-b");
    std::fs::write(wt.join("side.txt"), "side").unwrap();
    pearl_git::worktree::commit_paths(&wt, "line work", &[String::from("side.txt")]).unwrap();
    std::fs::write(dir.path().join("main.txt"), "main").unwrap();
    pearl_git::worktree::commit_paths(dir.path(), "main work", &[String::from("main.txt")])
        .unwrap();
    // The branch and the baseline have diverged. Removing the worktree before
    // the merge drains keeps the runner from rebasing the line into a
    // fast-forward, so the merge must go through a commit row.
    let wt_text = wt.to_string_lossy().to_string();
    git(dir.path(), &["worktree", "remove", "--force", &wt_text]);

    let hooks = dir.path().join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("commit-msg");
    std::fs::write(
        &hook,
        "#!/bin/sh\nhead -n1 \"$1\" | grep -q '^Project: ' || { echo 'the project wants Project: ' >&2; exit 1; }\n",
    )
    .unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();

    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("commit", commit_args("wrong style merge")),
            ("commit", commit_args("Project: merge line-b")),
            ("", String::new()),
        ]),
    );
    let line = queue.add_line(
        Line::workline(
            "line-b",
            dir.path().to_string_lossy(),
            wt.to_string_lossy(),
            "line-b",
            &base,
        )
        .owned(),
    );
    assert!(queue.request_merge(line));

    let mut steps = 0;
    while runner.step().await.unwrap().is_some() {
        steps += 1;
        assert!(
            steps < 10,
            "the merge did not settle through one commit row"
        );
    }

    let rows = queue.view();
    let commits: Vec<_> = rows
        .iter()
        .filter(|n| n.title.starts_with("Commit the merge of line-b"))
        .collect();
    assert_eq!(commits.len(), 1, "no commit row opened: {commits:?}");
    assert_eq!(commits[0].state, NodeState::Done, "{:?}", commits[0]);
    assert!(
        commits[0].commit_only,
        "the merge-commit resolve row did not run as a commit hand-off: {:?}",
        commits[0]
    );
    assert!(
        commits[0].bills.len() <= 4,
        "the merge-commit row ran past the short hand-off budget: {} rounds",
        commits[0].bills.len()
    );
    assert!(
        !pearl_git::worktree::in_merge(dir.path()),
        "the merge was left in progress"
    );
    assert_eq!(
        git(dir.path(), &["log", "-1", "--format=%s"]),
        "Project: merge line-b",
        "the hook-valid commit message did not land on the merge"
    );
    let parents = git(dir.path(), &["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(
        parents.split_whitespace().count(),
        3,
        "the merged line did not produce a merge commit: {parents}"
    );
    let merges: Vec<_> = rows
        .iter()
        .filter(|node| node.merge_of == Some(line))
        .collect();
    assert_eq!(
        merges.len(),
        1,
        "no merge row recorded the merge: {merges:?}"
    );
    assert_eq!(merges[0].state, NodeState::Done, "{:?}", merges[0]);
    assert!(
        queue.merge_row_for(line).is_none(),
        "the merge row did not settle"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("side.txt")).unwrap(),
        "side"
    );
    std::fs::remove_dir_all(&wt).ok();
}

#[rstest]
#[tokio::test]
async fn given_a_submodule_line_merge_conflict_when_it_resolves_then_the_row_works_in_the_submodule_checkout()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks")]);
    let sub = std::fs::canonicalize(sup.root.path().join("vendored/tks")).unwrap();
    let sub_text = sub.to_string_lossy().to_string();
    let base = git(&sub, &["rev-parse", "HEAD"]);

    let scratch = TempDir::new().unwrap();
    let wt = scratch.path().join("tokenizer-line");
    git(
        &sub,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "pearl/tokenizer",
            wt.to_str().unwrap(),
        ],
    );
    std::fs::write(wt.join("inner.txt"), "line side").unwrap();
    git(&wt, &["commit", "-qam", "line side"]);
    std::fs::write(sub.join("inner.txt"), "main side").unwrap();
    git(&sub, &["commit", "-qam", "main side"]);

    let queue = Queue::new();
    let line = queue.add_line(
        Line::new(
            "tokenizer",
            &sub_text,
            wt.to_string_lossy(),
            "pearl/tokenizer",
            &base,
            true,
        )
        .owned()
        .submodule(),
    );
    assert!(queue.request_merge(line));

    let mut runner = runner(
        &queue,
        sup.root.path(),
        Scripted::doing(vec![
            ("write", write_args("inner.txt")),
            ("commit", commit_args("Resolve the submodule merge")),
        ]),
    );
    runner.run().await.unwrap();

    let rows = queue.view();
    let resolve = rows
        .iter()
        .find(|n| n.title.starts_with("Resolve merge conflicts"))
        .expect("no resolve row opened");
    assert_eq!(
        queue.line_of(resolve.id),
        Some(line),
        "the resolve row belongs to the submodule line, not the superproject"
    );
    assert_eq!(resolve.state, NodeState::Done, "{resolve:?}");
    assert!(
        !resolve
            .notices
            .iter()
            .any(|n| n.contains("superproject line cannot write")),
        "the resolve row was refused as a superproject write: {:?}",
        resolve.notices
    );
    assert_eq!(
        std::fs::read_to_string(sub.join("inner.txt")).unwrap(),
        "row work",
        "the resolution did not land in the submodule checkout"
    );
    assert!(
        !sup.root.path().join("inner.txt").exists(),
        "the resolution landed in the superproject checkout"
    );
    assert!(
        !pearl_git::worktree::in_merge(&sub),
        "the submodule merge was left in progress"
    );
    assert_eq!(
        git(&sub, &["log", "-1", "--format=%s"]),
        "Resolve the submodule merge"
    );
    let parents = git(&sub, &["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(
        parents.split_whitespace().count(),
        3,
        "the submodule merge did not produce a merge commit: {parents}"
    );

    let wt_text = wt.to_string_lossy().to_string();
    let _ = git_out(&sub, &["worktree", "remove", "--force", &wt_text]);
    let _ = git_out(&sub, &["branch", "-D", "pearl/tokenizer"]);
}

#[rstest]
#[tokio::test]
async fn given_a_submodule_workline_needing_a_merge_commit_when_it_drains_then_the_commit_is_hosted_on_the_submodule_baseline()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks")]);
    let sub = std::fs::canonicalize(sup.root.path().join("vendored/tks")).unwrap();
    let sub_text = sub.to_string_lossy().to_string();
    let base = git(&sub, &["rev-parse", "HEAD"]);

    let scratch = TempDir::new().unwrap();
    let wt = scratch.path().join("tokenizer-branch");
    git(
        &sub,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "pearl/tokenizer",
            wt.to_str().unwrap(),
        ],
    );
    std::fs::write(wt.join("side.txt"), "side").unwrap();
    git(&wt, &["add", "side.txt"]);
    git(&wt, &["commit", "-qm", "line side"]);
    // The workline has diverged from the baseline. Removing its worktree
    // before the merge drains means the runner cannot rebase it into a
    // fast-forward, so merging back must produce a merge commit row.
    let wt_text = wt.to_string_lossy().to_string();
    git(&sub, &["worktree", "remove", "--force", &wt_text]);
    std::fs::write(sub.join("main.txt"), "main").unwrap();
    git(&sub, &["add", "main.txt"]);
    git(&sub, &["commit", "-qm", "main side"]);

    let queue = Queue::new();
    queue.set_default_line(
        &sup.root.path().to_string_lossy(),
        &sup.root.path().to_string_lossy(),
        "main",
        "abc",
    );
    let baseline = queue.add_line(
        Line::baseline("tokenizer", &sub_text, "main")
            .owned()
            .submodule(),
    );
    let line = queue.add_line(
        Line::workline(
            "tokenizer-work",
            &sub_text,
            wt.to_string_lossy(),
            "pearl/tokenizer",
            &base,
        )
        .owned()
        .submodule(),
    );
    assert!(
        queue.request_merge(line),
        "a workline must be able to request a merge"
    );
    assert_eq!(
        queue.merge_host_line(line),
        Some(baseline),
        "the merge must be hosted on the submodule baseline, not the superproject default line"
    );

    let mut runner = runner(
        &queue,
        sup.root.path(),
        Scripted::doing(vec![(
            "commit",
            commit_args("Merge pearl/tokenizer into main"),
        )]),
    );
    runner.run().await.unwrap();

    let rows = queue.view();
    let commit = rows
        .iter()
        .find(|n| n.title.starts_with("Commit the merge of pearl/tokenizer"))
        .expect("no merge commit row opened");
    assert_eq!(
        queue.line_of(commit.id),
        Some(baseline),
        "the commit row must belong to the submodule baseline"
    );
    assert_eq!(commit.state, NodeState::Done, "{commit:?}");
    assert!(
        queue.line(baseline).unwrap().is_baseline(),
        "the baseline must stay worktree-free after hosting the merge"
    );
    assert!(
        queue.line(baseline).unwrap().worktree_path().is_none(),
        "the merge commit row cut a worktree for the baseline"
    );
    assert!(
        !pearl_git::worktree::in_merge(&sub),
        "the submodule merge was left in progress"
    );
    assert_eq!(
        git(&sub, &["log", "-1", "--format=%s"]),
        "Merge pearl/tokenizer into main"
    );
    let parents = git(&sub, &["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(
        parents.split_whitespace().count(),
        3,
        "the submodule merge did not produce a merge commit: {parents}"
    );
    assert!(
        !sup.root.path().join("main.txt").exists(),
        "the merge commit landed in the superproject checkout"
    );

    let wt_text = wt.to_string_lossy().to_string();
    let _ = git_out(&sub, &["worktree", "remove", "--force", &wt_text]);
    let _ = git_out(&sub, &["branch", "-D", "pearl/tokenizer"]);
}

#[rstest]
#[tokio::test]
async fn given_a_row_on_a_submodule_baseline_when_it_commits_then_it_commits_in_place_and_never_requests_a_merge()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks")]);
    let sub = std::fs::canonicalize(sup.root.path().join("vendored/tks")).unwrap();
    let sub_text = sub.to_string_lossy().to_string();
    let queue = Queue::new();
    let baseline = queue.add_line(
        Line::baseline("tokenizer", &sub_text, "main")
            .owned()
            .submodule(),
    );
    let (id, _) = queue
        .place(
            Request::task("add baseline.txt").with_line(baseline),
            Position::Last,
        )
        .unwrap();
    let mut runner = runner(
        &queue,
        sup.root.path(),
        Scripted::doing(vec![
            ("write", write_args("baseline.txt")),
            ("commit", commit_args("Baseline work")),
        ]),
    );
    runner.run().await.unwrap();

    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done, "{row:?}");
    assert_eq!(queue.line_of(id), Some(baseline));
    assert_eq!(
        git(&sub, &["log", "-1", "--format=%s"]),
        "Baseline work",
        "the baseline row did not commit to the submodule checkout"
    );
    assert_eq!(
        worktree_status(&sub),
        "",
        "the submodule checkout was left dirty after the baseline row"
    );
    assert!(
        queue
            .view()
            .iter()
            .all(|node| node.merge_of != Some(baseline)),
        "a baseline row must never request a merge"
    );
    assert!(
        queue.line(baseline).unwrap().is_baseline(),
        "the submodule baseline turned into a workline"
    );
    let rows = queue.view();
    assert_eq!(
        rows.len(),
        1,
        "a completed row was copied to another line: {rows:?}"
    );
    assert_eq!(
        queue.line_of(rows[0].id),
        Some(baseline),
        "the row left its own line"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_submodule_line_row_naming_a_sibling_when_it_runs_then_it_moves_to_the_sibling_baseline()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks"), ("parser", "deps/parser")]);
    let sub = std::fs::canonicalize(sup.root.path().join("vendored/tks")).unwrap();
    let sub_text = sub.to_string_lossy().to_string();
    let queue = Queue::new();
    let baseline = queue.add_line(
        Line::baseline("tokenizer", &sub_text, "main")
            .owned()
            .submodule(),
    );
    let (id, _) = queue
        .place(
            Request::task("sync tokenizer with parser").with_line(baseline),
            Position::Last,
        )
        .unwrap();
    let mut runner = runner(&queue, sup.root.path(), Scripted::text());
    runner.run().await.unwrap();

    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done, "{row:?}");
    let line = queue.line(row.line.unwrap()).expect("row has no line");
    assert_eq!(
        line.name, "parser",
        "a submodule baseline did not dispatch onto the sibling baseline"
    );
    assert!(line.is_baseline() && line.submodule);
    assert!(
        row.notices
            .iter()
            .any(|n| n.contains("moved row to line:parser")),
        "the move was not announced: {:?}",
        row.notices
    );
}

#[rstest]
#[tokio::test]
async fn given_a_submodule_workline_row_that_commits_when_it_finishes_then_the_merge_is_hosted_on_the_submodule_baseline()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks")]);
    let sub = std::fs::canonicalize(sup.root.path().join("vendored/tks")).unwrap();
    let sub_text = sub.to_string_lossy().to_string();
    let base = pearl_git::worktree::head_sha(&sub).unwrap();
    let holder = TempDir::new().unwrap();
    let wt = holder.path().join("tokenizer-worktree");
    let wt_text = wt.to_string_lossy().to_string();
    git(
        &sub,
        &["worktree", "add", "-q", "-b", "pearl/tokenizer", &wt_text],
    );

    let queue = Queue::new();
    let baseline = queue.add_line(
        Line::baseline("tokenizer", &sub_text, "main")
            .owned()
            .submodule(),
    );
    let work = queue.add_line(
        Line::workline("tokenizer-2", &sub_text, &wt_text, "pearl/tokenizer", &base)
            .owned()
            .submodule(),
    );
    let (id, _) = queue
        .place(
            Request::task("write inner2.txt").with_line(work),
            Position::Last,
        )
        .unwrap();
    let super_head = git(sup.root.path(), &["rev-parse", "HEAD"]);
    let mut runner = runner(
        &queue,
        sup.root.path(),
        Scripted::doing(vec![
            ("write", write_args("inner2.txt")),
            ("commit", commit_args("Inner work")),
        ]),
    );
    runner.run().await.unwrap();

    assert_eq!(queue.get(id).unwrap().state, NodeState::Done);
    let merge = queue
        .view()
        .into_iter()
        .find(|node| node.merge_of == Some(work))
        .expect("the finished submodule workline did not request a merge");
    assert_eq!(
        queue.line_of(merge.id),
        Some(baseline),
        "the submodule merge row was hosted on the superproject default line instead of the submodule baseline"
    );
    assert_eq!(
        merge.state,
        NodeState::Done,
        "the merge row did not finish: {merge:?}"
    );
    assert_eq!(
        git(&sub, &["log", "-1", "--format=%s"]),
        "Inner work",
        "the workline commit was not merged into the submodule baseline"
    );
    assert_eq!(
        git(sup.root.path(), &["rev-parse", "HEAD"]),
        super_head,
        "the submodule merge changed the superproject checkout"
    );
    assert!(
        queue
            .view()
            .iter()
            .all(|node| node.title == "write inner2.txt"
                || node.title.starts_with("Merge pearl/tokenizer")),
        "unexpected rows were copied between lines: {:?}",
        queue.view()
    );

    let _ = git_out(&sub, &["worktree", "remove", "--force", &wt_text]);
    let _ = git_out(&sub, &["branch", "-D", "pearl/tokenizer"]);
}

#[rstest]
#[tokio::test]
async fn given_an_out_of_tree_submodule_baseline_when_a_row_writes_and_commits_then_it_commits_in_its_external_checkout()
 {
    let base = TempDir::new().unwrap();
    let sup = base.path().join("rust");
    std::fs::create_dir_all(&sup).unwrap();
    git(&sup, &["init", "-q", "-b", "main"]);
    std::fs::write(sup.join("base.txt"), "base").unwrap();
    git(&sup, &["add", "base.txt"]);
    git(&sup, &["commit", "-qm", "base"]);

    let outside = base.path().join("vendor/tks");
    std::fs::create_dir_all(&outside).unwrap();
    git(&outside, &["init", "-q", "-b", "main"]);
    std::fs::write(outside.join("lib.rs"), "tks").unwrap();
    git(&outside, &["add", "lib.rs"]);
    git(&outside, &["commit", "-qm", "tks"]);

    std::fs::write(
        sup.join(".gitmodules"),
        "[submodule \"tokenizer\"]\n\tpath = ../vendor/tks\n\turl = ../vendor/tks\n",
    )
    .unwrap();
    git(&sup, &["add", ".gitmodules"]);
    git(&sup, &["commit", "-qm", "reference outside submodule"]);

    let outside = std::fs::canonicalize(&outside).unwrap();
    let outside_text = outside.to_string_lossy().to_string();
    let queue = Queue::new();
    let baseline = queue.add_line(
        Line::baseline("tokenizer", &outside_text, "main")
            .owned()
            .submodule(),
    );
    let (id, _) = queue
        .place(
            Request::task("add outside.txt").with_line(baseline),
            Position::Last,
        )
        .unwrap();
    let mut runner = runner(
        &queue,
        &sup,
        Scripted::doing(vec![
            ("write", write_args("outside.txt")),
            ("commit", commit_args("Outside work")),
        ]),
    );
    runner.run().await.unwrap();

    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done, "{row:?}");
    assert_eq!(queue.line_of(id), Some(baseline));
    assert_eq!(
        git(&outside, &["log", "-1", "--format=%s"]),
        "Outside work",
        "the out-of-tree baseline row did not commit in its external checkout"
    );
    assert!(
        outside.join("outside.txt").exists(),
        "the row did not write into the external checkout"
    );
    assert_eq!(
        worktree_status(&outside),
        "",
        "the external checkout was left dirty after the baseline row"
    );
    assert!(
        !sup.join("outside.txt").exists(),
        "the row wrote into the superproject instead of the external checkout"
    );
    assert!(
        queue
            .view()
            .iter()
            .all(|node| node.merge_of != Some(baseline)),
        "a baseline row must never request a merge"
    );
    let rows = queue.view();
    assert_eq!(
        rows.len(),
        1,
        "a completed row was copied to another line: {rows:?}"
    );
    assert_eq!(
        queue.line_of(rows[0].id),
        Some(baseline),
        "the row left its own line"
    );
}

#[rstest]
#[tokio::test]
async fn given_a_workline_row_naming_its_own_repository_when_it_runs_then_it_stays_on_the_workline()
{
    let (_outer, root, _sources) = superproject_named("pearl-agent", &[]);
    let repo_path = root.to_string_lossy().to_string();
    let planned = Line::planned_worktree(&repo_path, "pearl-agent-9");
    let queue = Queue::new();
    queue.set_default_line(&repo_path, &repo_path, "main", "");
    let work = queue.add_line(
        Line::workline(
            "pearl-agent-9",
            &repo_path,
            &planned,
            "pearl/pearl-agent-9",
            "main",
        )
        .owned()
        .planned(),
    );
    let (id, _) = queue
        .place(
            Request::task("windows环境下使用pearl-agent会有哪些问题").with_line(work),
            Position::Last,
        )
        .unwrap();
    let mut runner = runner(&queue, &root, Scripted::text());
    runner.run().await.unwrap();

    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        queue.line_of(id),
        Some(work),
        "a workline row naming its own repository left its workline"
    );
    assert!(
        row.dispatch_lineage.is_empty() && row.dispatch_group.is_none(),
        "the row was auto-dispatched back to its own baseline: {:?}",
        row.dispatch_lineage
    );
    assert!(
        !row.notices
            .iter()
            .any(|notice| notice.contains("moved row to line")),
        "the row claimed a move it did not make: {:?}",
        row.notices
    );
    std::fs::remove_dir_all(&planned).ok();
}

#[rstest]
#[tokio::test]
async fn given_a_forked_default_workline_when_its_row_names_one_submodule_then_the_row_moves_to_that_submodule_baseline()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks")]);
    let repo_path = sup.root.path().to_string_lossy().to_string();
    let planned = Line::planned_worktree(&repo_path, "rust-2");
    let queue = Queue::new();
    let fork = queue.add_line(
        Line::workline("rust-2", &repo_path, &planned, "pearl/rust-2", "main")
            .owned()
            .planned(),
    );
    let (id, _) = queue
        .place(
            Request::task("fix tokenizer").with_line(fork),
            Position::Last,
        )
        .unwrap();
    let mut runner = runner(&queue, sup.root.path(), Scripted::text());
    runner.run().await.unwrap();

    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    let line = queue.line(row.line.unwrap()).expect("row has no line");
    assert_eq!(
        line.name, "tokenizer",
        "a workline row naming a submodule did not move to its baseline"
    );
    assert!(
        line.is_baseline(),
        "a workline dispatched the row to another workline"
    );
    assert!(
        row.notices
            .iter()
            .any(|n| n.contains("moved row to line:tokenizer")),
        "the move was not announced: {:?}",
        row.notices
    );
    std::fs::remove_dir_all(&planned).ok();
}

#[rstest]
#[tokio::test]
async fn given_a_forked_default_workline_when_its_row_names_two_submodules_then_it_fans_out_onto_both_baselines()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks"), ("parser", "deps/parser")]);
    let repo_path = sup.root.path().to_string_lossy().to_string();
    let planned = Line::planned_worktree(&repo_path, "rust-2");
    let queue = Queue::new();
    let fork = queue.add_line(
        Line::workline("rust-2", &repo_path, &planned, "pearl/rust-2", "main")
            .owned()
            .planned(),
    );
    let (id, _) = queue
        .place(
            Request::task("sync tokenizer with parser").with_line(fork),
            Position::Last,
        )
        .unwrap();
    let mut runner = runner(&queue, sup.root.path(), Scripted::text());
    runner.run().await.unwrap();

    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        queue.line_of(id),
        Some(fork),
        "the parent row left the workline it was typed on"
    );
    let children: Vec<_> = queue
        .view()
        .into_iter()
        .filter(|node| node.split_from == Some(id))
        .collect();
    assert_eq!(
        children.len(),
        2,
        "a workline row naming two submodules did not fan out: {children:?}"
    );
    for child in &children {
        let line = queue.line(child.line.unwrap()).expect("child has no line");
        assert!(
            line.is_baseline() && line.submodule,
            "{} is not a submodule baseline",
            line.name
        );
    }
    std::fs::remove_dir_all(&planned).ok();
}

#[rstest]
#[tokio::test]
async fn given_a_forked_default_workline_when_its_row_commits_then_it_merges_into_the_default_baseline()
 {
    let dir = repo();
    let repo_path = dir.path().to_string_lossy().to_string();
    let planned = Line::planned_worktree(&repo_path, "rust-2");
    let queue = Queue::new();
    let fork = queue.add_line(
        Line::workline("rust-2", &repo_path, &planned, "pearl/rust-2", "main")
            .owned()
            .planned(),
    );
    let (id, _) = queue
        .place(
            Request::task("add forked.txt").with_line(fork),
            Position::Last,
        )
        .unwrap();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("write", write_args("forked.txt")),
            ("commit", commit_args("Fork work")),
        ]),
    );
    runner.run().await.unwrap();

    assert_eq!(queue.line_of(id), Some(fork));
    assert_eq!(queue.get(id).unwrap().state, NodeState::Done);
    assert!(
        dir.path().join("forked.txt").exists(),
        "the fork's commit was not merged into the default baseline"
    );
    assert_eq!(
        git(dir.path(), &["log", "-1", "--format=%s"]),
        "Fork work",
        "the default baseline did not receive the fork's commit"
    );
    let merge = queue
        .view()
        .into_iter()
        .find(|node| node.merge_of == Some(fork))
        .expect("no merge row was queued for the fork");
    assert_eq!(
        queue.line_of(merge.id),
        Some(queue.default_line()),
        "the fork's merge was not hosted on the default baseline"
    );
    assert_eq!(merge.state, NodeState::Done, "{merge:?}");
    std::fs::remove_dir_all(&planned).ok();
}

#[rstest]
#[tokio::test]
async fn given_a_forked_submodule_baseline_when_its_row_commits_then_it_merges_back_to_that_baseline()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks")]);
    let sub = std::fs::canonicalize(sup.root.path().join("vendored/tks")).unwrap();
    let sub_text = sub.to_string_lossy().to_string();
    let planned = Line::planned_worktree(&sub_text, "tokenizer-2");
    let queue = Queue::new();
    let baseline = queue.add_line(
        Line::baseline("tokenizer", &sub_text, "main")
            .owned()
            .submodule(),
    );
    let fork = queue.add_line(
        Line::workline(
            "tokenizer-2",
            &sub_text,
            &planned,
            "pearl/tokenizer-2",
            "main",
        )
        .owned()
        .planned()
        .submodule(),
    );
    let (id, _) = queue
        .place(
            Request::task("add inner2.txt").with_line(fork),
            Position::Last,
        )
        .unwrap();
    let super_head = git(sup.root.path(), &["rev-parse", "HEAD"]);
    let mut runner = runner(
        &queue,
        sup.root.path(),
        Scripted::doing(vec![
            ("write", write_args("inner2.txt")),
            ("commit", commit_args("Inner fork work")),
        ]),
    );
    runner.run().await.unwrap();

    assert_eq!(queue.line_of(id), Some(fork));
    assert_eq!(queue.get(id).unwrap().state, NodeState::Done);
    assert!(
        Path::new(&planned).is_dir(),
        "the submodule fork's worktree was never created: {planned}"
    );
    assert_eq!(
        git(&sub, &["log", "-1", "--format=%s"]),
        "Inner fork work",
        "the fork's commit was not merged back into the submodule baseline"
    );
    let merge = queue
        .view()
        .into_iter()
        .find(|node| node.merge_of == Some(fork))
        .expect("no merge row was queued for the submodule fork");
    assert_eq!(
        queue.line_of(merge.id),
        Some(baseline),
        "the submodule fork's merge was not hosted on its own baseline"
    );
    assert_eq!(merge.state, NodeState::Done, "{merge:?}");
    assert_eq!(
        git(sup.root.path(), &["rev-parse", "HEAD"]),
        super_head,
        "the submodule fork's merge changed the superproject checkout"
    );
    std::fs::remove_dir_all(&planned).ok();
}

#[rstest]
#[tokio::test]
async fn given_a_merged_line_when_the_merge_row_settles_then_it_names_the_commit_that_landed() {
    let dir = repo();
    let wt = worktree(&dir, "line-b");
    std::fs::write(wt.join("side.txt"), "side").unwrap();
    pearl_git::worktree::commit_paths(&wt, "line work", &[String::from("side.txt")]).unwrap();
    let landing = git(&wt, &["rev-parse", "HEAD"]);
    let short: String = landing.chars().take(7).collect();
    let base = git(dir.path(), &["rev-parse", "main"]);

    let queue = Queue::new();
    let line = queue.add_line(
        Line::workline(
            "line-b",
            dir.path().to_string_lossy(),
            wt.to_string_lossy(),
            "line-b",
            &base,
        )
        .owned(),
    );
    assert!(queue.request_merge(line));
    let mut runner = runner(&queue, dir.path(), Scripted::text());
    runner.run().await.unwrap();

    let rows = queue.view();
    let merge = rows
        .iter()
        .find(|node| node.merge_of == Some(line))
        .expect("no merge row was queued for the line");
    assert_eq!(merge.state, NodeState::Done, "{merge:?}");
    let result = merge.result.clone().unwrap_or_default();
    assert!(
        result.contains(&format!("at {short}")),
        "the settled merge did not name the commit that landed: {result}"
    );
    assert!(
        result.contains("subject: line work"),
        "the settled merge did not say what the landed commit says: {result}"
    );
    assert_eq!(
        result.lines().next(),
        Some(format!("merged line-b into main at {short}").as_str()),
        "the subject leaked into the first line the list row reads: {result}"
    );
    assert_eq!(
        merge.title, "Merge line-b into main",
        "the merge row's title changed shape"
    );
    std::fs::remove_dir_all(&wt).ok();
}

#[rstest]
#[tokio::test]
async fn given_a_merge_that_cannot_begin_when_it_fails_then_the_row_names_the_commit_that_did_not_land()
 {
    let dir = repo();
    let wt = worktree(&dir, "line-b");
    std::fs::write(wt.join("side.txt"), "side").unwrap();
    pearl_git::worktree::commit_paths(&wt, "line work", &[String::from("side.txt")]).unwrap();
    let landing = git(&wt, &["rev-parse", "HEAD"]);
    let short: String = landing.chars().take(7).collect();
    let base = git(dir.path(), &["rev-parse", "main"]);
    // Another merge is already in progress in the checkout, so Pearl's merge
    // cannot start and leaves it to the human. The row has to say which
    // commit of the line was the one that did not land.
    git(dir.path(), &["checkout", "-q", "-b", "other"]);
    std::fs::write(dir.path().join("other.txt"), "other").unwrap();
    git(dir.path(), &["add", "other.txt"]);
    git(dir.path(), &["commit", "-qm", "other work"]);
    git(dir.path(), &["checkout", "-q", "main"]);
    let staged = git_out(dir.path(), &["merge", "--no-commit", "--no-ff", "other"]);
    assert!(staged.status.success(), "the foreign merge did not start");

    let queue = Queue::new();
    let line = queue.add_line(
        Line::workline(
            "line-b",
            dir.path().to_string_lossy(),
            wt.to_string_lossy(),
            "line-b",
            &base,
        )
        .owned(),
    );
    assert!(queue.request_merge(line));
    let mut runner = runner(&queue, dir.path(), Scripted::text());
    runner.run().await.unwrap();

    let rows = queue.view();
    let merge = rows
        .iter()
        .find(|node| node.merge_of == Some(line))
        .expect("no merge row was queued for the line");
    assert_eq!(merge.state, NodeState::Failed, "{merge:?}");
    let error = merge.error.clone().unwrap_or_default();
    assert!(
        error.contains(&format!("line-b at {short}")),
        "the failed merge did not name the commit that did not land: {error}"
    );
    assert!(
        pearl_git::worktree::in_merge(dir.path()),
        "Pearl aborted a merge it did not start"
    );
    git(dir.path(), &["merge", "--abort"]);
    std::fs::remove_dir_all(&wt).ok();
}

#[rstest]
#[tokio::test]
async fn given_a_submodule_baseline_row_naming_a_sibling_when_it_runs_then_it_moves_to_the_sibling_baseline()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks"), ("parser", "deps/parser")]);
    let queue = Queue::new();
    let mut runner = runner(&queue, sup.root.path(), Scripted::text());
    let (tks, _) = queue.ensure_baseline_line(
        "tokenizer",
        &std::fs::canonicalize(sup.root.path().join("vendored/tks"))
            .unwrap()
            .to_string_lossy(),
        "main",
        true,
    );
    let (source, _) = queue.append("fix parser and check the superproject");
    queue.assign_line(source, tks).unwrap();
    runner.run().await.unwrap();
    let row = queue.get(source).unwrap();
    assert_eq!(row.state, NodeState::Done);
    let line = queue.line(row.line.unwrap()).expect("row has no line");
    assert_eq!(
        line.name, "parser",
        "a submodule baseline did not dispatch onto the sibling baseline"
    );
    assert!(line.is_baseline() && line.submodule);
    assert!(
        row.notices
            .iter()
            .any(|n| n.contains("moved row to line:parser")),
        "the move was not announced: {:?}",
        row.notices
    );
}

#[rstest]
#[tokio::test]
async fn given_a_submodule_baseline_row_naming_the_superproject_when_it_runs_then_it_moves_to_the_default_baseline()
 {
    let (_outer, root, _sources) =
        superproject_named("superproject", &[("tokenizer", "vendored/tks")]);
    let queue = Queue::new();
    let mut runner = runner(&queue, &root, Scripted::text());
    let tks_path = std::fs::canonicalize(root.join("vendored/tks"))
        .unwrap()
        .to_string_lossy()
        .to_string();
    let (tks, _) = queue.ensure_baseline_line("tokenizer", &tks_path, "main", true);
    let (source, _) = queue.append("update the superproject README");
    queue.assign_line(source, tks).unwrap();
    runner.run().await.unwrap();
    let row = queue.get(source).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(
        queue.line_of(source),
        Some(queue.default_line()),
        "a submodule baseline row did not dispatch back to the superproject baseline: {:?}",
        row.notices
    );
    let line = queue.line(row.line.unwrap()).expect("row has no line");
    assert_eq!(line.name, "superproject");
    assert!(line.is_baseline() && !line.submodule);
    assert!(
        row.notices
            .iter()
            .any(|n| n.contains("moved row to line:superproject")),
        "the move was not announced: {:?}",
        row.notices
    );
}

#[rstest]
#[tokio::test]
async fn given_a_submodule_baseline_row_naming_a_nested_submodule_when_it_runs_then_the_row_moves_to_that_nested_baseline()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks")]);
    let inner = TempDir::new().unwrap();
    git(inner.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(inner.path().join("inner.txt"), "inner").unwrap();
    git(inner.path(), &["add", "inner.txt"]);
    git(inner.path(), &["commit", "-qm", "inner"]);
    let tokenizer = std::fs::canonicalize(sup.root.path().join("vendored/tks")).unwrap();
    let inner_path = inner.path().to_string_lossy().to_string();
    git(
        &tokenizer,
        &["submodule", "add", "-q", &inner_path, "libs/inner"],
    );
    git(&tokenizer, &["commit", "-qm", "add inner submodule"]);
    let queue = Queue::new();
    let tokenizer_text = tokenizer.to_string_lossy().to_string();
    let baseline = queue.add_line(
        Line::baseline("tokenizer", &tokenizer_text, "main")
            .owned()
            .submodule(),
    );
    let (id, _) = queue
        .place(
            Request::task("fix libs/inner").with_line(baseline),
            Position::Last,
        )
        .unwrap();
    let mut runner = runner(&queue, sup.root.path(), Scripted::text());
    runner.run().await.unwrap();

    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Done);
    let line = queue.line(row.line.unwrap()).expect("row has no line");
    assert_eq!(
        line.name, "inner",
        "a submodule baseline did not dispatch onto its own nested submodule baseline"
    );
    assert!(line.is_baseline() && line.submodule);
}

#[rstest]
#[tokio::test]
async fn given_a_submodule_baseline_row_naming_only_itself_when_it_runs_then_it_stays_put() {
    let sup = superproject_with(&[("tokenizer", "vendored/tks"), ("parser", "deps/parser")]);
    let queue = Queue::new();
    let mut runner = runner(&queue, sup.root.path(), Scripted::text());
    let tks_path = std::fs::canonicalize(sup.root.path().join("vendored/tks"))
        .unwrap()
        .to_string_lossy()
        .to_string();
    let (tks, _) = queue.ensure_baseline_line("tokenizer", &tks_path, "main", true);
    let (source, _) = queue.append("sync tokenizer with itself");
    queue.assign_line(source, tks).unwrap();
    runner.run().await.unwrap();
    let row = queue.get(source).unwrap();
    assert_eq!(row.state, NodeState::Done);
    assert_eq!(queue.line_of(source), Some(tks));
    assert!(
        row.notices.is_empty(),
        "a row naming only its own line was rerouted: {:?}",
        row.notices
    );
}

#[rstest]
#[tokio::test]
async fn given_a_forked_workline_row_that_leaves_work_uncommitted_when_the_commit_row_lands_it_then_the_merge_still_queues()
 {
    let dir = repo();
    let repo_path = dir.path().to_string_lossy().to_string();
    let planned = Line::planned_worktree(&repo_path, "rust-3");
    let queue = Queue::new();
    let fork = queue.add_line(
        Line::workline("rust-3", &repo_path, &planned, "pearl/rust-3", "main")
            .owned()
            .planned(),
    );
    let (first, _) = queue
        .place(
            Request::task("write forked.txt and do not commit").with_line(fork),
            Position::Last,
        )
        .unwrap();
    let (second, _) = queue
        .place(
            Request::task("next row on the workline").with_line(fork),
            Position::Last,
        )
        .unwrap();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("write", write_args("forked.txt")),
            ("", String::new()),
            ("commit", commit_args("Fork work")),
            ("", String::new()),
            ("", String::new()),
        ]),
    );
    runner.run().await.unwrap();

    let first_row = queue.get(first).unwrap();
    assert_eq!(first_row.state, NodeState::Done);
    let commit_row = queue
        .view()
        .into_iter()
        .find(|node| node.commit_of == Some(first))
        .expect("no commit row was opened for the workline row's uncommitted path");
    assert_eq!(commit_row.state, NodeState::Done, "{commit_row:?}");
    assert!(
        first_row.uncommitted.is_empty(),
        "the commit row left the blocker's path uncommitted: {:?}",
        first_row.uncommitted
    );
    let merge = queue
        .view()
        .into_iter()
        .find(|node| node.merge_of == Some(fork))
        .expect("the workline's commit row did not request a merge back to the baseline");
    assert_eq!(queue.line_of(merge.id), Some(queue.default_line()));
    assert_eq!(merge.state, NodeState::Done, "{merge:?}");
    assert_eq!(queue.get(second).unwrap().state, NodeState::Done);
    assert_eq!(
        git(dir.path(), &["log", "-1", "--format=%s"]),
        "Fork work",
        "the baseline did not receive the commit the commit row landed"
    );
    std::fs::remove_dir_all(&planned).ok();
}

#[rstest]
#[tokio::test]
async fn given_a_row_the_human_pauses_then_no_commit_row_is_queued_for_its_work() {
    let dir = repo();
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    let queue = Queue::new();
    let row = std::sync::Arc::new(std::sync::OnceLock::new());
    let mut runner = runner(
        &queue,
        dir.path(),
        Pauses {
            queue: queue.clone(),
            row: std::sync::Arc::clone(&row),
            calls: AtomicUsize::new(0),
        },
    );
    let (id, _) = queue.append("write half a file and wait");
    row.set(id).unwrap();
    runner.run().await.unwrap();

    let paused = queue.get(id).unwrap();
    assert_eq!(
        paused.state,
        NodeState::Paused,
        "the hold did not pause the row: {paused:?}"
    );
    let commit_row = queue
        .view()
        .into_iter()
        .find(|node| node.commit_of == Some(id));
    assert!(
        commit_row.is_none(),
        "pausing the row still queued a commit row for its half-done work: {commit_row:?}"
    );
    assert_eq!(
        git(dir.path(), &["rev-parse", "HEAD"]),
        head,
        "the pause committed the row's half-done work"
    );
    let status = worktree_status(dir.path());
    assert!(
        status.contains("left.txt"),
        "the paused row's work did not stay in the tree: {status}"
    );

    // The commit row was only held back, not lost: once the human lets the
    // row go on and it settles, the uncommitted work earns its commit row.
    queue.run(id).unwrap();
    runner.run().await.unwrap();
    assert_eq!(
        queue.get(id).unwrap().state,
        NodeState::Done,
        "the resumed row did not settle"
    );
    let commit_row = queue
        .view()
        .into_iter()
        .find(|node| node.commit_of == Some(id))
        .expect("the settled row's uncommitted work opened no commit row");
    assert_eq!(commit_row.state, NodeState::Done, "{commit_row:?}");
}
