//! Stories for the queue's journal: one checkpoint, one delta per change, a
//! bounded file, and a tail that never loses the last whole line.

use pearl_log::{StateLog, state_path};
use std::io::Write;
use tempfile::TempDir;

/// The state as data, so a key order that is merely the serializer's does
/// not read as a changed list.
fn state_of(path: &std::path::Path) -> Option<serde_json::Value> {
    pearl_log::state::read(path)
        .unwrap()
        .snapshot
        .map(|text| serde_json::from_str(&text).unwrap())
}

fn value(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap()
}

fn snapshot(nodes: &[(&str, &str)], roots: &[&str], focus: Option<&str>) -> String {
    let nodes: Vec<String> = nodes
        .iter()
        .map(|(id, title)| format!(r#""{id}":{{"title":"{title}"}}"#))
        .collect();
    let roots: Vec<String> = roots.iter().map(|r| format!(r#""{r}""#)).collect();
    format!(
        r#"{{"nodes":{{{}}},"serial":1,"roots":[{}],"focus":{}}}"#,
        nodes.join(","),
        roots.join(","),
        focus.map_or("null".into(), |f| format!(r#""{f}""#))
    )
}

#[test]
fn a_fresh_journal_reads_a_full_checkpoint_from_the_first_write() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("pearl-state.jsonl");
    assert_eq!(pearl_log::state::read(&path).unwrap().snapshot, None);

    let mut log = StateLog::open(&path).unwrap();
    let first = snapshot(&[("a", "one")], &["a"], None);
    assert!(log.apply(&first).unwrap());
    assert_eq!(state_of(&path), Some(value(first.as_str())));

    let lines: Vec<String> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains(r#""kind":"base""#));
}

#[test]
fn a_later_change_is_written_as_a_delta_and_replays_to_the_same_list() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("pearl-state.jsonl");
    let mut log = StateLog::open(&path).unwrap();
    log.apply(&snapshot(&[("a", "one")], &["a"], None)).unwrap();
    let second = snapshot(&[("a", "one"), ("b", "two")], &["a", "b"], Some("b"));
    assert!(log.apply(&second).unwrap());

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.lines().nth(1).unwrap().contains(r#""kind":"delta""#));
    let read = pearl_log::state::read(&path).unwrap();
    assert_eq!(read.snapshot.as_deref().map(value), Some(value(&second)));
    assert_eq!(read.rev, 2);
}

#[test]
fn a_change_that_changes_nothing_appends_nothing() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("pearl-state.jsonl");
    let mut log = StateLog::open(&path).unwrap();
    let first = snapshot(&[("a", "one")], &["a"], None);
    assert!(log.apply(&first).unwrap());
    assert!(!log.apply(&first).unwrap());
    assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 1);
}

#[test]
fn a_removed_node_travels_as_a_removal_and_replays_removed() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("pearl-state.jsonl");
    let mut log = StateLog::open(&path).unwrap();
    log.apply(&snapshot(
        &[("a", "one"), ("b", "two")],
        &["a", "b"],
        Some("b"),
    ))
    .unwrap();
    let after = snapshot(&[("a", "one")], &["a"], Some("a"));
    assert!(log.apply(&after).unwrap());
    let delta = std::fs::read_to_string(&path).unwrap();
    assert!(delta.contains(r#""del":["b"]"#), "{delta}");
    assert_eq!(state_of(&path), Some(value(after.as_str())));
}

#[test]
fn a_torn_tail_is_dropped_and_the_last_whole_state_survives() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("pearl-state.jsonl");
    let mut log = StateLog::open(&path).unwrap();
    let good = snapshot(&[("a", "one")], &["a"], None);
    log.apply(&good).unwrap();
    log.apply(&snapshot(&[("a", "two")], &["a"], None)).unwrap();
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    file.write_all(br#"{"v":1,"kind":"delta","set":"#).unwrap();
    drop(file);

    let read = pearl_log::state::read(&path).unwrap();
    assert_eq!(
        read.snapshot.as_deref().map(value),
        Some(value(&snapshot(&[("a", "two")], &["a"], None)))
    );

    let mut reopened = StateLog::open(&path).unwrap();
    assert_eq!(reopened.rev(), 2);
    // The torn bytes were cut away, so the next delta is a whole line again.
    assert!(
        reopened
            .apply(&snapshot(&[("a", "three")], &["a"], None))
            .unwrap()
    );
    assert_eq!(
        state_of(&path),
        Some(value(&snapshot(&[("a", "three")], &["a"], None)))
    );
}

#[test]
fn many_deltas_compact_into_one_checkpoint_without_changing_the_state() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("pearl-state.jsonl");
    let mut log = StateLog::open(&path).unwrap();
    let mut nodes: Vec<(String, String)> = (0..100)
        .map(|i| (format!("n{i}"), format!("title {i}")))
        .collect();
    let owned = |nodes: &[(String, String)]| -> String {
        let entries: Vec<String> = nodes
            .iter()
            .map(|(id, title)| format!(r#""{id}":{{"title":"{title}"}}"#))
            .collect();
        format!(
            r#"{{"nodes":{{{}}},"serial":1,"roots":["n0"],"focus":null}}"#,
            entries.join(",")
        )
    };
    log.apply(&owned(&nodes)).unwrap();
    let mut title = String::new();
    for round in 0..900 {
        title = format!("changed {round} with enough words to add up");
        nodes[0].1.clone_from(&title);
        log.apply(&owned(&nodes)).unwrap();
    }
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.lines().count() < 500,
        "deltas were not compacted: {} lines",
        text.lines().count()
    );
    assert!(
        text.len() < 40_000,
        "compacted journal still carries every delta: {} bytes",
        text.len()
    );
    assert!(text.lines().next().unwrap().contains(r#""kind":"base""#));
    let got = state_of(&path).unwrap();
    assert_eq!(got["nodes"]["n0"]["title"], serde_json::json!(title));
    assert_eq!(got["nodes"]["n1"]["title"], serde_json::json!("title 1"));
    assert_eq!(got["nodes"].as_object().unwrap().len(), 100);
}

#[test]
fn a_stale_prefix_is_dropped_on_open() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("pearl-state.jsonl");
    let mut log = StateLog::open(&path).unwrap();
    log.apply(&snapshot(&[("a", "one")], &["a"], None)).unwrap();
    log.compact().unwrap();
    let base = std::fs::read_to_string(&path).unwrap();
    // A second checkpoint after a checkpoint never happens through apply;
    // write one by hand to simulate a file that carries an old prefix.
    let newest = snapshot(&[("a", "two")], &["a"], None);
    let mut base_line: serde_json::Value = serde_json::from_str(base.trim()).unwrap();
    base_line["rev"] = serde_json::json!(9);
    let line = format!(
        "{base_line}\n{}\n",
        serde_json::json!({
            "v": 1, "rev": 10, "kind": "base", "state": serde_json::from_str::<serde_json::Value>(&newest).unwrap()
        })
    );
    std::fs::write(&path, line).unwrap();
    let reopened = StateLog::open(&path).unwrap();
    assert_eq!(
        reopened.snapshot().as_deref().map(value),
        Some(value(&newest))
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 1);
}

#[test]
fn the_default_log_keeps_its_state_beside_it_under_the_documented_name() {
    let path = state_path(std::path::Path::new("/work/pearl-log.jsonl"));
    assert_eq!(path, std::path::PathBuf::from("/work/pearl-state.jsonl"));
    let other = state_path(std::path::Path::new("/work/pearl-log.jsonl"));
    assert_eq!(other.file_name().unwrap(), "pearl-state.jsonl");
    let child = state_path(std::path::Path::new("/work/children/x/pearl-log.jsonl"));
    assert_eq!(
        child,
        std::path::PathBuf::from("/work/children/x/pearl-state.jsonl")
    );
}
