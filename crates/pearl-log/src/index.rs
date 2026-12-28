//! index --- every record's place in the log, held in memory and beside it on
//! disk.
//!
//! A view read on a multi-gigabyte log used to parse every line from the
//! beginning on every call; the index reads each appended byte once and lets a
//! read seek straight to the few lines the conversation holds.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::entry::{Coverage, Entry, Role};
use crate::store::{Lines, Result, Skim};

/// Logs at least this large are indexed once and advanced incrementally; a
/// shorter log is read straight through, because its bytes are cheaper than
/// keeping an index for it.
pub(crate) const INDEX_MIN_BYTES: u64 = 8 * 1024 * 1024;

pub(crate) fn large_enough_to_index(path: &Path) -> Result<bool> {
    Ok(std::fs::metadata(path)?.len() >= INDEX_MIN_BYTES)
}

/// How much decoded record text one log's in-memory index may hold. A request
/// reads the same line repeatedly as its rows run; keeping the decoded records
/// stops every read from decompressing and parsing the same JSON again. The
/// bound keeps a long night from turning the saving into a resident cost.
pub(crate) const VIEW_CACHE_BYTES: usize = 8 * 1024 * 1024;

/// Where one record sits in the log and who spoke it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct LineMeta {
    pub(crate) line: usize,
    pub(crate) seq: u64,
    pub(crate) role: Role,
    pub(crate) covers: Option<Coverage>,
    pub(crate) topic: Option<String>,
    pub(crate) task: Option<String>,
    pub(crate) offset: u64,
    pub(crate) end: u64,
    /// The record decoded once a view has needed it. An index belongs to one
    /// file state, so appends leave this valid and a reset drops it with the
    /// rest of the index. Never written beside the log.
    #[serde(skip)]
    pub(crate) decoded: Option<Arc<Entry>>,
}

/// What a selected record needs to be materialized. Keeping this separate from
/// `LineMeta` means a view does not clone the owner and topic strings of every
/// line it filters.
pub(crate) struct ReadSite {
    pub(crate) at: usize,
    pub(crate) line: usize,
    pub(crate) seq: u64,
    pub(crate) role: Role,
    pub(crate) offset: u64,
    pub(crate) end: u64,
    pub(crate) decoded: Option<Arc<Entry>>,
    /// Kept only through an explicit allowed set, from another line's talk.
    /// This line's fold coverage must not stand in for it.
    pub(crate) cross_line: bool,
}

/// What one pass over a log leaves behind: every record's place and who spoke
/// it, plus the launch mark a view starts after. A view read on a
/// multi-gigabyte log used to parse every line from the beginning on every
/// call; now each appended byte is read once and a read seeks straight to the
/// few lines the conversation holds.
#[derive(Debug, Default)]
pub(crate) struct LogIndex {
    /// Bytes already covered by the on-disk index, so a fresh read only
    /// re-walks the tail since the last save.
    pub(crate) persisted: u64,
    pub(crate) len: u64,
    pub(crate) id: (u64, u64),
    pub(crate) mtime: Option<SystemTime>,
    /// Every byte before this was parsed as a whole line.
    pub(crate) scanned: u64,
    /// Lines read so far, blank ones included, for error reports.
    pub(crate) line_no: usize,
    /// Byte just past the most recent launch mark; the view starts after it.
    pub(crate) start: u64,
    pub(crate) lines: Vec<LineMeta>,
    /// Decoded bytes held in `lines`. Bounded so a long night cannot grow the
    /// process without limit.
    pub(crate) cached_bytes: usize,
}

/// Where one selected record sits in the log. Reads that only need bytes keep
/// this instead of cloning a whole `LineMeta`, whose `topic` and `task` are
/// owned strings.
#[derive(Clone, Copy)]
pub(crate) struct LinePlace {
    pub(crate) line: usize,
    pub(crate) offset: u64,
    pub(crate) end: u64,
}

impl LinePlace {
    pub(crate) fn of(meta: &LineMeta) -> Self {
        Self {
            line: meta.line,
            offset: meta.offset,
            end: meta.end,
        }
    }
}

/// The index a log keeps beside it, so the next process seeks straight to
/// the records it wants instead of walking the file from the start.
#[derive(Debug, serde::Deserialize)]
pub(crate) struct DiskIndex {
    pub(crate) v: u32,
    pub(crate) dev: u64,
    pub(crate) ino: u64,
    pub(crate) len: u64,
    pub(crate) mtime: Option<(u64, u32)>,
    pub(crate) scanned: u64,
    pub(crate) line_no: usize,
    pub(crate) start: u64,
    pub(crate) lines: Vec<LineMeta>,
}

