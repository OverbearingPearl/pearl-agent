//! pearl-instructions --- the instructions a tree carries for the work in it.
//!
//! A tree says how its work is to be done in `AGENTS.md` files. The one at the
//! root speaks for the whole tree; one in a subdirectory speaks for the work
//! under it, and wins where the two disagree. Only files under the root the
//! work stands in are read: a worktree does not inherit the words of the check-
//! out above it, because those words describe a tree this launch was not given.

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
const MAX_BYTES: usize = 32 * 1024;

/// One instruction file as it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Where the file stands, relative to the root the work is in.
    pub path: PathBuf,
    /// What it says.
    pub words: String,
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
    let found = discover(root);
    if found.is_empty() {
        return String::new();
    }
    let mut said = String::from(
        "\n\nInstructions this tree carries for the work in it, each under the \
         file it came from. They are part of the task: a file nearer the work \
         wins where two disagree.",
    );
    for file in found {
        said.push_str(&format!("\n\n--- {}\n{}", file.path.display(), file.words));
    }
    said
}

fn walk(root: &Path, rel: &Path, found: &mut Vec<Found>) {
    if found.len() >= MAX_FILES {
        return;
    }
    let dir = root.join(rel);
    let file = dir.join(NAME);
    if let Ok(words) = std::fs::read_to_string(&file) {
        let words = words
            .trim_start_matches('\u{feff}')
            .replace("\r\n", "\n")
            .trim()
            .to_string();
        if !words.is_empty() {
            found.push(Found {
                path: rel.join(NAME),
                words: clip(words),
            });
        }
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
        walk(root, &rel.join(name), found);
    }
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
}
