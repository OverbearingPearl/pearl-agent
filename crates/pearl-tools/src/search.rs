//! search --- find the lines that name a thing, without running a shell.
//!
//! A log's messages were mostly `grep` through the shell: 166 invocations in
//! one log, 54 of them asking for line numbers and 16 walking the tree. Every
//! one of those paid for a whole-workspace baseline before it ran, which a
//! command that only looks cannot need, and then for a subprocess to do the
//! looking. This does the looking here.
//!
//! The pattern is text, not a regular expression, and it says so rather than
//! quietly matching the wrong thing: a leading `^` is honoured because most of
//! the greps in that log were anchors (`^fn`, `^## `), and anything else that
//! only a regex engine understands is refused with the door that does it.

use crate::scope::Scope;
use crate::tool::ToolError;
use std::io::BufRead;
use std::path::{Path, PathBuf};

/// Matches one search returns before it stops.
const MATCHES: usize = 100;
/// Bytes one search puts in the conversation.
const BYTES: usize = 6 * 1024;
/// Characters of a matching line shown. A hit in a minified bundle is a line
/// of a hundred thousand characters and the match is somewhere inside it.
const LINE_CHARS: usize = 300;
/// Files larger than this are not read: a search is for source, and a data
/// file of tens of megabytes would be read line by line to find nothing.
const FILE_BYTES: u64 = 2 * 1024 * 1024;

/// What a search found.
#[derive(Debug, Default)]
pub struct Found {
    /// `path:line:text`, in the order the tree was walked.
    pub hits: Vec<String>,
    /// How many matches there were, including the ones not shown.
    pub total: usize,
    /// How many files were read.
    pub files: usize,
    /// Entries the walk skipped because the scope hides them.
    pub skipped: usize,
    /// Whether the explicitly named `path` was itself hidden by the scope.
    pub within_hidden: bool,
}

/// Whether a pattern is text this can search, and what it means.
fn reading(pattern: &str) -> Result<(bool, &str), ToolError> {
    let (anchored, rest) = match pattern.strip_prefix('^') {
        Some(rest) => (true, rest),
        None => (false, pattern),
    };
    if rest.is_empty() {
        return Err(ToolError::Rejected(String::from(
            "search needs something to look for",
        )));
    }
    if rest.chars().any(|c| {
        matches!(
            c,
            '$' | '[' | ']' | '(' | ')' | '|' | '*' | '+' | '?' | '{' | '}' | '\\'
        )
    }) {
        return Err(ToolError::Rejected(format!(
            "this searches text, not a regular expression ({pattern}); \
             use bash grep for a pattern"
        )));
    }
    Ok((anchored, rest))
}

/// Find the lines naming `pattern` under `root`, or under `within` when given.
pub fn lines(
    root: &Path,
    within: Option<&str>,
    pattern: &str,
    ignore_case: bool,
) -> Result<Found, ToolError> {
    lines_with_scope(root, within, pattern, ignore_case, None, &Scope::new(root))
}

/// Whether a file's relative path answers to a narrowing like `*.rs` or
/// `crates/**/*.rs`.
///
/// This is the shell's `--include`, and it is here because a shell grep was
/// reached for to get it: the log this tool was written from has a command
/// asking for "melpa" in five kinds of file, and it read a build directory
/// of thirty-three gigabytes to answer. The narrowing is the part that made
/// the shell look necessary, so the search took it.
///
/// A glob with no `/` is matched against the file name, as `--include` is;
/// a glob with a `/` is matched against the path from the workspace root,
/// where `**` stands for any number of directories.
fn named(root: &Path, path: &Path, glob: &str) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    #[cfg(windows)]
    let glob = &glob.replace('\\', "/");
    let glob = glob
        .trim_start_matches("./")
        .trim_start_matches('/')
        .trim_end_matches('/');
    if glob.is_empty() {
        return false;
    }
    if !glob.contains('/') {
        return segment(name, glob);
    }
    let rel = path.strip_prefix(root).unwrap_or(path);
    let parts: Vec<&str> = rel
        .components()
        .filter_map(|part| part.as_os_str().to_str())
        .collect();
    let pattern: Vec<&str> = glob.split('/').filter(|part| !part.is_empty()).collect();
    path_matches(&pattern, &parts)
}

/// Whether one path segment answers to one glob segment (`*` and `?`).
///
/// Windows names are case-insensitive, so a glob that says `README*` answers
/// for `readme.md` there. The comparison folds ASCII case on that platform
/// only; Unix keeps its case-exact match.
fn segment(name: &str, glob: &str) -> bool {
    #[cfg(windows)]
    {
        return segment_bytes(
            name.to_ascii_lowercase().as_bytes(),
            glob.to_ascii_lowercase().as_bytes(),
        );
    }
    #[cfg(not(windows))]
    {
        segment_bytes(name.as_bytes(), glob.as_bytes())
    }
}

