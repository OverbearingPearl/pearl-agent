//! Stories for the launch ground: pearl starts inside a git repository root,
//! refuses a plain directory or a subdirectory that only borrows another
//! repository's history, and never mistakes a nested repository for its own.

#![cfg(not(windows))]

use pearl_core::{NodeState, Queue, Worktree};
use pearl_gwt::gwt;
use pearl_runner::Policy;
use pearl_tools::worktree::{commit_worktree, ensure_worktree, merge_into_main, require};
use rstest::rstest;
use std::path::Path;
use tempfile::TempDir;

fn git(args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(args)
        .env("GIT_AUTHOR_NAME", "tester")
        .env("GIT_AUTHOR_EMAIL", "tester@example.com")
        .env("GIT_COMMITTER_NAME", "tester")
        .env("GIT_COMMITTER_EMAIL", "tester@example.com")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

gwt! {
    effects(home, env, process);

    given "a plain directory that merely holds a git repository beneath it"
    when "pearl is started there"
    then "it refuses at startup and does not use the nested repository or create a log" {
        let home = TempDir::new().unwrap();
        let root = home.path().to_path_buf();
        let nested = root.join("inner");
        std::fs::create_dir_all(&nested).unwrap();
        git(&["init", "-q", "-b", "main", nested.to_str().unwrap()]);
        let log = root.join("named.jsonl");
        story.env("PEARL_CONFIG", root.join("config"));
        story.env("PEARL_BASE_URL", "http://127.0.0.1:9");

        let mut command = story.command(env!("CARGO_BIN_EXE_pearl"));
        command
            .arg("run")
            .arg("say hello")
            .arg("--root")
            .arg(&root)
            .arg("--log")
            .arg(&log)
            .arg("--fresh");
        let output = story.run(command);

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success(),
            "a plain directory was accepted as a repository:\nstdout: {}\nstderr: {stderr}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(
            stderr.contains("not a git repository"),
            "the refusal did not say the root is not a repository:\nstderr: {stderr}"
        );
        assert!(
            !log.exists(),
            "the refused launch created the log anyway: {}",
            log.display()
        );
    }
}

gwt! {
    effects(home, env, process);

    given "a subdirectory inside a repository"
    when "pearl is started there"
    then "it refuses and names the repository top instead of silently using the parent" {
        let home = TempDir::new().unwrap();
        let top = home.path().to_path_buf();
        git(&["init", "-q", "-b", "main", top.to_str().unwrap()]);
        let root = top.join("inside");
        std::fs::create_dir_all(&root).unwrap();
        let log = root.join("named.jsonl");
        story.env("PEARL_CONFIG", top.join("config"));
        story.env("PEARL_BASE_URL", "http://127.0.0.1:9");

        let mut command = story.command(env!("CARGO_BIN_EXE_pearl"));
        command
            .arg("run")
            .arg("say hello")
            .arg("--root")
            .arg(&root)
            .arg("--log")
            .arg(&log)
            .arg("--fresh");
        let output = story.run(command);

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success(),
            "a subdirectory was accepted as the repository root:\nstdout: {}\nstderr: {stderr}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(
            stderr.contains("not a repository root"),
            "the refusal did not name the real repository top:\nstderr: {stderr}"
        );
        assert!(!log.exists(), "the refused launch created a log");
    }
}

fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(&["init", "-q", "-b", "main", dir.path().to_str().unwrap()]);
    std::fs::write(dir.path().join("a.txt"), "base").unwrap();
    git(&["-C", dir.path().to_str().unwrap(), "add", "a.txt"]);
    git(&["-C", dir.path().to_str().unwrap(), "commit", "-qm", "base"]);
    dir
}

fn finished_topic_with_worktree(
    root: &Path,
    topic_name: &str,
    work: Option<&str>,
) -> (Queue, pearl_core::NodeId, String, String) {
    let queue = Queue::new();
    let (topic, _) = queue.topic(topic_name).unwrap();
    let (part, _) = queue.add_child(topic, "do the work").unwrap();
    queue.start(part).unwrap();
    queue.complete(part, "done").unwrap();
    assert_eq!(queue.get(topic).unwrap().state, NodeState::Done);
    let info = require(root).unwrap();
    let wt = ensure_worktree(
        &info,
        &format!("topic-{topic_name}"),
        info.current_head().as_deref(),
    )
    .unwrap();
    if let Some(words) = work {
        std::fs::write(wt.root.join("a.txt"), words).unwrap();
        commit_worktree(&wt.root, "topic: work").unwrap();
    }
    queue
        .bind_worktree(
            topic,
            Worktree {
                repo: info.root.to_string_lossy().into_owned(),
                path: wt.root.to_string_lossy().into_owned(),
                branch: wt.branch.clone(),
            },
        )
        .unwrap();
    (
        queue,
        topic,
        wt.root.to_string_lossy().into_owned(),
        wt.branch,
    )
}

fn key(code: crossterm::event::KeyCode) -> crossterm::event::KeyEvent {
    crossterm::event::KeyEvent::new(code, crossterm::event::KeyModifiers::NONE)
}

