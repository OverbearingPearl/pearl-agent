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

/// How a path is spelled when a person reads it: on Windows the verbatim
/// `\\?\` prefix `canonicalize` adds is dropped, and a UNC name keeps its
/// `\\server\share` form. Backslashes and case stay -- this is for reading,
/// not for comparison. Every other platform borrows the text untouched.
pub fn display(text: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(windows) {
        plain(text)
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// The same spelling decision on text, so the rule is tested on every platform
/// that runs the suite.
pub fn plain(text: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        Cow::Owned(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        Cow::Borrowed(rest)
    } else {
        Cow::Borrowed(text)
    }
}

/// `display` for a path value, owning the lossy spelling.
pub fn display_path(path: &std::path::Path) -> String {
    display(&path.to_string_lossy()).into_owned()
}

/// The key two workspace-relative names share, for comparing what git
/// reported with the name a tool call or an answer wrote: a leading `./`
/// goes, and on Windows the separators fold to `/` and the case folds with
/// them. On Unix the text is its own key -- case and backslash are part of
/// the name. One home for the rule `pearl-runner` and `carry` each wrote.
pub fn relative(value: &str) -> String {
    let value = value.trim_start_matches("./");
    #[cfg(windows)]
    {
        plain(value).replace('\\', "/").to_lowercase()
    }
    #[cfg(not(windows))]
    {
        value.to_string()
    }
}

/// The components of a path a mention may name, in the platform's spelling:
/// `/`-separated, empty parts and `.` dropped, and on Windows the case and
/// separator folds of `key` applied. On Unix `/` is the only separator and
/// case stays, so a backslash is part of a name.
pub fn parts(text: &str) -> Vec<String> {
    relative(text)
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .map(str::to_string)
        .collect()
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

/// Whether two written paths name one directory. Equal keys answer without
/// touching the disk; otherwise both are resolved and compared in real form,
/// so a symlink, a trailing separator or an 8.3 short name still finds the
/// line that already names it. An empty name names nothing.
pub fn same_text(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b || key(a) == key(b) {
        return true;
    }
    match (canonical(a), canonical(b)) {
        (Some(x), Some(y)) => same_canonical(&x, &y),
        _ => false,
    }
}

/// The real path behind `path`, remembered on this thread. The queue asks
/// which line a repository belongs to on every frame, comparing each line
/// with every other: one `realpath` per pair per draw is a filesystem call
/// the screen pays for a name it has already resolved. A path that cannot be
/// resolved is not remembered, so a directory that appears later still
/// resolves. Only `same_text` reads this cache; `real` resolves afresh, so a
/// directory the workspace itself removes is never answered from memory.
fn canonical(path: &str) -> Option<std::path::PathBuf> {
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

/// The path's real form, or the path itself when it cannot be resolved.
/// One home for the resolve-else-keep rule every comparison and profile in
/// the workspace needs.
pub fn real(path: &std::path::Path) -> std::path::PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Whether two paths on disk name the same file. Existing paths are
/// resolved first so a symlink or an 8.3 short name reaches the same answer
/// as the long name.
pub fn same(a: &std::path::Path, b: &std::path::Path) -> bool {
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
    use super::{key, parts, plain, relative};

    #[test]
    fn a_trailing_separator_is_not_part_of_the_name() {
        #[cfg(windows)]
        assert_eq!(key(r"C:\work\repo\"), key(r"c:/work/repo"));
        #[cfg(not(windows))]
        assert_eq!(key("/work/repo/"), "/work/repo");
    }

    #[test]
    fn verbatim_prefixes_are_spelled_for_reading() {
        assert_eq!(
            plain(r"\\?\C:\Users\Ada\projects"),
            r"C:\Users\Ada\projects"
        );
        assert_eq!(plain(r"\\?\UNC\server\share\work"), r"\\server\share\work");
        assert_eq!(plain(r"C:\Users\Ada"), r"C:\Users\Ada");
        assert_eq!(plain("/tmp/work"), "/tmp/work");
    }

    #[test]
    fn a_relative_name_drops_a_leading_dot_and_keeps_its_parts() {
        assert_eq!(relative("./a/b"), "a/b");
        assert_eq!(parts("./a/b"), ["a", "b"]);
        assert_eq!(parts("/work/repo/"), ["work", "repo"]);
        assert_eq!(parts("/"), Vec::<String>::new());
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_relative_keys_keep_case_and_backslashes_distinct() {
        assert_eq!(relative("Crates/a"), "Crates/a");
        assert_ne!(parts("a\\b"), parts("a/b"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_relative_keys_fold_case_slashes_and_extended_prefixes() {
        assert_eq!(relative("Vendor\\Sub\\x.rs"), "vendor/sub/x.rs");
        assert_eq!(relative(r"\\?\C:\Work\Src\Main.rs"), "c:/work/src/main.rs");
        assert_eq!(
            parts(r"\\?\C:\Work\Src\Main.rs"),
            ["c:", "work", "src", "main.rs"]
        );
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
