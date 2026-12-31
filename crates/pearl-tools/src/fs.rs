//! fs --- read, edit, and write inside a root.
//!
//! Edits are anchored by text, not line numbers, so they survive the file
//! shifting under them. Paths are confined to the root; the boundary is a
//! copy, not a cage. Undoing a write is git's job: the line's worktree holds
//! every change until it is committed.

use std::io::BufRead;
use std::path::{Path, PathBuf};

use crate::tool::ToolError;

/// Resolve a name to a path inside `root`, refusing escapes.
///
/// One rule for every tool that takes a path: `search` asks the same question
/// `read` and `write` ask, so a path that one of them accepts is a path the
/// others accept. A name is taken from the workspace root, and a name from the
/// root of the filesystem is read as the same file when it points inside -- the
/// model reads those out of `pwd` and out of every compiler error it is handed,
/// and a boundary that refuses the human's own tree by its real name is a false
/// positive wearing the sandbox's words. What it names outside the root is
/// refused, and the refusal names the root so the next round can correct it.
pub(crate) fn confine(root: &Path, rel: &str) -> Result<PathBuf, ToolError> {
    let name = Path::new(rel);
    let inside = if name.has_root() {
        match crate::paths::strip_root(name, root) {
            Some(inside) => inside,
            None => {
                return Err(ToolError::Rejected(format!(
                    "path escapes the root: {rel} (workspace root is {})",
                    root.display()
                )));
            }
        }
    } else {
        name.to_path_buf()
    };
    let mut depth: i32 = 0;
    for comp in inside.components() {
        match comp {
            std::path::Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return Err(ToolError::Rejected(format!(
                        "path escapes the root: {rel} (workspace root is {})",
                        root.display()
                    )));
                }
            }
            std::path::Component::Normal(_) => depth += 1,
            _ => {}
        }
    }
    let joined = root.join(&inside);
    // On Windows a junction or symlink inside the root can point outside it;
    // the lexical walk above cannot see that. Ask the filesystem about the
    // nearest object that already exists and refuse one whose real path left
    // the root. Unix keeps its exact path test.
    #[cfg(windows)]
    if escapes_by_link(root, &joined) {
        return Err(ToolError::Rejected(format!(
            "path escapes the root: {rel} (workspace root is {})",
            root.display()
        )));
    }
    Ok(joined)
}

/// Whether `path`, or the nearest ancestor of it that exists on disk, resolves
/// outside `root` through a reparse point (an NTFS junction or symlink).
#[cfg(windows)]
fn escapes_by_link(root: &Path, path: &Path) -> bool {
    let Ok(root_real) = std::fs::canonicalize(root) else {
        return false;
    };
    let mut probe = path.to_path_buf();
    loop {
        if let Ok(real) = std::fs::canonicalize(&probe) {
            return !pearl_core::paths::is_under(&real, &root_real);
        }
        match probe.parent() {
            Some(parent) if parent != probe => probe = parent.to_path_buf(),
            _ => return false,
        }
    }
}

/// A workspace rooted at a directory.
#[derive(Debug, Clone)]
pub struct Workspace {
    root: PathBuf,
}

/// A run of lines from one file, and what was left behind.
#[derive(Debug)]
pub struct Window {
    /// The lines asked for, without their line endings.
    pub lines: Vec<String>,
    /// How many lines the file has, so "there is more" is a number.
    pub total: usize,
    /// The line the window starts at, counting from one.
    pub from: usize,
    /// Whether the byte budget stopped the window before the line count did.
    pub bytes: bool,
}

/// What one read may put in the conversation. A tool result is appended to the
/// log and replayed into every request after it, so a budget here is paid once
/// and saved on every round that follows.
const READ_BYTES: usize = 16 * 1024;

impl Workspace {
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve a name to a path inside the root, refusing escapes.
    ///
    /// A name is taken from the workspace root: `crates/x.rs` is the file the
    /// log, the baseline and the undo all know. A name from the root of the
    /// filesystem is read as the same file when it points inside -- the model
    /// reads those out of `pwd` and out of every compiler error it is handed,
    /// and a boundary that refuses the human's own tree by its real name is a
    /// false positive wearing the sandbox's words. What it names outside the
    /// root is refused, and what comes back is always the path from the root.
    fn resolve(&self, rel: &str) -> Result<PathBuf, ToolError> {
        confine(&self.root, rel)
    }

