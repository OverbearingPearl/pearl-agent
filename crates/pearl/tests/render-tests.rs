//! Stories for replaying the surface against a log, headlessly.
//!
//! A running PEARL holds the log's lease and the state of its own screen. A
//! build under test reads the list back without that lease and draws it with
//! the same surface code, so a change to the UI is seen against the real
//! state instead of a fixture.

use pearl_core::Queue;
use pearl_gwt::gwt;
use pearl_log::Store;
use pearl_tui::{App, snapshot, snapshot_text};
use tempfile::TempDir;

fn long_answer() -> String {
    (1..=60)
        .map(|n| format!("answer line {n}"))
        .collect::<Vec<_>>()
        .join("\n")
}

gwt! {
    given "a running PEARL that still holds the log's lease"
    when "a new build restores the list and draws it without a terminal"
    then "the frame shows the row and the full report runs past the page" {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("pearl-log.jsonl");
        let source = Queue::new();
        let (id, _) = source.append("check the report scrollback");
        source.start(id).unwrap();
        source.complete(id, long_answer()).unwrap();
        let mut store = Store::open(&path).unwrap();
        store.append_queue(source.snapshot()).unwrap();
        store.in_task(Some(id.to_string()));
        store
            .append(pearl_log::Role::Assistant, long_answer())
            .unwrap();
        store.in_task(None);

        let restored = Queue::new();
        pearl_agent::restore_queue_at(&path, &restored).unwrap();
        let row = restored.get(id).expect("the row was not restored from the held log");
        assert!(
            row.result.as_deref() == Some(long_answer().as_str()),
            "the answer was not read back from the held log: {:?}",
            row.result
        );

        let app = App::new(restored);
        let shot = snapshot(&app, 100, 18);
        let text = snapshot_text(&shot, "all").unwrap();
        assert!(
            shot.frame.contains("check the report scrollback"),
            "the restored row is not on the glass:\n{}",
            shot.frame
        );
        assert!(
            !shot.frame.contains("answer line 60"),
            "the frame shows past the window:\n{}",
            shot.frame
        );
        assert!(
            shot.report.contains("answer line 60"),
            "the replayed report stops at the visible page:\n{text}"
        );
        // The writer is still holding the log when the reader is done, which
        // is the point: no second lease was taken.
        drop(store);
    }
}
