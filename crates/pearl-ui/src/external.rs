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

/// The program to start. On Unix the name is handed to the spawn as it was
/// written: the shell's own lookup already knows what a bare `code` means.
///
/// On Windows a bare `code` is not an executable at all -- what the PATH holds
/// is a `.cmd` shim, and `CreateProcessW` appends only `.exe`, so a name the
/// human's own shell runs without a thought came back as "would not start".
/// The lookup walks PATH with the PATHEXT extensions the machine names, and
/// returns the shim it found.
#[cfg(windows)]
fn resolve(program: &str) -> String {
    use std::path::Path;
    if program.contains(['\\', '/', ':']) || Path::new(program).extension().is_some() {
        return program.to_string();
    }
    let exts = std::env::var("PATHEXT").unwrap_or_else(|_| String::from(".COM;.EXE;.BAT;.CMD"));
    let mut names: Vec<String> = exts
        .split(';')
        .filter(|ext| !ext.is_empty())
        .map(|ext| format!("{program}{ext}"))
        .collect();
    names.push(program.to_string());
    let dirs = std::env::var("PATH").unwrap_or_default();
    for dir in dirs.split(';').filter(|dir| !dir.is_empty()) {
        for name in &names {
            let candidate = Path::new(dir).join(name);
            if candidate.is_file() {
                return candidate.to_string_lossy().into_owned();
            }
        }
    }
    program.to_string()
}

/// No lookup is needed off Windows; the name goes to the spawn as written.
#[cfg(not(windows))]
fn resolve(program: &str) -> String {
    program.to_string()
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
    let ran = Command::new(resolve(&program))
        .args(&args)
        .arg(&path)
        .status();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn given_a_plain_name_on_unix_when_resolved_then_it_is_the_name_written() {
        #[cfg(not(windows))]
        assert_eq!(super::resolve("emacsclient"), "emacsclient");
        #[cfg(not(windows))]
        assert_eq!(super::resolve("code --wait"), "code --wait");
    }

    #[cfg(windows)]
    #[test]
    fn given_a_cmd_shim_on_the_path_when_resolved_then_the_shim_is_returned() {
        let dir = std::env::temp_dir().join(format!("pearl-editor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shim = dir.join("code.cmd");
        std::fs::write(&shim, "@echo off\r\n").unwrap();
        let old_path = std::env::var("PATH").unwrap_or_default();
        let old_ext = std::env::var("PATHEXT").ok();
        unsafe {
            std::env::set_var("PATH", dir.to_string_lossy().into_owned());
            std::env::set_var("PATHEXT", ".EXE;.CMD");
        }
        let resolved = super::resolve("code");
        unsafe {
            std::env::set_var("PATH", old_path);
            match old_ext {
                Some(ext) => std::env::set_var("PATHEXT", ext),
                None => std::env::remove_var("PATHEXT"),
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            resolved.to_lowercase(),
            shim.to_string_lossy().to_lowercase()
        );
    }
}
