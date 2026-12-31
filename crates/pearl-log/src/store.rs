//! store --- the append-only log, one writer, resumable.
//!
//! A log has one writer. Entries are appended as JSON lines and read
//! back in order; nothing is rewritten in place, so a kill and reopen finds the
//! history exactly where it stopped.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use thiserror::Error;

use crate::entry::{Entry, Role};
use crate::index::{LinePlace, forget_index, index_path, large_enough_to_index, with_index};
use crate::lease::Lease;
use crate::reader::{
    Lines, Skim, Spoken, for_each_line, head_role, last_launch_end, last_line, line_start_before,
};
use crate::view::{read_lines, read_place};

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

pub(crate) type Result<T> = std::result::Result<T, StoreError>;

/// Put the file at `tmp` in `dest`'s place in one step, so a reader sees
/// either the old file or the new one. On Windows that is `MoveFileExW` with
/// `MOVEFILE_REPLACE_EXISTING`: `std::fs::rename` there can fail when the
/// destination is momentarily open and leaves no way to avoid a window in
/// which the destination does not exist. Unix keeps `std::fs::rename`.
pub(crate) fn replace_path(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        };
        let from: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
        let to: Vec<u16> = dest.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: both pointers name NUL-terminated UTF-16 buffers that live
        // for the call, and the flags are the documented replace form.
        let ok = unsafe {
            MoveFileExW(
                from.as_ptr(),
                to.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        let _ = std::fs::remove_file(tmp);
        return Err(error);
    }
    #[cfg(not(windows))]
    {
        std::fs::rename(tmp, dest)
    }
}

/// The open writer and the next sequence number, shared by every clone. One
/// lock covers both so a record's number and its place in the file cannot
/// disagree, and the file is opened once rather than on every append.
#[derive(Debug)]
pub(crate) struct Journal {
    pub(crate) next_seq: u64,
    pub(crate) file: File,
}

/// An append-only JSONL log at a path.
#[derive(Debug, Clone)]
pub struct Store {
    pub(crate) path: PathBuf,
    /// Shared by every clone: the runner and the queue's watcher both append,
    /// and two counters started from the same total would write the same
    /// sequence twice.
    pub(crate) journal: Arc<Mutex<Journal>>,
    /// The topic the next entry belongs to. Set by the runner before it asks a
    /// task for words, so no append call has to carry it: every entry written
    /// while this is set is stamped with it.
    pub(crate) topic: Option<String>,
    /// The task the next entry is spoken for. Stamped like the topic, and read
    /// by the view: an entry belongs to a task, and the task's place on the
    /// list decides which conversation reads it.
    pub(crate) task: Option<String>,
    /// Which attempt of `task` the next entry belongs to. Stamped beside the
    /// task so a retry can tell its fresh rounds from the ones before it.
    pub(crate) attempt: u32,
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
            attempt: 0,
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
        let start = line_start_before(&mut file, len)?;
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
        replace_path(&tmp, &self.path)?;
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
    /// such entry. The lookup does not walk the tree and does not consult any
    /// scope (ADR 79).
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
        let Some((_, line)) = last_line(&mut file)? else {
            return Ok(0);
        };
        serde_json::from_slice::<Skim>(&line)
            .map(|skim| skim.seq + 1)
            .map_err(|_| StoreError::Malformed {
                line: 0,
                message: "the last record cannot be read".into(),
            })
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
        let Some((_, line)) = last_line(&mut file)? else {
            return Ok(None);
        };
        let end = line
            .iter()
            .rposition(|b| !b.is_ascii_whitespace())
            .map_or(0, |i| i + 1);
        serde_json::from_slice(&line[..end])
            .map(Some)
            .map_err(|e| StoreError::Malformed {
                line: 1,
                message: e.to_string(),
            })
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