    /// The name a file is recorded under: the path from the workspace root,
    /// whatever the caller called it. One spelling in the log and in the
    /// report, or the reader has to work out whether two lines are two files.
    pub fn label(&self, rel: &str) -> String {
        let name = Path::new(rel);
        if name.has_root() {
            if let Some(inside) = crate::paths::strip_root(name, &self.root) {
                return inside.display().to_string();
            }
        }
        rel.to_string()
    }

    /// Read a file inside the root.
    pub fn read(&self, rel: &str) -> Result<String, ToolError> {
        let path = self.resolve(rel)?;
        read_text(&path)
    }

    /// Read a run of lines from a file, and say how long the file is.
    ///
    /// The window is what is held: a file is streamed a line at a time and
    /// only the asked-for lines are kept, so reading twenty lines of a large
    /// file does not put the file in the conversation, the log, and every
    /// request after it. The count is carried on to the end because a reader
    /// who is told "there is more" without being told how much cannot decide
    /// whether to keep reading.
    pub fn read_window(&self, rel: &str, offset: usize, limit: usize) -> Result<Window, ToolError> {
        let path = self.resolve(rel)?;
        // Windows editors may save a text file as UTF-16 with a byte-order
        // mark; the stream below reads UTF-8. Only a file whose first two
        // bytes are a mark is read whole and decoded, so an ordinary file is
        // still streamed. Off Windows nothing changes.
        #[cfg(windows)]
        {
            use std::io::Read as _;
            let mut probe = [0u8; 2];
            let mut head = std::fs::File::open(&path)?;
            let read = head.read(&mut probe).unwrap_or(0);
            if read == 2 && matches!(probe, [0xFF, 0xFE] | [0xFE, 0xFF]) {
                let bytes = std::fs::read(&path)?;
                if let Some((text, _)) = decode_utf16(&bytes) {
                    return Ok(window_from_text(&text, offset, limit));
                }
            }
        }
        let file = std::fs::File::open(&path)?;
        let mut reader = std::io::BufReader::new(file);
        let from = offset.max(1);
        let mut lines: Vec<String> = Vec::new();
        let mut total = 0usize;
        let mut held = 0usize;
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                    return Err(ToolError::Rejected(format!(
                        "{rel} is not text; this reads text files"
                    )));
                }
                Err(e) => return Err(ToolError::Io(e)),
            }
            total += 1;
            if total < from || lines.len() >= limit || held >= READ_BYTES {
                continue;
            }
            while line.ends_with('\n') || line.ends_with('\r') {
                line.pop();
            }
            held += line.len();
            lines.push(line);
        }
        Ok(Window {
            lines,
            total,
            from,
            bytes: held >= READ_BYTES,
        })
    }

    /// Replace a unique anchor text with new text.
    pub fn edit(&mut self, rel: &str, anchor: &str, replacement: &str) -> Result<(), ToolError> {
        let path = self.resolve(rel)?;
        let (content, utf16) = read_editable(&path)?;
        let updated = replace_once(&content, anchor, replacement)?;
        write_editable(&path, &updated, utf16)?;
        Ok(())
    }

    /// Replace several unique anchors in one file, all or nothing. Every
    /// anchor is checked against the file as the edits before it will have
    /// left it, so an anchor that is missing or matches twice names itself
    /// and the file is left exactly as it was -- a batch that half-lands is
    /// a file the model must discover it has to describe twice.
    pub fn edit_many(&mut self, rel: &str, edits: &[(String, String)]) -> Result<(), ToolError> {
        let path = self.resolve(rel)?;
        let (mut content, utf16) = read_editable(&path)?;
        for (anchor, replacement) in edits {
            content = replace_once(&content, anchor, replacement)?;
        }
        write_editable(&path, &content, utf16)?;
        Ok(())
    }

    /// Write a whole file.
    pub fn write(&mut self, rel: &str, content: &str) -> Result<(), ToolError> {
        let path = self.resolve(rel)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, content)?;
        Ok(())
    }
}

