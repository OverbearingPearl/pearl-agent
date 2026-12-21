//! Stories for what the surface may find: git's ignored files stay out of
//! discovery until the human says otherwise.

use std::process::Command;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use pearl_core::Queue;
use pearl_tools::scope::Scope;
use pearl_tools::search;
use pearl_ui::{App, screen};
use tempfile::TempDir;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
}

#[test]
fn given_an_ignored_file_when_the_human_includes_it_then_search_finds_it_and_the_header_says_so() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(root)
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(root.join(".gitignore"), "secret.txt\n").unwrap();
    std::fs::write(root.join("secret.txt"), "needle in the ignored file\n").unwrap();
    std::fs::write(root.join("public.txt"), "needle in the kept file\n").unwrap();

    let scope = Scope::new(root);
    let mut app = App::new(Queue::new()).with_scope(scope.clone());

    // The git-ignored file is not part of discovery until a person says so.
    let before = search::lines_with_scope(root, None, "needle", false, None, &scope).unwrap();
    assert_eq!(
        before.hits.len(),
        1,
        "the ignored file was found: {before:?}"
    );
    assert!(
        before.hits[0].contains("public.txt"),
        "the wrong file was found: {:?}",
        before.hits
    );

    // A key, a path, Enter: the exception is the human's, and the header owns
    // the memory of it so nobody has to guess what the agent can see.
    app.handle_key(key(KeyCode::Char('X')));
    typed(&mut app, "secret.txt");
    app.handle_key(key(KeyCode::Enter));

    let first = screen(&app, 120, 22)
        .lines()
        .next()
        .unwrap_or_default()
        .to_string();
    assert!(
        first.contains("scope+1"),
        "the exception was not on the header: {first}"
    );

    let after = search::lines_with_scope(root, None, "needle", false, None, &scope).unwrap();
    assert_eq!(
        after.hits.len(),
        2,
        "the included file stayed hidden: {after:?}"
    );
    assert!(
        after.hits.iter().any(|h| h.contains("secret.txt")),
        "the included file was not searched: {:?}",
        after.hits
    );
}
