//! Stories for external keys: the same request placed twice is one row, and
//! the key survives a queue snapshot so a restored host still finds it.

use pearl_core::{Position, Queue, Request};
use rstest::rstest;
use tempfile::TempDir;

#[rstest]
fn given_a_keyed_request_when_placed_twice_then_it_is_one_row() {
    let queue = Queue::new();
    let first = queue
        .place_once(
            Request::task("triage PROJ-1").with_key("jira:PROJ-1:u1"),
            Position::Last,
        )
        .unwrap();
    let second = queue
        .place_once(
            Request::task("triage PROJ-1").with_key("jira:PROJ-1:u1"),
            Position::Last,
        )
        .unwrap();
    assert!(first.1, "the first placement should create a row");
    assert!(!second.1, "the second placement should find the row");
    assert_eq!(first.0, second.0);
    assert!(second.2.is_empty(), "a duplicate placement emits no events");
    assert_eq!(queue.len(), 1);
    assert_eq!(
        queue.find_by_key("jira:PROJ-1:u1"),
        Some(first.0),
        "the key should find the row it placed"
    );
}

#[rstest]
fn given_a_request_without_a_key_when_placed_twice_then_two_rows_appear() {
    let queue = Queue::new();
    let first = queue
        .place_once(Request::task("one"), Position::Last)
        .unwrap();
    let second = queue
        .place_once(Request::task("two"), Position::Last)
        .unwrap();
    assert_ne!(first.0, second.0);
    assert!(first.1 && second.1);
    assert_eq!(queue.len(), 2);
}

#[rstest]
fn given_a_keyed_row_when_the_queue_is_restored_then_the_key_finds_it() {
    let dir = TempDir::new().unwrap();
    let queue = Queue::new();
    let (id, _, _) = queue
        .place_once(
            Request::task("triage PROJ-2").with_key("jira:PROJ-2:u3"),
            Position::Last,
        )
        .unwrap();
    let snapshot = queue.snapshot();
    let restored = Queue::new();
    restored.restore(&snapshot);
    assert_eq!(restored.find_by_key("jira:PROJ-2:u3"), Some(id));
    let again = restored
        .place_once(
            Request::task("triage PROJ-2").with_key("jira:PROJ-2:u3"),
            Position::Last,
        )
        .unwrap();
    assert!(!again.1);
    assert_eq!(again.0, id);
    let _ = dir;
}
