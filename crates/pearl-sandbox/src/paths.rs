//! How this platform says two spellings name one path.
//!
//! The sandbox hands ACLs to Windows by name. A cache listed once as
//! `C:\Users\Ada\.cargo` and once as `\\?\C:\Users\Ada\.cargo` is the same
//! directory; writing two ACLs for it is wasted work. A repository's main
//! worktree versus a linked worktree must also be told apart despite the
//! drive letter and separator spelling.

use std::path::Path;

/// The key two spellings of one Windows path share: separators unified, the
/// `\\?\` extended prefix dropped, and the name case-folded. On Unix this
/// leaves the text alone, because case and backslash are part of the name.
pub(crate) fn key(text: &str) -> String {
    #[cfg(windows)]
    {
        let mut text = text.trim_start_matches("./").to_string();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            text = format!(r"\\{rest}");
        } else if let Some(rest) = text.strip_prefix(r"\\?\") {
            text = rest.to_string();
        }
        text.replace('/', "\\").to_lowercase()
    }
    #[cfg(not(windows))]
    {
        text.to_string()
    }
}

fn trimmed(mut key: String) -> String {
    #[cfg(windows)]
    {
        while key.len() > 3 && key.ends_with('\\') {
            key.pop();
        }
    }
    #[cfg(not(windows))]
    {
        while key.len() > 1 && key.ends_with('/') {
            key.pop();
        }
    }
    key
}

pub(crate) fn key_path(path: &Path) -> String {
    trimmed(key(&path.to_string_lossy()))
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
