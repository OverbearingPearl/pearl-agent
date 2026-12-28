//! reads --- whether a shell command can only look.
//!
//! The runner keeps the read and search memory it has earned only when the
//! command that earned it could not have written anything. The parse below is
//! deliberately conservative: a small allowlist of programs, no output
//! redirect except `/dev/null` or a file descriptor copy, no command
//! substitution, and per-program checks for flags that write files.

/// Whether a shell command can only look, so the runner may keep the read
/// and search memory it has earned. Deliberately conservative: a small
/// allowlist of programs, no output redirect except `/dev/null` or a file
/// descriptor copy, no command substitution, and per-program checks for
/// flags that write files.
pub(crate) fn shell_reads_only(command: &str) -> bool {
    let Some(segments) = shell_segments(command) else {
        return false;
    };
    !segments.is_empty() && segments.iter().all(|words| words_read_only(words))
}

/// Split one shell command into simple commands. Returns `None` on anything
/// this does not parse, so the caller treats the command as able to mutate.
fn shell_segments(command: &str) -> Option<Vec<Vec<String>>> {
    Some(shell_pipelines(command)?.into_iter().flatten().collect())
}

/// Split a shell command into pipelines, each pipeline into simple commands,
/// and each simple command into words. A `|` joins commands in one pipeline;
/// `&&`, `||`, `;` and a newline start a new one. Returns `None` on anything
/// this does not parse, so the caller treats the command as able to mutate.
pub(crate) fn shell_pipelines(command: &str) -> Option<Vec<Vec<Vec<String>>>> {
    fn end_word(words: &mut Vec<String>, word: &mut String, has_word: &mut bool) {
        if *has_word {
            words.push(std::mem::take(word));
            *has_word = false;
        }
    }
    fn end_command(pipeline: &mut Vec<Vec<String>>, words: &mut Vec<String>) {
        if !words.is_empty() {
            pipeline.push(std::mem::take(words));
        }
    }
    fn end_pipeline(pipelines: &mut Vec<Vec<Vec<String>>>, pipeline: &mut Vec<Vec<String>>) {
        if !pipeline.is_empty() {
            pipelines.push(std::mem::take(pipeline));
        }
    }

    let mut pipelines: Vec<Vec<Vec<String>>> = Vec::new();
    let mut pipeline: Vec<Vec<String>> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut has_word = false;
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else if c == '\\' && q == '"' {
                if let Some(next) = chars.next() {
                    word.push(next);
                }
                has_word = true;
            } else {
                if c == '`' || (c == '$' && chars.peek() == Some(&'(')) {
                    return None;
                }
                word.push(c);
                has_word = true;
            }
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                has_word = true;
            }
            '\\' => {
                if let Some(next) = chars.next() {
                    word.push(next);
                    has_word = true;
                }
            }
            '`' => return None,
            '$' if chars.peek() == Some(&'(') => return None,
            '>' => {
                // A bare fd number before `>` is syntax, not an argument.
                if has_word && word.chars().all(|d| d.is_ascii_digit()) {
                    word.clear();
                    has_word = false;
                }
                end_word(&mut words, &mut word, &mut has_word);
                match chars.next() {
                    Some('>') => return None,
                    Some('&') => {
                        // fd duplication such as 2>&1: read-only.
                        while chars.peek().is_some_and(|d| d.is_ascii_digit()) {
                            chars.next();
                        }
                    }
                    Some('/') => {
                        let mut target = String::from("/");
                        while let Some(&next) = chars.peek() {
                            if next.is_whitespace() || matches!(next, ';' | '|' | '&' | '>' | '<') {
                                break;
                            }
                            target.push(next);
                            chars.next();
                        }
                        if target != "/dev/null" {
                            return None;
                        }
                    }
                    _ => return None,
                }
            }
            '<' => {
                if chars.peek().is_some_and(|p| matches!(p, '(' | '<')) {
                    return None;
                }
                // Input redirection reads a file; the target becomes an extra
                // word for the allowlist.
                end_word(&mut words, &mut word, &mut has_word);
            }
            ';' => {
                end_word(&mut words, &mut word, &mut has_word);
                end_command(&mut pipeline, &mut words);
                end_pipeline(&mut pipelines, &mut pipeline);
            }
            '&' => {
                if chars.peek() == Some(&'&') {
                    chars.next();
                } else {
                    return None; // a background job
                }
                end_word(&mut words, &mut word, &mut has_word);
                end_command(&mut pipeline, &mut words);
                end_pipeline(&mut pipelines, &mut pipeline);
            }
            '|' => {
                if chars.peek() == Some(&'|') {
                    chars.next();
                    end_word(&mut words, &mut word, &mut has_word);
                    end_command(&mut pipeline, &mut words);
                    end_pipeline(&mut pipelines, &mut pipeline);
                } else {
                    end_word(&mut words, &mut word, &mut has_word);
                    end_command(&mut pipeline, &mut words);
                }
            }
            '\n' => {
                end_word(&mut words, &mut word, &mut has_word);
                end_command(&mut pipeline, &mut words);
                end_pipeline(&mut pipelines, &mut pipeline);
            }
            c if c.is_whitespace() => {
                end_word(&mut words, &mut word, &mut has_word);
            }
            other => {
                word.push(other);
                has_word = true;
            }
        }
    }
    if quote.is_some() {
        return None;
    }
    end_word(&mut words, &mut word, &mut has_word);
    end_command(&mut pipeline, &mut words);
    end_pipeline(&mut pipelines, &mut pipeline);
    Some(pipelines)
}

