//! store --- the append-only log, one writer, resumable.
//!
//! A log has one writer. Entries are appended as JSON lines and read
//! back in order; nothing is rewritten in place, so a kill and reopen finds the
//! history exactly where it stopped.

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use thiserror::Error;

use crate::entry::{Coverage, Entry, Role};

#[cfg(not(windows))]
unsafe extern "C" {
    /// Ask the kernel whether a process exists, without sending a signal.
    fn kill(pid: i32, sig: i32) -> i32;
}

#[cfg(not(windows))]
fn libc_kill(pid: i32, sig: i32) -> i32 {
    unsafe { kill(pid, sig) }
}

/// Who spoke, and where it belongs, and nothing else. Deserializing this
/// scans a line without allocating for its content, which is how a reader
/// skips a record it does not want and how an open counts records it will
/// never hold.
#[derive(serde::Deserialize)]
struct Spoken {
    role: Role,
}

/// The same scan, with what a view needs to decide about a line: the range a
/// summary covers, and who the record was spoken for.
#[derive(serde::Deserialize)]
struct Skim<'a> {
    seq: u64,
    role: Role,
    #[serde(default)]
    covers: Option<Coverage>,
    #[serde(default, borrow)]
    topic: Option<std::borrow::Cow<'a, str>>,
    #[serde(default, borrow)]
    task: Option<std::borrow::Cow<'a, str>>,
}

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("malformed log line {line}: {message}")]
    Malformed { line: usize, message: String },
    #[error("nothing to resume in {path}: no launch has been recorded there")]
    Nothing { path: PathBuf },
    #[error(
        "one window per directory: {path} is in use by another PEARL. Close it, or remove {lock} if it is really gone"
    )]
    Busy { path: PathBuf, lock: PathBuf },
}

/// What a claim says about the process that took it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holder {
    /// The process is there: the claim is live and the directory is taken.
    Runs,
    /// The process is gone: a window killed by its terminal, whose claim the
    /// next window may clear.
    Gone,
    /// Nothing here can say. The claim stands, because a guess that it does
    /// not is the guess that costs a running window its log.
    Unknown,
}

