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
