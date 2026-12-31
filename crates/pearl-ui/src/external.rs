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
    let mut words = split_editor_line(&line).into_iter();
    let program = words.next()?;
    Some((program, words.collect()))
}

/// Split an editor command line into its programme and arguments.
///
/// Unix keeps the original whitespace split: the shell that launched PEARL
/// already chose the quoting. Windows programme paths routinely hold spaces
/// (`C:\Program Files\...`), so there a double-quoted run is one word and
/// the backslash rules `CommandLineToArgvW` uses are honoured.
#[cfg(not(windows))]
fn split_editor_line(line: &str) -> Vec<String> {
    line.split_whitespace().map(String::from).collect()
}

#[cfg(windows)]
fn split_editor_line(line: &str) -> Vec<String> {
    split_windows_command_line(line)
}

/// `CommandLineToArgvW`'s splitting, enough for an `$EDITOR` line: blanks
/// separate words except inside double quotes, two backslashes before a quote
/// become one and a backslash doubles as an escape only before a quote.
#[cfg(any(windows, test))]
fn split_windows_command_line(line: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                in_word = true;
                quoted = !quoted;
            }
            '\\' if quoted || chars.peek() == Some(&'"') => {
                let mut count = 1usize;
                while chars.peek() == Some(&'\\') {
                    chars.next();
                    count += 1;
                }
                if chars.peek() == Some(&'"') {
                    chars.next();
                    for _ in 0..count / 2 {
                        word.push('\\');
                    }
                    if count % 2 == 0 {
                        quoted = false;
                    } else {
                        word.push('"');
                    }
                    in_word = true;
                } else {
                    for _ in 0..count {
                        word.push('\\');
                    }
                    in_word = true;
                }
            }
            c if c.is_whitespace() && !quoted => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            c => {
                word.push(c);
                in_word = true;
            }
        }
    }
    if in_word {
        words.push(word);
    }
    words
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
    // On Windows the PATH holds `code.cmd` shims as often as `.exe`; the
    // programme behind either is the same `code` that needs `--wait`.
    let mut name = name.to_lowercase();
    #[cfg(windows)]
    for suffix in [".exe", ".cmd", ".bat"] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            name = stripped.to_string();
            break;
        }
    }
    #[cfg(not(windows))]
    if let Some(stripped) = name.strip_suffix(".exe") {
        name = stripped.to_string();
    }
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

/// The command that starts the editor on the draft.
///
/// Off Windows the resolved name is the whole answer. Windows needs one more
/// step for the shims a PATH actually holds: `CreateProcessW` appends only
/// `.exe`, so a `code.cmd` handed to `Command::new` fails with "not a valid
/// Win32 application" -- the shim has to be run by the shell that reads batch
/// files. The whole line goes in one raw argument wrapped in quotes, because
/// `cmd /C` strips the outer pair only when the word after it is quoted and
/// has no special characters of its own.
#[cfg(not(windows))]
fn launch(program: &str, args: &[String], draft: &std::path::Path) -> Command {
    let mut command = Command::new(resolve(program));
    command.args(args).arg(draft);
    command
}

#[cfg(windows)]
fn launch(program: &str, args: &[String], draft: &std::path::Path) -> Command {
    use std::os::windows::process::CommandExt;
    let resolved = resolve(program);
    let Some(line) = batch_command_line(&resolved, args, draft) else {
        let mut command = Command::new(&resolved);
        command.args(args).arg(draft);
        return command;
    };
    let mut command = Command::new("cmd");
    command.arg("/C").raw_arg(line);
    command
}

/// The command line to hand `cmd /C` when the editor is a batch shim, or
/// `None` for a program `CreateProcessW` can start itself.
#[cfg(any(windows, test))]
fn batch_command_line(program: &str, args: &[String], draft: &std::path::Path) -> Option<String> {
    let name = program.to_lowercase();
    if !(name.ends_with(".cmd") || name.ends_with(".bat")) {
        return None;
    }
    let mut words: Vec<String> = vec![program.to_string()];
    words.extend(args.iter().cloned());
    words.push(draft.to_string_lossy().into_owned());
    let inner = words
        .iter()
        .map(|word| quote_for_cmd(word))
        .collect::<Vec<_>>()
        .join(" ");
    Some(format!("\"{inner}\""))
}

/// One word for a `cmd` command line: wrapped in quotes when it is empty or
/// holds a blank or a character `cmd` would read as syntax.
#[cfg(any(windows, test))]
fn quote_for_cmd(word: &str) -> String {
    let needs = word.is_empty()
        || word.chars().any(|c| {
            matches!(
                c,
                ' ' | '\t' | '&' | '^' | '|' | '<' | '>' | '(' | ')' | '%' | '"'
            )
        });
    if !needs {
        return word.to_string();
    }
    let mut out = String::with_capacity(word.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for c in word.chars() {
        match c {
            '\\' => {
                backslashes += 1;
                out.push('\\');
            }
            '"' => {
                for _ in 0..=backslashes {
                    out.push('\\');
                }
                backslashes = 0;
                out.push('"');
            }
            _ => {
                backslashes = 0;
                out.push(c);
            }
        }
    }
    for _ in 0..backslashes {
        out.push('\\');
    }
    out.push('"');
    out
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
    let ran = launch(&program, &args, &path).status();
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

    #[test]
    fn given_a_quoted_editor_path_when_split_then_spaces_stay_in_the_program() {
        let words = split_windows_command_line(
            r#""C:\Program Files\Microsoft VS Code\Code.exe" --wait --reuse-window"#,
        );
        assert_eq!(
            words,
            vec![
                r"C:\Program Files\Microsoft VS Code\Code.exe".to_string(),
                "--wait".to_string(),
                "--reuse-window".to_string(),
            ],
            "a quoted editor path was split on its spaces"
        );
        let words = split_windows_command_line(r#"code --wait"#);
        assert_eq!(words, vec!["code".to_string(), "--wait".to_string()]);
    }

    #[test]
    fn given_a_batch_shim_when_launched_then_it_goes_through_cmd() {
        let draft = std::path::Path::new(r"C:\Users\Ada\Temp\pearl-draft\draft.md");
        let args = vec![String::from("--wait")];
        let line = super::batch_command_line(
            r"C:\Program Files\Microsoft VS Code\bin\code.cmd",
            &args,
            draft,
        )
        .expect("a .cmd shim has to be run by cmd");
        // The outer pair is `cmd /C`'s own and the inner quotes keep the
        // programme path whole; the draft has no blank, so it goes bare.
        assert_eq!(
            line,
            r#"""C:\Program Files\Microsoft VS Code\bin\code.cmd" --wait C:\Users\Ada\Temp\pearl-draft\draft.md""#
        );
        // An .exe is left to CreateProcessW: no shell, no quoting question.
        assert_eq!(
            super::batch_command_line(r"C:\Tools\code.exe", &args, draft),
            None
        );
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
