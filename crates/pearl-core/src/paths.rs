//! How this platform decides that two spellings name one path.
//!
//! Paths reach pearl from several hands: the shell's current directory, git's
//! forward-slash output, a model's relative file name, and Windows APIs that
//! return `\\?\C:\...`. The filesystem knows these are the same place; string
//! equality does not.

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
        text.to_string()
    }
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
        assert_eq!(key("/work/repo/"), "/work/repo/");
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
