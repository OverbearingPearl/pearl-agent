//! state --- the queue's own journal, beside the conversation log.
//!
//! The conversation log records what was said; the queue is the human's state
//! and is not something said. Keeping the two in one file meant a snapshot of
//! the whole list for every edit, and a night of work carried hundreds of
//! megabytes of list the conversation never reads. Here the list lives in a
//! file of its own: one full checkpoint, then one small delta per change,
//! rewritten to a fresh checkpoint when the deltas outgrow the base.
//!
//! A reader reconstructs the newest list from the file alone: the last
//! checkpoint and the deltas after it. A write is one appended line, so a
//! killed process leaves at most a torn tail that is dropped on the next open.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::store::StoreError;

/// The format version written at the head of every line.
const VERSION: u64 = 1;
/// Deltas smaller than this never trigger a compaction rewrite on their own.
const COMPACT_FLOOR: usize = 64 * 1024;

/// The queue journal that belongs beside a conversation log.
///
/// The default log keeps its companion under the name the product documents;
/// a log with any other name keeps `<name>.state`, so a child task's own log
/// carries its own list without a second directory.
pub fn state_path(log: &Path) -> PathBuf {
    let name = log
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("pearl-log.jsonl");
    let sibling = if name == "pearl-log.jsonl" {
        "pearl-state.jsonl".to_string()
    } else {
        format!("{name}.state")
    };
    log.with_file_name(sibling)
}

/// The queue state a journal holds: the newest snapshot and the revision it
/// was written at.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub rev: u64,
    pub snapshot: Option<String>,
}

/// Reconstruct the newest state from a journal, without holding a writer or
/// repairing the file. A trailing line that never finished is ignored: an
/// uncommitted append is not state.
pub fn read(path: &Path) -> Result<State, StoreError> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(State::default()),
        Err(e) => return Err(e.into()),
    };
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let mut state = State::default();
    let mut base: Option<Value> = None;
    let mut offset = 0usize;
    let mut line_no = 0usize;
    while offset < bytes.len() {
        let Some(nl) = bytes[offset..].iter().position(|b| *b == b'\n') else {
            // A line without its newline is an append that did not finish.
            break;
        };
        let line = &bytes[offset..offset + nl];
        offset += nl + 1;
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        line_no += 1;
        let line = std::str::from_utf8(line).map_err(|e| StoreError::Malformed {
            line: line_no,
            message: e.to_string(),
        })?;
        let value: Value = serde_json::from_str(line).map_err(|e| StoreError::Malformed {
            line: line_no,
            message: e.to_string(),
        })?;
        step(&mut base, &value, line_no)?;
        state.rev = value
            .get("rev")
            .and_then(Value::as_u64)
            .unwrap_or(state.rev);
    }
    state.snapshot = base.map(|value| value.to_string());
    Ok(state)
}

/// One parsed journal line folded into the running base.
fn step(base: &mut Option<Value>, line: &Value, line_no: usize) -> Result<(), StoreError> {
    let malformed = |message: &str| StoreError::Malformed {
        line: line_no,
        message: message.to_string(),
    };
    match line.get("v").and_then(Value::as_u64) {
        Some(VERSION) => {}
        _ => return Err(malformed("unknown state journal version")),
    }
    match line.get("kind").and_then(Value::as_str) {
        Some("base") => {
            let state = line
                .get("state")
                .cloned()
                .ok_or_else(|| malformed("base without state"))?;
            *base = Some(state);
            Ok(())
        }
        Some("delta") => {
            let slot = base
                .as_mut()
                .ok_or_else(|| malformed("delta before base"))?;
            if apply_delta(slot, line) {
                Ok(())
            } else {
                Err(malformed("delta does not fit its base"))
            }
        }
        _ => Err(malformed("unknown state journal record")),
    }
}

