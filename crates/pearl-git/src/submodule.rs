//! submodule --- the repository topology around a checkout: a superproject,
//! its submodules, nested submodules, and the routing names a task uses for
//! them.
//!
//! This sits beside `worktree`: `worktree` owns branches, checkouts, commits
//! and merges; `submodule` owns which repository a task means when several
//! repositories are reachable from one launch root.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::worktree::{git, text};

/// Which submodule repositories a task text names, as indices into `repos`
/// (the repository the scan started from is index 0 and is never returned). A
/// task names one by its declared name, by its path under that repository, or
/// by the path of a submodule whose working directory sits outside it.
pub fn named_submodules(repos: &[(String, PathBuf)], text: &str) -> Vec<usize> {
    if repos.len() <= 1 {
        return Vec::new();
    }
    let root = &repos[0].1;
    let lower = text.to_lowercase().replace('\\', "/");
    let mut hits = Vec::new();
    for (i, (name, path)) in repos.iter().enumerate().skip(1) {
        let name = name.to_lowercase();
        let by_name = mentions_at_boundary(&lower, &name);
        let by_path = path_candidates(root, path)
            .iter()
            .any(|candidate| mentions_at_boundary(&lower, candidate));
        if by_name || by_path {
            hits.push(i);
        }
    }
    hits
}

/// Whether `text` names the repository at `path` (known as `name`), using
/// any spelling a task may write: its declared name, its directory basename,
/// or a path relative to `root` -- including `../` forms, interior suffixes
/// and the absolute path. Matching respects identifier boundaries, so
/// `parser` never matches inside `parser-core` and `libs/sub` never matches
/// inside `libs/sub2`.
pub fn names_repo(root: &Path, name: &str, path: &Path, text: &str) -> bool {
    let lower = text.to_lowercase().replace('\\', "/");
    let name = name.to_lowercase();
    if !name.is_empty() && mentions_at_boundary(&lower, &name) {
        return true;
    }
    if let Some(base) = path.file_name() {
        let base = base.to_string_lossy().to_lowercase();
        if !base.is_empty() && mentions_at_boundary(&lower, &base) {
            return true;
        }
    }
    path_candidates(root, path)
        .iter()
        .any(|candidate| mentions_at_boundary(&lower, candidate))
}

/// The path or command in `text` that names work in the origin repository
/// itself, if any, as the token the task wrote.
///
/// A task that drives the origin repository -- runs a script at its root or
/// edits a file there -- names submodules as arguments or subjects without
/// standing inside them. Routing on those names alone would move or fan the
/// row onto the submodules, and the script would never run where it lives.
/// So this looks for a token that resolves on disk to an existing file in the
/// origin checkout, or to an existing path written with a separator, outside
/// every submodule repository. That is a fact about the checkout, not a guess
/// about the words: a bare submodule name resolves inside that submodule and
/// is not origin work, a path inside a submodule stays the submodule's, and a
/// token that names nothing on disk is left to the ordinary submodule scan.
pub fn names_origin_work(repos: &[(String, PathBuf)], text: &str) -> Option<String> {
    let (_, root) = repos.first()?;
    let root = crate::paths::real(root);
    let submodules: Vec<PathBuf> = repos
        .iter()
        .skip(1)
        .map(|(_, path)| crate::paths::real(path))
        .collect();
    for token in path_tokens(text) {
        let Ok(resolved) = std::fs::canonicalize(root.join(&token)) else {
            continue;
        };
        if !resolved.starts_with(&root) {
            continue;
        }
        if submodules
            .iter()
            .any(|sub| resolved == *sub || resolved.starts_with(sub))
        {
            continue;
        }
        let written_as_path = token.contains('/') || token.contains('\\');
        if resolved.is_file() || written_as_path {
            return Some(token);
        }
    }
    None
}

/// The runs of path letters a task text can name a file with: ASCII letters,
/// digits, `_`, `-`, `.`, `/` and `\\`. Written without CJK or shell
/// punctuation, so a path named inside a sentence written without spaces
/// around it is still one token and a backtick or comma is never part of it.
fn path_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '\\') {
            at.push(c);
        } else {
            push_token(&mut out, &mut at);
        }
    }
    push_token(&mut out, &mut at);
    out
}

fn push_token(out: &mut Vec<String>, at: &mut String) {
    let token = at.trim_end_matches('.').to_string();
    at.clear();
    if token.is_empty() || token == "." || token == ".." {
        return;
    }
    if !token.chars().any(|c| c.is_ascii_alphanumeric()) {
        return;
    }
    out.push(token);
}

