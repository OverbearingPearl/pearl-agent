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
    Ok(root.join(&inside))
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
        Ok(std::fs::read_to_string(path)?)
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
        let content = std::fs::read_to_string(&path)?;
        let updated = replace_once(&content, anchor, replacement)?;
        std::fs::write(&path, updated)?;
        Ok(())
    }

    /// Replace several unique anchors in one file, all or nothing. Every
    /// anchor is checked against the file as the edits before it will have
    /// left it, so an anchor that is missing or matches twice names itself
    /// and the file is left exactly as it was -- a batch that half-lands is
    /// a file the model must discover it has to describe twice.
    pub fn edit_many(&mut self, rel: &str, edits: &[(String, String)]) -> Result<(), ToolError> {
        let path = self.resolve(rel)?;
        let mut content = std::fs::read_to_string(&path)?;
        for (anchor, replacement) in edits {
            content = replace_once(&content, anchor, replacement)?;
        }
        std::fs::write(&path, content)?;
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
}