/// The claim one process holds on a log.
///
/// A log with one writer is what lets a launch hand the queue back on the next
/// start: two processes restoring the same list would run the same tasks twice
/// and charge for both. The claim is a file beside the log, created exclusively
/// and removed when the last handle closes. A process that dies without
/// cleaning up leaves it behind, so the words name the file to remove.
#[derive(Debug)]
struct Lease {
    path: PathBuf,
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Lease {
    fn take(lock: PathBuf, log: &Path) -> Result<Arc<Self>> {
        Self::take_once(lock, log, 0)
    }

    /// What the process named by a claim is doing.
    ///
    /// `kill -0` answers for a zombie too, and a window closed by its terminal
    /// manager is exactly the case this is for, so the process's state is read:
    /// a dead one is a `Z`, and one that no longer exists prints nothing.
    ///
    /// The three answers are not two. A probe that fails says nothing about
    /// the process -- a machine may have no `ps`, and a confinement may
    /// refuse to run one -- and reading that failure as "gone" cleared the
    /// claim of a window that was running, which is this file's one promise
    /// gone quietly. So an unreadable claim and an unanswerable probe are
    /// their own answer, and the claim stands.
    fn holder(pid: &str) -> Holder {
        if pid.is_empty() || !pid.bytes().all(|byte| byte.is_ascii_digit()) {
            return Holder::Unknown;
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::{
                CloseHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, GetLastError,
            };
            use windows_sys::Win32::System::Threading::{
                GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            };

            // `STILL_ACTIVE` is a macro in the Windows headers, not an export
            // `windows-sys` carries.
            const STILL_ACTIVE: u32 = 259;

            let Ok(pid) = pid.parse::<u32>() else {
                return Holder::Unknown;
            };
            // SAFETY: OpenProcess returns null or a handle this scope owns.
            let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if handle.is_null() {
                // SAFETY: reads the error OpenProcess just set on this thread.
                return match unsafe { GetLastError() } {
                    ERROR_INVALID_PARAMETER => Holder::Gone,
                    ERROR_ACCESS_DENIED => Holder::Runs,
                    _ => Holder::Unknown,
                };
            }
            let mut code = 0u32;
            // SAFETY: the handle is valid and `code` is a live local.
            let read = unsafe { GetExitCodeProcess(handle, &mut code) };
            // SAFETY: we own the handle and use it no further.
            unsafe { CloseHandle(handle) };
            if read == 0 {
                return Holder::Unknown;
            }
            if code == STILL_ACTIVE {
                Holder::Runs
            } else {
                Holder::Gone
            }
        }
        #[cfg(not(windows))]
        {
            let alive = libc_kill(pid.parse::<i32>().unwrap_or(-1), 0) == 0;
            if !alive {
                let err = std::io::Error::last_os_error();
                return if err.raw_os_error() == Some(3) {
                    Holder::Gone
                } else {
                    Holder::Unknown
                };
            }
            let seen = std::process::Command::new("ps")
                .args(["-o", "stat=", "-p", pid])
                .stderr(std::process::Stdio::null())
                .output();
            let out = match seen {
                Ok(out) => out,
                Err(_) => return Holder::Unknown,
            };
            let stat = String::from_utf8_lossy(&out.stdout);
            let stat = stat.trim();
            if stat.is_empty() {
                return if out.status.code() == Some(1) {
                    Holder::Gone
                } else {
                    Holder::Unknown
                };
            }
            if stat.starts_with('Z') {
                Holder::Gone
            } else {
                Holder::Runs
            }
        }
    }

    fn take_once(lock: PathBuf, log: &Path, tries: usize) -> Result<Arc<Self>> {
        match OpenOptions::new().write(true).create_new(true).open(&lock) {
            Ok(mut file) => {
                let _ = writeln!(file, "{}", std::process::id());
                Ok(Arc::new(Self { path: lock }))
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && tries == 0 => {
                let holder = std::fs::read_to_string(&lock).unwrap_or_default();
                if Self::holder(holder.trim()) == Holder::Gone {
                    let _ = std::fs::remove_file(&lock);
                    Self::take_once(lock, log, 1)
                } else {
                    Err(StoreError::Busy {
                        path: log.to_path_buf(),
                        lock,
                    })
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(StoreError::Busy {
                path: log.to_path_buf(),
                lock,
            }),
            Err(e) => Err(e.into()),
        }
    }
}

/// One buffered pass over a log's non-blank lines, reusing one buffer and
/// remembering the line number and byte offset. Every reader here walks the
/// same way; keeping it in one place means malformed lines are reported the
/// same way by all of them.
struct Lines {
    reader: BufReader<File>,
    buf: Vec<u8>,
    n: usize,
    at: u64,
}

impl Lines {
    fn open(path: &Path) -> Result<Self> {
        Ok(Self {
            reader: BufReader::new(File::open(path)?),
            buf: Vec::new(),
            n: 0,
            at: 0,
        })
    }

    /// Open a reader at a byte offset reached by an earlier read. Line numbers
    /// count from that offset, which is enough to name a malformed tail line.
    fn open_at(path: &Path, at: u64) -> Result<Self> {
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(at))?;
        Ok(Self {
            reader: BufReader::new(file),
            buf: Vec::new(),
            n: 0,
            at,
        })
    }

    /// The next non-blank line, with its 1-based line number.
    fn next(&mut self) -> Result<Option<(usize, u64, &[u8])>> {
        loop {
            self.buf.clear();
            let read = self.reader.read_until(b'\n', &mut self.buf)?;
            if read == 0 {
                return Ok(None);
            }
            self.n += 1;
            self.at += read as u64;
            if self.buf.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            return Ok(Some((self.n, self.at, &self.buf)));
        }
    }

    fn malformed(n: usize, e: serde_json::Error) -> StoreError {
        StoreError::Malformed {
            line: n,
            message: e.to_string(),
        }
    }
}

/// Walk a log's non-blank lines with their 1-based numbers. Lines that fit in
/// the read buffer are handed over without a copy; only a line crossing a
/// chunk edge (a long list snapshot) is carried across.
fn for_each_line(path: &Path, mut f: impl FnMut(usize, &[u8]) -> Result<()>) -> Result<()> {
    let mut reader = BufReader::with_capacity(1 << 20, File::open(path)?);
    let mut carry = Vec::new();
    let mut n = 0usize;
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            if !carry.is_empty() {
                n += 1;
                if !carry.iter().all(u8::is_ascii_whitespace) {
                    f(n, &carry)?;
                }
            }
            return Ok(());
        }
        let mut start = 0usize;
        while let Some(i) = memchr::memchr(b'\n', &buf[start..]) {
            let end = start + i + 1;
            let line = if carry.is_empty() {
                &buf[start..end]
            } else {
                carry.extend_from_slice(&buf[start..end]);
                &carry[..]
            };
            n += 1;
            if !line.iter().all(u8::is_ascii_whitespace) {
                f(n, line)?;
            }
            carry.clear();
            start = end;
        }
        if start < buf.len() {
            carry.extend_from_slice(&buf[start..]);
        }
        let used = buf.len();
        reader.consume(used);
    }
}

/// The role in the opening `{"seq":N,"role":"..."` fields, without parsing the
/// (often huge) content that follows. `None` means the line is not laid out
/// that way and the caller must parse the whole line.
fn head_role(line: &[u8], want: &[u8]) -> Option<bool> {
    let head = &line[..line.len().min(96)];
    let rest = head.strip_prefix(b"{\"seq\":")?;
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let rest = rest[digits..].strip_prefix(b",\"role\":\"")?;
    let end = rest.iter().position(|b| *b == b'"')?;
    if !matches!(rest.get(end + 1), Some(b',' | b'}')) {
        return None;
    }
    Some(&rest[..end] == want)
}

/// Logs at least this large are indexed once and advanced incrementally; a
/// shorter log is read straight through, because its bytes are cheaper than
/// keeping an index for it.
const INDEX_MIN_BYTES: u64 = 8 * 1024 * 1024;

/// How much decoded record text one log's in-memory index may hold. A request
/// reads the same line repeatedly as its rows run; keeping the decoded records
/// stops every read from decompressing and parsing the same JSON again. The
/// bound keeps a long night from turning the saving into a resident cost.
const VIEW_CACHE_BYTES: usize = 8 * 1024 * 1024;

/// Where one record sits in the log and who spoke it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct LineMeta {
    line: usize,
    seq: u64,
    role: Role,
    covers: Option<Coverage>,
    topic: Option<String>,
    task: Option<String>,
    offset: u64,
    end: u64,
    /// The record decoded once a view has needed it. An index belongs to one
    /// file state, so appends leave this valid and a reset drops it with the
    /// rest of the index. Never written beside the log.
    #[serde(skip)]
    decoded: Option<Arc<Entry>>,
}

/// What a selected record needs to be materialized. Keeping this separate from
/// `LineMeta` means a view does not clone the owner and topic strings of every
/// line it filters.
struct ReadSite {
    at: usize,
    line: usize,
    seq: u64,
    role: Role,
    offset: u64,
    end: u64,
    decoded: Option<Arc<Entry>>,
    /// Kept only through an explicit allowed set, from another line's talk.
    /// This line's fold coverage must not stand in for it.
    cross_line: bool,
}

