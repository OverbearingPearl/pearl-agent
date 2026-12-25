//! pearl-instructions --- the instructions a tree carries for the work in it.
//!
//! A tree says how its work is to be done in `AGENTS.md` files. The one at the
//! root speaks for the whole tree; one in a subdirectory speaks for the work
//! under it, and wins where the two disagree. Only files under the root the
//! work stands in are read: a worktree does not inherit the words of the check-
//! out above it, and the walk stops at a nested git checkout, because those
//! words describe a repo this launch was not given.
//!
//! Pearl keeps its own user-level file in its home (`PEARL_HOME`, or
//! `$HOME/.pearl`): words that hold for every project, said before the tree's
//! own and losing to them where the two disagree.

use std::path::{Path, PathBuf};

/// The name a tree's instructions are written under.
pub const NAME: &str = "AGENTS.md";

/// Directories that never carry instructions for the work, however deep the
/// walk goes.
const SKIP: &[&str] = &["target", "node_modules", "venv", "vendor"];

/// How many files are read, and how much of each: a tree's instructions are a
/// few paragraphs, and a file larger than this is a document rather than a
/// contract with the work.
const MAX_FILES: usize = 8;
const MAX_BYTES: usize = 8 * 1024;
/// The whole instruction block is capped too: eight files at the per-file cap
/// would still be a long document on every request. Kept bodies are charged
/// against this budget in the order they are said.
const MAX_TOTAL: usize = 16 * 1024;

/// The name the user-level file is said under: the ground says where the words
/// came from, and pearl's home is not under the root the work stands in.
pub const HOME_LABEL: &str = "~/.pearl/AGENTS.md (user-level, every project)";

/// One instruction file as it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Where the file stands, as the ground names it: relative to the root for
    /// a tree's file, and [`HOME_LABEL`] for the user-level one.
    pub path: PathBuf,
    /// What it says.
    pub words: String,
}

/// The user's home directory as the platform spells it.
///
/// On Unix that is `HOME`. On Windows `USERPROFILE` (or `HOMEDRIVE` +
/// `HOMEPATH`) is the native spelling; Git Bash and MSYS set `HOME` to a
/// POSIX path such as `/c/Users/Ada`, which a native Windows program cannot
/// open. Such a path is translated when it is the only answer.
pub fn user_home() -> Option<PathBuf> {
    user_home_from(&|name| std::env::var_os(name))
}

/// Where pearl keeps its own files: `PEARL_HOME` when it is set, and
/// `<home>/.pearl` otherwise -- the directory `pearl` keeps its config in.
pub fn home() -> Option<PathBuf> {
    home_from(&|name| std::env::var_os(name))
}

fn home_from(get: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    if let Some(p) = get("PEARL_HOME").filter(|p| !p.is_empty()) {
        return Some(to_path(p));
    }
    Some(user_home_from(get)?.join(".pearl"))
}

fn user_home_from(get: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(home) = get("USERPROFILE").and_then(native_home) {
            return Some(home);
        }
        if let (Some(drive), Some(path)) = (get("HOMEDRIVE"), get("HOMEPATH")) {
            let mut combined = drive;
            combined.push(path);
            if let Some(home) = native_home(combined) {
                return Some(home);
            }
        }
        get("HOME").and_then(native_home)
    }
    #[cfg(not(windows))]
    {
        get("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
    }
}

/// Translate an environment value into a path this platform can open.
fn to_path(value: std::ffi::OsString) -> PathBuf {
    #[cfg(windows)]
    {
        let text = value.to_string_lossy();
        if let Some(translated) = msys_to_windows(&text) {
            return PathBuf::from(translated);
        }
    }
    PathBuf::from(value)
}

/// A home must be an absolute native path: a POSIX `/c/Users/...` is
/// translated first, and anything still lacking a drive or UNC prefix is not
/// a Windows home at all.
#[cfg(windows)]
fn native_home(value: std::ffi::OsString) -> Option<PathBuf> {
    if value.is_empty() {
        return None;
    }
    let path = to_path(value);
    matches!(
        path.components().next(),
        Some(std::path::Component::Prefix(_))
    )
    .then_some(path)
}