#[rstest]
fn given_a_topic_bound_to_a_worktree_when_the_surface_draws_then_the_row_wears_the_tree_and_the_report_names_the_branch()
 {
    let dir = repo();
    let root = dir.path();
    let (queue, topic, _worktree, branch) =
        finished_topic_with_worktree(root, "parser", Some("topic work"));
    let app =
        pearl_tui::App::new(queue.clone()).with_place(root.to_path_buf(), Policy::WorkspaceWrite);
    app.queue.focus_on(topic).unwrap();

    let screen = pearl_tui::screen(&app, 100, 20);
    let repo_name = Path::new(root)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        screen.contains(&format!("⑂ {repo_name}")),
        "the topic row does not name the repository it works in:\n{screen}"
    );
    assert!(
        !screen.contains("pearl/topic/"),
        "the topic row showed its branch UUID instead of a repository name:\n{screen}"
    );

    let report = pearl_tui::report_lines(&app, 100)
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        report.contains(&branch),
        "the report does not name the worktree branch {branch}:\n{report}"
    );
}

#[rstest]
fn given_a_restored_topic_whose_rows_changed_a_submodule_when_the_surface_starts_then_the_row_names_it()
 {
    let dir = repo();
    let root = dir.path();
    std::fs::write(
        root.join(".gitmodules"),
        "[submodule \"pearl-agent\"]\n\tpath = pearl-agent\n\turl = https://example.com/pearl-agent.git\n",
    )
    .unwrap();
    let (queue, topic, _worktree, _branch) =
        finished_topic_with_worktree(root, "parser", Some("topic work"));
    let part = queue.get(topic).unwrap().children[0];
    queue
        .changed_to(
            part,
            vec![String::from("pearl-agent/crates/pearl-tui/src/view.rs")],
        )
        .unwrap();
    let app =
        pearl_tui::App::new(queue.clone()).with_place(root.to_path_buf(), Policy::WorkspaceWrite);
    app.queue.focus_on(topic).unwrap();

    let screen = pearl_tui::screen(&app, 100, 20);
    assert!(
        screen.contains("⑂ pearl-agent"),
        "a restored topic lost the submodule it worked in:\n{screen}"
    );
}

#[rstest]
fn given_a_finished_topic_with_unmerged_work_when_drop_is_pressed_then_it_is_refused_and_names_git() {
    let dir = repo();
    let root = dir.path();
    let (queue, topic, worktree, _branch) =
        finished_topic_with_worktree(root, "parser", Some("topic work"));
    let mut app =
        pearl_tui::App::new(queue.clone()).with_place(root.to_path_buf(), Policy::WorkspaceWrite);
    app.queue.focus_on(topic).unwrap();
    app.handle_key(key(crossterm::event::KeyCode::Char('c')));

    assert!(
        queue.get(topic).is_some(),
        "the topic vanished before its work was merged"
    );
    assert!(!queue.get(topic).unwrap().dropping);
    assert!(
        app.notice.as_deref().is_some_and(|said| {
            said.contains("not in the main line") && said.contains("git")
        }),
        "the surface did not send the human to git: {:?}",
        app.notice
    );
    assert!(
        Path::new(&worktree).exists(),
        "the refused drop removed the worktree"
    );
}

#[rstest]
fn given_a_finished_topic_already_merged_when_drop_is_pressed_twice_then_it_leaves() {
    let dir = repo();
    let root = dir.path();
    let (queue, topic, worktree, branch) =
        finished_topic_with_worktree(root, "parser", Some("topic work"));
    let info = require(root).unwrap();
    merge_into_main(&info.root, &branch).unwrap();
    let mut app =
        pearl_tui::App::new(queue.clone()).with_place(root.to_path_buf(), Policy::WorkspaceWrite);
    app.queue.focus_on(topic).unwrap();
    app.handle_key(key(crossterm::event::KeyCode::Char('c')));

    // The first `c` asks: removing the worktree deletes its branch.
    assert!(queue.get(topic).is_some(), "one press removed the worktree");
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|said| said.contains("c again")),
        "the first press did not say it needed a second: {:?}",
        app.notice
    );

    app.handle_key(key(crossterm::event::KeyCode::Char('c')));

    assert!(
        queue.get(topic).is_none(),
        "the confirmed drop left the topic on the list"
    );
    assert!(
        !Path::new(&worktree).exists(),
        "the dropped topic's worktree was left behind"
    );
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|said| said.contains("dropped")),
        "the surface did not say the topic left: {:?}",
        app.notice
    );
}

#[rstest]
fn given_a_dirty_worktree_when_drop_is_pressed_then_it_is_refused_and_names_the_uncommitted_work() {
    let dir = repo();
    let root = dir.path();
    let (queue, topic, worktree, _branch) =
        finished_topic_with_worktree(root, "parser", Some("topic work"));
    std::fs::write(Path::new(&worktree).join("a.txt"), "dirty").unwrap();
    let mut app =
        pearl_tui::App::new(queue.clone()).with_place(root.to_path_buf(), Policy::WorkspaceWrite);
    app.queue.focus_on(topic).unwrap();
    app.handle_key(key(crossterm::event::KeyCode::Char('c')));

    assert!(queue.get(topic).is_some(), "a dirty topic was dropped");
    assert!(!queue.get(topic).unwrap().dropping);
    assert!(
        app.notice
            .as_deref()
            .is_some_and(|said| said.contains("uncommitted")),
        "the refusal did not name the uncommitted work: {:?}",
        app.notice
    );
    assert!(Path::new(&worktree).exists());
}
