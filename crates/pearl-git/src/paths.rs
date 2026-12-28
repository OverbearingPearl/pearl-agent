//! How this platform says two spellings name one path.
//!
//! git reports repository-relative names with forward slashes, the Windows
//! filesystem and `canonicalize` hand back backslashes and `\\?\` prefixes,
//! and a model may write either. The filesystem treats them as one place;
//! string equality does not. The rules live in `pearl_core::paths`.

pub(crate) use pearl_core::paths::{display, is_under, real, same, same_rel, trim_separators};

#[cfg(test)]
mod tests {
    use super::{is_under, same_rel, trim_separators};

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
