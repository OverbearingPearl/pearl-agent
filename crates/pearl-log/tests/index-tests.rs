//! Stories for the index kept beside a large log: built by the reads that
//! seek, saved, reused by the next read, never trusted when it describes
//! another file -- and never built by a reopen's restore or ground read.

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::sync::OnceLock;

use pearl_log::{Role, Store};
use tempfile::TempDir;

/// One incompressible megabyte, generated once so every test writes a log
/// over the index threshold without paying to pack it again.
fn body() -> &'static str {
    static BODY: OnceLock<String> = OnceLock::new();
    BODY.get_or_init(|| {
        let mut state = 0x1234_5678u32;
        (0..1024 * 1024)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                char::from(33 + (state % 90) as u8)
            })
            .collect()
    })
}

/// Write one record in the log's own JSONL shape, bypassing the packer: the
/// story needs a file over the threshold, not a compression exercise.
fn write_record(file: &mut File, seq: u64, role: &str, content: &str) {
    let content = serde_json::to_string(content).unwrap();
    writeln!(
        file,
        "{{\"seq\":{seq},\"role\":\"{role}\",\"content\":{content}}}"
    )
    .unwrap();
}

/// A log over the index threshold, made of nine long records.
fn big_log(dir: &TempDir) -> std::path::PathBuf {
    let path = dir.path().join("big.jsonl");
    let mut file = File::create(&path).unwrap();
    let body = body();
    for i in 0..9 {
        write_record(&mut file, i, "user", &format!("record {i} {body}"));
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
    let store = Store::open(&path).unwrap();
    let entries = store.read_view(None, &HashMap::new()).unwrap();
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
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.read_view(None, &HashMap::new()).unwrap().len(), 9);
    let before = std::fs::read(index_path(&path)).unwrap();
    store.append(Role::User, "the tenth record").unwrap();
    pearl_log::forget_index(&path);
    let tenth = store
        .entry(9)
        .unwrap()
        .expect("the appended record was not found");
    assert_eq!(tenth.content, "the tenth record");
    let after = std::fs::read(index_path(&path)).unwrap();
    assert_eq!(before, after);
    let entries = Store::read_restore_at(&path).unwrap();
    assert_eq!(entries.len(), 10);
    assert!(entries.iter().any(|e| e.content == "the tenth record"));
}

#[test]
fn a_broken_index_file_is_no_obstacle_to_reading_the_log() {
    let dir = TempDir::new().unwrap();
    let path = big_log(&dir);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.read_view(None, &HashMap::new()).unwrap().len(), 9);
    std::fs::write(index_path(&path), b"not an index").unwrap();
    pearl_log::forget_index(&path);
    assert_eq!(store.read_view(None, &HashMap::new()).unwrap().len(), 9);
    assert_eq!(Store::read_restore_at(&path).unwrap().len(), 9);
    let repaired: serde_json::Value =
        serde_json::from_slice(&std::fs::read(index_path(&path)).unwrap()).unwrap();
    assert_eq!(repaired["lines"].as_array().unwrap().len(), 9);
}

#[test]
fn an_index_that_names_another_length_is_rebuilt_from_the_log() {
    let dir = TempDir::new().unwrap();
    let path = big_log(&dir);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.read_view(None, &HashMap::new()).unwrap().len(), 9);
    let mut disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(index_path(&path)).unwrap()).unwrap();
    disk["len"] = serde_json::json!(u64::MAX);
    disk["scanned"] = serde_json::json!(u64::MAX);
    std::fs::write(index_path(&path), serde_json::to_vec(&disk).unwrap()).unwrap();
    pearl_log::forget_index(&path);
    assert_eq!(store.read_view(None, &HashMap::new()).unwrap().len(), 9);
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

#[test]
fn a_large_reopen_reads_without_building_an_index() {
    let dir = TempDir::new().unwrap();
    let path = big_log(&dir);
    let mut store = Store::open(&path).unwrap();
    store.append(Role::System, "ground before").unwrap();
    store.append(Role::User, "before launch").unwrap();
    store.append(Role::Launch, "net:on").unwrap();
    store.append(Role::System, "ground after").unwrap();
    store.in_task(Some("row-a".into()));
    store.append(Role::Bill, "bill-1").unwrap();
    store.append(Role::Assistant, "answer").unwrap();
    store.in_task(None);
    store.append(Role::User, "after launch").unwrap();

    let reports = Store::read_restore_reports_at(&path).unwrap();
    let report_contents: Vec<&str> = reports.iter().map(|e| e.content.as_str()).collect();
    assert_eq!(report_contents, ["bill-1", "answer"]);
    let restored = Store::read_restore_at(&path).unwrap();
    let restored_contents: Vec<&str> = restored.iter().map(|e| e.content.as_str()).collect();
    assert_eq!(
        restored_contents,
        ["ground after", "bill-1", "answer", "after launch"]
    );
    assert!(store.said(Role::System, "ground after").unwrap());
    assert!(
        !store.said(Role::System, "ground before").unwrap(),
        "a ground written before the newest launch was counted"
    );
    let mut bills = Vec::new();
    store
        .for_each_content(Role::Bill, &mut |content| bills.push(content))
        .unwrap();
    assert_eq!(bills, ["bill-1"]);
    assert!(
        !index_path(&path).exists(),
        "a reopen read built an index beside the log"
    );
}

#[test]
fn a_streamed_bill_read_carries_a_long_line_and_a_final_line_without_a_newline() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("bills.jsonl");
    let mut file = File::create(&path).unwrap();
    let body = body();
    write_record(&mut file, 0, "launch", "net:on");
    write_record(&mut file, 1, "bill", &format!("long {body}"));
    writeln!(file).unwrap();
    write_record(&mut file, 2, "user", &format!("note {body}"));
    write!(file, "{{\"seq\":3,\"role\":\"bill\",\"content\":\"last\"}}").unwrap();
    drop(file);

    let store = Store::open(&path).unwrap();
    let mut bills = Vec::new();
    store
        .for_each_content(Role::Bill, &mut |content| bills.push(content))
        .unwrap();
    assert_eq!(bills.len(), 2);
    assert!(
        bills[0].starts_with("long "),
        "the long line lost its content"
    );
    assert_eq!(bills[1], "last");
}
