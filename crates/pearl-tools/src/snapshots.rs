//! snapshots --- before-snapshot bytes on disk, so the ledger holds ids, not
//! files.
//!
//! A command's two captures walk every work file, and a run performs hundreds
//! of them. Held in memory that is the workspace multiplied by the number of
//! commands: one 142 MB workspace and 761 ops measured 23.68 GB. The bytes are
//! almost all identical from one op to the next, so they are written once, by
//! content, and every op keeps only the ids of the paths it changed.
//!
//! Nothing about the promise changes: every op is still revertible, each op is
//! still independent, and the bytes that come back are the bytes that were
//! there. What changes is where they wait (ADR 13).
//!
//! The store lives in the system's temporary directory, beside nothing the
//! human owns, and is removed when the last holder goes. A blob that the
//! system cleaned away is an honest refusal, not a half-restored tree.

use std::fs;
use std::hash::{DefaultHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};

/// One file's bytes, named by what they are. Small enough to keep one per
/// captured path per op: the id and the length, and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSnapshot {
    id: u128,
    len: u64,
}

impl FileSnapshot {
    /// The id of these bytes, without writing them anywhere.
    pub fn of(bytes: &[u8]) -> Self {
        Self {
            id: fingerprint(bytes),
            len: bytes.len() as u64,
        }
    }

    /// The two numbers this snapshot is, so it can be written down and read
    /// back by something that keeps it for later.
    pub fn parts(&self) -> (u128, u64) {
        (self.id, self.len)
    }

    /// A snapshot from the two numbers it was written down as. Only the
    /// writer of those bytes can say they are still the same file, so this is
    /// for the record of a before-snapshot and not for checking one.
    pub fn from_parts(id: u128, len: u64) -> Self {
        Self { id, len }
    }

    /// Whether `bytes` are exactly what this snapshot names.
    pub fn matches(&self, bytes: &[u8]) -> bool {
        bytes.len() as u64 == self.len && fingerprint(bytes) == self.id
    }

    fn name(&self) -> String {
        format!("{:032x}", self.id)
    }
}

/// A 128-bit fingerprint from the standard library's hasher, run twice over
/// different inputs. No dependency for a number, and a collision would be
/// caught on read rather than restored as the wrong file.
fn fingerprint(bytes: &[u8]) -> u128 {
    let mut first = DefaultHasher::new();
    first.write(bytes);
    let mut second = DefaultHasher::new();
    second.write_u8(0xff);
    second.write(bytes);
    ((first.finish() as u128) << 64) | second.finish() as u128
}

static STORES: AtomicU64 = AtomicU64::new(0);

/// A directory of blobs, shared by every op that keeps one. Removed when the
/// last holder drops, so a finished run leaves nothing behind.
#[derive(Debug)]
pub struct SnapshotStore {
    dir: PathBuf,
}

impl SnapshotStore {
    /// A store of its own. The directory is created on the first write, so a
    /// run that never captures anything leaves no trace.
    pub fn open() -> io::Result<Self> {
        sweep_stale_once();
        let n = STORES.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("pearl-undo-{}-{n}", std::process::id()));
        Ok(Self { dir })
    }

    /// Whether these bytes are already held here, so a caller holding them in
    /// another store can share this one without writing them again.
    pub fn holds(&self, snapshot: FileSnapshot) -> bool {
        self.dir.join(snapshot.name()).is_file()
    }

    /// Keep these bytes, returning what names them. Bytes already held are not
    /// written again: a hundred ops over an unchanged tree cost one copy.
    pub fn put(&self, bytes: &[u8]) -> io::Result<FileSnapshot> {
        let snapshot = FileSnapshot::of(bytes);
        let path = self.dir.join(snapshot.name());
        if path.exists() {
            return Ok(snapshot);
        }
        fs::create_dir_all(&self.dir)?;
        // Written beside its name and moved into place, so a reader never sees
        // half a file and two ops writing the same bytes cannot collide.
        let temp = self.dir.join(format!("{}.part", snapshot.name()));
        fs::write(&temp, bytes)?;
        fs::rename(&temp, &path)?;
        Ok(snapshot)
    }

    /// The bytes this snapshot names. A snapshot whose blob is gone, or whose
    /// bytes are not the ones recorded, is an error the caller must report:
    /// taking an op back is all or nothing.
    pub fn get(&self, snapshot: FileSnapshot) -> io::Result<Vec<u8>> {
        let path = self.dir.join(snapshot.name());
        let bytes = fs::read(&path).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!(
                    "the before-snapshot for this op is no longer on disk ({}): {e}",
                    path.display()
                ),
            )
        })?;
        if !snapshot.matches(&bytes) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the before-snapshot on disk is not the bytes it was recorded as",
            ));
        }
        Ok(bytes)
    }
}

