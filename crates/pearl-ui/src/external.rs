//! external --- the draft in the human's own editor.
//!
//! A long paragraph is not something a single-row draft should have to carry
//! alone, so one key hands the whole draft to `$VISUAL` or `$EDITOR` and takes
//! back whatever that program wrote. The surface itself stays pure: the key
//! only says a draft wants out, and the host loop does the work between two
//! frames, when it owns the terminal and can drop raw mode for the child.

use std::process::Command;

/// Which program edits a file: `$VISUAL`, then `$EDITOR`, read as a command
/// line so `code --wait` works. The programme is the first word.
fn editor() -> Option<(String, Vec<String>)> {
    let line = ["VISUAL", "EDITOR"]
        .iter()
        .find_map(|name| std::env::var(name).ok())
        .filter(|worth| !worth.trim().is_empty())?;
    let mut words = line.split_whitespace().map(String::from);
    let program = words.next()?;
    Some((program, words.collect()))
}

/// The file the child edits. Named by process and frame so two surfaces in one
/// session never write the same path, under the temporary directory the
/// platform gave this process.
fn scratch() -> std::path::PathBuf {
    let seed = format!(
        "pearl-draft-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0)
    );
    std::env::temp_dir().join(seed).join("draft.md")
}

/// Hand `text` to the human's editor and read back what it wrote, or say why
/// there is nothing to take back. Raw mode is dropped for the child and put
/// back before the surface draws again, on every path out.
pub fn edit(text: &str) -> Result<String, String> {
    let Some((program, args)) = editor() else {
        return Err(String::from(
            "no editor named: set $VISUAL or $EDITOR to edit the draft outside",
        ));
    };
    let path = scratch();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("no scratch file for the draft: {e}"))?;
    }
    std::fs::write(&path, text).map_err(|e| format!("no scratch file for the draft: {e}"))?;
    let raw = crossterm::terminal::is_raw_mode_enabled().unwrap_or(false);
    if raw {
        let _ = crossterm::terminal::disable_raw_mode();
    }
    let ran = Command::new(&program).args(&args).arg(&path).status();
    if raw {
        let _ = crossterm::terminal::enable_raw_mode();
    }
    let taken = match ran {
        Ok(status) if status.success() => std::fs::read_to_string(&path)
            .map_err(|e| format!("the editor left no draft to read: {e}")),
        Ok(status) => Err(match status.code() {
            Some(code) => format!("{program} left with {code}: the draft is as it was"),
            None => format!("{program} did not finish: the draft is as it was"),
        }),
        Err(e) => Err(format!("{program} would not start: {e}")),
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
    taken
}