/// The same index written back without cloning every record's owner strings.
#[derive(serde::Serialize)]
pub(crate) struct DiskIndexOut<'a> {
    pub(crate) v: u32,
    pub(crate) dev: u64,
    pub(crate) ino: u64,
    pub(crate) len: u64,
    pub(crate) mtime: Option<(u64, u32)>,
    pub(crate) scanned: u64,
    pub(crate) line_no: usize,
    pub(crate) start: u64,
    pub(crate) lines: &'a [LineMeta],
}

pub(crate) const DISK_INDEX_VERSION: u32 = 1;
/// How many new bytes may go unindexed on disk before the index is saved
/// again. The tail past the saved index is re-walked on the next open.
pub(crate) const INDEX_SAVE_EVERY: u64 = 256 * 1024;

pub(crate) fn index_path(log: &Path) -> PathBuf {
    let name = log
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "pearl-log.jsonl".into());
    log.with_file_name(format!("{name}.idx"))
}

pub(crate) fn mtime_parts(time: Option<SystemTime>) -> Option<(u64, u32)> {
    let since = time?.duration_since(UNIX_EPOCH).ok()?;
    Some((since.as_secs(), since.subsec_nanos()))
}

pub(crate) fn mtime_time(parts: Option<(u64, u32)>) -> Option<SystemTime> {
    let (secs, nanos) = parts?;
    Some(UNIX_EPOCH + Duration::new(secs, nanos))
}

/// Read the index saved beside `path`, keeping it only when it still
/// describes the file in front of us: same file, not shorter, and unchanged
/// if its length is the one the index was written at.
pub(crate) fn load_index(path: &Path, meta: &std::fs::Metadata) -> Option<LogIndex> {
    let bytes = std::fs::read(index_path(path)).ok()?;
    let disk: DiskIndex = serde_json::from_slice(&bytes).ok()?;
    if disk.v != DISK_INDEX_VERSION {
        return None;
    }
    let id = file_identity(meta);
    let len = meta.len();
    let mtime = meta.modified().ok();
    if len < disk.len || (disk.scanned > 0 && len < disk.scanned) {
        return None;
    }
    if id != (0, 0) && (id.0 != disk.dev || id.1 != disk.ino) {
        return None;
    }
    if len == disk.len && mtime_parts(mtime) != disk.mtime {
        return None;
    }
    Some(LogIndex {
        persisted: disk.scanned,
        len: disk.len,
        id,
        mtime: mtime_time(disk.mtime),
        scanned: disk.scanned,
        line_no: disk.line_no,
        start: disk.start,
        lines: disk.lines,
        cached_bytes: 0,
    })
}

/// Save the index beside its log, atomically through a temporary file.
pub(crate) fn save_index(path: &Path, index: &LogIndex) -> std::io::Result<()> {
    let idx = index_path(path);
    let mtime = mtime_parts(index.mtime);
    let disk = DiskIndexOut {
        v: DISK_INDEX_VERSION,
        dev: index.id.0,
        ino: index.id.1,
        len: index.len,
        mtime,
        scanned: index.scanned,
        line_no: index.line_no,
        start: index.start,
        lines: &index.lines,
    };
    let bytes = serde_json::to_vec(&disk).map_err(std::io::Error::other)?;
    let name = idx
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "index".into());
    let tmp = idx.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, &bytes)?;
    if std::fs::rename(&tmp, &idx).is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(&idx);
    let result = std::fs::rename(&tmp, &idx);
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub(crate) static LOG_INDEXES: OnceLock<Mutex<HashMap<PathBuf, LogIndex>>> = OnceLock::new();

pub(crate) fn log_indexes() -> &'static Mutex<HashMap<PathBuf, LogIndex>> {
    LOG_INDEXES.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(unix)]
