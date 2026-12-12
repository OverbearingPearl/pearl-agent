//! Stories for the whole product: the key, the mark on the row and the row
//! that lands the work all have to be visible, not merely present in a node.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_tools::Policy;
use pearl_tui::{App, screen};
use rstest::rstest;
use tempfile::TempDir;

fn key(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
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
    assert_eq!(binding.repo, root.to_string_lossy());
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
