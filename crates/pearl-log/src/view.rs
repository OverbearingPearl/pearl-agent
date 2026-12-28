//! view --- the log as a projection over one topic, and the fold that stands
//! in for what it covers.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use crate::entry::{Coverage, Entry, Role};
use crate::index::{
    LinePlace, ReadSite, cache_decoded, ensure_index, large_enough_to_index, log_indexes,
};
use crate::reader::{Lines, Skim};
use crate::store::{Result, Store};

/// A workspace-change note the harness wrote as a user turn before `Note`
/// existed. It is not the human's word, so a fold takes it rather than
/// sparing it, just as a fold takes a `Note` today, and a request drops it
/// even when no fold covers it: an old multi-megabyte note must not ride the
/// wire again.
fn is_harness_elsewhere(content: &str) -> bool {
    content.starts_with("elsewhere in this workspace, other work changed ")
}

/// Where a record read for a view lands: dropped, kept as a message, or kept
/// for the report because a fold covered the human's own words, which are
/// never folded away. One rule for both reads -- the indexed one and the
/// streaming one -- so a log a little under the index size cannot answer
/// differently from a log a little over it.
enum Slot {
    Skip,
    Out,
    Said,
}

fn slot(entry: &Entry, cross_line: bool, gone: &crate::fold::Covered) -> Slot {
    // A workspace-change note the old harness wrote as a user turn is never
    // the human's word, covered or not: a fold must not spare it and a fresh
    // request must not send a multi-megabyte stale note.
    if entry.role == Role::User && is_harness_elsewhere(&entry.content) {
        return Slot::Skip;
    }
    let covered = !cross_line && gone.holds(entry.seq);
    match (covered, entry.role) {
        (false, _) | (true, Role::System) => Slot::Out,
        (true, Role::User) => Slot::Said,
        (true, _) => Slot::Skip,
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
    /// A summary makes the log a projection, and a projection read by
    /// materializing the whole file first is no projection at all: 31 MiB of
    /// folded messages cost one question 48 MiB and 418 ms, for entries the
    /// request never saw. So the file is streamed twice instead. The first
    /// pass reads nothing but who spoke, where a launch began and which
    /// ranges the summaries stand in for; the second starts at that launch
    /// and keeps a line only when the view would show it.
    ///
    /// Peak memory is then the conversation, not the log, and a night of
    /// folded work costs the digest it was folded into.
    pub fn read_view(
        &self,
        topic: Option<&str>,
        owners: &std::collections::HashMap<String, String>,
    ) -> Result<Vec<Entry>> {
        Self::read_view_at(&self.path, topic, owners)
    }

    /// The view a request carries, and the turns of the human a fold stands in
    /// for. A fold summarizes rounds; what the human said is the row's own
    /// text, and a number that answers a list nobody can see any more is not an
    /// answer -- on the log this was read from, a row spent fifty rounds
    /// re-deriving a codepoint because the round that asked was folded away and
    /// all that was left was "the human said 17". The two are returned apart
    /// because they are inserted apart: the summary measures the view, and the
    /// human's turns go on the wire after it.
    pub fn read_view_scoped_spared(
        &self,
        topic: Option<&str>,
        owners: &std::collections::HashMap<String, String>,
        allowed: Option<&std::collections::HashSet<String>>,
    ) -> Result<(Vec<Entry>, Vec<Entry>)> {
        Self::read_view_at_scoped_parts(&self.path, topic, owners, allowed, None)
    }

    /// The view the next request would carry if `page` were appended now,
    /// covering `covers`, without writing it. A caller weighing whether a fold
    /// is worth taking needs the same projection the next read would build:
    /// covered human turns are spared, cross-line records stay whole, and the
    /// page itself takes its place in the order. Asking the read instead of
    /// re-deriving the rule is what keeps the guard and the wire from drifting.
    pub fn read_view_scoped_spared_after_fold(
        &self,
        topic: Option<&str>,
        owners: &std::collections::HashMap<String, String>,
        allowed: Option<&std::collections::HashSet<String>>,
        page: &Entry,
    ) -> Result<(Vec<Entry>, Vec<Entry>)> {
        let Some(covers) = page.covers else {
            return Self::read_view_at_scoped_parts(&self.path, topic, owners, allowed, None);
        };
        Self::read_view_at_scoped_parts(
            &self.path,
            topic,
            owners,
            allowed,
            Some((page.clone(), covers)),
        )
    }

    /// The same read, from a log this store does not own: a child's report is
    /// read without opening a window on that child.
    pub fn read_view_at(
        path: &Path,
        topic: Option<&str>,
        owners: &std::collections::HashMap<String, String>,
    ) -> Result<Vec<Entry>> {
        Self::read_view_at_scoped(path, topic, owners, None)
    }

    /// The scoped read, from a log this store does not own.
    pub fn read_view_at_scoped(
        path: &Path,
        topic: Option<&str>,
        owners: &std::collections::HashMap<String, String>,
        allowed: Option<&std::collections::HashSet<String>>,
    ) -> Result<Vec<Entry>> {
        Ok(Self::read_view_at_scoped_parts(path, topic, owners, allowed, None)?.0)
    }

    fn read_view_at_scoped_parts(
        path: &Path,
        topic: Option<&str>,
        owners: &HashMap<String, String>,
        allowed: Option<&HashSet<String>>,
        extra: Option<(Entry, Coverage)>,
    ) -> Result<(Vec<Entry>, Vec<Entry>)> {
        if !path.exists() {
            return Ok((vec![], vec![]));
        }
        // A log too small to index is parsed from the start: its bytes are
        // cheaper than the memory an index would hold across reads.
        if !large_enough_to_index(path)? {
            return Self::read_view_streaming(path, topic, owners, allowed, extra);
        }
        // The metadata pass over the large log is cached, so a read walks only
        // what was appended since the last one and materializes only the
        // records this view keeps.
        let (picked, gone) = {
            let mut registry = log_indexes().lock().unwrap_or_else(|e| e.into_inner());
            let index = ensure_index(&mut registry, path)?;
            let mut folds: Vec<(u64, Coverage)> = Vec::new();
            let mut kept: Vec<ReadSite> = Vec::new();
            if let Some((page, covers)) = &extra {
                folds.push((page.seq, *covers));
            }
            for (at, meta) in index.lines.iter().enumerate() {
                let keeps = crate::fold::keeps(
                    meta.role,
                    meta.task.as_deref(),
                    meta.topic.as_deref(),
                    topic,
                    owners,
                    allowed,
                );
                if let Some(covers) = meta.covers
                    && keeps
                {
                    folds.push((meta.seq, covers));
                }
                if keeps && meta.offset >= index.start {
                    kept.push(ReadSite {
                        at,
                        line: meta.line,
                        seq: meta.seq,
                        role: meta.role,
                        offset: meta.offset,
                        end: meta.end,
                        decoded: meta.decoded.clone(),
                        cross_line: crate::fold::cross_line(
                            meta.task.as_deref(),
                            meta.topic.as_deref(),
                            topic,
                            owners,
                        ),
                    });
                }
            }
            let gone = crate::fold::Covered::of(&folds);
            let picked: Vec<ReadSite> = kept
                .into_iter()
                .filter(|site| {
                    site.cross_line
                        || !gone.holds(site.seq)
                        || matches!(site.role, Role::User | Role::System)
                })
                .collect();
            (picked, gone)
        };
        if picked.is_empty() {
            return Ok((vec![], vec![]));
        }
        let mut file: Option<File> = None;
        let mut buf = Vec::new();
        let mut fresh: Vec<(usize, u64, u64, Arc<Entry>)> = Vec::new();
        let mut out = Vec::with_capacity(picked.len());
        let mut said = Vec::new();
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
            match slot(&entry, meta.cross_line, &gone) {
                Slot::Skip => {}
                Slot::Out => out.push(entry),
                Slot::Said => said.push(entry),
            }
        }
        if !fresh.is_empty() {
            cache_decoded(path, &fresh);
        }
        if let Some((page, _)) = extra {
            out.push(page);
        }
        out.sort_by_key(Entry::accounts_from);
        said.sort_by_key(Entry::accounts_from);
        Ok((out, said))
    }

    /// The same view read for a log small enough that parsing it from the
    /// start costs less than the memory an index would keep. The file is
    /// walked once: a launch resets the records in hand, and the folds met
    /// along the way are applied when the walk ends.
    fn read_view_streaming(
        path: &Path,
        topic: Option<&str>,
        owners: &HashMap<String, String>,
        allowed: Option<&HashSet<String>>,
        extra: Option<(Entry, Coverage)>,
    ) -> Result<(Vec<Entry>, Vec<Entry>)> {
        let mut lines = Lines::open(path)?;
        let mut folds = Vec::new();
        let mut kept = Vec::new();
        while let Some((n, _, line)) = lines.next()? {
            let malformed = |e| Lines::malformed(n, e);
            let skimp: Skim = serde_json::from_slice(line).map_err(malformed)?;
            if skimp.role == Role::Launch {
                kept.clear();
                continue;
            }
            let keeps = crate::fold::keeps(
                skimp.role,
                skimp.task.as_deref(),
                skimp.topic.as_deref(),
                topic,
                owners,
                allowed,
            );
            if !keeps {
                continue;
            }
            if let Some(covers) = skimp.covers {
                folds.push((skimp.seq, covers));
            }
            let entry: Entry = serde_json::from_slice(line).map_err(malformed)?;
            kept.push(entry);
        }
        if let Some((page, covers)) = &extra {
            folds.push((page.seq, *covers));
        }
        let gone = crate::fold::Covered::of(&folds);
        let mut out = Vec::with_capacity(kept.len());
        let mut said = Vec::new();
        for entry in kept {
            let cross_line = crate::fold::cross_line(
                entry.task.as_deref(),
                entry.topic.as_deref(),
                topic,
                owners,
            );
            match slot(&entry, cross_line, &gone) {
                Slot::Skip => {}
                Slot::Out => out.push(entry),
                Slot::Said => said.push(entry),
            }
        }
        if let Some((page, _)) = extra {
            out.push(page);
        }
        out.sort_by_key(Entry::accounts_from);
        said.sort_by_key(Entry::accounts_from);
        Ok((out, said))
    }
}