/// Turn the POSIX spelling Git Bash and MSYS give a drive path into the
/// native one. Only `/<drive>/...` and `/cygdrive/<drive>/...` are translated;
/// a path that names no single drive is left for the OS to judge.
#[cfg(windows)]
fn msys_to_windows(text: &str) -> Option<String> {
    let rest = text
        .trim()
        .strip_prefix("/cygdrive/")
        .or_else(|| text.trim().strip_prefix('/'))?;
    let (drive, tail) = rest.split_once('/').unwrap_or((rest, ""));
    if drive.len() != 1 || !drive.as_bytes()[0].is_ascii_alphabetic() {
        return None;
    }
    let drive = drive.to_ascii_uppercase();
    if tail.is_empty() {
        Some(format!("{drive}:\\"))
    } else {
        Some(format!("{drive}:\\{}", tail.replace('/', "\\")))
    }
}

/// The user-level file: `<home>/AGENTS.md`, read the same way a tree's files
/// are.
pub fn home_found(home: &Path) -> Option<Found> {
    let words = read_words(home)?;
    Some(Found {
        path: PathBuf::from(HOME_LABEL),
        words,
    })
}

/// The instruction files under `root`, the one at the root first and the ones
/// nearer the work after it.
pub fn discover(root: &Path) -> Vec<Found> {
    let mut found = Vec::new();
    walk(root, Path::new(""), &mut found);
    found
}

/// The block the ground carries, or nothing at all when the tree says nothing.
pub fn block(root: &Path) -> String {
    block_for(home().as_deref(), root)
}

/// The same block, with pearl's home named rather than looked up, so a story
/// states both sides without depending on the machine it runs on.
pub fn block_for(home: Option<&Path>, root: &Path) -> String {
    let user = home.and_then(home_found);
    let tree = discover(root);
    if user.is_none() && tree.is_empty() {
        return String::new();
    }

    // A body repeated in more than one file says nothing new. Keep the first
    // copy (the user-level file, then the root, then the nearer files) and
    // charge only kept bodies against the whole-block budget.
    let mut seen: Vec<String> = Vec::new();
    let mut left = MAX_TOTAL;
    let mut keep = |file: Found| -> Option<Found> {
        if seen.iter().any(|words| words == &file.words) {
            return None;
        }
        if file.words.len() > left {
            return None;
        }
        left -= file.words.len();
        seen.push(file.words.clone());
        Some(file)
    };
    let user = user.and_then(&mut keep);
    let tree: Vec<Found> = tree.into_iter().filter_map(&mut keep).collect();
    if user.is_none() && tree.is_empty() {
        return String::new();
    }

    let mut said = String::new();
    if let Some(file) = user {
        said.push_str(
            "\n\nInstructions kept for every project in pearl's own home, each under \
             the file it came from. They are part of every task; words nearer the \
             work win where two disagree.",
        );
        said.push_str(&format!("\n\n--- {}\n{}", file.path.display(), file.words));
    }
    if !tree.is_empty() {
        said.push_str(
            "\n\nInstructions this tree carries for the work in it, each under the \
             file it came from. They are part of the task: a file nearer the work \
             wins where two disagree.",
        );
        for file in tree {
            said.push_str(&format!("\n\n--- {}\n{}", file.path.display(), file.words));
        }
    }
    said
}

fn walk(root: &Path, rel: &Path, found: &mut Vec<Found>) {
    if found.len() >= MAX_FILES {
        return;
    }
    let dir = root.join(rel);
    if let Some(words) = read_words(&dir) {
        let mut path = rel.join(NAME);
        // A path in the ground is always written with `/`, so the words read
        // the same on Windows as on the other platforms.
        if cfg!(windows) {
            path = PathBuf::from(path.to_string_lossy().replace('\\', "/"));
        }
        found.push(Found { path, words });
    }
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let mut dirs: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .file_type()
                .map(|kind| kind.is_dir() && !kind.is_symlink())
                .unwrap_or(false)
        })
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.') && !SKIP.contains(&name.as_str()))
        .collect();
    dirs.sort();
    for name in dirs {
        let child = rel.join(name);
        // A nested checkout -- submodule, worktree or separate repository -- is
        // a tree of its own. Its AGENTS.md speaks for that tree, not for the
        // launch root, and a superproject row that reads sibling repos' words
        // pays for them on every request and answers the wrong contract.
        if root.join(&child).join(".git").exists() {
            continue;
        }
        walk(root, &child, found);
    }
}

