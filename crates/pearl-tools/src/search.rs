//! search --- find the lines or files that name a thing, without running a
//! shell.
//!
//! A log's messages were mostly `grep` through the shell: 166 invocations in
//! one log, 54 of them asking for line numbers and 16 walking the tree. Every
//! one of those paid for a whole-workspace baseline before it ran, which a
//! command that only looks cannot need, and then for a subprocess to do the
//! looking. This does the looking here.
//!
//! The pattern is literal by default, with a leading `^` honoured because
//! most of the greps in that log were anchors (`^fn`, `^## `). A caller that
//! wants a regular expression asks for one explicitly, so a literal `foo(bar)`
//! never quietly becomes a group and a regex never silently searches for its
//! own punctuation. Context lines and file-name lookup live beside it because
//! the shell calls that used them were doing the same walk.

use crate::scope::Scope;
use crate::tool::ToolError;
use regex::RegexBuilder;
use std::collections::VecDeque;
use std::io::BufRead;
use std::path::{Path, PathBuf};

/// Matches one search returns before it stops.
const MATCHES: usize = 100;
/// File paths one lookup returns before it stops.
const PATHS: usize = 200;
/// Bytes one search puts in the conversation.
const BYTES: usize = 6 * 1024;
/// Characters of a matching line shown. A hit in a minified bundle is a line
/// of a hundred thousand characters and the match is somewhere inside it.
const LINE_CHARS: usize = 300;
/// Files larger than this are not read: a search is for source, and a data
/// file of tens of megabytes would be read line by line to find nothing.
const FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Most context lines a caller can ask for on either side of a match.
pub const MAX_CONTEXT: usize = 20;

/// What a search found.
#[derive(Debug, Default)]
pub struct Found {
    /// Returned rows: `path:line:text` for a match and `path-line-text` for
    /// a context line, in the order the tree was walked.
    pub hits: Vec<String>,
    /// How many matching lines are in `hits` (context rows are not matches).
    pub shown: usize,
    /// How many matching lines there were, including the ones not shown.
    pub total: usize,
    /// How many files were read.
    pub files: usize,
    /// Entries the walk skipped because the scope hides them.
    pub skipped: usize,
    /// Whether the explicitly named `path` was itself hidden by the scope.
    pub within_hidden: bool,
}

/// What a file-name lookup found.
#[derive(Debug, Default)]
pub struct FilesFound {
    /// Relative paths returned, sorted.
    pub paths: Vec<String>,
    /// How many files matched, including the ones not shown.
    pub total: usize,
    /// How many visible files were walked.
    pub files: usize,
    /// Entries the walk skipped because the scope hides them.
    pub skipped: usize,
    /// Whether the explicitly named `path` was itself hidden by the scope.
    pub within_hidden: bool,
}

/// What one line search asks for. `files` narrows the walk by path; `before`
/// and `after` add surrounding lines to each hit.
#[derive(Debug, Clone, Copy)]
pub struct Query<'a> {
    pub within: Option<&'a str>,
    pub pattern: &'a str,
    pub regex: bool,
    pub ignore_case: bool,
    pub files: Option<&'a str>,
    pub before: usize,
    pub after: usize,
}

/// What a line is compared against.
enum Matcher {
    Literal {
        needle: String,
        anchored: bool,
        ignore_case: bool,
    },
    Regex(regex::Regex),
}

impl Matcher {
    fn build(pattern: &str, regex: bool, ignore_case: bool) -> Result<Self, ToolError> {
        if pattern.is_empty() {
            return Err(ToolError::Rejected(String::from(
                "search needs something to look for",
            )));
        }
        if regex {
            let built = RegexBuilder::new(pattern)
                .case_insensitive(ignore_case)
                .build()
                .map_err(|why| {
                    ToolError::Rejected(format!("invalid regular expression {pattern:?}: {why}"))
                })?;
            return Ok(Matcher::Regex(built));
        }
        let (anchored, rest) = match pattern.strip_prefix('^') {
            Some(rest) => (true, rest),
            None => (false, pattern),
        };
        if rest.is_empty() {
            return Err(ToolError::Rejected(String::from(
                "search needs something to look for",
            )));
        }
        let needle = if ignore_case {
            rest.to_lowercase()
        } else {
            rest.to_string()
        };
        Ok(Matcher::Literal {
            needle,
            anchored,
            ignore_case,
        })
    }

