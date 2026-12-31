//! How this platform compares paths the tools receive.
//!
//! A model reads a Windows path out of `pwd` and writes it back, or names a
//! file with forward slashes while the filesystem uses backslashes, or uses a
//! different case for a directory. The filesystem treats those as one place;
//! a string comparison would call them different files and hide the work.

pub(crate) fn same_rel(a: &std::path::Path, b: &std::path::Path) -> bool {
    pearl_core::paths::same_rel(a, b)
}

/// Whether `path` is `base` itself or lies below it.
pub(crate) fn under(path: &std::path::Path, base: &std::path::Path) -> bool {
    pearl_core::paths::is_under(path, base)
}

/// Whether two relative paths are on the same line of discovery: one holds
/// the other.
pub(crate) fn related(a: &std::path::Path, b: &std::path::Path) -> bool {
    pearl_core::paths::related(a, b)
}

/// The platform spelling of a path with the `\\?\` prefix and any `./` lead
/// removed and the separators unified, keeping the case it was written in.
#[cfg(windows)]
fn plain_spelling(text: &str) -> String {
    let mut text = text.trim_start_matches("./").to_string();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        text = format!(r"\\{rest}");
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        text = rest.to_string();
    }
    text.replace('/', "\\")
}

/// Strip `root` from an absolute `path` using the platform's spelling rules.
///
/// An exact prefix wins first, so Unix behaves exactly as before. On Windows
/// a drive letter in another case, `/` instead of `\`, or a `\\?\` prefix
/// still names the same tree.
pub(crate) fn strip_root(
    path: &std::path::Path,
    root: &std::path::Path,
) -> Option<std::path::PathBuf> {
    if let Ok(inside) = path.strip_prefix(root) {
        return Some(inside.to_path_buf());
    }
    #[cfg(windows)]
    {
        use std::path::PathBuf;
        // The key folds case, unifies separators and drops `\\?\`, so it is
        // what finds the prefix. The tail is then cut out of the original
        // spelling: returning the folded text would hand the model
        // `src\main.rs` for a file actually called `Src\Main.rs`.
        let key = pearl_core::paths::key;
        let seen = plain_spelling(&path.to_string_lossy());
        let root_seen = plain_spelling(&root.to_string_lossy());
        let folded: Vec<char> = seen.to_lowercase().chars().collect();
        let root_key: Vec<char> = key(&root_seen).chars().collect();
        if root_key.is_empty() || !folded.starts_with(&root_key) {
            return None;
        }
        if folded.len() == root_key.len() {
            return Some(PathBuf::new());
        }
        // A fold that changed the character count (some scripts expand) would
        // misplace the cut; the folded tail is still the right answer there.
        let rest = if seen.chars().count() == folded.len() {
            String::from_iter(seen.chars().skip(root_key.len()))
        } else {
            String::from_iter(folded.iter().skip(root_key.len()).copied())
        };
        // The prefix has to end at a separator. `C:\work\repo` is a string
        // prefix of `C:\work\repo2`, and cutting there would hand the model a
        // relative name (`2\file`) for a file that is not in the root at all.
        // A drive root (`C:\`) already ends at one and owes no separator of
        // its own.
        let rest = if root_seen.ends_with('\\') {
            rest.strip_prefix('\\').unwrap_or(&rest)
        } else {
            rest.strip_prefix('\\')?
        };
        return Some(PathBuf::from(rest));
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{related, same_rel, strip_root, under};

    #[test]
    fn child_paths_are_under_their_parent_and_siblings_are_not() {
        assert!(under(Path::new("crates/pearl-tools"), Path::new("crates")));
        assert!(!under(Path::new("crates2/x"), Path::new("crates")));
        assert!(related(Path::new("crates/a"), Path::new("crates")));
        assert!(same_rel(Path::new("crates/a"), Path::new("crates/a")));
    }

    #[test]
    fn an_absolute_path_inside_the_root_is_stripped() {
        assert_eq!(
            strip_root(Path::new("/work/repo/src/main.rs"), Path::new("/work/repo")),
            Some(Path::new("src/main.rs").to_path_buf())
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_spellings_of_one_path_match() {
        assert!(same_rel(
            Path::new(r"crates\pearl-tools\src"),
            Path::new("crates/pearl-tools/src")
        ));
        assert_eq!(
            strip_root(
                Path::new(r"\\?\c:\Work\Repo\src\main.rs"),
                Path::new(r"C:\work\repo")
            ),
            Some(Path::new(r"src\main.rs").to_path_buf())
        );
        assert_eq!(
            strip_root(Path::new(r"C:\work\repo\"), Path::new(r"C:\work\repo")),
            Some(PathBuf::new())
        );
        // A sibling whose name merely starts with the root's is outside it:
        // cutting the prefix at a non-separator is what made `repo2` look
        // like a directory inside `repo`.
        assert_eq!(
            strip_root(
                Path::new(r"C:\work\repo2\src\main.rs"),
                Path::new(r"C:\work\repo")
            ),
            None
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_case_and_backslash_stay_significant() {
        assert!(!same_rel(Path::new("Crates/a"), Path::new("crates/a")));
        assert!(!under(Path::new(r"crates\x"), Path::new("crates")));
    }
}
