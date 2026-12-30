//! view --- the log as a projection over one topic.
//!
//! A conversation is every record after the last launch, filtered to the rows
//! one request may read. The log itself is untouched and append-only; the
//! projection is recomputed on every read.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use crate::entry::{Entry, Role};
use crate::index::{
    LinePlace, ReadSite, cache_decoded, ensure_index, large_enough_to_index, log_indexes,
};
use crate::reader::{Lines, Skim};
use crate::store::{Result, Store};

/// A workspace-change note the harness wrote as a user turn before `Note`
/// existed. It is not the human's word, and a request drops it so an old
/// multi-megabyte note never rides the wire again.
fn is_harness_elsewhere(content: &str) -> bool {
    content.starts_with("elsewhere in this workspace, other work changed ")
}

/// The roles no view carries: the human's list and the keys they pressed are
/// the surface's state, never a message (ADR 29). Named once so the reader that
/// skips them and the view that drops them cannot drift apart.
pub(crate) const NOT_MESSAGES: &[Role] = &[Role::Queue, Role::Bill, Role::Usage];

/// Whether one record belongs in the view of `asked`.
///
/// This is the filter a streaming reader applies to a line before it decides
/// to hold it, so it is stated once here: a reader that skipped records and a
/// view that dropped them may not drift apart.
pub(crate) fn keeps(
    role: Role,
    task: Option<&str>,
    topic: Option<&str>,
    asked: Option<&str>,
    owners: &HashMap<String, String>,
    allowed: Option<&HashSet<String>>,
) -> bool {
    if NOT_MESSAGES.contains(&role) {
        return false;
    }
    // An explicit allowed set is the request's whole context. It may name rows
    // on another line -- a carrier's source, or a continuation reading the
    // submodule rows it dispatched -- whose entries carry that line's topic, so
    // membership decides before topic isolation runs.
    if let Some((task, allowed)) = task.zip(allowed) {
        return allowed.contains(task);
    }
    let own = task
        .and_then(|task| owners.get(task).map(String::as_str))
        .or(topic);
    match (own, asked) {
        (Some(own), Some(topic)) => own == topic,
        (None, _) => true,
        (Some(_), None) => false,
    }
}

/// The conversation this log holds: every message after the last launch.
pub fn view(entries: &[Entry]) -> Vec<Entry> {
    let entries = conversation(entries);
    entries
        .iter()
        .filter(|entry| !NOT_MESSAGES.contains(&entry.role))
        .filter(|entry| !(entry.role == Role::User && is_harness_elsewhere(&entry.content)))
        .cloned()
        .collect()
}

/// The stretch of the log the last launch began.
///
/// A log is every run in a directory, and a request is one conversation. A log
/// written before the launch mark existed has no marker of where a run started,
/// so it is the conversation it holds.
fn conversation(entries: &[Entry]) -> &[Entry] {
    match entries.iter().rposition(|e| e.role == Role::Launch) {
        Some(at) => &entries[at + 1..],
        None => entries,
    }
}

/// Read one record at a known byte range into `buf` and decode it.
pub(crate) fn read_place(file: &mut File, buf: &mut Vec<u8>, place: &LinePlace) -> Result<Entry> {
    buf.resize((place.end - place.offset) as usize, 0);
    file.seek(SeekFrom::Start(place.offset))?;
    file.read_exact(buf)?;
    serde_json::from_slice(buf).map_err(|e| Lines::malformed(place.line, e))
}

/// Materialize the selected records by their byte ranges, in the order given.
fn read_places<T>(
    path: &Path,
    places: &[LinePlace],
    mut f: impl FnMut(Entry) -> T,
) -> Result<Vec<T>> {
    if places.is_empty() {
        return Ok(Vec::new());
    }
    let mut file = File::open(path)?;
    let mut out = Vec::with_capacity(places.len());
    let mut buf = Vec::new();
    for place in places {
        out.push(f(read_place(&mut file, &mut buf, place)?));
    }
    Ok(out)
}

pub(crate) fn read_lines(path: &Path, places: &[LinePlace]) -> Result<Vec<Entry>> {
    read_places(path, places, |entry| entry)
}

impl Store {
    /// Read the log as a view of one topic, holding only what the view shows.
    ///
    /// The file is streamed twice rather than parsed whole: the first pass
    /// reads only metadata and the second materializes the records the view
    /// keeps. Peak memory is then the conversation, not the log.
    pub fn read_view(
        &self,
        topic: Option<&str>,
        owners: &HashMap<String, String>,
    ) -> Result<Vec<Entry>> {
        Self::read_view_at(&self.path, topic, owners)
    }

