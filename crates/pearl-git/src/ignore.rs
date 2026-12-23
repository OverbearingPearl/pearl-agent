//! ignore --- the lines that keep Pearl's own files out of the human's git.
//!
//! Pearl leaves two kinds of files beside the work it reads. Disposable
//! scratch is hidden and belongs in the dot namespace: `.pearl-*` covers the
//! capture files, fan-out copies, linked worktree siblings and verification
//! target. Records that grow with use stay visible and carry the `pearl-`
//! prefix: the conversation log, its before-fresh copies, index and claim,
//! the queue state and the round failure record. Hiding a log that keeps
//! growing would make it harder to find, not tidier. Configuration is
//! deliberately absent: the knobs in
//! `~/.pearl/config` (or the file `PEARL_CONFIG` names) are the human's to
//! keep or commit, not Pearl's to ignore.

use std::collections::HashSet;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use crate::worktree::{CommitOutcome, commit_paths, discover};

/// The comment Pearl puts above lines it adds to a `.gitignore`.
const MARKER: &str = "# Pearl runtime state and scratch output";

/// Whether a line keeps disposable scratch or a record that grows with use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Disposable internal scratch; hidden under a `.pearl-*` name.
    Scratch,
    /// A record that grows with use; visible under a `pearl-*` name.
    Record,
}

/// A runtime file Pearl creates and the `.gitignore` line that covers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    /// A concrete path git can judge; the file itself need not exist.
    pub probe: &'static str,
    /// The line added to `.gitignore` when the probe is not ignored.
    pub line: &'static str,
    /// Which family the line belongs to.
    pub kind: Kind,
}

/// The files Pearl leaves in every repository it runs in.
///
/// Configuration paths are not in this list: a project may want to commit
/// its own settings.
pub const RULES: &[Rule] = &[
    Rule {
        probe: ".pearl-out-43/msg.txt",
        line: ".pearl-*",
        kind: Kind::Scratch,
    },
    Rule {
        probe: "pearl-log.jsonl",
        line: "pearl-log.jsonl",
        kind: Kind::Record,
    },
    Rule {
        probe: "pearl-log.before-fresh.20260101T000000.jsonl",
        line: "pearl-log.before-fresh.*.jsonl",
        kind: Kind::Record,
    },
    Rule {
        probe: "pearl-log.lock",
        line: "pearl-log.lock",
        kind: Kind::Record,
    },
    Rule {
        probe: "pearl-state.jsonl",
        line: "pearl-state.jsonl",
        kind: Kind::Record,
    },
    Rule {
        probe: "pearl-log.jsonl.idx",
        line: "pearl-*.jsonl.idx",
        kind: Kind::Record,
    },
    Rule {
        probe: "pearl-other.jsonl.state",
        line: "pearl-*.jsonl.state",
        kind: Kind::Record,
    },
    Rule {
        probe: "pearl-round-failures.jsonl",
        line: "pearl-round-failures.jsonl",
        kind: Kind::Record,
    },
];

/// The commit message Pearl writes when the human asks for a `.gitignore`
/// commit.
pub const COMMIT_MESSAGE: &str = "Ignore Pearl runtime files\n\n\
Pearl writes its conversation log, state and scratch directories in the\n\
tree it runs in. Let git ignore them so they do not look like untracked\n\
work or slip into a row's commit.";

/// One repository whose ignore rules leave Pearl's files visible to git.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    /// The repository's directory name, as a work line names it.
    pub name: String,
    /// The repository's top-level directory.
    pub root: PathBuf,
    /// The `.gitignore` the missing lines belong in.
    pub gitignore: PathBuf,
    /// The lines that repository's ignore rules do not cover.
    pub lines: Vec<&'static str>,
}

/// Whether git already ignores `probe` under `repo_root`.
///
/// `--no-index` makes the question about the ignore rules rather than about
/// whether the file happens to be tracked already, and `--quiet` turns the
/// answer into an exit status.
pub fn ignored(repo_root: &Path, probe: &str) -> bool {
    let out = crate::command()
        .arg("-C")
        .arg(repo_root)
        .args(["check-ignore", "--no-index", "--quiet", "--"])
        .arg(probe)
        .output();
    matches!(out, Ok(out) if out.status.success())
}

/// The repository at `root` and every submodule below it whose ignore rules
/// leave any of Pearl's runtime files visible to git.
pub fn missing(root: &Path) -> Vec<Missing> {
    let mut repos = Vec::new();
    let mut seen = HashSet::new();
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| String::from("root"));
    collect(&name, root, &mut seen, &mut repos);
    repos
        .into_iter()
        .filter_map(|(name, path)| {
            let lines: Vec<&'static str> = RULES
                .iter()
                .filter(|rule| !ignored(&path, rule.probe))
                .map(|rule| rule.line)
                .collect();
            (!lines.is_empty()).then(|| Missing {
                name,
                gitignore: path.join(".gitignore"),
                root: path,
                lines,
            })
        })
        .collect()
}

