//! paths --- how a path is spelled when a person reads it.
//!
//! `std::fs::canonicalize` returns `\\?\C:\...` on Windows so the OS can take
//! long names; the prefix is right for syscalls and noise in a line header, a
//! picker row or a status banner. Backslashes and case are left alone -- this
//! is for reading, not for comparison. Every other platform passes through
//! borrowed, so the Unix surface does no extra work.

use std::borrow::Cow;

/// Strip the verbatim prefix Windows adds when a path is canonicalized.
pub(crate) fn display(text: &str) -> Cow<'_, str> {
    if cfg!(windows) {
        plain(text)
    } else {
        Cow::Borrowed(text)
    }
}

/// The same spelling decision on text, so the rule is tested on every platform
/// that runs the suite.
fn plain(text: &str) -> Cow<'_, str> {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        Cow::Owned(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        Cow::Borrowed(rest)
    } else {
        Cow::Borrowed(text)
    }
}

#[cfg(test)]
mod tests {
    use super::plain;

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
}
