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
        let path = pearl_core::paths::key(&path.to_string_lossy());
        let root = pearl_core::paths::key(&root.to_string_lossy());
        if root.is_empty() || !path.starts_with(&root) {
            return None;
        }
        let tail = &path[root.len()..];
        if tail.is_empty() {
            return Some(PathBuf::new());
        }
        return tail.strip_prefix('\\').map(PathBuf::from);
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
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_case_and_backslash_stay_significant() {
        assert!(!same_rel(Path::new("Crates/a"), Path::new("crates/a")));
        assert!(!under(Path::new(r"crates\x"), Path::new("crates")));
    }
}