pub(crate) fn file_identity(meta: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

#[cfg(not(unix))]
pub(crate) fn file_identity(_: &std::fs::Metadata) -> (u64, u64) {
    (0, 0)
}

pub(crate) fn refresh_index(path: &Path, index: &mut LogIndex) -> Result<()> {
    match refresh_index_inner(path, index) {
        Ok(()) => Ok(()),
        Err(error) => {
            *index = LogIndex::default();
            Err(error)
        }
    }
}

pub(crate) fn refresh_index_inner(path: &Path, index: &mut LogIndex) -> Result<()> {
    let meta = std::fs::metadata(path)?;
    let len = meta.len();
    let id = file_identity(&meta);
    let mtime = meta.modified().ok();
    if len < index.scanned
        || id != index.id
        || (len == index.len && mtime != index.mtime && index.len != 0)
    {
        *index = LogIndex {
            id,
            ..LogIndex::default()
        };
    }
    if len > index.scanned {
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(index.scanned))?;
        let mut reader = BufReader::new(file);
        let mut buf = Vec::new();
        let mut pos = index.scanned;
        loop {
            buf.clear();
            let read = reader.read_until(b'\n', &mut buf)?;
            if read == 0 {
                break;
            }
            if !buf.ends_with(b"\n") {
                break;
            }
            let end = pos + read as u64;
            index.line_no += 1;
            if !buf.iter().all(u8::is_ascii_whitespace) {
                let skimp: Skim =
                    serde_json::from_slice(&buf).map_err(|e| Lines::malformed(index.line_no, e))?;
                let line = LineMeta {
                    line: index.line_no,
                    seq: skimp.seq,
                    role: skimp.role,
                    covers: skimp.covers,
                    topic: skimp.topic.map(|t| t.into_owned()),
                    task: skimp.task.map(|t| t.into_owned()),
                    offset: pos,
                    end,
                    decoded: None,
                };
                if line.role == Role::Launch {
                    index.start = line.end;
                }
                index.lines.push(line);
            }
            pos = end;
        }
        index.scanned = pos;
    }
    index.len = len;
    index.id = id;
    index.mtime = mtime;
    Ok(())
}

/// Run `f` against the cached index for `path`, advancing it to the file end.
/// Drop the in-memory index cached for `path`, so the next indexed read
/// loads the saved one from disk again. A test uses this to stand in for a
/// fresh process; a tool can use it after rewriting a log behind the store.
pub fn forget_index(path: &Path) {
    let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    log_indexes()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key);
}

pub(crate) fn with_index<T>(path: &Path, f: impl FnOnce(&LogIndex) -> Result<T>) -> Result<T> {
    let mut registry = log_indexes().lock().unwrap_or_else(|e| e.into_inner());
    let index = ensure_index(&mut registry, path)?;
    f(index)
}

/// The cached index for `path`, loaded from disk when this process has not
/// held one yet, advanced to the file end, and saved when enough new bytes
/// have been covered.
pub(crate) fn ensure_index<'a>(
    registry: &'a mut HashMap<PathBuf, LogIndex>,
    path: &Path,
) -> Result<&'a mut LogIndex> {
    let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let index = registry.entry(key).or_default();
    if index.scanned == 0 && index.lines.is_empty() {
        if let Ok(meta) = std::fs::metadata(path) {
            if let Some(loaded) = load_index(path, &meta) {
                *index = loaded;
            }
        }
    }
    refresh_index(path, index)?;
    // The in-memory index is only built for logs large enough to be worth it;
    // they are the ones that also keep an index file beside them, so the next
    // process seeks straight to the records it wants instead of walking the
    // file from the start.
    if index.len >= INDEX_MIN_BYTES
        && index.scanned > 0
        && (index.persisted == 0
            || index.scanned.saturating_sub(index.persisted) >= INDEX_SAVE_EVERY)
    {
        if save_index(path, index).is_ok() {
            index.persisted = index.scanned;
        }
    }
    Ok(index)
}

/// Remember records a view just decoded, within the per-log bound. The index
/// may have been reset or replaced while the file was read, so each entry is
/// kept only when the same record still sits at the same place.
pub(crate) fn cache_decoded(path: &Path, fresh: &[(usize, u64, u64, Arc<Entry>)]) {
    let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut registry = log_indexes().lock().unwrap_or_else(|e| e.into_inner());
    let Some(index) = registry.get_mut(&key) else {
        return;
    };
    for (at, offset, seq, entry) in fresh {
        let weight = entry.content.len() + entry.calls.as_deref().map_or(0, str::len) + 64;
        if weight > VIEW_CACHE_BYTES / 2 {
            continue;
        }
        let current = index.lines.get(*at);
        if current
            .is_none_or(|meta| meta.offset != *offset || meta.seq != *seq || meta.decoded.is_some())
        {
            continue;
        }
        if index.cached_bytes.saturating_add(weight) > VIEW_CACHE_BYTES {
            for line in &mut index.lines {
                line.decoded = None;
            }
            index.cached_bytes = 0;
        }
        if let Some(meta) = index.lines.get_mut(*at) {
            meta.decoded = Some(entry.clone());
        }
        index.cached_bytes += weight;
    }
}