/// What one pass over a log leaves behind: every record's place and who spoke
/// it, plus the launch mark a view starts after. A view read on a
/// multi-gigabyte log used to parse every line from the beginning on every
/// call; now each appended byte is read once and a read seeks straight to the
/// few lines the conversation holds.
#[derive(Debug, Default)]
struct LogIndex {
    /// Bytes already covered by the on-disk index, so a fresh read only
    /// re-walks the tail since the last save.
    persisted: u64,
    len: u64,
    id: (u64, u64),
    mtime: Option<SystemTime>,
    /// Every byte before this was parsed as a whole line.
    scanned: u64,
    /// Lines read so far, blank ones included, for error reports.
    line_no: usize,
    /// Byte just past the most recent launch mark; the view starts after it.
    start: u64,
    lines: Vec<LineMeta>,
    /// Decoded bytes held in `lines`. Bounded so a long night cannot grow the
    /// process without limit.
    cached_bytes: usize,
}

/// Where one selected record sits in the log. Reads that only need bytes keep
/// this instead of cloning a whole `LineMeta`, whose `topic` and `task` are
/// owned strings.
#[derive(Clone, Copy)]
struct LinePlace {
    line: usize,
    offset: u64,
    end: u64,
}

impl LinePlace {
    fn of(meta: &LineMeta) -> Self {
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
struct DiskIndex {
    v: u32,
    dev: u64,
    ino: u64,
    len: u64,
    mtime: Option<(u64, u32)>,
    scanned: u64,
    line_no: usize,
    start: u64,
    lines: Vec<LineMeta>,
}

/// The same index written back without cloning every record's owner strings.
#[derive(serde::Serialize)]
struct DiskIndexOut<'a> {
    v: u32,
    dev: u64,
    ino: u64,
    len: u64,
    mtime: Option<(u64, u32)>,
    scanned: u64,
    line_no: usize,
    start: u64,
    lines: &'a [LineMeta],
}

const DISK_INDEX_VERSION: u32 = 1;
/// How many new bytes may go unindexed on disk before the index is saved
/// again. The tail past the saved index is re-walked on the next open.
const INDEX_SAVE_EVERY: u64 = 256 * 1024;

fn index_path(log: &Path) -> PathBuf {
    let name = log
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "pearl-log.jsonl".into());
    log.with_file_name(format!("{name}.idx"))
}

/// The wall clock in epoch milliseconds, stamped on every record the writer
/// appends. Zero when the clock is before the epoch, so a broken clock never
/// stops the log.
fn epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn mtime_parts(time: Option<SystemTime>) -> Option<(u64, u32)> {
    let since = time?.duration_since(UNIX_EPOCH).ok()?;
    Some((since.as_secs(), since.subsec_nanos()))
}

fn mtime_time(parts: Option<(u64, u32)>) -> Option<SystemTime> {
    let (secs, nanos) = parts?;
    Some(UNIX_EPOCH + Duration::new(secs, nanos))
}