    /// The view limited to the rows a request may read.
    pub fn read_view_scoped(
        &self,
        topic: Option<&str>,
        owners: &HashMap<String, String>,
        allowed: Option<&HashSet<String>>,
    ) -> Result<Vec<Entry>> {
        Self::read_view_at_scoped(&self.path, topic, owners, allowed)
    }

    /// The same read, from a log this store does not own: a child's report is
    /// read without opening a window on that child.
    pub fn read_view_at(
        path: &Path,
        topic: Option<&str>,
        owners: &HashMap<String, String>,
    ) -> Result<Vec<Entry>> {
        Self::read_view_at_scoped(path, topic, owners, None)
    }

    /// The scoped read, from a log this store does not own.
    pub fn read_view_at_scoped(
        path: &Path,
        topic: Option<&str>,
        owners: &HashMap<String, String>,
        allowed: Option<&HashSet<String>>,
    ) -> Result<Vec<Entry>> {
        if !path.exists() {
            return Ok(Vec::new());
        }
        if !large_enough_to_index(path)? {
            return Self::read_view_streaming(path, topic, owners, allowed);
        }
        let picked: Vec<ReadSite> = {
            let mut registry = log_indexes().lock().unwrap_or_else(|e| e.into_inner());
            let index = ensure_index(&mut registry, path)?;
            index
                .lines
                .iter()
                .enumerate()
                .filter(|(_, meta)| {
                    meta.offset >= index.start
                        && keeps(
                            meta.role,
                            meta.task.as_deref(),
                            meta.topic.as_deref(),
                            topic,
                            owners,
                            allowed,
                        )
                })
                .map(|(at, meta)| ReadSite {
                    at,
                    line: meta.line,
                    seq: meta.seq,
                    offset: meta.offset,
                    end: meta.end,
                    decoded: meta.decoded.clone(),
                })
                .collect()
        };
        if picked.is_empty() {
            return Ok(Vec::new());
        }
        let mut file: Option<File> = None;
        let mut buf = Vec::new();
        let mut fresh: Vec<(usize, u64, u64, Arc<Entry>)> = Vec::new();
        let mut out = Vec::with_capacity(picked.len());
        for meta in picked {
            let entry = match meta.decoded {
                Some(entry) => (*entry).clone(),
                None => {
                    let file = match file.as_mut() {
                        Some(file) => file,
                        None => {
                            file = Some(File::open(path)?);
                            file.as_mut().expect("just opened")
                        }
                    };
                    buf.resize((meta.end - meta.offset) as usize, 0);
                    file.seek(SeekFrom::Start(meta.offset))?;
                    file.read_exact(&mut buf)?;
                    let entry: Entry =
                        serde_json::from_slice(&buf).map_err(|e| Lines::malformed(meta.line, e))?;
                    let entry = Arc::new(entry);
                    fresh.push((meta.at, meta.offset, meta.seq, entry.clone()));
                    (*entry).clone()
                }
            };
            if entry.role == Role::User && is_harness_elsewhere(&entry.content) {
                continue;
            }
            out.push(entry);
        }
        if !fresh.is_empty() {
            cache_decoded(path, &fresh);
        }
        Ok(out)
    }

    /// The same view read for a log small enough that parsing it from the
    /// start costs less than the memory an index would keep.
    fn read_view_streaming(
        path: &Path,
        topic: Option<&str>,
        owners: &HashMap<String, String>,
        allowed: Option<&HashSet<String>>,
    ) -> Result<Vec<Entry>> {
        let mut lines = Lines::open(path)?;
        let mut kept = Vec::new();
        while let Some((n, _, line)) = lines.next()? {
            let malformed = |e| Lines::malformed(n, e);
            let skimp: Skim = serde_json::from_slice(line).map_err(malformed)?;
            if skimp.role == Role::Launch {
                kept.clear();
                continue;
            }
            if !keeps(
                skimp.role,
                skimp.task.as_deref(),
                skimp.topic.as_deref(),
                topic,
                owners,
                allowed,
            ) {
                continue;
            }
            let entry: Entry = serde_json::from_slice(line).map_err(malformed)?;
            if entry.role == Role::User && is_harness_elsewhere(&entry.content) {
                continue;
            }
            kept.push(entry);
        }
        Ok(kept)
    }
}