/// Whether one simple command (with leading wrappers already removed) reads.
fn words_read_only(words: &[String]) -> bool {
    let mut words = words;
    loop {
        let Some(first) = words.first().map(String::as_str) else {
            return true;
        };
        if first.contains('=') && !first.starts_with('-') {
            return false; // an environment override can change what runs
        }
        match first {
            "timeout" => {
                let mut i = 1;
                while i < words.len() {
                    let w = words[i].as_str();
                    if matches!(w, "-s" | "-k" | "--signal" | "--kill-after") {
                        i += 2;
                    } else if w.starts_with('-') {
                        i += 1;
                    } else {
                        break;
                    }
                }
                if i >= words.len() {
                    return false;
                }
                words = &words[i + 1..];
            }
            "command" => {
                let rest = &words[1..];
                if rest
                    .first()
                    .is_some_and(|w| matches!(w.as_str(), "-v" | "-V"))
                {
                    return true;
                }
                if rest.first().map(String::as_str) == Some("--") {
                    words = &rest[1..];
                } else {
                    words = rest;
                }
            }
            _ => break,
        }
    }
    let Some(first) = words.first().map(String::as_str) else {
        return true;
    };
    let args = &words[1..];
    match first {
        "cd" | "ls" | "cat" | "head" | "tail" | "wc" | "echo" | "printf" | "pwd" | "basename"
        | "dirname" | "realpath" | "stat" | "file" | "du" | "df" | "cmp" | "comm" | "cut"
        | "tr" | "nl" | "rev" | "paste" | "column" | "fold" | "fmt" | "expand" | "unexpand"
        | "od" | "xxd" | "strings" | "md5sum" | "sha1sum" | "sha256sum" | "readlink" | "which"
        | "type" | "test" | "[" | "true" | "false" | "grep" | "egrep" | "fgrep" => true,
        "rg" => !args.iter().any(|w| {
            w == "--pre"
                || w.starts_with("--pre=")
                || w == "--pre-glob"
                || w.starts_with("--pre-glob=")
        }),
        "sort" => !args.iter().any(|w| {
            w == "-o"
                || w.starts_with("-o")
                || w == "--output"
                || w.starts_with("--output=")
                || w == "--compress-program"
                || w.starts_with("--compress-program=")
        }),
        "uniq" => uniq_positionals(args) <= 1,
        "diff" => !args
            .iter()
            .any(|w| w == "-o" || w == "--output" || w.starts_with("--output=")),
        "sed" => sed_reads_only(args),
        "find" => !args.iter().any(|w| {
            matches!(
                w.as_str(),
                "-exec" | "-execdir" | "-ok" | "-okdir" | "-delete" | "-fls"
            ) || w.starts_with("-fprint")
        }),
        "git" => git_reads_only(args),
        "xargs" => xargs_reads_only(args),
        _ => false,
    }
}

/// How many file arguments `uniq` was given. A second one is the output file.
fn uniq_positionals(args: &[String]) -> usize {
    let mut i = 0;
    let mut positionals = 0;
    while i < args.len() {
        let w = args[i].as_str();
        if w == "--" {
            positionals += args.len() - i - 1;
            break;
        }
        if matches!(
            w,
            "-f" | "-s" | "-w" | "--skip-fields" | "--skip-chars" | "--check-chars"
        ) {
            i += 2;
            continue;
        }
        if w.starts_with('-') && w != "-" {
            i += 1;
            continue;
        }
        positionals += 1;
        i += 1;
    }
    positionals
}

/// Whether `sed`'s flags and script only print. In-place edits, `-e`/`-f`
/// scripts, and a `w`/`e` script command are refused.
fn sed_reads_only(args: &[String]) -> bool {
    let mut i = 0;
    while i < args.len() {
        let w = args[i].as_str();
        if w == "--" {
            i += 1;
            break;
        }
        if w.starts_with('-') && w != "-" {
            match w {
                "-n" | "-E" | "-r" | "-s" | "-u" | "--quiet" | "--silent" | "--regexp-extended"
                | "--separate" | "--unbuffered" => i += 1,
                _ => return false,
            }
            continue;
        }
        break;
    }
    let Some(script) = args.get(i).map(String::as_str) else {
        return false;
    };
    sed_script_reads_only(script)
}

