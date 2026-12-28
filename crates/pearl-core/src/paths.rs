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