/// The matcher itself, over bytes already folded the way the platform wants.
fn segment_bytes(name: &[u8], glob: &[u8]) -> bool {
    let (mut g, mut n) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while n < name.len() {
        if g < glob.len() && (glob[g] == b'?' || glob[g] == name[n]) {
            g += 1;
            n += 1;
        } else if g < glob.len() && glob[g] == b'*' {
            star = g;
            mark = n;
            g += 1;
        } else if star != usize::MAX {
            g = star + 1;
            mark += 1;
            n = mark;
        } else {
            return false;
        }
    }
    while g < glob.len() && glob[g] == b'*' {
        g += 1;
    }
    g == glob.len()
}

/// Whether a path's segments answer to a glob's segments, with `**` matching
/// zero or more of them.
fn path_matches(pattern: &[&str], parts: &[&str]) -> bool {
    let Some((first, rest)) = pattern.split_first() else {
        return parts.is_empty();
    };
    if *first == "**" {
        return path_matches(rest, parts)
            || (!parts.is_empty() && path_matches(pattern, &parts[1..]));
    }
    let Some((part, tail)) = parts.split_first() else {
        return false;
    };
    segment(part, first) && path_matches(rest, tail)
}

/// Find lines under one scope. The scope is the same handle the surface
/// edits, so a path the human put back into discovery is one the search sees.
pub fn lines_with_scope(
    root: &Path,
    within: Option<&str>,
    pattern: &str,
    ignore_case: bool,
    names: Option<&str>,
    scope: &Scope,
) -> Result<Found, ToolError> {
    let (anchored, text) = reading(pattern)?;
    let needle = if ignore_case {
        text.to_lowercase()
    } else {
        text.to_string()
    };
    let start = match within {
        Some(rel) => crate::fs::confine(root, rel)?,
        None => root.to_path_buf(),
    };
    let mut found = Found::default();
    // A named file is still read (the scope governs the walk, not a direct
    // request), but a named directory is a walk and obeys the scope. Say so
    // rather than silently reporting zero files searched.
    if within.is_some() && start.is_dir() {
        let rel = crate::paths::strip_root(&start, root).unwrap_or_else(|| start.clone());
        if scope.hidden(&rel) {
            found.skipped = 1;
            found.within_hidden = true;
            return Ok(found);
        }
    }
    let mut held = 0usize;
    let mut stack = vec![start];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            if dir.is_file() {
                if names.is_some_and(|glob| !named(root, &dir, glob)) {
                    continue;
                }
                read_one(
                    root,
                    &dir,
                    &needle,
                    anchored,
                    ignore_case,
                    &mut found,
                    &mut held,
                );
            }
            continue;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let rel = crate::paths::strip_root(&path, root).unwrap_or_else(|| path.clone());
            if path.is_dir() {
                if scope.hidden(&rel) {
                    found.skipped += 1;
                } else {
                    stack.push(path);
                }
                continue;
            }
            if scope.hidden(&rel) {
                found.skipped += 1;
                continue;
            }
            if names.is_some_and(|glob| !named(root, &path, glob)) {
                continue;
            }
            read_one(
                root,
                &path,
                &needle,
                anchored,
                ignore_case,
                &mut found,
                &mut held,
            );
        }
    }
    Ok(found)
}

#[allow(clippy::too_many_arguments)]
fn read_one(
    root: &Path,
    path: &Path,
    needle: &str,
    anchored: bool,
    ignore_case: bool,
    found: &mut Found,
    held: &mut usize,
) {
    let Ok(meta) = path.metadata() else { return };
    if meta.len() > FILE_BYTES {
        return;
    }
    let Ok(file) = std::fs::File::open(path) else {
        return;
    };
    found.files += 1;
    let rel = path
        .strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    let mut reader = std::io::BufReader::new(file);
    let mut number = 0usize;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => return,
        }
        number += 1;
        while line.ends_with('\n') || line.ends_with('\r') {
            line.pop();
        }
        let hay = if ignore_case {
            line.to_lowercase()
        } else {
            line.clone()
        };
        let hit = if anchored {
            hay.starts_with(needle)
        } else {
            hay.contains(needle)
        };
        if !hit {
            continue;
        }
        found.total += 1;
        if found.hits.len() >= MATCHES || *held >= BYTES {
            continue;
        }
        let shown: String = if line.chars().count() > LINE_CHARS {
            let cut: String = line.chars().take(LINE_CHARS).collect();
            format!("{cut}\u{2026}")
        } else {
            line
        };
        let row = format!("{rel}:{number}:{shown}");
        *held += row.len();
        found.hits.push(row);
    }
}