/// Remove stores left behind by processes that are gone. A killed process
/// does not run `Drop`, and its blobs can be gigabytes; the next process to
/// open a store sweeps them without touching a live process's store.
fn sweep_stale_once() {
    static SWEEP: Once = Once::new();
    SWEEP.call_once(|| {
        let _ = std::thread::spawn(sweep_stale);
    });
}

fn sweep_stale() {
    let Ok(entries) = fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    let me = std::process::id();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(rest) = name.strip_prefix("pearl-undo-") else {
            continue;
        };
        let Some((pid, _)) = rest.split_once('-') else {
            continue;
        };
        let Ok(pid) = pid.parse::<u32>() else {
            continue;
        };
        if pid == me || process_alive(pid) {
            continue;
        }
        let _ = fs::remove_dir_all(entry.path());
    }
}

#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    let Ok(pid) = i32::try_from(pid) else {
        return false;
    };
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    // Signal 0 asks whether the process exists without delivering anything.
    // EPERM still means it exists, owned by another user.
    let asked = unsafe { kill(pid, 0) };
    asked == 0 || io::Error::last_os_error().raw_os_error() == Some(1)
}

#[cfg(not(unix))]
fn process_alive(_pid: u32) -> bool {
    true
}

impl Drop for SnapshotStore {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// One file's state before a change, as much of it as the holder must keep.
///
/// A shell op keeps one of these per path, and a write keeps one for the file
/// it replaced, so this is the shape of the whole memory bill: an id when the
/// bytes can wait on disk, the bytes themselves only when there is nowhere
/// else to put them.
#[derive(Debug, Clone)]
pub(crate) enum Kept {
    /// The file did not exist: taking the change back means removing it.
    Nothing,
    /// The bytes wait in a store.
    At(FileSnapshot),
    /// No store, or its disk was full, so the bytes are held here. Undo still
    /// works; it costs what it used to cost.
    Held(Vec<u8>),
}

impl Kept {
    /// Save what was there, in the store when there is one.
    pub(crate) fn save(store: Option<&SnapshotStore>, before: Option<Vec<u8>>) -> Self {
        match before {
            None => Kept::Nothing,
            Some(bytes) => match store {
                Some(store) => match store.put(&bytes) {
                    Ok(snapshot) => Kept::At(snapshot),
                    // The store is the cheap way, not the only way: a full
                    // disk may not become an undo that does not work.
                    Err(_) => Kept::Held(bytes),
                },
                None => Kept::Held(bytes),
            },
        }
    }

    /// Put it back, or say why it cannot be. The directory is made again when
    /// the op removed it whole; a file's before-snapshot is no good if its
    /// parent is still missing.
    pub(crate) fn restore(&self, path: &Path, store: Option<&SnapshotStore>) -> io::Result<()> {
        match self {
            Kept::Nothing => {
                if path.exists() {
                    fs::remove_file(path)?;
                }
                Ok(())
            }
            Kept::Held(bytes) => {
                Self::make_parent(path)?;
                fs::write(path, bytes)
            }
            Kept::At(snapshot) => match store {
                Some(store) => {
                    let bytes = store.get(*snapshot)?;
                    Self::make_parent(path)?;
                    fs::write(path, bytes)
                }
                None => Err(io::Error::other(
                    "the before-snapshot for this change is no longer on disk",
                )),
            },
        }
    }

    fn make_parent(path: &Path) -> io::Result<()> {
        match path.parent() {
            Some(parent) => fs::create_dir_all(parent),
            None => Ok(()),
        }
    }
}
