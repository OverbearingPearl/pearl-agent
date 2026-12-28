//! reader --- the one walk over a log's lines, forwards and backwards.
//!
//! Every read in the crate finds records the same way: the index advances by
//! walking `Lines`, the run-scoped reads begin at the launch mark the backward
//! scan finds, and `newest` and the open's sequence count read the last line
//! through the same helper. Keeping the walk, the backward scan and the tail
//! read here means malformed lines are named alike by all of them.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::entry::{Coverage, Role};
use crate::store::{Result, StoreError};

/// Who spoke, and where it belongs, and nothing else. Deserializing this
/// scans a line without allocating for its content, which is how a reader
/// skips a record it does not want and how an open counts records it will
/// never hold.
#[derive(serde::Deserialize)]
pub(crate) struct Spoken {
    pub(crate) role: Role,
}

/// The same scan, with what a view needs to decide about a line: the range a
/// summary covers, and who the record was spoken for.
#[derive(serde::Deserialize)]
pub(crate) struct Skim<'a> {
    pub(crate) seq: u64,
    pub(crate) role: Role,
    #[serde(default)]
    pub(crate) covers: Option<Coverage>,
    #[serde(default, borrow)]
    pub(crate) topic: Option<std::borrow::Cow<'a, str>>,
    #[serde(default, borrow)]
    pub(crate) task: Option<std::borrow::Cow<'a, str>>,
}

/// The read buffer one walk holds. It is the reader's chunk size, not the
/// line size: a line longer than this is still read whole into `buf`, which
/// keeps its capacity for the rest of the walk, so a long list snapshot costs
/// its own length either way and a short walk does not pay for a megabyte it
/// never fills.
const WALK_BYTES: usize = 64 * 1024;

/// One buffered pass over a log's non-blank lines, reusing one buffer and
/// remembering the line number and byte offset. Every reader walks the same
/// way; keeping it in one place means malformed lines are reported the same
/// way by all of them.
pub(crate) struct Lines {
    reader: BufReader<File>,
    buf: Vec<u8>,
    n: usize,
    at: u64,
}

impl Lines {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        Ok(Self {
            reader: BufReader::with_capacity(WALK_BYTES, File::open(path)?),
            buf: Vec::new(),
            n: 0,
            at: 0,
        })
    }

    /// Open a reader at a byte offset reached by an earlier read. Line numbers
    /// count from that offset, which is enough to name a malformed tail line.
    pub(crate) fn open_at(path: &Path, at: u64) -> Result<Self> {
        Self::open_at_from(path, at, 0)
    }

    /// Open a reader at an offset whose lines already number `n`, so a walk
    /// that resumes after a saved offset keeps the file's own line numbers.
    pub(crate) fn open_at_from(path: &Path, at: u64, n: usize) -> Result<Self> {
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(at))?;
        Ok(Self {
            reader: BufReader::with_capacity(WALK_BYTES, file),
            buf: Vec::new(),
            n,
            at,
        })
    }

    /// The byte offset the walk has reached.
    pub(crate) fn at(&self) -> u64 {
        self.at
    }

    /// The next non-blank line, with its 1-based line number and end offset.
    pub(crate) fn next(&mut self) -> Result<Option<(usize, u64, &[u8])>> {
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

    pub(crate) fn malformed(n: usize, e: serde_json::Error) -> StoreError {
        StoreError::Malformed {
            line: n,
            message: e.to_string(),
        }
    }
}

/// Walk a log's non-blank lines with their 1-based numbers. One walker for the
/// whole crate: `Lines` carries the same walk as a cursor and this is the loop
/// over it, so the two readings cannot drift.
pub(crate) fn for_each_line(
    path: &Path,
    mut f: impl FnMut(usize, &[u8]) -> Result<()>,
) -> Result<()> {
    let mut lines = Lines::open(path)?;
    while let Some((n, _, line)) = lines.next()? {
        f(n, line)?;
    }
    Ok(())
}

/// The role in the opening `{"seq":N,"role":"..."` fields, without parsing the
/// (often huge) content that follows. `None` means the line is not laid out
/// that way and the caller must parse the whole line.
pub(crate) fn head_role(line: &[u8], want: &[u8]) -> Option<bool> {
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
pub(crate) fn last_launch_end(path: &Path) -> Result<Option<u64>> {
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
            if let Ok(skim) = serde_json::from_slice::<Skim>(&line) {
                if skim.role == Role::Launch {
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

/// The offset just past the last newline before `at`, or zero when none lies
/// before it. The one backward scan in the crate: the launch search, the tail
/// repair and the last line all find their line's start here.
pub(crate) fn line_start_before(file: &mut File, at: u64) -> Result<u64> {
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

/// The offset just past the last non-whitespace byte before `len`, or `None`
/// when the file holds nothing but whitespace.
fn last_content(file: &mut File, len: u64) -> Result<Option<u64>> {
    let mut buf = [0u8; 4096];
    let mut end = len;
    while end > 0 {
        let n = end.min(buf.len() as u64) as usize;
        file.seek(SeekFrom::Start(end - n as u64))?;
        file.read_exact(&mut buf[..n])?;
        if let Some(i) = buf[..n].iter().rposition(|b| !b.is_ascii_whitespace()) {
            return Ok(Some(end - n as u64 + i as u64 + 1));
        }
        end -= n as u64;
    }
    Ok(None)
}

/// Read the line at `at` up to and including its newline, or to the end of the
/// file when it has none.
pub(crate) fn read_line_from(file: &mut File, at: u64) -> Result<Vec<u8>> {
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

/// The last non-blank line of the file and its start offset, or `None` when the
/// file holds no non-blank byte. The open's sequence count and `newest` both
/// want exactly this line, so both read it here.
pub(crate) fn last_line(file: &mut File) -> Result<Option<(u64, Vec<u8>)>> {
    let len = file.metadata()?.len();
    let Some(at) = last_content(file, len)? else {
        return Ok(None);
    };
    let start = line_start_before(file, at)?;
    let line = read_line_from(file, start)?;
    Ok(Some((start, line)))
}
