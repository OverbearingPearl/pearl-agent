//! How this platform says two spellings name one path.
//!
//! The sandbox hands ACLs to Windows by name. A cache listed once as
//! `C:\Users\Ada\.cargo` and once as `\\?\C:\Users\Ada\.cargo` is the same
//! directory; writing two ACLs for it is wasted work. A repository's main
//! worktree versus a linked worktree must also be told apart despite the
//! drive letter and separator spelling.

use std::path::Path;

/// Whether two paths name one directory, from the one home for the
/// comparison in `pearl-core`.
pub(crate) fn same(a: &Path, b: &Path) -> bool {
    pearl_core::paths::same(a, b)
}

/// The resolved path, or the path itself when it cannot be resolved.
pub(crate) use pearl_core::paths::real;

/// Whether `path` is `base` itself or lies below it.
pub(crate) fn is_under(path: &Path, base: &Path) -> bool {
    pearl_core::paths::is_under(path, base)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{is_under, same};

    #[test]
    fn a_child_is_under_its_parent_but_a_sibling_prefix_is_not() {
        assert!(is_under(
            Path::new("/work/repo/sub"),
            Path::new("/work/repo")
        ));
        assert!(!is_under(Path::new("/work/repo2"), Path::new("/work/repo")));
        assert!(same(Path::new("/work/repo/"), Path::new("/work/repo")));
    }

    #[cfg(windows)]
    #[test]
    fn windows_spellings_name_one_directory() {
        assert!(same(
            Path::new(r"C:\work\repo\"),
            Path::new(r"c:/work/repo")
        ));
        assert!(is_under(
            Path::new(r"\\?\C:\work\repo\sub"),
            Path::new(r"c:/work/repo")
        ));
    }
}
