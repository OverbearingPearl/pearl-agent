//! Stories for the queue's own journal: the list is kept beside the
//! conversation log, never inside it, and a workspace written before the
//! split still opens.

use pearl_core::Queue;
use pearl_log::Store;
use tempfile::TempDir;

#[test]
fn keeping_a_queue_writes_its_journal_and_not_a_snapshot_in_the_conversation_log() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("pearl-log.jsonl");
    let mut store = Store::open(&path).unwrap();
    store.append(pearl_log::Role::User, "hello").unwrap();
    let queue = Queue::new();
    queue.append("write the parser");

    pearl_agent::keep(&queue, store.clone());

    let journal = dir.path().join("pearl-state.jsonl");
    assert!(journal.exists(), "the queue journal was not written");
    let log = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        log.lines().count(),
        1,
        "the log grew a queue snapshot:\n{log}"
    );
    assert!(!log.contains("write the parser"));

    let restored = Queue::new();
    let held = pearl_agent::restore_queue(&store, &restored).unwrap();
    assert_eq!(held, Some(1));
    let titles: Vec<String> = restored.view().into_iter().map(|n| n.title).collect();
    assert_eq!(titles, ["write the parser"]);
}

#[test]
fn a_later_change_is_one_small_delta_line_in_the_journal() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("pearl-log.jsonl");
    let store = Store::open(&path).unwrap();
    let queue = Queue::new();
    let (first, _) = queue.append("first");
    pearl_agent::keep(&queue, store.clone());
    let before = std::fs::read_to_string(dir.path().join("pearl-state.jsonl"))
        .unwrap()
        .lines()
        .count();
    queue.retitle(first, "first, renamed").unwrap();
    pearl_agent::keep(&queue, store.clone());
    let text = std::fs::read_to_string(dir.path().join("pearl-state.jsonl")).unwrap();
    assert_eq!(
        text.lines().count(),
        before + 1,
        "the change was not one line"
    );
    let last = text.lines().last().unwrap();
    assert!(last.contains(r#""kind":"delta""#), "{last}");
    assert!(last.contains("first, renamed"), "{last}");
    assert!(
        !last.contains("\"first\""),
        "the delta repeated the base: {last}"
    );
}

#[test]
fn a_workspace_written_before_the_split_still_restores_from_its_log_snapshot() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("pearl-log.jsonl");
    let queue = Queue::new();
    queue.append("an older row");
    let mut store = Store::open(&path).unwrap();
    store.append_queue(queue.snapshot()).unwrap();
    assert!(!dir.path().join("pearl-state.jsonl").exists());

    let restored = Queue::new();
    let held = pearl_agent::restore_queue(&store, &restored).unwrap();
    assert_eq!(held, Some(1));
    assert_eq!(restored.view()[0].title, "an older row");
}

#[tokio::test]
async fn the_watcher_keeps_the_journal_in_step_with_the_list() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("pearl-log.jsonl");
    let store = Store::open(&path).unwrap();
    let queue = Queue::new();
    pearl_agent::watch_queue(queue.clone(), store.clone());
    queue.append("typed at the keyboard");

    let journal = dir.path().join("pearl-state.jsonl");
    let mut restored = Queue::new();
    for _ in 0..40 {
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        if journal.exists() {
            let mut probe = Queue::new();
            if pearl_agent::restore_queue(&store, &mut probe)
                .unwrap()
                .is_some()
            {
                probe.focus_on(probe.view()[0].id).unwrap();
                restored = probe;
                break;
            }
        }
    }
    let titles: Vec<String> = restored.view().into_iter().map(|n| n.title).collect();
    assert_eq!(titles, ["typed at the keyboard"]);
    let log = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        !log.contains("typed at the keyboard"),
        "the watcher wrote the list into the log"
    );
}
