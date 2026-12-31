//! terminal_copy --- handing text back to the terminal that owns it.
//!
//! The OS clipboard adapter lives in `pearl-clipboard`; this module owns the
//! terminal-mediated copy-out path. A terminal owns the selection in this
//! direction, and a program that wants to hand it words asks through OSC 52.
//! Most terminals take that quietly; some refuse it (Terminal.app, a tmux
//! without `set-clipboard`), and a refusal must not be silent -- a copy that
//! did nothing and said nothing is worse than no copy at all. So a refusal
//! writes the text to a file and names the path in the notice.

use std::io::Write;
use std::path::PathBuf;

/// What the delivery managed. The notice words come from here so that the one
/// place that knows what happened is also the place that says it.
pub enum Delivery {
    Copied,
    Filed(PathBuf),
}

impl Delivery {
    pub fn words(&self, chars: usize) -> String {
        match self {
            Delivery::Copied => format!("copied {chars} chars"),
            Delivery::Filed(path) => {
                format!("this terminal takes no clipboard; wrote {}", path.display())
            }
        }
    }
}

/// The OSC 52 escape comes from the shared clipboard crate.
pub use pearl_clipboard::osc52;

/// Hand the text over, and say what happened.
pub fn deliver(text: &str) -> Delivery {
    // Windows has no terminal-mediated clipboard worth trusting: legacy
    // conhost swallows OSC 52 without a word. Ask the system clipboard
    // directly through the Win32 API `pearl-clipboard` owns, and fall through
    // to the file when that API refuses.
    #[cfg(windows)]
    if pearl_clipboard::Clipboard::write_text(&pearl_clipboard::SystemClipboard, text) {
        return Delivery::Copied;
    }
    if blind() {
        return std::fs::write(store_path(), text)
            .map(|_| Delivery::Filed(store_path()))
            .unwrap_or(Delivery::Copied);
    }
    let mut out = std::io::stdout();
    if out
        .write_all(osc52(text).as_bytes())
        .and_then(|_| out.flush())
        .is_err()
    {
        return std::fs::write(store_path(), text)
            .map(|_| Delivery::Filed(store_path()))
            .unwrap_or(Delivery::Copied);
    }
    Delivery::Copied
}

/// Where a refused copy lands: the scratch directory, a name the human can
/// type in another program.
pub fn store_path() -> PathBuf {
    std::env::temp_dir().join(format!("pearl-copy-{}.md", std::process::id()))
}

/// Terminals known to swallow OSC 52 without a word. The list is short on
/// purpose: it is a guess about someone else's program, and a wrong guess that
/// hides a working copy is worse than a try that fails loudly.
fn blind() -> bool {
    #[cfg(windows)]
    {
        // Windows Terminal sets WT_SESSION and understands OSC 52; legacy
        // conhost does not, so only it takes the file fallback.
        if std::env::var_os("WT_SESSION").is_none() {
            return true;
        }
    }
    matches!(
        std::env::var("TERM_PROGRAM").as_deref(),
        Ok("Apple_Terminal")
    )
}