/// The words of `<dir>/AGENTS.md`, or nothing when there is no file or it
/// says nothing.
fn read_words(dir: &Path) -> Option<String> {
    let words = std::fs::read_to_string(dir.join(NAME)).ok()?;
    let words = words
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .trim()
        .to_string();
    if words.is_empty() {
        return None;
    }
    Some(clip(words))
}

/// Cut a file at a character boundary, saying that it was cut.
fn clip(words: String) -> String {
    if words.len() <= MAX_BYTES {
        return words;
    }
    let mut cut = MAX_BYTES;
    while cut > 0 && !words.is_char_boundary(cut) {
        cut -= 1;
    }
    format!(
        "{}\n\n(the rest of this file was not read: it is longer than the ground carries)",
        &words[..cut]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use tempfile::TempDir;

    fn env_of(
        pairs: &'static [(&'static str, &'static str)],
    ) -> impl Fn(&str) -> Option<std::ffi::OsString> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| std::ffi::OsString::from(*value))
        }
    }

    #[cfg(windows)]
    #[rstest]
    fn given_an_msys_home_and_a_userprofile_when_the_home_is_resolved_then_userprofile_wins() {
        let get = env_of(&[("USERPROFILE", r"C:\Users\Ada"), ("HOME", "/c/Users/Ada")]);
        assert_eq!(
            home_from(&get),
            Some(PathBuf::from(r"C:\Users\Ada").join(".pearl"))
        );
    }

    #[cfg(windows)]
    #[rstest]
    fn given_only_an_msys_home_when_the_home_is_resolved_then_the_drive_is_translated() {
        let get = env_of(&[("HOME", "/c/Users/Ada")]);
        assert_eq!(user_home_from(&get), Some(PathBuf::from(r"C:\Users\Ada")));
    }

    #[cfg(not(windows))]
    #[rstest]
    fn given_a_unix_home_when_it_is_resolved_then_home_is_used_and_userprofile_is_not() {
        let get = env_of(&[("HOME", "/home/ada"), ("USERPROFILE", r"C:\Users\Ada")]);
        assert_eq!(user_home_from(&get), Some(PathBuf::from("/home/ada")));
    }

    #[rstest]
    fn given_a_tree_with_no_instructions_when_it_is_read_then_the_ground_says_nothing() {
        let dir = TempDir::new().unwrap();
        assert_eq!(block(dir.path()), "");
    }

    #[rstest]
    fn given_a_tree_with_instructions_when_it_is_read_then_the_file_at_the_root_comes_first_and_the_nearer_one_after()
     {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join(NAME), "run the suite before you answer\n").unwrap();
        std::fs::create_dir_all(dir.path().join("crates/x")).unwrap();
        std::fs::write(
            dir.path().join("crates/x").join(NAME),
            "this crate is edition 2024\r\n",
        )
        .unwrap();

        let found = discover(dir.path());
        let paths: Vec<String> = found.iter().map(|f| f.path.display().to_string()).collect();
        assert_eq!(paths, ["AGENTS.md", "crates/x/AGENTS.md"]);
        assert_eq!(found[1].words, "this crate is edition 2024");

        let said = block(dir.path());
        let root_at = said.find("run the suite before you answer").unwrap();
        let near_at = said.find("this crate is edition 2024").unwrap();
        assert!(
            root_at < near_at,
            "the nearer file is not after the root one: {said}"
        );
    }

    #[rstest]
    fn given_nested_repositories_when_the_tree_is_read_then_only_this_tree_speaks() {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join(NAME), "root words").unwrap();
        std::fs::create_dir_all(dir.path().join("crates/x")).unwrap();
        std::fs::write(dir.path().join("crates/x").join(NAME), "same tree words").unwrap();

        // A sibling repository and a linked worktree are separate trees: their
        // `.git` is a directory and a file respectively.
        std::fs::create_dir_all(dir.path().join("sibling/.git")).unwrap();
        std::fs::write(dir.path().join("sibling").join(NAME), "sibling repo words").unwrap();
        std::fs::create_dir_all(dir.path().join("worktree")).unwrap();
        std::fs::write(dir.path().join("worktree/.git"), "gitdir: elsewhere\n").unwrap();
        std::fs::write(dir.path().join("worktree").join(NAME), "linked repo words").unwrap();

        let paths: Vec<String> = discover(dir.path())
            .iter()
            .map(|f| f.path.display().to_string())
            .collect();
        assert_eq!(paths, ["AGENTS.md", "crates/x/AGENTS.md"]);

        let said = block(dir.path());
        assert!(
            said.contains("root words"),
            "the root words are missing: {said}"
        );
        assert!(
            said.contains("same tree words"),
            "a nested directory in the same tree is missing: {said}"
        );
        assert!(
            !said.contains("sibling repo words"),
            "a sibling repo spoke: {said}"
        );
        assert!(
            !said.contains("linked repo words"),
            "a linked worktree spoke: {said}"
        );
    }

    #[rstest]
    fn given_an_empty_instruction_file_when_it_is_read_then_it_is_not_said() {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join(NAME), "  \n\r\n").unwrap();
        assert!(discover(dir.path()).is_empty());
        assert_eq!(block(dir.path()), "");
    }

    #[rstest]
    fn given_a_tree_whose_instructions_sit_in_a_skipped_directory_when_it_is_read_then_they_are_not_read()
     {
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("target/debug")).unwrap();
        std::fs::write(dir.path().join("target/debug").join(NAME), "build output").unwrap();
        std::fs::create_dir_all(dir.path().join(".git")).unwrap();
        std::fs::write(dir.path().join(".git").join(NAME), "not instructions").unwrap();
        assert!(discover(dir.path()).is_empty());
    }

    #[rstest]
    fn given_a_user_level_file_and_a_silent_tree_when_the_ground_is_written_then_the_user_level_words_are_said()
     {
        let home = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        std::fs::write(home.path().join(NAME), "answer in the human's tongue\r\n").unwrap();

        let said = block_for(Some(home.path()), root.path());

        assert!(
            said.contains("answer in the human's tongue"),
            "the user-level file was not said: {said}"
        );
        assert!(
            said.contains(HOME_LABEL),
            "the user-level file is not named: {said}"
        );
        assert!(
            !said.contains("Instructions this tree carries"),
            "a silent tree was given words: {said}"
        );
    }

    #[rstest]
    fn given_user_level_and_root_instructions_when_the_ground_is_written_then_the_tree_speaks_after_the_user_level_one()
     {
        let home = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        std::fs::write(home.path().join(NAME), "user words").unwrap();
        std::fs::write(root.path().join(NAME), "root words").unwrap();

        let said = block_for(Some(home.path()), root.path());

        let user_at = said
            .find("user words")
            .expect("the user-level file was not read");
        let root_at = said.find("root words").expect("the root file was not read");
        assert!(
            user_at < root_at,
            "the tree does not speak after the user-level file: {said}"
        );
    }

    #[rstest]
    fn given_no_user_level_file_when_the_ground_is_written_then_nothing_is_said_about_user_level() {
        let home = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();

        assert_eq!(home_found(home.path()), None);
        assert_eq!(block_for(Some(home.path()), root.path()), "");
        assert_eq!(block_for(None, root.path()), "");
    }

    #[rstest]
    fn given_identical_instructions_in_two_files_when_the_ground_is_written_then_they_are_said_once()
     {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join(NAME), "run the suite before you answer\n").unwrap();
        std::fs::create_dir_all(dir.path().join("crates/x")).unwrap();
        std::fs::write(
            dir.path().join("crates/x").join(NAME),
            "run the suite before you answer\r\n",
        )
        .unwrap();

        let said = block(dir.path());

        assert_eq!(
            said.matches("run the suite before you answer").count(),
            1,
            "a repeated body was sent twice: {said}"
        );
        assert!(said.contains("AGENTS.md"));
    }

    #[rstest]
    fn given_many_large_instruction_files_when_the_ground_is_written_then_the_block_stays_bounded()
    {
        let dir = TempDir::new().unwrap();
        for n in 0..3 {
            let sub = if n == 0 {
                dir.path().to_path_buf()
            } else {
                dir.path().join(format!("crates/x{n}"))
            };
            std::fs::create_dir_all(&sub).unwrap();
            std::fs::write(sub.join(NAME), format!("{n}").repeat(MAX_BYTES)).unwrap();
        }

        let said = block(dir.path());

        let bodies = MAX_BYTES * 2;
        assert!(
            said.len() < bodies + 1024,
            "the whole instruction block exceeded its budget: {} bytes",
            said.len()
        );
        assert!(!said.contains(&"2".repeat(MAX_BYTES)), "a third body fit");
    }
}
