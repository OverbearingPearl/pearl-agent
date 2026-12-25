//! paths --- how a path is spelled when a person reads it.

use std::path::Path;

/// Strip the verbatim prefix Windows adds when a path is canonicalized.
///
/// `canonicalize` returns `\\?\C:\...` so the OS can handle long names; the
/// prefix is right for syscalls and noise in a prompt, a status line or a
/// refusal. Backslashes and case are left alone -- this is for reading, not
/// for comparison. Paths from every other platform come back unchanged.
pub(crate) fn display(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        plain(&text)
    } else {
        text.into_owned()
    }
}

/// The same spelling decision as `display`, on text, so the rule can be tested
/// on every platform that runs the suite.
pub(crate) fn plain(text: &str) -> String {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{display, plain};
    use std::path::Path;

    #[test]
    fn verbatim_prefixes_are_spelled_for_reading() {
        assert_eq!(
            plain(r"\\?\C:\Users\Ada\projects"),
            r"C:\Users\Ada\projects"
        );
        assert_eq!(plain(r"\\?\UNC\server\share\work"), r"\\server\share\work");
        assert_eq!(plain(r"C:\Users\Ada"), r"C:\Users\Ada");
        assert_eq!(plain("/tmp/work"), "/tmp/work");
        assert_eq!(default_display(Path::new("/tmp/work")), "/tmp/work");
    }

    fn default_display(path: &Path) -> String {
        display(path)
    }
}
