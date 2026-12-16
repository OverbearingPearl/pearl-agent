//! Stories for the whole product: the key, the mark on the row and the row
//! that lands the work all have to be visible, not merely present in a node.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_sandbox::Policy;
use pearl_tui::{App, screen};
use rstest::rstest;
use tempfile::TempDir;

fn key(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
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

fn repo(dir: &TempDir) -> std::path::PathBuf {
    let root = std::fs::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.name", "Pearl Test"]);
    git(&root, &["config", "user.email", "pearl@example.test"]);
    std::fs::write(root.join("a.txt"), "before").unwrap();
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-qm", "first"]);
    root
}

fn legend(app: &App) -> String {
    app.key_groups()
        .into_iter()
        .flat_map(|(_, items)| items)
        .collect::<Vec<_>>()
        .join("⋮ ")
}

#[rstest]
fn given_a_topic_with_no_worktree_when_the_row_is_read_then_it_offers_only_o() {
    // The row is a keyboard. With no tree to land, `O` would answer "no
    // worktree; o gives it one" -- a key that cannot be pressed must not be
    // printed. The two keys are one help row, but not one row on the screen.
    let dir = TempDir::new().unwrap();
    let root = repo(&dir);
    let queue = Queue::new();
    let (topic, _) = queue.topic("port the parser").unwrap();
    queue.focus_on(topic).unwrap();
    let app = App::new(queue).with_place(root, Policy::WorkspaceWrite);

    let said = legend(&app);

    assert!(
        said.contains("o worktree"),
        "a topic that can take a tree lost o: {said}"
    );
    assert!(
        !said.contains("O land"),
        "a topic with no tree was offered the key that lands one: {said}"
    );
}

#[rstest]
fn given_a_bound_topic_when_the_row_is_read_then_it_offers_only_capital_o() {
    let dir = TempDir::new().unwrap();
    let root = repo(&dir);
    let queue = Queue::new();
    let (topic, _) = queue.topic("port the parser").unwrap();
    queue
        .bind_worktree(topic, "/tmp/parser-tree", &*root.to_string_lossy())
        .unwrap();
    queue.focus_on(topic).unwrap();
    let app = App::new(queue).with_place(root, Policy::WorkspaceWrite);

    let said = legend(&app);

    assert!(
        said.contains("O land"),
        "a topic holding a tree lost the key that lands it: {said}"
    );
    assert!(
        !said.contains("o worktree"),
        "a topic already in a tree was offered the key that cuts another: {said}"
    );
}

#[rstest]
fn given_the_worktree_pair_when_help_is_read_then_both_keys_stand_on_one_row() {
    let app = App::new(Queue::new());
    let rows: Vec<_> = app
        .help_groups()
        .into_iter()
        .flat_map(|(_, _, rows)| rows)
        .collect();
    let pair = rows.iter().find(|row| row.keys == "o|O");
    assert!(pair.is_some(), "o and O are not taught as one pair");
    let pair = pair.unwrap();
    assert!(pair.en.contains('o') && pair.en.contains('O'));
    assert!(pair.zh.contains('o') && pair.zh.contains('O'));
}

#[rstest]
fn given_a_topic_outside_a_git_repo_when_the_row_is_read_then_it_hides_the_worktree_keys() {
    let dir = TempDir::new().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let queue = Queue::new();
    let (topic, _) = queue.topic("port the parser").unwrap();
    queue.focus_on(topic).unwrap();
    let app = App::new(queue).with_place(root, Policy::WorkspaceWrite);

    let said = legend(&app);

    assert!(
        !said.contains("o worktree") && !said.contains("O land"),
        "a tree cannot be cut here: {said}"
    );
}

#[rstest]
fn given_a_task_in_a_git_repo_when_the_row_is_read_then_it_hides_the_worktree_keys() {
    let dir = TempDir::new().unwrap();
    let root = repo(&dir);
    let queue = Queue::new();
    let (task, _) = queue.append("read the notes");
    queue.focus_on(task).unwrap();
    let app = App::new(queue).with_place(root, Policy::WorkspaceWrite);

    let said = legend(&app);

    assert!(
        !said.contains("o worktree") && !said.contains("O land"),
        "a task is not a work line: {said}"
    );
}

#[rstest]
fn given_a_topic_in_a_git_repository_when_o_is_pressed_then_the_row_lights_up() {
    let dir = TempDir::new().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.name", "Pearl Test"]);
    git(&root, &["config", "user.email", "pearl@example.test"]);
    std::fs::write(root.join("a.txt"), "before").unwrap();
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-qm", "first"]);

    let queue = Queue::new();
    let (topic, _) = queue.topic("port the parser").unwrap();
    queue.focus_on(topic).unwrap();
    let mut app = App::new(queue.clone()).with_place(root.clone(), Policy::WorkspaceWrite);

    app.handle_key(key('o'));

    let shown = screen(&app, 140, 20);
    assert!(
        shown.contains("✚⌁"),
        "the topic is still drawn as an ordinary place: {shown}"
    );
    let binding = queue.worktree_of(topic).expect("no binding on the topic");
    assert_eq!(binding.repo, root.join(".git").to_string_lossy());
    assert!(
        std::path::Path::new(&binding.path).is_dir(),
        "the marked topic has no tree behind it"
    );
}

#[rstest]
fn given_a_bound_topic_when_capital_o_is_pressed_then_a_landing_row_appears() {
    let dir = TempDir::new().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.name", "Pearl Test"]);
    git(&root, &["config", "user.email", "pearl@example.test"]);
    std::fs::write(root.join("a.txt"), "before").unwrap();
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-qm", "first"]);

    let queue = Queue::new();
    let (topic, _) = queue.topic("port the parser").unwrap();
    queue.focus_on(topic).unwrap();
    let mut app = App::new(queue.clone()).with_place(root, Policy::WorkspaceWrite);
    app.handle_key(key('o'));

    app.handle_key(key('O'));

    let shown = screen(&app, 140, 20);
    assert!(
        shown.contains("land worktree:")
            || app
                .notice
                .as_deref()
                .is_some_and(|s| s.starts_with("land:")),
        "the key did not queue or explain a landing: {shown}"
    );
    assert!(
        queue
            .view()
            .iter()
            .any(|n| n.title.starts_with("land worktree:")),
        "no landing row was queued"
    );
}