    fn hit(&self, line: &str) -> bool {
        match self {
            Matcher::Regex(re) => re.is_match(line),
            Matcher::Literal {
                needle,
                anchored,
                ignore_case,
            } => {
                let hay = if *ignore_case {
                    line.to_lowercase()
                } else {
                    line.to_string()
                };
                if *anchored {
                    hay.starts_with(needle)
                } else {
                    hay.contains(needle)
                }
            }
        }
    }
}

/// Whether a literal pattern looks like something a regex caller meant to
/// write. Used only to point a failed search at `regex: true`, never to
/// change what the literal search matches.
pub(crate) fn looks_like_regex(pattern: &str) -> bool {
    let rest = pattern.strip_prefix('^').unwrap_or(pattern);
    rest.chars().any(|c| {
        matches!(
            c,
            '$' | '[' | ']' | '(' | ')' | '|' | '*' | '+' | '?' | '{' | '}' | '\\'
        )
    })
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
fn named(root: &Path, path: &Path, glob: &str, ignore_case: bool) -> bool {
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
        return segment(name, glob, ignore_case);
    }
    let rel = path.strip_prefix(root).unwrap_or(path);
    let parts: Vec<&str> = rel
        .components()
        .filter_map(|part| part.as_os_str().to_str())
        .collect();
    let pattern: Vec<&str> = glob.split('/').filter(|part| !part.is_empty()).collect();
    path_matches(&pattern, &parts, ignore_case)
}

/// Whether one path segment answers to one glob segment (`*` and `?`).
///
/// Windows names are case-insensitive, so a glob that says `README*` answers
/// for `readme.md` there. A caller asking for `ignore_case` gets the same
/// folding everywhere; otherwise Unix keeps its case-exact match.
fn segment(name: &str, glob: &str, ignore_case: bool) -> bool {
    if ignore_case || cfg!(windows) {
        let name = name.to_lowercase();
        let glob = glob.to_lowercase();
        segment_bytes(name.as_bytes(), glob.as_bytes())
    } else {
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
fn path_matches(pattern: &[&str], parts: &[&str], ignore_case: bool) -> bool {
    let Some((first, rest)) = pattern.split_first() else {
        return parts.is_empty();
    };
    if *first == "**" {
        return path_matches(rest, parts, ignore_case)
            || (!parts.is_empty() && path_matches(pattern, &parts[1..], ignore_case));
    }
    let Some((part, tail)) = parts.split_first() else {
        return false;
    };
    segment(part, first, ignore_case) && path_matches(rest, tail, ignore_case)
}

/// A path as the conversation names it: slash-separated, relative to `root`.
fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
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
    let query = Query {
        within,
        pattern,
        regex: false,
        ignore_case,
        files: names,
        before: 0,
        after: 0,
    };
    lines_with_query(root, &query, scope)
}

/// Find lines for a full query: literal or regex, optional path filter, and
/// optional context lines around each hit.
pub fn lines_with_query(root: &Path, query: &Query<'_>, scope: &Scope) -> Result<Found, ToolError> {
    let matcher = Matcher::build(query.pattern, query.regex, query.ignore_case)?;
    let start = match query.within {
        Some(rel) => crate::fs::confine(root, rel)?,
        None => root.to_path_buf(),
    };
    let mut found = Found::default();
    // A named file is still read (the scope governs the walk, not a direct
    // request), but a named directory is a walk and obeys the scope. Say so
    // rather than silently reporting zero files searched.
    if query.within.is_some() && start.is_dir() {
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
                if query
                    .files
                    .is_some_and(|glob| !named(root, &dir, glob, false))
                {
                    continue;
                }
                read_one(
                    root,
                    &dir,
                    &matcher,
                    query.before,
                    query.after,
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
            if query
                .files
                .is_some_and(|glob| !named(root, &path, glob, false))
            {
                continue;
            }
            read_one(
                root,
                &path,
                &matcher,
                query.before,
                query.after,
                &mut found,
                &mut held,
            );
        }
    }
    Ok(found)
}

/// Add one row to the answer while the row and byte budgets allow it.
fn emit_row(
    found: &mut Found,
    held: &mut usize,
    rel: &str,
    number: usize,
    line: &str,
    hit: bool,
) -> bool {
    if found.hits.len() >= MATCHES || *held >= BYTES {
        return false;
    }
    let mark = if hit { ':' } else { '-' };
    let shown: String = if line.chars().count() > LINE_CHARS {
        let cut: String = line.chars().take(LINE_CHARS).collect();
        format!("{cut}…")
    } else {
        line.to_string()
    };
    let row = format!("{rel}{mark}{number}{mark}{shown}");
    *held += row.len();
    found.hits.push(row);
    true
}

fn read_one(
    root: &Path,
    path: &Path,
    matcher: &Matcher,
    before: usize,
    after: usize,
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
    let rel = relative(root, path);
    let mut reader = std::io::BufReader::new(file);
    let mut number = 0usize;
    let mut before_buf: VecDeque<(usize, String)> = VecDeque::new();
    let mut after_left = 0usize;
    let mut last_emitted = 0usize;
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
        if matcher.hit(&line) {
            found.total += 1;
            if before > 0 {
                for (at, text) in before_buf.iter() {
                    if *at > last_emitted && emit_row(found, held, &rel, *at, text, false) {
                        last_emitted = *at;
                    }
                }
            }
            if emit_row(found, held, &rel, number, &line, true) {
                found.shown += 1;
                last_emitted = number;
            }
            after_left = after;
        } else if after_left > 0 {
            if number > last_emitted && emit_row(found, held, &rel, number, &line, false) {
                last_emitted = number;
            }
            after_left -= 1;
        }
        if before > 0 {
            before_buf.push_back((number, line));
            while before_buf.len() > before {
                before_buf.pop_front();
            }
        }
    }
}