/// Walk one repository and its declared submodules, keeping each directory
/// once so a cycle in `.gitmodules` cannot loop.
fn collect(name: &str, path: &Path, seen: &mut HashSet<PathBuf>, out: &mut Vec<(String, PathBuf)>) {
    let root = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if !seen.insert(root.clone()) || discover(&root).is_none() {
        return;
    }
    out.push((name.to_string(), root.clone()));
    for (sub_name, sub_path) in crate::worktree::repositories(&root).into_iter().skip(1) {
        collect(&sub_name, &sub_path, seen, out);
    }
}

/// Append `lines` to `repo_root/.gitignore`, keeping every existing line.
/// Returns how many new lines were written; a line already present is not
/// written twice.
pub fn add(repo_root: &Path, lines: &[&str]) -> io::Result<usize> {
    let path = repo_root.join(".gitignore");
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let mut wanted: Vec<&str> = Vec::new();
    for line in lines {
        if !existing.lines().any(|have| have.trim() == *line) && !wanted.contains(line) {
            wanted.push(line);
        }
    }
    if wanted.is_empty() {
        return Ok(0);
    }
    let mut out = existing.clone();
    let has_marker = existing.contains(MARKER);
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        if !has_marker {
            out.push('\n');
        }
    }
    if !has_marker {
        out.push_str(MARKER);
        out.push('\n');
    }
    for line in &wanted {
        out.push_str(line);
        out.push('\n');
    }
    std::fs::write(&path, out)?;
    Ok(wanted.len())
}

/// Commit only `.gitignore` in `repo_root`, leaving any other staged or
/// unstaged work where it stands.
pub fn commit(repo_root: &Path) -> io::Result<CommitOutcome> {
    commit_paths(repo_root, COMMIT_MESSAGE, &[String::from(".gitignore")])
}

/// Check the launch root and its submodules, then ask the human on `input` /
/// `out` whether to add the missing lines and whether to commit each
/// `.gitignore` on its own. Declining either question changes nothing.
pub fn offer<R: BufRead, W: Write>(root: &Path, input: &mut R, out: &mut W) -> io::Result<()> {
    let gaps = missing(root);
    if gaps.is_empty() {
        return Ok(());
    }
    writeln!(
        out,
        "Pearl runtime files are not ignored in these repositories:"
    )?;
    for gap in &gaps {
        writeln!(
            out,
            "  {}  (missing: {})",
            gap.root.display(),
            gap.lines.join(", ")
        )?;
    }
    if !yes(
        input,
        out,
        "Add the missing lines to their .gitignore files? [y/N] ",
    )? {
        return Ok(());
    }
    let mut updated = Vec::new();
    for gap in &gaps {
        match add(&gap.root, &gap.lines) {
            Ok(n) if n > 0 => {
                writeln!(out, "updated {} (+{n} line(s))", gap.gitignore.display())?;
                updated.push(gap);
            }
            Ok(_) => {}
            Err(e) => writeln!(out, "could not update {}: {e}", gap.gitignore.display())?,
        }
    }
    if updated.is_empty() {
        return Ok(());
    }
    if !yes(
        input,
        out,
        "Commit each .gitignore change as its own commit? [y/N] ",
    )? {
        return Ok(());
    }
    for gap in updated {
        match commit(&gap.root) {
            Ok(CommitOutcome::Committed { head, .. }) => {
                writeln!(
                    out,
                    "committed .gitignore in {} ({})",
                    gap.root.display(),
                    &head[..head.len().min(7)]
                )?;
            }
            Ok(CommitOutcome::Empty) => {
                writeln!(out, "nothing to commit in {}", gap.root.display())?
            }
            Ok(CommitOutcome::Conflicts(paths)) => {
                writeln!(
                    out,
                    "not committed: {} has unmerged paths: {}",
                    gap.root.display(),
                    paths.join(", ")
                )?;
            }
            Err(e) => writeln!(
                out,
                "could not commit .gitignore in {}: {e}",
                gap.root.display()
            )?,
        }
    }
    Ok(())
}

/// Ask a yes/no question; an empty line, EOF or anything not `y`/`yes` is no.
fn yes<R: BufRead, W: Write>(input: &mut R, out: &mut W, question: &str) -> io::Result<bool> {
    write!(out, "{question}")?;
    out.flush()?;
    let mut said = String::new();
    let read = input.read_line(&mut said)?;
    if read == 0 {
        writeln!(out)?;
        return Ok(false);
    }
    let said = said.trim();
    Ok(said.eq_ignore_ascii_case("y") || said.eq_ignore_ascii_case("yes"))
}
