//! A topic's worktree is a fact about the row, not a hope in the runner: it
//! has to survive the snapshot a restart reads back.

use pearl_core::{Form, Queue};

#[test]
fn given_a_topic_when_a_worktree_is_bound_then_the_snapshot_keeps_it() {
    let queue = Queue::new();
    let (topic, _) = queue.topic("port the parser").unwrap();
    queue
        .bind_worktree(topic, "/repo/.git/pearl-worktrees/7", "/repo")
        .unwrap();

    let restored = Queue::new();
    assert_eq!(restored.restore(&queue.snapshot()), Some(1));

    let binding = restored
        .worktree_of(topic)
        .expect("the restart lost the topic's tree");
    assert_eq!(binding.path, "/repo/.git/pearl-worktrees/7");
    assert_eq!(binding.repo, "/repo");
    assert_eq!(
        restored.get(topic).unwrap().form,
        Form::Topic,
        "the binding changed the row's form"
    );
}

#[test]
fn given_two_bound_topics_when_the_restored_list_is_read_then_both_bindings_are_offered() {
    let queue = Queue::new();
    let (a, _) = queue.topic("first line").unwrap();
    let (b, _) = queue.topic("second line").unwrap();
    queue
        .bind_worktree(a, "/repo/.git/pearl-worktrees/a", "/repo")
        .unwrap();
    queue
        .bind_worktree(b, "/repo/.git/pearl-worktrees/b", "/repo")
        .unwrap();

    let found = queue.worktrees();
    assert_eq!(found.len(), 2, "a restart could not find both trees");
    assert!(
        found
            .iter()
            .any(|(id, w)| *id == a && w.path.ends_with("/a"))
    );
    assert!(
        found
            .iter()
            .any(|(id, w)| *id == b && w.path.ends_with("/b"))
    );
}

#[test]
fn given_a_bound_topic_when_the_binding_is_cleared_then_the_snapshot_is_plain() {
    let queue = Queue::new();
    let (topic, _) = queue.topic("port the parser").unwrap();
    queue
        .bind_worktree(topic, "/repo/.git/pearl-worktrees/7", "/repo")
        .unwrap();
    queue.unbind_worktree(topic).unwrap();

    let restored = Queue::new();
    restored.restore(&queue.snapshot());
    assert!(restored.worktree_of(topic).is_none());
}
