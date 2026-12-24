//! Stories for the index kept beside a large log: built once, saved, reused
//! by the next read, and never trusted when it describes another file.

use pearl_log::{Role, Store};
use tempfile::TempDir;

/// A log over the index threshold, made of a handful of long records so the
/// test writes megabytes without thousands of appends.
fn big_log(dir: &TempDir) -> std::path::PathBuf {
    let path = dir.path().join("big.jsonl");
    let mut store = Store::open(&path).unwrap();
    let mut state = 0x1234_5678u32;
    let body: String = (0..1024 * 1024)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            char::from(33 + (state % 90) as u8)
        })
        .collect();
    for i in 0..9 {
        store
            .append(Role::User, format!("record {i} {body}"))
            .unwrap();
    }
    path
}

fn index_path(log: &std::path::Path) -> std::path::PathBuf {
    log.with_file_name(format!(
        "{}.idx",
        log.file_name().unwrap().to_string_lossy()
    ))
}

#[test]
fn reading_a_large_log_leaves_an_index_that_names_every_record() {
    let dir = TempDir::new().unwrap();
    let path = big_log(&dir);
    let entries = Store::read_restore_at(&path).unwrap();
    assert_eq!(entries.len(), 9);
    let saved = std::fs::read(index_path(&path)).expect("index was not saved");
    let disk: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(disk["v"], 1);
    assert_eq!(disk["lines"].as_array().unwrap().len(), 9);
    assert_eq!(
        disk["scanned"].as_u64().unwrap(),
        std::fs::metadata(&path).unwrap().len()
    );
}

#[test]
fn reading_one_entry_by_number_from_a_large_log_returns_it() {
    let dir = TempDir::new().unwrap();
    let path = big_log(&dir);
    let store = Store::open(&path).unwrap();

    let entry = store.entry(5).unwrap().expect("record 5 was not indexed");
    assert!(entry.content.starts_with("record 5 "));
    assert!(store.entry(99).unwrap().is_none());
}

#[test]
fn a_record_appended_after_the_index_was_saved_is_read_without_rebuilding() {
    let dir = TempDir::new().unwrap();
    let path = big_log(&dir);
    assert_eq!(Store::read_restore_at(&path).unwrap().len(), 9);
    let before = std::fs::read(index_path(&path)).unwrap();
    let mut store = Store::open(&path).unwrap();
    store.append(Role::User, "the tenth record").unwrap();
    let entries = Store::read_restore_at(&path).unwrap();
    assert_eq!(entries.len(), 10);
    assert!(entries.iter().any(|e| e.content == "the tenth record"));
    let after = std::fs::read(index_path(&path)).unwrap();
    assert_eq!(before, after);
}

#[test]
fn a_broken_index_file_is_no_obstacle_to_reading_the_log() {
    let dir = TempDir::new().unwrap();
    let path = big_log(&dir);
    assert_eq!(Store::read_restore_at(&path).unwrap().len(), 9);
    std::fs::write(index_path(&path), b"not an index").unwrap();
    pearl_log::forget_index(&path);
    let entries = Store::read_restore_at(&path).unwrap();
    assert_eq!(entries.len(), 9);
    let repaired: serde_json::Value =
        serde_json::from_slice(&std::fs::read(index_path(&path)).unwrap()).unwrap();
    assert_eq!(repaired["lines"].as_array().unwrap().len(), 9);
}

#[test]
fn an_index_that_names_another_length_is_rebuilt_from_the_log() {
    let dir = TempDir::new().unwrap();
    let path = big_log(&dir);
    assert_eq!(Store::read_restore_at(&path).unwrap().len(), 9);
    let mut disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(index_path(&path)).unwrap()).unwrap();
    disk["len"] = serde_json::json!(u64::MAX);
    disk["scanned"] = serde_json::json!(u64::MAX);
    std::fs::write(index_path(&path), serde_json::to_vec(&disk).unwrap()).unwrap();
    pearl_log::forget_index(&path);
    let entries = Store::read_restore_at(&path).unwrap();
    assert_eq!(entries.len(), 9);
    let rebuilt: serde_json::Value =
        serde_json::from_slice(&std::fs::read(index_path(&path)).unwrap()).unwrap();
    assert_eq!(
        rebuilt["scanned"].as_u64().unwrap(),
        std::fs::metadata(&path).unwrap().len()
    );
}

#[test]
fn a_small_log_writes_no_index_beside_it() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("small.jsonl");
    let mut store = Store::open(&path).unwrap();
    store.append(Role::User, "short").unwrap();
    assert_eq!(Store::read_restore_at(&path).unwrap().len(), 1);
    assert!(!index_path(&path).exists());
}

#[test]
fn restoring_a_list_skips_the_huge_notes_that_are_not_a_report() {
    let dir = TempDir::new().unwrap();
    let path = big_log(&dir);
    let mut store = Store::open(&path).unwrap();
    store.in_task(Some("row-a".into()));
    store.append(Role::Assistant, "the answer").unwrap();
    store.append(Role::Reasoning, "the thinking").unwrap();
    store.in_task(None);
    store
        .append(Role::User, "a note that is not a report")
        .unwrap();

    let reports = Store::read_restore_reports_at(&path).unwrap();
    assert!(
        reports
            .iter()
            .all(|e| !matches!(e.role, Role::User | Role::Tool)),
        "a restore materialized records it never reads: {:?}",
        reports.iter().map(|e| e.role).collect::<Vec<_>>()
    );
    assert!(reports.iter().all(|e| e.task.is_some()));
    assert!(reports.iter().any(|e| e.content == "the answer"));
    assert!(reports.iter().any(|e| e.content == "the thinking"));
}