fn sed_script_reads_only(script: &str) -> bool {
    for part in script.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let op = part.trim_start_matches(|c: char| {
            c.is_ascii_digit() || matches!(c, '$' | ',' | '+' | '~' | ' ')
        });
        if op.len() == 1
            && op.chars().all(|c| {
                matches!(
                    c,
                    'p' | 'd'
                        | 'q'
                        | 'Q'
                        | '='
                        | 'l'
                        | 'n'
                        | 'N'
                        | 'P'
                        | 'D'
                        | 'h'
                        | 'H'
                        | 'g'
                        | 'G'
                        | 'x'
                        | 'z'
                        | 'b'
                        | 't'
                        | 'T'
                )
            })
        {
            continue;
        }
        if !sed_substitution_reads_only(op) {
            return false;
        }
    }
    true
}

fn sed_substitution_reads_only(op: &str) -> bool {
    let mut chars = op.chars();
    if !matches!(chars.next(), Some('s' | 'y')) {
        return false;
    }
    let Some(delim) = chars.next() else {
        return false;
    };
    let rest: String = chars.collect();
    let mut pieces = 0usize;
    let mut start = 0usize;
    let mut escaped = false;
    for (i, c) in rest.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
            continue;
        }
        if c == delim {
            pieces += 1;
            start = i + c.len_utf8();
        }
    }
    if pieces < 2 {
        return false;
    }
    rest[start..]
        .chars()
        .all(|c| matches!(c, 'g' | 'i' | 'I' | 'p' | 'm' | 'M' | '0'..='9'))
}

/// The only `git` subcommands whose job is to look, plus the flags that let
/// them write a file or launch a program.
fn git_reads_only(args: &[String]) -> bool {
    let mut i = 0;
    while i < args.len() {
        let w = args[i].as_str();
        match w {
            "-C" | "--git-dir" | "--work-tree" | "--namespace" => i += 2,
            "--no-pager" | "-P" | "--bare" | "--no-replace-objects" | "--literal-pathspecs" => {
                i += 1
            }
            _ if w.starts_with("--git-dir=") || w.starts_with("--work-tree=") => i += 1,
            _ => break,
        }
    }
    let Some(sub) = args.get(i).map(String::as_str) else {
        return false;
    };
    let rest = &args[i + 1..];
    if rest.iter().any(|w| {
        w == "--output"
            || w.starts_with("--output=")
            || w == "--ext-diff"
            || w.starts_with("--open-files-in-pager")
            || (sub == "grep" && w == "-O")
    }) {
        return false;
    }
    matches!(
        sub,
        "log"
            | "show"
            | "status"
            | "diff"
            | "rev-parse"
            | "rev-list"
            | "grep"
            | "ls-files"
            | "ls-tree"
            | "blame"
            | "shortlog"
            | "describe"
            | "cat-file"
            | "whatchanged"
            | "version"
            | "help"
    )
}

/// `xargs` runs the command that follows its options; only allow it when that
/// command is itself read-only.
fn xargs_reads_only(args: &[String]) -> bool {
    let mut i = 0;
    while i < args.len() {
        let w = args[i].as_str();
        if w == "--" {
            i += 1;
            break;
        }
        if !w.starts_with('-') || w == "-" {
            break;
        }
        if matches!(
            w,
            "-I" | "-n"
                | "-L"
                | "-P"
                | "-s"
                | "-d"
                | "-E"
                | "-a"
                | "--max-args"
                | "--max-lines"
                | "--max-procs"
                | "--max-chars"
                | "--delimiter"
                | "--eof"
                | "--arg-file"
                | "--replace"
        ) {
            i += 2;
        } else {
            i += 1;
        }
    }
    let rest = &args[i.min(args.len())..];
    rest.is_empty() || words_read_only(rest)
}

#[cfg(test)]
mod tests {
    use super::shell_reads_only;

    #[test]
    fn given_shell_commands_when_the_runner_asks_whether_they_read_then_only_readers_say_yes() {
        for command in [
            "ls -la && grep -rn \"needle\" crates | head -20",
            "cd /tmp/tree && sed -n '1,60p' crates/pearl-ui/src/app/keys.rs",
            "git log --oneline -8 -- crates/pearl-ui/src/app/keys.rs",
            "find crates -name '*.rs' | xargs wc -l",
            "ls target/debug/pearl 2>/dev/null; wc -l pearl-log.jsonl 2>&1",
            "grep -n needle file | sort -u | cut -d: -f1",
            "command -v git",
        ] {
            assert!(
                shell_reads_only(command),
                "a read-only command was treated as a write: {command}"
            );
        }
        for command in [
            "echo x > out.txt",
            "echo x >> out.txt",
            "sed -i 's/a/b/' file",
            "sed 's/a/b/w out.txt' file",
            "find . -delete",
            "find . -exec rm {} +",
            "find . -fprint out.txt",
            "touch out.txt",
            "git commit -m x",
            "git diff --output=out.txt",
            "sort -o out.txt in.txt",
            "uniq in.txt out.txt",
            "echo $(rm x)",
            "echo `rm x`",
            "grep x file | tee out.txt",
            "cat file &",
            "LC_ALL=C grep x file",
            "python3 -c 'print(1)'",
        ] {
            assert!(
                !shell_reads_only(command),
                "a writing command was treated as a read: {command}"
            );
        }
    }
}
