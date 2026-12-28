//! How this platform decides that two spellings name one path.
//!
//! Paths reach pearl from several hands: the shell's current directory, git's
//! forward-slash output, a model's relative file name, and Windows APIs that
//! return `\\?\C:\...`. The filesystem knows these are the same place; string
//! equality does not.

/// The key two spellings of one path share: on Windows the separators are
/// unified, the `\\?\` extended prefix is dropped, the name is case-folded
/// and trailing separators go except at a filesystem root. On Unix case and
/// backslash are part of the name and only a trailing `/` goes.
pub fn key(text: &str) -> String {
    #[cfg(windows)]
    {
        let mut text = text.trim_start_matches("./").to_string();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            text = format!(r"\\{rest}");
        } else if let Some(rest) = text.strip_prefix(r"\\?\") {
            text = rest.to_string();
        }
        let mut text = text.replace('/', "\\").to_lowercase();
        // Keep `C:\` and `\\server\share\` roots intact; drop trailing
        // separators everywhere else.
        while text.len() > 3 && text.ends_with('\\') {
            text.pop();
        }
        text
    }
    #[cfg(not(windows))]
    {
        let mut text = text.to_string();
        while text.len() > 1 && text.ends_with('/') {
            text.pop();
        }
        text
    }
}

/// Drop trailing directory separators from a git-reported path. On Unix a
/// trailing backslash is an ordinary character in a filename and stays.
pub fn trim_separators(path: &str) -> &str {
    #[cfg(windows)]
    {
        path.trim_end_matches(['/', '\\'])
    }
    #[cfg(not(windows))]
    {
        path.trim_end_matches('/')
    }
}

/// The real path behind `path`, remembered on this thread. The queue asks
/// which line a repository belongs to on every frame, comparing each line
/// with every other: one `realpath` per pair per draw is a filesystem call
/// the screen pays for a name it has already resolved. A path that cannot be
/// resolved is not remembered, so a directory that appears later still
/// resolves.
pub(crate) fn canonical(path: &str) -> Option<std::path::PathBuf> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static SEEN: RefCell<HashMap<String, std::path::PathBuf>> =
            RefCell::new(HashMap::new());
    }
    if let Some(found) = SEEN.with(|seen| seen.borrow().get(path).cloned()) {
        return Some(found);
    }
    let resolved = std::fs::canonicalize(path).ok()?;
    SEEN.with(|seen| {
        seen.borrow_mut().insert(path.to_owned(), resolved.clone());
    });
    Some(resolved)
}

/// Whether two paths on disk name the same file. Existing paths are
/// resolved first so a symlink or an 8.3 short name reaches the same answer
/// as the long name.
pub fn same(a: &std::path::Path, b: &std::path::Path) -> bool {
    let real = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    same_canonical(&real(a), &real(b))
}

/// Whether two names are the same path, without touching the disk.
pub fn same_rel(a: impl AsRef<std::path::Path>, b: impl AsRef<std::path::Path>) -> bool {
    let (a, b) = (a.as_ref(), b.as_ref());
    #[cfg(windows)]
    {
        key(&a.to_string_lossy()) == key(&b.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

/// Whether `path` is `prefix` itself or lies below it. On Windows the
/// separator and the spelling of the letters do not decide the answer.
pub fn is_under(path: impl AsRef<std::path::Path>, prefix: impl AsRef<std::path::Path>) -> bool {
    let (path, prefix) = (path.as_ref(), prefix.as_ref());
    if prefix.as_os_str().is_empty() || path == prefix {
        return !prefix.as_os_str().is_empty();
    }
    #[cfg(windows)]
    {
        let (path, prefix) = (key(&path.to_string_lossy()), key(&prefix.to_string_lossy()));
        path.strip_prefix(&prefix)
            .is_some_and(|rest| rest.starts_with('\\'))
    }
    #[cfg(not(windows))]
    {
        path.starts_with(prefix)
    }
}

/// Whether two paths on one line of discovery hold one another.
pub fn related(a: impl AsRef<std::path::Path>, b: impl AsRef<std::path::Path>) -> bool {
    let (a, b) = (a.as_ref(), b.as_ref());
    same_rel(a, b) || is_under(a, b) || is_under(b, a)
}

/// Whether two canonical forms name the same file.
pub(crate) fn same_canonical(a: &std::path::Path, b: &std::path::Path) -> bool {
    #[cfg(windows)]
    {
        key(&a.to_string_lossy()) == key(&b.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

#[cfg(test)]
mod tests {
    use super::key;

    #[test]
    fn a_trailing_separator_is_not_part_of_the_name() {
        #[cfg(windows)]
        assert_eq!(key(r"C:\work\repo\"), key(r"c:/work/repo"));
        #[cfg(not(windows))]
        assert_eq!(key("/work/repo/"), "/work/repo");
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_fold_case_separators_and_extended_prefixes() {
        assert_eq!(key(r"\\?\C:\Work\Repo"), key(r"c:/work/repo/"));
        assert_eq!(
            key(r"\\?\UNC\server\share\Tree"),
            key(r"\\SERVER\share\tree")
        );
        assert_eq!(key(r"C:\"), r"c:\");
    }
}
