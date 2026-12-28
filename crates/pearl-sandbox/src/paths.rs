//! How this platform says two spellings name one path.
//!
//! The sandbox hands ACLs to Windows by name. A cache listed once as
//! `C:\Users\Ada\.cargo` and once as `\\?\C:\Users\Ada\.cargo` is the same
//! directory; writing two ACLs for it is wasted work. A repository's main
//! worktree versus a linked worktree must also be told apart despite the
//! drive letter and separator spelling.

use std::path::Path;

/// The path's key, from the one home for it in `pearl-core`. Trailing
/// separators go there too, so `C:\work\repo\` and `c:/work/repo` agree.
fn key_path(path: &Path) -> String {
    pearl_core::paths::key(&path.to_string_lossy())
}

/// Whether two paths name one directory. Existing paths are resolved first so
/// a symlink or an 8.3 short name reaches the same answer as the long name.
pub(crate) fn same(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let a = real(a);
    let b = real(b);
    #[cfg(windows)]
    {
        key_path(&a) == key_path(&b)
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

/// Whether `path` is `base` itself or lies below it.
pub(crate) fn is_under(path: &Path, base: &Path) -> bool {
    let path = key_path(path);
    let base = key_path(base);
    if base.is_empty() {
        return false;
    }
    if path == base {
        return true;
    }
    path.strip_prefix(&base).is_some_and(|rest| {
        #[cfg(windows)]
        {
            rest.starts_with('\\')
        }
        #[cfg(not(windows))]
        {
            rest.starts_with('/')
        }
    })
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
