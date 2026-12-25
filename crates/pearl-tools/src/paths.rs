//! How this platform compares paths the tools receive.
//!
//! A model reads a Windows path out of `pwd` and writes it back, or names a
//! file with forward slashes while the filesystem uses backslashes, or uses a
//! different case for a directory. The filesystem treats those as one place;
//! a string comparison would call them different files and hide the work.

#[cfg(windows)]
fn win_norm(text: &str) -> String {
    let mut text = text.trim_start_matches("./").to_string();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        text = format!(r"\\{rest}");
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        text = rest.to_string();
    }
    text.replace('/', "\\")
}

fn trim_trailing(mut text: String) -> String {
    #[cfg(windows)]
    {
        while text.len() > 3 && text.ends_with('\\') {
            text.pop();
        }
    }
    #[cfg(not(windows))]
    {
        while text.len() > 1 && text.ends_with('/') {
            text.pop();
        }
    }
    text
}

/// A key two spellings of one relative path share. Windows folds case and
/// separates on either slash; Unix leaves both alone.
pub(crate) fn key(path: &std::path::Path) -> String {
    #[cfg(windows)]
    {
        trim_trailing(win_norm(&path.to_string_lossy()).to_lowercase())
    }
    #[cfg(not(windows))]
    {
        trim_trailing(path.to_string_lossy().into_owned())
    }
}

pub(crate) fn same_rel(a: &std::path::Path, b: &std::path::Path) -> bool {
    key(a) == key(b)
}

/// Whether `path` is `base` itself or lies below it.
pub(crate) fn under(path: &std::path::Path, base: &std::path::Path) -> bool {
    let path = key(path);
    let base = key(base);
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

/// Whether two relative paths are on the same line of discovery: one holds
/// the other.
pub(crate) fn related(a: &std::path::Path, b: &std::path::Path) -> bool {
    same_rel(a, b) || under(a, b) || under(b, a)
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
        let path = trim_trailing(win_norm(&path.to_string_lossy()));
        let root = trim_trailing(win_norm(&root.to_string_lossy()));
        if root.is_empty() || path.len() < root.len() || !path.is_char_boundary(root.len()) {
            return None;
        }
        let (head, tail) = path.split_at(root.len());
        if head.to_lowercase() != root.to_lowercase() {
            return None;
        }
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