/// Read the index saved beside `path`, keeping it only when it still
/// describes the file in front of us: same file, not shorter, and unchanged
/// if its length is the one the index was written at.
fn load_index(path: &Path, meta: &std::fs::Metadata) -> Option<LogIndex> {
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
fn save_index(path: &Path, index: &LogIndex) -> std::io::Result<()> {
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

static LOG_INDEXES: OnceLock<Mutex<HashMap<PathBuf, LogIndex>>> = OnceLock::new();

fn log_indexes() -> &'static Mutex<HashMap<PathBuf, LogIndex>> {
    LOG_INDEXES.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(unix)]
fn file_identity(meta: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

#[cfg(not(unix))]
fn file_identity(_: &std::fs::Metadata) -> (u64, u64) {
    (0, 0)
}

fn refresh_index(path: &Path, index: &mut LogIndex) -> Result<()> {
    match refresh_index_inner(path, index) {
        Ok(()) => Ok(()),
        Err(error) => {
            *index = LogIndex::default();
            Err(error)
        }
    }
}

fn refresh_index_inner(path: &Path, index: &mut LogIndex) -> Result<()> {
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

/// A workspace-change note the harness wrote as a user turn before `Note`
/// existed. It is not the human's word, so a fold takes it rather than
/// sparing it, just as a fold takes a `Note` today, and a request drops it
/// even when no fold covers it: an old multi-megabyte note must not ride the
/// wire again.
fn is_harness_elsewhere(content: &str) -> bool {
    content.starts_with("elsewhere in this workspace, other work changed ")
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

fn with_index<T>(path: &Path, f: impl FnOnce(&LogIndex) -> Result<T>) -> Result<T> {
    let mut registry = log_indexes().lock().unwrap_or_else(|e| e.into_inner());
    let index = ensure_index(&mut registry, path)?;
    f(index)
}

/// The cached index for `path`, loaded from disk when this process has not
/// held one yet, advanced to the file end, and saved when enough new bytes
/// have been covered.
fn ensure_index<'a>(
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

/// Read one record at a known byte range into `buf` and decode it.
fn read_place(file: &mut File, buf: &mut Vec<u8>, place: &LinePlace) -> Result<Entry> {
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

fn read_lines(path: &Path, places: &[LinePlace]) -> Result<Vec<Entry>> {
    read_places(path, places, |entry| entry)
}

/// Remember records a view just decoded, within the per-log bound. The index
/// may have been reset or replaced while the file was read, so each entry is
/// kept only when the same record still sits at the same place.
fn cache_decoded(path: &Path, fresh: &[(usize, u64, u64, Arc<Entry>)]) {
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

fn large_enough_to_index(path: &Path) -> Result<bool> {
    Ok(std::fs::metadata(path)?.len() >= INDEX_MIN_BYTES)
}

/// The bytes a serialized launch record carries. A launch is the only record
/// whose role sits in this exact place, and the whole line is small.
const LAUNCH_MARK: &[u8] = b"\"role\":\"launch\"";

/// The byte just past the newest launch record, or `None` when the log has
/// never been launched.
///
/// The run-scoped reads (restore and grounding) only look at the run the last
/// launch began, so they start here. Finding the mark reads a little of the
/// tail backwards instead of indexing the whole night and throwing the part
/// before the launch away.
fn last_launch_end(path: &Path) -> Result<Option<u64>> {
    const BLOCK: usize = 64 * 1024;
    let overlap = LAUNCH_MARK.len() - 1;
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    if len == 0 {
        return Ok(None);
    }
    let mut end = len;
    // The first bytes of the block already read, so a mark split across the
    // block edge is still seen whole when scanning backwards.
    let mut following: Vec<u8> = Vec::new();
    while end > 0 {
        let start = end.saturating_sub(BLOCK as u64);
        let mut region = vec![0u8; (end - start) as usize];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut region)?;
        let fresh = region.len();
        region.extend_from_slice(&following);
        // Only marks that begin in the freshly read block are new; marks in
        // `following` were examined in the previous round.
        let mut search = (fresh + overlap).min(region.len());
        while let Some(pos) = region[..search]
            .windows(LAUNCH_MARK.len())
            .rposition(|w| w == LAUNCH_MARK)
        {
            let at = start + pos as u64;
            let line_start = line_start_before(&mut file, at)?;
            let line = read_line_from(&mut file, line_start)?;
            if let Ok(skimp) = serde_json::from_slice::<Skim>(&line) {
                if skimp.role == Role::Launch {
                    return Ok(Some(line_start + line.len() as u64));
                }
            }
            // The mark was inside a record's own text; keep looking earlier.
            search = pos + overlap;
        }
        following = region[..overlap.min(region.len())].to_vec();
        end = start;
    }
    Ok(None)
}

fn line_start_before(file: &mut File, at: u64) -> Result<u64> {
    let mut pos = at;
    let mut buf = [0u8; 4096];
    while pos > 0 {
        let n = pos.min(buf.len() as u64) as usize;
        file.seek(SeekFrom::Start(pos - n as u64))?;
        file.read_exact(&mut buf[..n])?;
        if let Some(i) = buf[..n].iter().rposition(|b| *b == b'\n') {
            return Ok(pos - n as u64 + i as u64 + 1);
        }
        pos -= n as u64;
    }
    Ok(0)
}

fn read_line_from(file: &mut File, at: u64) -> Result<Vec<u8>> {
    file.seek(SeekFrom::Start(at))?;
    let mut line = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if let Some(i) = buf[..n].iter().position(|b| *b == b'\n') {
            line.extend_from_slice(&buf[..=i]);
            break;
        }
        line.extend_from_slice(&buf[..n]);
    }
    Ok(line)
}

type Result<T> = std::result::Result<T, StoreError>;

/// The open writer and the next sequence number, shared by every clone. One
/// lock covers both so a record's number and its place in the file cannot
/// disagree, and the file is opened once rather than on every append.
#[derive(Debug)]
struct Journal {
    next_seq: u64,
    file: File,
}

/// An append-only JSONL log at a path.
#[derive(Debug, Clone)]
pub struct Store {
    path: PathBuf,
    /// Shared by every clone: the runner and the queue's watcher both append,
    /// and two counters started from the same total would write the same
    /// sequence twice.
    journal: Arc<Mutex<Journal>>,
    /// The topic the next entry belongs to. Set by the runner before it asks a
    /// task for words, so no append call has to carry it: every entry written
    /// while this is set is stamped with it.
    topic: Option<String>,
    /// The task the next entry is spoken for. Stamped like the topic, and read
    /// by the view: an entry belongs to a task, and the task's place on the
    /// list decides which conversation reads it.
    task: Option<String>,
    /// Held by every clone and released when the last one goes: the log's one
    /// writer, and the reason a default launch may restore the last list.
    _lease: Arc<Lease>,
}

impl Store {
    /// Open (or create) the log at `path`, counting existing records so the
    /// next append continues the sequence rather than restarting it. A line an
    /// interrupted append left half written is put right first (ADR 46).
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        Self::repair_tail(&path)?;
        let next_seq = if path.exists() {
            Self::last_seq(&path)?
        } else {
            0
        };
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let lock = path.with_extension("lock");
        let lease = Lease::take(lock, &path)?;
        Ok(Self {
            path,
            journal: Arc::new(Mutex::new(Journal { next_seq, file })),
            topic: None,
            task: None,
            _lease: lease,
        })
    }

    /// Put right the last line an interrupted append left (ADR 46).
    ///
    /// A record ends with a newline, so a file that does not is holding either
    /// half a record or a whole one whose newline never landed. The first was
    /// never a record and is dropped; the second is kept by writing the
    /// newline it lost. A tail that is neither is not guessed at -- the read
    /// reports it, because inventing a split is how records are lost quietly.
    fn repair_tail(path: &Path) -> Result<()> {
        if !path.exists() {
            return Ok(());
        }
        let mut file = OpenOptions::new().read(true).write(true).open(path)?;
        let len = file.metadata()?.len();
        if len == 0 {
            return Ok(());
        }
        let start = Self::last_newline(&mut file, len)?;
        file.seek(SeekFrom::Start(start))?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail)?;
        if tail.is_empty() {
            return Ok(());
        }
        match serde_json::from_slice::<Entry>(&tail) {
            Ok(_) => {
                file.seek(SeekFrom::End(0))?;
                file.write_all(b"\n")?;
            }
            Err(e) if e.classify() == serde_json::error::Category::Eof => {
                file.set_len(start)?;
            }
            Err(_) => {}
        }
        Ok(())
    }

    /// The offset just past the last newline of `len` bytes, or zero if the
    /// file has none.
    fn last_newline(file: &mut File, len: u64) -> Result<u64> {
        let mut end = len;
        let mut buf = vec![0u8; 64 * 1024];
        while end > 0 {
            let start = end.saturating_sub(buf.len() as u64);
            let n = (end - start) as usize;
            file.seek(SeekFrom::Start(start))?;
            file.read_exact(&mut buf[..n])?;
            if let Some(i) = buf[..n].iter().rposition(|&b| b == b'\n') {
                return Ok(start + i as u64 + 1);
            }
            end = start;
        }
        Ok(0)
    }

    /// Append one entry, returning the sequence number it was written at.
    pub fn append(&mut self, role: crate::entry::Role, content: impl Into<String>) -> Result<u64> {
        self.write(Entry::new(0, role, content))
    }

    /// Append the queue as it stands, for a resume to restore (ADR 29).
    pub fn append_queue(&mut self, snapshot: impl Into<String>) -> Result<u64> {
        self.write(Entry::new(0, crate::entry::Role::Queue, snapshot))
    }

    /// Rewrite the log without legacy list snapshots and with large text
    /// packed, atomically replacing the file. Returns bytes before and after.
    pub fn compact(&mut self) -> Result<(u64, u64)> {
        let before = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        let entries: Vec<Entry> = self
            .read()?
            .into_iter()
            .filter(|e| e.role != Role::Queue)
            .collect();
        let tmp = self.path.with_extension("jsonl.compact");
        {
            let mut out = std::io::BufWriter::new(File::create(&tmp)?);
            for entry in &entries {
                serde_json::to_writer(&mut out, entry).map_err(|e| StoreError::Malformed {
                    line: 0,
                    message: e.to_string(),
                })?;
                out.write_all(b"\n")?;
            }
            out.flush()?;
        }
        std::fs::rename(&tmp, &self.path)?;
        let after = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        let mut journal = self
            .journal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        journal.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        journal.next_seq = entries.iter().map(|e| e.seq + 1).max().unwrap_or(0);
        drop(journal);
        forget_index(&self.path);
        Ok((before, after))
    }

    /// The newest sequence number written, so a page can name the range it
    /// stands in for. Zero when nothing has been written yet.
    pub fn watermark(&self) -> u64 {
        let journal = self
            .journal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        journal.next_seq.saturating_sub(1)
    }

    /// The newest queue snapshot of the conversation the last launch began.
    ///
    /// A snapshot belongs to the run that wrote it. Reading the newest one in
    /// the file would hand a fresh launch the list from before its own launch
    /// mark -- the one thing a fresh launch promises not to do.
    pub fn last_queue(&self) -> Result<Option<String>> {
        Ok(self
            .read_restore()?
            .into_iter()
            .rev()
            .find(|entry| entry.role == crate::entry::Role::Queue)
            .map(|entry| entry.content))
    }

    /// Append a message that carried pictures. A picture a human attaches to
    /// a row is evidence for the conversation, not just a mark on the screen:
    /// the reference goes into the log so the next request can carry the
    /// pixels and a fold still takes away only words.
    pub fn append_with_images(
        &mut self,
        role: crate::entry::Role,
        content: impl Into<String>,
        images: Vec<pearl_image::ImageRef>,
    ) -> Result<u64> {
        self.write(Entry::new(0, role, content).with_images(images))
    }

    /// Append an assistant message that asked for tools, with the calls it
    /// asked for, so a replay can answer them.
    pub fn append_asked(
        &mut self,
        calls: impl Into<String>,
        content: impl Into<String>,
    ) -> Result<u64> {
        self.write(Entry::asked(0, calls, content))
    }

    /// Append a tool message, saying which call it answers.
    pub fn append_answered(
        &mut self,
        call: impl Into<String>,
        content: impl Into<String>,
    ) -> Result<u64> {
        self.write(Entry::answered(0, call, content))
    }

    /// A tool answer that carried a picture. The log keeps the reference, so
    /// a replay can send the pixels again without a second copy of the file.
    pub fn append_answered_with_images(
        &mut self,
        call: impl Into<String>,
        content: impl Into<String>,
        images: Vec<pearl_image::ImageRef>,
    ) -> Result<u64> {
        self.write(Entry::answered(0, call, content).with_images(images))
    }

    /// Append the summary of a folded range, recording the range it covers so
    /// a resumed run can show the view without paying for it again.
    pub fn append_fold(
        &mut self,
        content: impl Into<String>,
        covers: crate::entry::Coverage,
    ) -> Result<u64> {
        self.write(Entry::fold(0, content, covers))
    }

    /// Append the mark that a conversation begins here.
    ///
    /// A launch writes one before its first request, so the view a model is
    /// shown starts at this run and not at the oldest thing the file holds.
    /// `--resume` is the one launch that writes none.
    ///
    /// `note` is what this launch was given and the log should remember: an
    /// empty string for a launch with nothing to say, which is what every
    /// log written before this parameter existed holds.
    pub fn append_launch(&mut self, note: impl Into<String>) -> Result<u64> {
        self.write(Entry::new(0, crate::entry::Role::Launch, note.into()))
    }

    /// Write one record and advance the sequence.
    /// Work from now on belongs to `topic`: the id of the topic, or `None`
    /// for the shared line.
    pub fn in_topic(&mut self, topic: Option<String>) {
        self.topic = topic;
    }

    /// Work from now on is spoken for `task`, the id of the row it is done for.
    pub fn in_task(&mut self, task: Option<String>) {
        self.task = task;
    }

    fn write(&mut self, mut entry: Entry) -> Result<u64> {
        if entry.topic.is_none()
            && !matches!(
                entry.role,
                crate::entry::Role::Queue | crate::entry::Role::Launch
            )
        {
            entry.topic = self.topic.clone();
            entry.task = self.task.clone();
        }
        let mut journal = self
            .journal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let seq = journal.next_seq;
        entry.seq = seq;
        if entry.at.is_none() {
            entry.at = Some(epoch_ms());
        }
        let mut line = serde_json::to_vec(&entry).map_err(|e| StoreError::Malformed {
            line: seq as usize,
            message: e.to_string(),
        })?;
        line.push(b'\n');
        journal.file.write_all(&line)?;
        journal.next_seq = seq + 1;
        Ok(seq)
    }

    /// The contents of every record with one role, in order. Streams the log
    /// and materializes only the matching lines, so a launch that wants the
    /// bills does not turn every tool result and list snapshot into an Entry.
    pub fn contents_of(&self, role: Role) -> Result<Vec<String>> {
        let mut out = Vec::new();
        self.for_each_content(role, &mut |content| out.push(content))?;
        Ok(out)
    }

    /// Hand each record with one role to `f` as it is read, without first
    /// collecting a vector of every matching line. A long night's bills are
    /// thousands of strings; the launch can parse and seed them as they pass
    /// instead of holding the whole ledger twice.
    pub fn for_each_content(&self, role: Role, f: &mut dyn FnMut(String)) -> Result<()> {
        if !self.path.exists() {
            return Ok(());
        }
        // One walk of the file, decoding only the record asked for. Building
        // the index to skip the other roles reads the night twice and holds
        // every record's owner in memory, which is more than the walk costs.
        // The writer puts `seq` and `role` first, so most lines can be ruled
        // out from their opening bytes without copying or parsing the rest.
        let quoted = serde_json::to_vec(&role).unwrap_or_default();
        let want = quoted
            .strip_prefix(b"\"")
            .and_then(|q| q.strip_suffix(b"\""))
            .filter(|q| !q.is_empty());
        for_each_line(&self.path, |n, line| {
            let malformed = |e| Lines::malformed(n, e);
            match want.and_then(|want| head_role(line, want)) {
                Some(true) => {}
                Some(false) => return Ok(()),
                None => {
                    let skimp: Skim = serde_json::from_slice(line).map_err(malformed)?;
                    if skimp.role != role {
                        return Ok(());
                    }
                }
            }
            let entry: Entry = serde_json::from_slice(line).map_err(malformed)?;
            f(entry.content);
            Ok(())
        })
    }

    /// Read every record back in order.
    pub fn read(&self) -> Result<Vec<Entry>> {
        Self::read_some(&self.path, &[])
    }

    /// One record by its sequence number, or `None` when this log has no
    /// such entry. A fold line carries the number of the output it stands in
    /// for, and `read {"seq": N}` resolves it here; the lookup does not walk
    /// the tree and does not consult any scope (ADR 79).
    pub fn entry(&self, seq: u64) -> Result<Option<Entry>> {
        if !self.path.exists() {
            return Ok(None);
        }
        if !large_enough_to_index(&self.path)? {
            let mut lines = Lines::open(&self.path)?;
            while let Some((n, _, line)) = lines.next()? {
                let malformed = |e| Lines::malformed(n, e);
                let skimp: Skim = serde_json::from_slice(line).map_err(malformed)?;
                if skimp.seq == seq {
                    return serde_json::from_slice(line).map(Some).map_err(malformed);
                }
            }
            return Ok(None);
        }
        // Sequence numbers are dense and append-only, so the index is sorted by
        // them and a read by number can seek through it instead of walking the
        // whole night.
        let found = with_index(&self.path, |index| {
            let Ok(at) = index.lines.binary_search_by_key(&seq, |meta| meta.seq) else {
                return Ok(None);
            };
            let meta = &index.lines[at];
            Ok(Some((meta.decoded.clone(), LinePlace::of(meta))))
        })?;
        let Some((decoded, place)) = found else {
            return Ok(None);
        };
        if let Some(decoded) = decoded {
            return Ok(Some((*decoded).clone()));
        }
        Ok(read_lines(&self.path, &[place])?.into_iter().next())
    }

    /// Read a log without opening a window on it: no claim on the directory,
    /// nothing created. A child's work is in its own log, and reading its
    /// report is not a second window on that child's conversation.
    pub fn peek(path: impl AsRef<Path>) -> Result<Vec<Entry>> {
        Self::read_some(path.as_ref(), &[])
    }

    /// Read the log for a view: every record except the roles a view drops.
    /// A list snapshot is the surface's state and never a message (ADR 29), and
    /// a night of them is most of a long log. Skipping them here means their
    /// bytes are never turned into a String at all, so asking one question pays
    /// for the conversation rather than for the whole list. `read` still
    /// answers with everything: the surface restores from it, and the file is
    /// the record either way.
    pub fn read_for_view(&self) -> Result<Vec<Entry>> {
        Self::read_some(&self.path, crate::fold::NOT_MESSAGES)
    }

    /// How many records the log holds, without holding them.
    ///
    /// An open only needs the next sequence number. Reading every record to
    /// count them made opening a night's log cost the whole log, and a torn
    /// last line is still refused here: the line is parsed, just not kept.
    /// The next sequence number: one past the last record's.
    ///
    /// A sequence is dense and append-only, so the count and the next number
    /// are the same thing, and finding it needs the last record and nothing
    /// else. Reading the whole file to learn that was the one cost a launch
    /// paid in proportion to its own history: every process start and every
    /// child handed a copy paid for a parse of every line ever written, to
    /// look at one number.
    ///
    /// What is given up: a torn line in the middle of the log is no longer
    /// refused at open. It is refused by the first read, which is the next
    /// thing every caller does and the same `Malformed` with the same line
    /// number -- the read that builds a request parses every line anyway, so
    /// nothing is hidden, it is only found one call later. The *tail* is still
    /// checked here, because it is the line this launch is about to append
    /// after and `repair_tail` has just been through it.
    fn last_seq(path: &Path) -> Result<u64> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        if len == 0 {
            return Ok(0);
        }
        let mut want = 4096u64;
        loop {
            let take = want.min(len);
            file.seek(std::io::SeekFrom::Start(len - take))?;
            let mut buf = Vec::with_capacity(take as usize);
            file.read_to_end(&mut buf)?;
            let mut lines: Vec<&[u8]> = buf.split(|b| *b == b'\n').collect();
            lines.retain(|l| !l.iter().all(u8::is_ascii_whitespace));
            if let Some(last) = lines.last() {
                let last = *last;
                if let Ok(skim) = serde_json::from_slice::<Skim>(last) {
                    return Ok(skim.seq + 1);
                }
            }
            if take == len {
                return Err(StoreError::Malformed {
                    line: 0,
                    message: "the last record cannot be read".into(),
                });
            }
            want = (want * 4).min(len);
        }
    }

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

    /// The same read, limited to the rows a request may carry.
    pub fn read_view_scoped(
        &self,
        topic: Option<&str>,
        owners: &std::collections::HashMap<String, String>,
        allowed: Option<&std::collections::HashSet<String>>,
    ) -> Result<Vec<Entry>> {
        Self::read_view_at_scoped(&self.path, topic, owners, allowed)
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
            // A workspace-change note the old harness wrote as a user turn is
            // never the human's word, covered or not: a fold must not spare it
            // and a fresh request must not send a multi-megabyte stale note.
            if meta.role == Role::User && is_harness_elsewhere(&entry.content) {
                continue;
            }
            let covered = !meta.cross_line && gone.holds(entry.seq);
            if covered && meta.role == Role::User {
                said.push(entry);
            } else {
                out.push(entry);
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
            // Same rule as the indexed read: an old harness workspace note
            // stored as a user turn is dropped whether or not a fold covers it.
            if entry.role == Role::User && is_harness_elsewhere(&entry.content) {
                continue;
            }
            let cross_line = crate::fold::cross_line(
                entry.task.as_deref(),
                entry.topic.as_deref(),
                topic,
                owners,
            );
            let covered = !cross_line && gone.holds(entry.seq);
            if covered && !matches!(entry.role, Role::User | Role::System) {
                continue;
            }
            if covered && entry.role == Role::User {
                said.push(entry);
            } else {
                out.push(entry);
            }
        }
        if let Some((page, _)) = extra {
            out.push(page);
        }
        out.sort_by_key(Entry::accounts_from);
        said.sort_by_key(Entry::accounts_from);
        Ok((out, said))
    }

    /// The records a window needs to come back: the run the last launch
    /// began, each row's answers, thinking and bills, and the newest list.
    ///
    /// A restore is a reading of the list, not a reading of the night that
    /// produced it. Materializing the log to find these cost a 24 MiB read for
    /// a 23 MiB night, and the night is tool results the list does not show.
    /// So the file is walked once, from the start, and the run begins again at
    /// every launch mark; tool results are dropped as they go past, and of the
    /// list snapshots only the newest is kept, since only the newest is what a
    /// resume restores (ADR 29).
    pub fn read_restore(&self) -> Result<Vec<Entry>> {
        Self::read_restore_at(&self.path)
    }

    /// The same reading, from a log this store does not own: a child's report
    /// is read where the child wrote it.
    pub fn read_restore_at(path: &Path) -> Result<Vec<Entry>> {
        Self::read_restore_where_at(path, |role, _| !matches!(role, Role::Tool | Role::Queue))
    }

    /// What restoring the list needs from the conversation: the newest queue
    /// snapshot, and each row's answer, thinking and bills. The human's
    /// notes, the harness's workspace-change messages and every other record
    /// are skipped, so a night whose notes run to megabytes does not
    /// materialize them just to put back a list.
    pub fn read_restore_reports(&self) -> Result<Vec<Entry>> {
        Self::read_restore_reports_at(&self.path)
    }

    /// The same reading, from a log this store does not own.
    pub fn read_restore_reports_at(path: &Path) -> Result<Vec<Entry>> {
        Self::read_restore_where_at(path, |role, task| {
            task.is_some() && matches!(role, Role::Assistant | Role::Reasoning | Role::Bill)
        })
    }

    /// Stream what restoring the list needs, one record at a time: each row's
    /// answer, thinking and bills, plus the newest list snapshot at the end.
    ///
    /// A restore hands these records straight to the queue instead of first
    /// building a vector of every answer in the run. On a long night that
    /// vector was a second copy of all the thinking and answers held at the
    /// same time as the restored list, which is the difference between a
    /// reopen that fits in memory and one that does not.
    pub fn for_each_restore_report(&self, f: &mut dyn FnMut(Entry)) -> Result<()> {
        Self::for_each_restore_report_at(&self.path, f)
    }

    /// The same streaming restore, from a log this store does not own.
    pub fn for_each_restore_report_at(path: &Path, f: &mut dyn FnMut(Entry)) -> Result<()> {
        Self::for_each_restore_where_at(
            path,
            |role, task| {
                task.is_some() && matches!(role, Role::Assistant | Role::Reasoning | Role::Bill)
            },
            f,
        )
    }

    fn read_restore_where_at(
        path: &Path,
        keep: impl Fn(Role, Option<&str>) -> bool,
    ) -> Result<Vec<Entry>> {
        let mut out = Vec::new();
        Self::for_each_restore_where_at(path, keep, &mut |entry| out.push(entry))?;
        Ok(out)
    }

    fn for_each_restore_where_at(
        path: &Path,
        keep: impl Fn(Role, Option<&str>) -> bool,
        f: &mut dyn FnMut(Entry),
    ) -> Result<()> {
        if !path.exists() {
            return Ok(());
        }
        // A restore reads only the run the newest launch began. A large log
        // starts at that mark, so the earlier night is never walked or
        // indexed; a small log is walked from the start and resets at each
        // launch as before.
        let from = if large_enough_to_index(path)? {
            last_launch_end(path)?.unwrap_or(0)
        } else {
            0
        };
        let mut lines = Lines::open_at(path, from)?;
        let mut places: Vec<LinePlace> = Vec::new();
        let mut latest: Option<LinePlace> = None;
        while let Some((n, end, line)) = lines.next()? {
            let malformed = |e| Lines::malformed(n, e);
            let skimp: Skim = serde_json::from_slice(line).map_err(malformed)?;
            if skimp.role == Role::Launch {
                places.clear();
                latest = None;
                continue;
            }
            let offset = end - line.len() as u64;
            if skimp.role == Role::Queue {
                latest = Some(LinePlace {
                    line: n,
                    offset,
                    end,
                });
            } else if keep(skimp.role, skimp.task.as_deref()) {
                places.push(LinePlace {
                    line: n,
                    offset,
                    end,
                });
            }
        }
        let mut file = File::open(path)?;
        let mut buf = Vec::new();
        for place in places.into_iter().chain(latest) {
            f(read_place(&mut file, &mut buf, &place)?);
        }
        Ok(())
    }

    /// Whether the run the last launch began already said something that
    /// starts with `prefix`.
    ///
    /// The ground is written once per conversation, and asking whether it was
    /// written used to mean reading every message of the run. Only the record
    /// that could answer is materialized here, which is one line in the whole
    /// file.
    pub fn said(&self, role: Role, prefix: &str) -> Result<bool> {
        if !self.path.exists() {
            return Ok(false);
        }
        let large = large_enough_to_index(&self.path)?;
        // The ground is asked about the run the newest launch began. A large
        // log starts there; a small log resets at every launch while walking.
        let from = if large {
            last_launch_end(&self.path)?.unwrap_or(0)
        } else {
            0
        };
        let mut lines = Lines::open_at(&self.path, from)?;
        let mut said = false;
        while let Some((n, _, line)) = lines.next()? {
            let malformed = |e| Lines::malformed(n, e);
            let skimp: Skim = serde_json::from_slice(line).map_err(malformed)?;
            if skimp.role == Role::Launch {
                said = false;
                continue;
            }
            if skimp.role != role {
                continue;
            }
            let entry: Entry = serde_json::from_slice(line).map_err(malformed)?;
            if entry.content.starts_with(prefix) {
                if large {
                    // There is no later launch in a log read from its newest
                    // one, so the first match is the answer.
                    return Ok(true);
                }
                said = true;
            }
        }
        Ok(said)
    }

    /// The newest record in the log, read from the end.
    ///
    /// One line is wanted and the file is a night long. Reading forwards meant
    /// holding the night to print one answer.
    pub fn newest(&self) -> Result<Option<Entry>> {
        if !self.path.exists() {
            return Ok(None);
        }
        let mut file = File::open(&self.path)?;
        let last = file.metadata()?.len();
        let mut end = last;
        let mut tail: Vec<u8> = Vec::new();
        while end > 0 {
            let start = end.saturating_sub(64 * 1024);
            let mut chunk = vec![0u8; (end - start) as usize];
            file.seek(std::io::SeekFrom::Start(start))?;
            file.read_exact(&mut chunk)?;
            tail.splice(0..0, chunk);
            end = start;
            let mut at = tail.len();
            while at > 0 && tail[at - 1].is_ascii_whitespace() {
                at -= 1;
            }
            let Some(nl) = tail[..at].iter().rposition(|b| *b == b'\n') else {
                if start > 0 {
                    continue;
                }
                return serde_json::from_slice(&tail[..at]).map(Some).map_err(|e| {
                    StoreError::Malformed {
                        line: 1,
                        message: e.to_string(),
                    }
                });
            };
            if nl + 1 >= at && start > 0 {
                continue;
            }
            return serde_json::from_slice(&tail[nl + 1..at])
                .map(Some)
                .map_err(|e| StoreError::Malformed {
                    line: 1,
                    message: e.to_string(),
                });
        }
        Ok(None)
    }

    fn read_some(path: &Path, skip: &[Role]) -> Result<Vec<Entry>> {
        if !path.exists() {
            return Ok(vec![]);
        }
        let mut lines = Lines::open(path)?;
        let mut out = Vec::new();
        while let Some((n, _, line)) = lines.next()? {
            let malformed = |e| Lines::malformed(n, e);
            if !skip.is_empty() {
                let head: Spoken = serde_json::from_slice(line).map_err(malformed)?;
                if skip.contains(&head.role) {
                    continue;
                }
            }
            out.push(serde_json::from_slice(line).map_err(malformed)?);
        }
        Ok(out)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The queue journal kept beside this log.
    pub fn state_path(&self) -> PathBuf {
        crate::state::state_path(&self.path)
    }

    /// The directory holding this log; derived logs live beside it.
    pub fn dir(&self) -> PathBuf {
        self.path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// Files PEARL writes beside the log as a run's own state: the log, its
    /// lease, its index and the queue journal. None of them is workspace work.
    pub fn runtime_paths(&self) -> Vec<PathBuf> {
        vec![
            self.path.clone(),
            self.path.with_extension("lock"),
            index_path(&self.path),
            self.state_path(),
        ]
    }
}
