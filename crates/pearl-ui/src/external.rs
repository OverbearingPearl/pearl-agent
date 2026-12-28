//! external --- the draft in the human's own editor.
//!
//! A long paragraph is not something a single-row draft should have to carry
//! alone, so one key hands the whole draft to `$VISUAL` or `$EDITOR` and takes
//! back whatever that program wrote. The surface itself stays pure: the key
//! only says a draft wants out, and the host loop does the work between two
//! frames, when it owns the terminal and can hand the whole lease back to the
//! child and take it again after.

use std::io::Write;
use std::process::Command;

use crossterm::event::{EnableBracketedPaste, EnableMouseCapture};
use crossterm::terminal::{EnterAlternateScreen, disable_raw_mode, enable_raw_mode};
use pearl_terminal::screen::{push_key_flags, restore};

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

/// What to name in the notice when no editor can hold the terminal.
const ADVICE: &str =
    "set $EDITOR to `code --wait` or `emacsclient -t` to edit the draft in its row";

/// Editors that take no terminal of their own, or run no interactive session:
/// `emacs` opens its own window unless told `-nw` (`--no-window-system`),
/// `emacsclient` asks an Emacs frame to show the file unless told `-t` or `-nw`
/// (`--tty`), `code` (and its forks) hands the file off and returns before the
/// human has edited it unless told `--wait` (or `-w`), and `--batch` leaves no
/// one at the keyboard at all. None of them can see the draft's row or give
/// the terminal back to PEARL, so the key says why and names a pair that can
/// instead of starting a program whose edit never comes back.
fn takes_no_terminal(program: &str, args: &[String]) -> Option<String> {
    let name = std::path::Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program);
    let name = name.strip_suffix(".exe").unwrap_or(name).to_lowercase();
    let has = |flags: &[&str]| args.iter().any(|arg| flags.contains(&arg.as_str()));
    let batch = has(&["--batch", "-batch"]);
    let why = match name.as_str() {
        "emacsclient" if batch => "emacsclient runs no editor in batch mode",
        "emacsclient" if !has(&["-t", "-nw", "--tty"]) => "emacsclient opens no terminal",
        "emacs" if batch => "emacs runs no editor in batch mode",
        "emacs" if !has(&["-nw", "--no-window-system"]) => "emacs opens its own window",
        "code" | "code-insiders" | "codium" | "cursor" if !has(&["--wait", "-w"]) => {
            "code returns before the file is edited"
        }
        _ => return None,
    };
    Some(format!("{why}: {ADVICE}"))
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
/// there is nothing to take back.
///
/// The whole terminal lease goes back to the child: `asked` says whether the
/// keyboard flag stack was pushed, and `restore` leaves the alternate screen,
/// turns off bracketed paste and mouse capture, and pops those flags. Raw mode
/// comes off last so the terminal does not echo the sequences on their way
/// out. The same lease is taken again before the surface draws, on every path
/// out of the child.
pub fn edit(text: &str, asked: bool) -> Result<String, String> {
    let Some((program, args)) = editor() else {
        return Err(String::from(
            "no editor named: set $VISUAL or $EDITOR to edit the draft outside",
        ));
    };
    if let Some(why) = takes_no_terminal(&program, &args) {
        return Err(why);
    }
    let path = scratch();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("no scratch file for the draft: {e}"))?;
    }
    std::fs::write(&path, text).map_err(|e| format!("no scratch file for the draft: {e}"))?;
    let raw = crossterm::terminal::is_raw_mode_enabled().unwrap_or(false);
    if raw {
        let mut out = std::io::stdout();
        restore(&mut out, asked);
        let _ = out.flush();
        let _ = disable_raw_mode();
    }
    let ran = Command::new(&program).args(&args).arg(&path).status();
    if raw {
        let _ = enable_raw_mode();
        let mut out = std::io::stdout();
        // Each command on its own: a console can refuse the mouse request, and
        // a chain would stop everything after it.
        let _ = crossterm::execute!(out, EnterAlternateScreen);
        let _ = crossterm::execute!(out, EnableBracketedPaste);
        let _ = crossterm::execute!(out, EnableMouseCapture);
        if asked {
            let _ = push_key_flags(&mut out);
        }
        let _ = out.flush();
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