/// Find files whose path answers to `pattern` under one scope. A pattern with
/// `*` or `?` is read as a glob (`*.rs`, `crates/**/*.rs`); a plain name
/// matches any path that contains it.
pub fn files_with_scope(
    root: &Path,
    within: Option<&str>,
    pattern: &str,
    ignore_case: bool,
    scope: &Scope,
) -> Result<FilesFound, ToolError> {
    if pattern.trim().is_empty() {
        return Err(ToolError::Rejected(String::from(
            "file lookup needs a file name or glob",
        )));
    }
    let start = match within {
        Some(rel) => crate::fs::confine(root, rel)?,
        None => root.to_path_buf(),
    };
    let mut found = FilesFound::default();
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
                found.files += 1;
                if file_answers(root, &dir, pattern, ignore_case) {
                    record_file(&mut found, &mut held, root, &dir);
                }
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
            found.files += 1;
            if file_answers(root, &path, pattern, ignore_case) {
                record_file(&mut found, &mut held, root, &path);
            }
        }
    }
    found.paths.sort();
    Ok(found)
}

/// Whether a file's path answers to a lookup pattern. Wildcards use the same
/// glob matcher as the content filter; a plain name is a path substring so a
/// caller who types `search` still finds `search.rs`.
fn file_answers(root: &Path, path: &Path, pattern: &str, ignore_case: bool) -> bool {
    if pattern.contains(['*', '?']) {
        return named(root, path, pattern, ignore_case);
    }
    let rel = relative(root, path);
    if ignore_case {
        rel.to_lowercase().contains(&pattern.to_lowercase())
    } else {
        rel.contains(pattern)
    }
}

fn record_file(found: &mut FilesFound, held: &mut usize, root: &Path, path: &Path) {
    found.total += 1;
    if found.paths.len() >= PATHS || *held >= BYTES {
        return;
    }
    let rel = relative(root, path);
    if *held + rel.len() > BYTES {
        return;
    }
    *held += rel.len() + 1;
    found.paths.push(rel);
}
