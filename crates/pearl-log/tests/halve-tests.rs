//! Stories for the log's byte economy: large text is packed only when packing
//! actually makes the line smaller.

use pearl_gwt::gwt;
use pearl_log::{Role, Store};

/// Deterministic text that gzip shrinks a little, so raw-deflate is smaller
/// than the text while the base64 envelope is larger than it. A packer that
/// checks only the deflate size would grow this entry on disk.
fn barely_compressible() -> String {
    let mut state = 7u64;
    let mut body = String::with_capacity(600);
    for i in 0..600 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let pick = (state >> 33) as usize;
        let byte = if i % 100 < 50 {
            b'a' + (pick % 8) as u8
        } else {
            b' ' + (pick % 90) as u8
        };
        body.push(if byte == b'"' || byte == b'\\' {
            b'x'
        } else {
            byte
        } as char);
    }
    body
}

gwt! {
    given "a bill body that compresses only slightly"
    when "it is appended to the log"
    then "the recorded content is never longer than the text it stands for" {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("log.jsonl");
        let body = barely_compressible();
        assert!(body.len() >= 256, "the fixture is below the packing threshold");
        {
            let mut store = Store::open(&path).unwrap();
            store.append(Role::Bill, body.clone()).unwrap();
        }
        let raw = std::fs::read_to_string(&path).unwrap();
        let line: serde_json::Value = serde_json::from_str(raw.lines().next().unwrap()).unwrap();
        let stored = line["content"].as_str().unwrap();
        assert!(
            !stored.starts_with("z1:") || stored.len() < body.len(),
            "packing expanded {} bytes to {} bytes",
            body.len(),
            stored.len()
        );
        let store = Store::open(&path).unwrap();
        assert_eq!(store.read().unwrap()[0].content, body);
    }
}

gwt! {
    given "a long repetitive body"
    when "it is appended to the log"
    then "it is packed on disk and reads back whole" {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("log.jsonl");
        let body = "repeatable line of work\n".repeat(400);
        {
            let mut store = Store::open(&path).unwrap();
            store.append(Role::Tool, body.clone()).unwrap();
        }
        let raw = std::fs::read_to_string(&path).unwrap();
        let line: serde_json::Value = serde_json::from_str(raw.lines().next().unwrap()).unwrap();
        let stored = line["content"].as_str().unwrap();
        assert!(stored.starts_with("z1:"), "repetitive text was left unpacked");
        assert!(stored.len() < body.len() / 2, "packing barely helped");
        let store = Store::open(&path).unwrap();
        assert_eq!(store.read().unwrap()[0].content, body);
    }
}