/// The path spellings a task may use to name `path`. Inside the superproject
/// that is the relative path; outside it we also try the relative `../...`
/// form and interior suffixes such as `libs/tks` so a task never has to write
/// the whole absolute path.
pub fn path_candidates(root: &Path, path: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rel) = path.strip_prefix(root) {
        let rel = rel.to_string_lossy().replace('\\', "/").to_lowercase();
        if !rel.is_empty() {
            out.push(rel);
        }
        return out;
    }
    let full = path.to_string_lossy().replace('\\', "/").to_lowercase();
    let trimmed = full.trim_start_matches('/').to_string();
    if !trimmed.is_empty() {
        out.push(trimmed.clone());
    }
    // A `../relative` spelling computed from the two absolute paths.
    let root_parts: Vec<String> = root
        .to_string_lossy()
        .replace('\\', "/")
        .split('/')
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    let path_parts: Vec<String> = path
        .to_string_lossy()
        .replace('\\', "/")
        .split('/')
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    let common = root_parts
        .iter()
        .zip(path_parts.iter())
        .take_while(|(a, b)| a == b)
        .count();
    if common < root_parts.len() && common < path_parts.len() {
        let mut relative = String::new();
        for _ in common..root_parts.len() {
            relative.push_str("../");
        }
        relative.push_str(&path_parts[common..].join("/"));
        let relative = relative.to_lowercase();
        if !relative.is_empty() {
            out.push(relative.clone());
            if let Some(stripped) = relative.strip_prefix("../") {
                out.push(stripped.to_string());
            }
        }
    }
    // Interior two-component suffixes (or longer) of an absolute outside path.
    let parts: Vec<&str> = trimmed.split('/').filter(|part| !part.is_empty()).collect();
    for start in 0..parts.len().saturating_sub(1) {
        let suffix = parts[start..].join("/");
        if !suffix.is_empty() && !out.contains(&suffix) {
            out.push(suffix);
        }
    }
    out
}

/// Whether `haystack` mentions `needle` without running into a neighbouring
/// identifier character. This keeps `parser` from matching inside
/// `parser-core` and `libs/sub` from matching inside `libs/sub2`, while a
/// trailing `/` still lets a submodule path match a file below it. Only ASCII
/// counts as an identifier character, so a submodule named inside a sentence
/// written without spaces around it (`是不是pearl-text/pearl-vim的bug`) is still
/// named.
pub fn mentions_at_boundary(haystack: &str, needle: &str) -> bool {
    pearl_core::mentions(haystack, needle, is_identifier_char)
}

fn is_identifier_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// The repositories a launch can cut a work line from: the superproject's
/// root, then every submodule declared in `.gitmodules`, recursively through
/// nested submodules. Paths are absolute so a line always cuts from the
/// repository it names, never from whichever checkout happens to be the launch
/// root. A submodule directory may live outside the superproject directory
/// (a `../libs/tks` path in `.gitmodules`); it is still discovered. Each
/// repository is visited once, which also breaks any `.gitmodules` cycle.
pub fn repositories(root: &Path) -> Vec<(String, PathBuf)> {
    let root = crate::paths::real(root);
    let root_name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| String::from("root"));
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    seen.insert(root.clone());
    out.push((root_name, root.clone()));
    discover_submodules(&root, &mut out, &mut seen, 0);
    out
}

fn discover_submodules(
    repo: &Path,
    out: &mut Vec<(String, PathBuf)>,
    seen: &mut HashSet<PathBuf>,
    depth: usize,
) {
    if depth > 32 {
        return;
    }
    let modules = repo.join(".gitmodules");
    if !modules.is_file() {
        return;
    }
    let file = modules.to_string_lossy().to_string();
    let Ok(out_git) = git(
        repo,
        &[
            "config",
            "-f",
            &file,
            "--get-regexp",
            r"^submodule\..*\.path$",
        ],
    ) else {
        return;
    };
    for line in text(&out_git).lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let Some(rel) = parts.next() else { continue };
        let name = key
            .strip_prefix("submodule.")
            .and_then(|k| k.strip_suffix(".path"))
            .unwrap_or(rel);
        let name = name.rsplit('/').next().unwrap_or(name).to_string();
        let path = repo.join(rel);
        let Ok(canonical) = std::fs::canonicalize(&path) else {
            continue;
        };
        if !canonical.is_dir() || !seen.insert(canonical.clone()) {
            continue;
        }
        out.push((name, canonical.clone()));
        discover_submodules(&canonical, out, seen, depth + 1);
    }
}

/// Paths recorded as gitlinks (submodule pointers) in this repository.
pub fn gitlink_paths(root: &Path) -> Vec<String> {
    gitlinks(root)
}

fn gitlinks(root: &Path) -> Vec<String> {
    let Ok(out) = git(root, &["ls-files", "--stage", "-z"]) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter_map(|entry| {
            let (meta, path) = entry.split_once('\t')?;
            meta.starts_with("160000 ").then(|| path.to_string())
        })
        .collect()
}

/// The submodule paths recorded by a repository's `.gitmodules`, read once
/// per root.
pub fn submodule_paths(repo_root: &Path) -> Vec<String> {
    static PATHS: OnceLock<Mutex<HashMap<PathBuf, Vec<String>>>> = OnceLock::new();
    let cache = PATHS.get_or_init(|| Mutex::new(HashMap::new()));
    let key = repo_root.to_path_buf();
    if let Ok(paths) = cache.lock()
        && let Some(found) = paths.get(&key)
    {
        return found.clone();
    }
    let mut found = Vec::new();
    if let Ok(body) = std::fs::read_to_string(repo_root.join(".gitmodules")) {
        for line in body.lines() {
            let line = line.trim();
            if let Some((key, value)) = line.split_once('=')
                && key.trim() == "path"
            {
                let path = value.trim();
                if !path.is_empty() {
                    found.push(path.to_string());
                }
            }
        }
    }
    if !found.is_empty()
        && let Ok(mut paths) = cache.lock()
    {
        paths.insert(key, found.clone());
    }
    found
}
