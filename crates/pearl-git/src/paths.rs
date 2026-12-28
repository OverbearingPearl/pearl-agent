//! How this platform says two spellings name one path.
//!
//! git reports repository-relative names with forward slashes, the Windows
//! filesystem and `canonicalize` hand back backslashes and `\\?\` prefixes,
//! and a model may write either. The filesystem treats them as one place;
//! string equality does not.

use std::borrow::Cow;
use std::path::Path;

pub(crate) use pearl_core::paths::{key, trim_separators};

/// Strip the verbatim prefix Windows adds when a path is canonicalized, for
/// text a person reads. Backslashes and case stay; every other platform comes
/// back borrowed and untouched.
pub(crate) fn display(text: &str) -> Cow<'_, str> {
    if cfg!(windows) {
        plain(text)
    } else {
        Cow::Borrowed(text)
    }
}

fn plain(text: &str) -> Cow<'_, str> {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        Cow::Owned(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        Cow::Borrowed(rest)
    } else {
        Cow::Borrowed(text)
    }
}

/// Whether two paths on disk name the same file.
pub(crate) fn same(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let a = real(a);
    let b = real(b);
    #[cfg(windows)]
    {
        key(&a.to_string_lossy()) == key(&b.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

/// Whether two repository-relative names are the same entry.
pub(crate) fn same_rel(a: &str, b: &str) -> bool {
    #[cfg(windows)]
    {
        key(a) == key(b)
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

/// Whether `path` is `prefix` itself or lies below it. On Windows the
/// separator and the spelling of the letters do not decide the answer.
pub(crate) fn is_under(path: &str, prefix: &str) -> bool {
    let path = crate::paths::key(path);
    let prefix = crate::paths::key(prefix);
    if prefix.is_empty() {
        return false;
    }
    if path == prefix {
        return true;
    }
    path.strip_prefix(&prefix).is_some_and(|rest| {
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
    use super::{display, is_under, plain, same_rel, trim_separators};

    #[test]
    fn verbatim_prefixes_are_spelled_for_reading() {
        assert_eq!(
            plain(r"\\?\C:\Users\Ada\projects"),
            r"C:\Users\Ada\projects"
        );
        assert_eq!(plain(r"\\?\UNC\server\share\work"), r"\\server\share\work");
        assert_eq!(plain(r"C:\Users\Ada"), r"C:\Users\Ada");
        assert_eq!(plain("/tmp/work"), "/tmp/work");
        assert_eq!(display("/tmp/work"), "/tmp/work");
    }

    #[test]
    fn a_path_is_under_its_directory_but_not_its_sibling() {
        assert!(is_under("crates/pearl-git/src/lib.rs", "crates/pearl-git"));
        assert!(is_under("crates/pearl-git", "crates/pearl-git/"));
        assert!(!is_under(
            "crates/pearl-git2/src/lib.rs",
            "crates/pearl-git"
        ));
    }

    #[cfg(windows)]
    #[test]
    fn windows_spellings_compare_as_one_entry() {
        assert!(same_rel(
            r"crates\pearl-git\src\lib.rs",
            "crates/pearl-git/src/lib.rs"
        ));
        assert!(is_under(r"crates\Pearl-Git\src", "crates/pearl-git/"));
        assert_eq!(trim_separators(r"dir\"), "dir");
        assert_eq!(trim_separators("dir/"), "dir");
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_keeps_case_and_backslash_significant() {
        assert!(!same_rel("Crates/x", "crates/x"));
        assert!(!is_under("crates\\x", "crates"));
        assert_eq!(trim_separators("dir/"), "dir");
        assert_eq!(trim_separators("dir\\"), "dir\\");
    }
}