/// Read a whole text file. Unix reads UTF-8 exactly as before; Windows also
/// decodes UTF-16 files saved with a byte-order mark by PowerShell or an older
/// editor, which `read_to_string` would refuse as not text.
fn read_text(path: &Path) -> Result<String, ToolError> {
    #[cfg(windows)]
    {
        let bytes = std::fs::read(path)?;
        if let Some((text, _)) = decode_utf16(&bytes) {
            return Ok(text);
        }
        return String::from_utf8(bytes).map_err(|error| {
            ToolError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, error))
        });
    }
    #[cfg(not(windows))]
    {
        Ok(std::fs::read_to_string(path)?)
    }
}

/// Read a file for an edit, also naming the encoding it arrived in so a write
/// can put the same spelling back. Unix always answers plain UTF-8.
fn read_editable(path: &Path) -> Result<(String, Option<bool>), ToolError> {
    #[cfg(windows)]
    {
        let bytes = std::fs::read(path)?;
        if let Some((text, little_endian)) = decode_utf16(&bytes) {
            return Ok((text, Some(little_endian)));
        }
        return String::from_utf8(bytes)
            .map(|text| (text, None))
            .map_err(|error| {
                ToolError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, error))
            });
    }
    #[cfg(not(windows))]
    {
        Ok((std::fs::read_to_string(path)?, None))
    }
}

/// Put an edited file back, preserving UTF-16 when it came that way.
fn write_editable(path: &Path, text: &str, utf16: Option<bool>) -> Result<(), ToolError> {
    match utf16 {
        None => std::fs::write(path, text)?,
        Some(little_endian) => {
            let mut bytes = Vec::with_capacity(2 + text.len() * 2);
            bytes.extend(if little_endian {
                [0xFF, 0xFE]
            } else {
                [0xFE, 0xFF]
            });
            for unit in text.encode_utf16() {
                bytes.extend(if little_endian {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                });
            }
            std::fs::write(path, bytes)?;
        }
    }
    Ok(())
}

/// Decode UTF-16 text that begins with a byte-order mark, returning the text
/// and whether the bytes were little-endian. `None` when there is no mark or
/// the body is not a whole number of code units. Pure, so the rule is tested
/// on every platform even though only the Windows file path uses it.
#[cfg(any(windows, test))]
fn decode_utf16(bytes: &[u8]) -> Option<(String, bool)> {
    let (body, little_endian) = match bytes {
        [0xFF, 0xFE, rest @ ..] => (rest, true),
        [0xFE, 0xFF, rest @ ..] => (rest, false),
        _ => return None,
    };
    if body.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = body
        .chunks_exact(2)
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    Some((String::from_utf16_lossy(&units), little_endian))
}

/// The same window `read_window` streams, cut from decoded text so a UTF-16
/// file on Windows is read through the one line rule.
#[cfg(windows)]
fn window_from_text(text: &str, offset: usize, limit: usize) -> Window {
    let from = offset.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut total = 0usize;
    let mut held = 0usize;
    for raw in text.split_inclusive('\n') {
        total += 1;
        if total < from || lines.len() >= limit || held >= READ_BYTES {
            continue;
        }
        let mut line = raw.to_string();
        while line.ends_with('\n') || line.ends_with('\r') {
            line.pop();
        }
        held += line.len();
        lines.push(line);
    }
    Window {
        lines,
        total,
        from,
        bytes: held >= READ_BYTES,
    }
}