/// Apply the patch a delta line records: nodes set and removed, top-level
/// fields set and removed. Everything the queue holds beyond `nodes` --
/// serial, roots, focus, scope -- is small, so a changed field travels whole.
fn apply_delta(base: &mut Value, delta: &Value) -> bool {
    let Some(object) = base.as_object_mut() else {
        return false;
    };
    if let Some(set) = delta.get("set").and_then(Value::as_object) {
        let Some(nodes) = object.get_mut("nodes").and_then(Value::as_object_mut) else {
            return false;
        };
        for (id, node) in set {
            nodes.insert(id.clone(), node.clone());
        }
    }
    if let Some(del) = delta.get("del").and_then(Value::as_array) {
        if let Some(nodes) = object.get_mut("nodes").and_then(Value::as_object_mut) {
            for id in del {
                if let Some(id) = id.as_str() {
                    nodes.remove(id);
                }
            }
        }
    }
    if let Some(meta) = delta.get("meta").and_then(Value::as_object) {
        for (key, value) in meta {
            object.insert(key.clone(), value.clone());
        }
    }
    if let Some(unset) = delta.get("unset").and_then(Value::as_array) {
        for key in unset {
            if let Some(key) = key.as_str() {
                object.remove(key);
            }
        }
    }
    true
}

/// What changed between two tree snapshots, or `None` when nothing did.
fn diff(old: &Value, new: &Value) -> Option<Value> {
    if old == new {
        return None;
    }
    let (Some(old_object), Some(new_object)) = (old.as_object(), new.as_object()) else {
        return Some(full_delta(new));
    };
    let empty = Map::new();
    let old_nodes = old_object
        .get("nodes")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let new_nodes = new_object
        .get("nodes")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let mut set = Map::new();
    for (id, node) in new_nodes {
        if old_nodes.get(id) != Some(node) {
            set.insert(id.clone(), node.clone());
        }
    }
    let del: Vec<Value> = old_nodes
        .keys()
        .filter(|id| !new_nodes.contains_key(*id))
        .map(|id| Value::String(id.clone()))
        .collect();
    let mut meta = Map::new();
    let mut unset = Vec::new();
    for key in new_object.keys() {
        if key == "nodes" {
            continue;
        }
        let value = &new_object[key];
        if old_object.get(key) != Some(value) {
            meta.insert(key.clone(), value.clone());
        }
    }
    for key in old_object.keys() {
        if key != "nodes" && !new_object.contains_key(key) {
            unset.push(Value::String(key.clone()));
        }
    }
    let mut delta = Map::new();
    delta.insert("v".into(), Value::from(VERSION));
    delta.insert("kind".into(), Value::from("delta"));
    if !set.is_empty() {
        delta.insert("set".into(), Value::Object(set));
    }
    if !del.is_empty() {
        delta.insert("del".into(), Value::Array(del));
    }
    if !meta.is_empty() {
        delta.insert("meta".into(), Value::Object(meta));
    }
    if !unset.is_empty() {
        delta.insert("unset".into(), Value::Array(unset));
    }
    if delta.len() == 2 {
        return None;
    }
    Some(Value::Object(delta))
}

fn full_delta(state: &Value) -> Value {
    let mut line = Map::new();
    line.insert("v".into(), Value::from(VERSION));
    line.insert("kind".into(), Value::from("base"));
    line.insert("state".into(), state.clone());
    Value::Object(line)
}

/// The writing handle on a queue journal.
#[derive(Debug)]
pub struct StateLog {
    path: PathBuf,
    base: Option<Value>,
    rev: u64,
    /// Bytes of delta lines written after the base checkpoint.
    since_base: usize,
}

