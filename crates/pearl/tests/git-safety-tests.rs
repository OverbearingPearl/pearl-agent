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
    commit_message: &'static str,
}

impl Scripted {
    fn text() -> Self {
        Self {
            calls: AtomicUsize::new(0),
            plan: Vec::new(),
            commit_message: "Describe the committed change",
        }
    }

    fn doing(plan: Vec<(&'static str, String)>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            plan,
            commit_message: "Describe the committed change",
        }
    }

    fn generating(mut self, message: &'static str) -> Self {
        self.commit_message = message;
        self
    }
}

impl Provider for Scripted {
    async fn stream(
        &self,
        request: CompletionRequest,
        _on_delta: &mut (dyn FnMut(pearl_provider::Delta) + Send),
    ) -> Result<Completion, ProviderError> {
        // The commit tool's message request is a side call, not a scripted
        // step; answer it without advancing the row's plan.
        if request.messages.iter().any(|m| {
            m.content
                .contains("Write one meaningful git commit message")
        }) {
            return Ok(Completion::text(self.commit_message, "mock"));
        }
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

fn runner(queue: &Queue, dir: &Path, scripted: Scripted) -> Runner<Scripted> {
    let store = Store::open(dir.join("pearl-log.jsonl")).unwrap();
    Runner::new(queue.clone(), scripted, store, "mock")
        .with_settings(Settings::new("mock"))
        .with_tools(dir, Policy::WorkspaceWrite)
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
async fn given_a_commit_without_a_message_when_the_tool_is_called_then_the_model_writes_the_message()
 {
    let dir = repo();
    let queue = Queue::new();
    let mut runner = runner(
        &queue,
        dir.path(),
        Scripted::doing(vec![
            ("write", write_args("owned.txt")),
            ("commit", String::from("{}")),
        ])
        .generating("Add the file the row wrote"),
    );
    let (id, _) = queue.append("write without a message");
    runner.run().await.unwrap();
    assert_eq!(
        git(dir.path(), &["log", "-1", "--format=%s"]),
        "Add the file the row wrote",
        "the commit tool did not ask the model for a message"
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
async fn given_a_pending_line_when_its_first_row_runs_then_a_linked_worktree_is_created() {
    let dir = repo();
    let queue = Queue::new();
    let pending = queue.add_line(Line::new("auth", "", "", "pearl/auth", "", false));
    let mut runner = runner(&queue, dir.path(), Scripted::text());
    let (id, _) = queue
        .place(
            Request::task("inspect auth").with_line(pending),
            Position::Last,
        )
        .unwrap();
    runner.run().await.unwrap();
    let line = queue.line(pending).unwrap();
    assert!(!line.path.is_empty(), "pending line was not bound");
    assert!(
        Path::new(&line.path).is_dir(),
        "line worktree missing: {}",
        line.path
    );
    assert_eq!(line.branch, "pearl/auth");
    assert_eq!(
        git(Path::new(&line.path), &["branch", "--show-current"]),
        "pearl/auth"
    );
    assert_eq!(queue.get(id).unwrap().state, pearl_core::NodeState::Done);
    std::fs::remove_dir_all(&line.path).ok();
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
    assert_eq!(line.branch, "pearl/tokenizer");
    let expected = std::fs::canonicalize(sup.root.path().join("vendored/tks")).unwrap();
    assert_eq!(line.repo, expected.to_string_lossy());
    assert!(
        !line.path.is_empty(),
        "the submodule line did not get a worktree"
    );
    assert!(
        Path::new(&line.path).is_dir(),
        "submodule worktree missing: {}",
        line.path
    );
    assert_eq!(
        git(Path::new(&line.path), &["branch", "--show-current"]),
        "pearl/tokenizer"
    );
    assert!(
        row.notices
            .iter()
            .any(|n| n.contains("moved row to line:tokenizer")),
        "the move was not announced: {:?}",
        row.notices
    );
    std::fs::remove_dir_all(&line.path).ok();
}

#[rstest]
#[tokio::test]
async fn given_a_task_naming_two_submodules_when_it_runs_then_the_row_fails_and_both_lines_wait_as_pending()
 {
    let sup = superproject_with(&[("tokenizer", "vendored/tks"), ("parser", "deps/parser")]);
    let queue = Queue::new();
    let mut runner = runner(&queue, sup.root.path(), Scripted::text());
    let (id, _) = queue.append("sync tokenizer with parser");
    runner.run().await.unwrap();
    let row = queue.get(id).unwrap();
    assert_eq!(row.state, NodeState::Failed);
    let error = row.error.clone().unwrap_or_default();
    assert!(
        error.contains("split it into one row per submodule"),
        "{error}"
    );
    assert_eq!(
        queue.line_of(id),
        Some(queue.default_line()),
        "a two-submodule row stayed on one line"
    );
    for (name, branch) in [("tokenizer", "pearl/tokenizer"), ("parser", "pearl/parser")] {
        let line = queue
            .lines()
            .into_iter()
            .find(|l| l.name == name)
            .unwrap_or_else(|| panic!("missing pending line {name}"));
        assert_eq!(line.branch, branch);
        assert!(
            line.path.is_empty(),
            "pending line {name} created a worktree before use"
        );
    }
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
            ("commit", String::from("{}")),
            ("", String::new()),
        ])
        .generating("Resolve the line rebase"),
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
            ("commit", String::from("{}")),
            ("", String::new()),
        ])
        .generating("Project: merge line-b"),
    );
    let line = queue.add_line(Line::new(
        "line-b",
        dir.path().to_string_lossy(),
        "",
        "line-b",
        &base,
        true,
    ));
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
async fn given_a_submodule_line_needing_a_merge_commit_when_it_drains_then_the_commit_runs_in_the_submodule_checkout()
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
    let wt_text = wt.to_string_lossy().to_string();
    git(&sub, &["worktree", "remove", "--force", &wt_text]);
    std::fs::write(sub.join("main.txt"), "main").unwrap();
    git(&sub, &["add", "main.txt"]);
    git(&sub, &["commit", "-qm", "main side"]);

    let queue = Queue::new();
    let line = queue.add_line(
        Line::new("tokenizer", &sub_text, "", "pearl/tokenizer", &base, false)
            .owned()
            .submodule(),
    );
    assert!(queue.request_merge(line));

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
        Some(line),
        "the commit row belongs to the submodule line, not the superproject"
    );
    assert_eq!(commit.state, NodeState::Done, "{commit:?}");
    assert!(
        queue.line(line).unwrap().path.is_empty(),
        "the merge commit row cut a worktree for itself"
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
}