/// Replace one unique anchor, tolerating the line endings a Windows editor
/// wrote. An exact match wins, so files and anchors that already agree are
/// byte-for-byte unchanged. When the file uses CRLF and the anchor was written
/// with LF, the match runs on a normalized copy and the replacement is spliced
/// back with the file's own CRLF endings.
fn replace_once(content: &str, anchor: &str, replacement: &str) -> Result<String, ToolError> {
    let count = content.matches(anchor).count();
    if count == 1 {
        return Ok(content.replacen(anchor, replacement, 1));
    }
    if count > 1 {
        return Err(ToolError::AnchorAmbiguous);
    }
    if !content.contains("\r\n") {
        return Err(ToolError::AnchorNotFound);
    }
    let normalized = content.replace("\r\n", "\n");
    let wanted = anchor.replace("\r\n", "\n");
    let count = normalized.matches(&wanted).count();
    if count == 0 {
        return Err(ToolError::AnchorNotFound);
    }
    if count > 1 {
        return Err(ToolError::AnchorAmbiguous);
    }
    let at = normalized
        .find(&wanted)
        .expect("a count of one has one position");
    let (start, end) = original_range(content, at, at + wanted.len());
    let replacement = replacement.replace("\r\n", "\n").replace('\n', "\r\n");
    let mut updated = String::with_capacity(content.len() - (end - start) + replacement.len());
    updated.push_str(&content[..start]);
    updated.push_str(&replacement);
    updated.push_str(&content[end..]);
    Ok(updated)
}

/// Translate a byte range in CRLF-normalized text back to the original text.
fn original_range(content: &str, start: usize, end: usize) -> (usize, usize) {
    let bytes = content.as_bytes();
    let mut original = 0usize;
    let mut normalized = 0usize;
    let mut from = None;
    let mut to = None;
    loop {
        if normalized == start && from.is_none() {
            from = Some(original);
        }
        if normalized == end {
            to = Some(original);
            break;
        }
        if original >= bytes.len() {
            break;
        }
        if bytes[original] == b'\r' && bytes.get(original + 1) == Some(&b'\n') {
            original += 2;
        } else {
            original += 1;
        }
        normalized += 1;
    }
    (from.unwrap_or(start), to.unwrap_or(end))
}

#[cfg(test)]
mod tests {
    use super::{ToolError, replace_once};

    #[test]
    fn lf_files_keep_exact_replacement_semantics() {
        let content = "one\ntwo\nthree\n";
        let updated = replace_once(content, "two", "TWO").expect("anchor found");
        assert_eq!(updated, "one\nTWO\nthree\n");
        assert!(matches!(
            replace_once(content, "missing", "x"),
            Err(ToolError::AnchorNotFound)
        ));
        assert!(matches!(
            replace_once("a\na\n", "a", "b"),
            Err(ToolError::AnchorAmbiguous)
        ));
    }

    #[test]
    fn an_lf_anchor_finds_a_crlf_file_and_keeps_crlf() {
        let content = "fn main() {\r\n    old();\r\n}\r\n";
        let updated =
            replace_once(content, "    old();\n}", "    new();\n}").expect("anchor found");
        assert_eq!(updated, "fn main() {\r\n    new();\r\n}\r\n");
    }

    #[test]
    fn a_crlf_anchor_also_matches_a_crlf_file() {
        let content = "fn main() {\r\n    old();\r\n}\r\n";
        let updated = replace_once(content, "old();\r\n}", "new();\r\n}").expect("anchor found");
        assert_eq!(updated, "fn main() {\r\n    new();\r\n}\r\n");
    }

    #[test]
    fn mixed_endings_only_touch_the_anchor_range() {
        let content = "a\r\nb\r\nc\n";
        let updated = replace_once(content, "b\nc", "B\nC").expect("anchor found");
        assert_eq!(updated, "a\r\nB\r\nC\n");
    }

    #[test]
    fn a_utf16_file_with_a_mark_is_decoded_in_either_byte_order() {
        let mut little = vec![0xFF, 0xFE];
        for unit in "one\r\ntwo".encode_utf16() {
            little.extend(unit.to_le_bytes());
        }
        let (text, le) = super::decode_utf16(&little).expect("LE mark");
        assert!(le, "little-endian mark was read as big-endian");
        assert_eq!(text, "one\r\ntwo");

        let mut big = vec![0xFE, 0xFF];
        for unit in "one\r\ntwo".encode_utf16() {
            big.extend(unit.to_be_bytes());
        }
        let (text, le) = super::decode_utf16(&big).expect("BE mark");
        assert!(!le, "big-endian mark was read as little-endian");
        assert_eq!(text, "one\r\ntwo");

        assert!(
            super::decode_utf16(b"plain utf-8").is_none(),
            "a file without a UTF-16 mark was treated as UTF-16"
        );
    }
}