impl StateLog {
    /// Open the journal at `path`, repairing a torn tail and reading the
    /// newest state. A stale checkpoint prefix is dropped on the way in.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let (base, rev, since_base, prefix) = Self::load(&path)?;
        let mut log = Self {
            path,
            base,
            rev,
            since_base,
        };
        if prefix > 0 {
            log.compact()?;
        }
        Ok(log)
    }

    fn load(path: &Path) -> Result<(Option<Value>, u64, usize, usize), StoreError> {
        let mut file = match OpenOptions::new().read(true).write(true).open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((None, 0, 0, 0));
            }
            Err(e) => return Err(e.into()),
        };
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let mut base: Option<Value> = None;
        let mut rev = 0u64;
        let mut since_base = 0usize;
        let mut last_base_at = 0usize;
        let mut good = 0usize;
        let mut offset = 0usize;
        let mut line_no = 0usize;
        while offset < bytes.len() {
            let Some(nl) = bytes[offset..].iter().position(|b| *b == b'\n') else {
                // A write that stopped before its newline is not a record:
                // the file is cut back to the last whole line below.
                break;
            };
            let line = &bytes[offset..offset + nl];
            let end = offset + nl + 1;
            if line.iter().all(u8::is_ascii_whitespace) {
                offset = end;
                good = end;
                continue;
            }
            line_no += 1;
            let parsed = std::str::from_utf8(line)
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(text).ok());
            let Some(value) = parsed else {
                if end == bytes.len() {
                    break;
                }
                return Err(StoreError::Malformed {
                    line: line_no,
                    message: "state record cannot be read".into(),
                });
            };
            step(&mut base, &value, line_no)?;
            if value.get("kind").and_then(Value::as_str) == Some("base") {
                last_base_at = offset;
                since_base = 0;
            } else {
                since_base += end - offset;
            }
            rev = value.get("rev").and_then(Value::as_u64).unwrap_or(rev);
            offset = end;
            good = end;
        }
        if good < bytes.len() {
            file.set_len(good as u64)?;
        }
        Ok((base, rev, since_base, last_base_at))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The newest state as the snapshot string a queue restores from.
    pub fn snapshot(&self) -> Option<String> {
        self.base.as_ref().map(Value::to_string)
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Offer the list as it stands: append the delta from what was last
    /// written, or nothing when the list did not change. Returns whether a
    /// line was appended.
    pub fn apply(&mut self, snapshot: &str) -> Result<bool, StoreError> {
        let new: Value = match serde_json::from_str(snapshot) {
            Ok(value) => value,
            Err(_) => return Ok(false),
        };
        let line = match &self.base {
            None => full_delta(&new),
            Some(old) => match diff(old, &new) {
                Some(delta) => delta,
                None => return Ok(false),
            },
        };
        self.rev += 1;
        let mut line = line;
        if let Some(object) = line.as_object_mut() {
            object.insert("rev".into(), Value::from(self.rev));
        }
        let mut text = line.to_string();
        text.push('\n');
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(text.as_bytes())?;
        if line.get("kind").and_then(Value::as_str) == Some("base") {
            self.since_base = 0;
        } else {
            self.since_base += text.len();
        }
        self.base = Some(new);
        self.maybe_compact()?;
        Ok(true)
    }

    /// Rewrite the journal as one checkpoint when the deltas after the base
    /// have grown past the base and past the floor. A busy day of edits then
    /// costs one bounded file instead of an ever-longer chain.
    fn maybe_compact(&mut self) -> Result<(), StoreError> {
        let base_bytes = self
            .base
            .as_ref()
            .map(Value::to_string)
            .map(|text| text.len())
            .unwrap_or(0);
        if self.since_base >= COMPACT_FLOOR && self.since_base >= base_bytes {
            self.compact()?;
        }
        Ok(())
    }

    /// Replace the journal with its base checkpoint, atomically.
    pub fn compact(&mut self) -> Result<(), StoreError> {
        let Some(base) = &self.base else {
            if self.path.exists() {
                std::fs::write(&self.path, b"")?;
            }
            self.since_base = 0;
            return Ok(());
        };
        let mut text = full_delta(base).to_string();
        text.push('\n');
        replace_file(&self.path, text.as_bytes())?;
        self.since_base = 0;
        Ok(())
    }
}

/// Put `bytes` at `path` so a reader sees either the old file or the new one.
fn replace_file(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "state".into());
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    {
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    if std::fs::rename(&tmp, path).is_ok() {
        return Ok(());
    }
    // Windows refuses a rename over a file another reader holds open; a
    // reader there is a snapshot reader that opened and closed, so one retry
    // after removing the old name is enough.
    let _ = std::fs::remove_file(path);
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}
