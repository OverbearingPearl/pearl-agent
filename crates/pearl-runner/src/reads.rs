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
/// The leading `cd <one path>` walk-ins of a shell command and what remains.
/// The shell a row is handed starts at the root of its copy, so a command
/// written with an absolute `cd` in front still names its file relative to
/// that root.
fn split_walk_in(command: &str) -> (Vec<String>, &str) {
    let mut c = command.trim_start();
    let mut walked = Vec::new();
    loop {
        let Some(rest) = c.strip_prefix("cd ") else {
            return (walked, c);
        };
        let Some(cut) = rest.find("&&").or_else(|| rest.find(';')) else {
            return (walked, c);
        };
        let dir = rest[..cut].trim();
        if dir.is_empty() || dir.split_whitespace().count() != 1 {
            return (walked, c);
        }
        walked.push(dir.to_string());
        c = rest[cut..]
            .trim_start_matches("&&")
            .trim_start_matches(';')
            .trim_start();
    }
}

/// A clean lexical path: no `.` or `..` components and no trailing slash.
/// Used as the shared key for what the `read` tool and a shell read saw.
fn clean_path(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::Component;
    let mut out = std::path::PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push(part.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The workspace-relative key a read or shell path names. A shell command may
/// start with `cd`, and either tool may name a file relatively or absolutely;
/// all of those spellings meet here so a repeat is recognized whichever way
/// it was asked.
pub(crate) fn read_path_key(
    path: &str,
    root: Option<&std::path::Path>,
    walked: &[String],
) -> String {
    let raw = std::path::Path::new(path.trim());
    let mut base = root.map(clean_path);
    for dir in walked {
        let dir = std::path::Path::new(dir);
        if dir.is_absolute() {
            base = Some(clean_path(dir));
        } else if let Some(current) = base.as_ref() {
            base = Some(clean_path(&current.join(dir)));
        }
    }
    let resolved = if raw.is_absolute() {
        clean_path(raw)
    } else if let Some(base) = base.as_ref() {
        clean_path(&base.join(raw))
    } else {
        clean_path(raw)
    };
    // The key is shared with the `read` tool, which spells a path with forward
    // slashes on every platform; a Windows separator folds to `/` here.
    let key = |path: &std::path::Path| {
        path.to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/")
    };
    if let Some(root) = root {
        let root = clean_path(root);
        if let Ok(rel) = resolved.strip_prefix(&root) {
            return key(rel);
        }
        if let (Ok(root), Ok(path)) = (root.canonicalize(), resolved.canonicalize())
            && let Ok(rel) = path.strip_prefix(&root)
        {
            return key(rel);
        }
    }
    key(&resolved)
}

/// One file range a shell command plainly prints. `start` is the first file
/// line in the output; a sed range also names its own end. Pipeline stages
/// that only number or truncate lines preserve the mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShellReadSpec {
    pub(crate) path: String,
    pub(crate) walked: Vec<String>,
    pub(crate) start: usize,
    pub(crate) sed_range: Option<(usize, usize)>,
}

fn positive_number(text: &str) -> Option<usize> {
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn sed_range_script(script: &str) -> Option<(usize, usize)> {
    let expr = script.trim();
    let range = expr.strip_suffix('p')?.split_once(',')?;
    let start = positive_number(range.0.trim())?;
    let end = positive_number(range.1.trim())?;
    if start == 0 || end < start {
        return None;
    }
    Some((start, end))
}

fn sed_source_range(words: &[String]) -> Option<(String, usize, usize)> {
    let args = &words[1..];
    let mut numbered = false;
    let mut positionals = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let w = args[i].as_str();
        if w == "--" {
            positionals.extend(args[i + 1..].iter().cloned());
            break;
        }
        if w.starts_with('-') && w != "-" {
            match w {
                "-n" | "--quiet" | "--silent" => numbered = true,
                "-E" | "-r" | "-s" | "-u" | "--regexp-extended" | "--separate" | "--unbuffered" => {
                }
                _ => return None,
            }
            i += 1;
            continue;
        }
        positionals.push(w.to_string());
        i += 1;
    }
    if !numbered || positionals.len() != 2 {
        return None;
    }
    let (start, end) = sed_range_script(&positionals[0])?;
    if positionals[1].trim().is_empty() {
        return None;
    }
    Some((positionals[1].clone(), start, end))
}

fn head_args(args: &[String]) -> Option<(Option<usize>, Vec<String>)> {
    let mut i = 0;
    let mut limit = None;
    let mut positionals = Vec::new();
    while i < args.len() {
        let w = args[i].as_str();
        if w == "--" {
            positionals.extend(args[i + 1..].iter().cloned());
            break;
        }
        if w == "-n" {
            limit = Some(positive_number(args.get(i + 1)?)?);
            i += 2;
        } else if let Some(value) = w.strip_prefix("-n") {
            limit = Some(positive_number(value)?);
            i += 1;
        } else if let Some(value) = w.strip_prefix("--lines=") {
            limit = Some(positive_number(value)?);
            i += 1;
        } else if w.starts_with('-') && w.len() > 1 && w[1..].chars().all(|c| c.is_ascii_digit()) {
            limit = Some(positive_number(&w[1..])?);
            i += 1;
        } else if w.starts_with('-') && w != "-" {
            return None;
        } else {
            positionals.push(w.to_string());
            i += 1;
        }
    }
    Some((limit, positionals))
}

fn cat_args(args: &[String]) -> Option<Vec<String>> {
    let mut i = 0;
    let mut positionals = Vec::new();
    while i < args.len() {
        let w = args[i].as_str();
        if w == "--" {
            positionals.extend(args[i + 1..].iter().cloned());
            break;
        }
        if w.starts_with("--") {
            if matches!(
                w,
                "--number"
                    | "--number-nonblank"
                    | "--show-all"
                    | "--show-ends"
                    | "--show-tabs"
                    | "--show-nonprinting"
            ) {
                i += 1;
                continue;
            }
            return None;
        }
        if w.starts_with('-') && w != "-" {
            if !w[1..]
                .chars()
                .all(|c| matches!(c, 'n' | 'b' | 'A' | 'e' | 'E' | 't' | 'T' | 'v' | 'u'))
            {
                return None;
            }
            i += 1;
            continue;
        }
        positionals.push(w.to_string());
        i += 1;
    }
    Some(positionals)
}

fn nl_args(args: &[String]) -> Option<Vec<String>> {
    let mut positionals = Vec::new();
    for w in args {
        if w.starts_with('-') && w != "-" {
            if !matches!(w.as_str(), "-ba" | "-bt" | "-bn") {
                return None;
            }
            continue;
        }
        positionals.push(w.clone());
    }
    Some(positionals)
}

fn file_source(words: &[String]) -> Option<(String, usize, Option<(usize, usize)>)> {
    match words.first().map(String::as_str)? {
        "sed" => {
            let (path, start, end) = sed_source_range(words)?;
            Some((path, start, Some((start, end))))
        }
        "head" => {
            let (_, positionals) = head_args(&words[1..])?;
            if positionals.len() != 1 {
                return None;
            }
            Some((positionals[0].clone(), 1, None))
        }
        "cat" => {
            let positionals = cat_args(&words[1..])?;
            if positionals.len() != 1 {
                return None;
            }
            Some((positionals[0].clone(), 1, None))
        }
        "nl" => {
            let positionals = nl_args(&words[1..])?;
            if positionals.len() != 1 {
                return None;
            }
            Some((positionals[0].clone(), 1, None))
        }
        _ => None,
    }
}

/// A path token the shell will pass to the reader as one literal file.
/// Quotes were already stripped by the tokenizer, so a glob, variable, tilde
/// or comment could expand into a different file (or several); such a token
/// cannot be keyed against the tool read map.
fn plain_shell_path(path: &str) -> bool {
    path != "-"
        && !path.starts_with('~')
        && !path
            .chars()
            .any(|c| matches!(c, '*' | '?' | '[' | ']' | '{' | '}' | '$' | '`' | '#'))
}

fn pass_through_stage(words: &[String]) -> bool {
    match words.first().map(String::as_str) {
        Some("cat") => cat_args(&words[1..]).is_some_and(|p| p.is_empty()),
        Some("nl") => nl_args(&words[1..]).is_some_and(|p| p.is_empty()),
        Some("head") => head_args(&words[1..]).is_some_and(|(_, p)| p.is_empty()),
        _ => false,
    }
}

/// `tail` reading its standard input: `tail -n N`, and not the older `-N`
/// alone? Both end the stream at its last N lines. `tail -n +N` starts
/// instead of ending, `tail -f` never settles, and a file operand names its
/// own source, so each of those returns none.
fn tail_args(args: &[String]) -> Option<Vec<String>> {
    let mut i = 0;
    let mut positionals = Vec::new();
    while i < args.len() {
        let w = args[i].as_str();
        if w == "--" {
            positionals.extend(args[i + 1..].iter().cloned());
            break;
        }
        if w == "-n" {
            positive_number(args.get(i + 1)?)?;
            i += 2;
        } else if let Some(value) = w.strip_prefix("-n") {
            positive_number(value)?;
            i += 1;
        } else if let Some(value) = w.strip_prefix("--lines=") {
            positive_number(value)?;
            i += 1;
        } else if w.starts_with('-') && w.len() > 1 && w[1..].chars().all(|c| c.is_ascii_digit()) {
            positive_number(&w[1..])?;
            i += 1;
        } else if w.starts_with('-') && w != "-" {
            return None;
        } else {
            positionals.push(w.to_string());
            i += 1;
        }
    }
    Some(positionals)
}

/// `wc` counting the stream it was piped: only the count requests, and not a
/// file operand, which would count that file instead.
fn wc_stdin_only(args: &[String]) -> bool {
    args.iter().all(|w| {
        matches!(
            w.as_str(),
            "-l" | "-c" | "-w" | "-m" | "--lines" | "--bytes" | "--words" | "--chars"
        )
    })
}

/// A pipeline stage that shows only a view of what reached it: it numbers or
/// truncates the lines, or counts them. Such a command is never *recorded* as
/// a read -- a count holds no lines and a tail holds only the end, so no
/// pointer may claim the log holds that range -- but the advice to open the
/// range with the read tool is still about the same file and the same lines.
fn viewing_stage(words: &[String]) -> bool {
    match words.first().map(String::as_str) {
        Some("tail") => tail_args(&words[1..]).is_some_and(|p| p.is_empty()),
        Some("wc") => wc_stdin_only(&words[1..]),
        _ => pass_through_stage(words),
    }
}

/// The file range a single read-only shell pipeline prints. Anything that
/// filters, reorders, runs more than one command, or can write returns none:
/// no pointer should claim bytes the log does not actually hold.
pub(crate) fn shell_read_spec(command: &str) -> Option<ShellReadSpec> {
    let (walked, rest) = split_walk_in(command);
    let mut pipelines = shell_pipelines(rest)?;
    if pipelines.len() != 1 {
        return None;
    }
    let stages = pipelines.pop()?;
    let (first, rest) = stages.split_first()?;
    let (path, start, sed_range) = file_source(first)?;
    if !plain_shell_path(&path) || !rest.iter().all(|stage| pass_through_stage(stage)) {
        return None;
    }
    Some(ShellReadSpec {
        path,
        walked,
        start,
        sed_range,
    })
}

/// The one sentence the loop adds when a turn asks for a file range through
/// `sed -n 'A,Bp'` instead of the read tool. The log keeps the tool answer
/// alone; the sentence is wire-only and appears at the tail of that answer.
///
/// A pipeline that only numbers, truncates or counts the range still gets the
/// sentence: the person wanted lines of this file either way, and the shell
/// command with a `| head` or a `| wc -l` after it is the shape that costs
/// most -- `shell_read_spec` refuses those -- so the advice cannot be gated
/// on the same refusal.
pub(crate) fn sed_range_nudge(command: &str) -> Option<String> {
    let (_, rest) = split_walk_in(command);
    let mut pipelines = shell_pipelines(rest)?;
    if pipelines.len() != 1 {
        return None;
    }
    let stages = pipelines.pop()?;
    let (first, tail) = stages.split_first()?;
    let (path, start, end) = sed_source_range(first)?;
    if !plain_shell_path(&path) || !tail.iter().all(|stage| viewing_stage(stage)) {
        return None;
    }
    Some(format!(
        "read this with the read tool: offset {start}, limit {} -- it names the file and skips the baseline every shell command pays",
        end - start + 1
    ))
}

/// The number of output lines a successful shell command printed after the
/// `exit N` header. A shell answer cut by the tool's byte budget is not a
/// complete read, so it is not recorded as one.
pub(crate) fn shell_output_lines(content: &str) -> Option<usize> {
    if content.contains("bytes omitted") {
        return None;
    }
    let body = content.split_once('\n').map_or("", |(_, body)| body);
    let lines = body.lines().count();
    (lines > 0).then_some(lines)
}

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

#[cfg(test)]
mod shell_read_tests {
    use super::*;

    #[test]
    fn given_a_piped_sed_range_when_parsed_then_the_range_and_file_are_known() {
        let spec = shell_read_spec("cd /tmp/tree && sed -n '10,20p' crates/a.rs | cat -n").unwrap();
        assert_eq!(spec.path, "crates/a.rs");
        assert_eq!(spec.start, 10);
        assert_eq!(spec.sed_range, Some((10, 20)));
        assert_eq!(spec.walked, vec!["/tmp/tree".to_string()]);
        let nudge = sed_range_nudge("sed -n '10,20p' crates/a.rs | cat -n").unwrap();
        assert!(nudge.contains("offset 10, limit 11"), "{nudge}");
    }

    #[test]
    fn given_a_reader_with_a_filtering_or_writing_tail_then_it_is_not_recorded_as_a_read() {
        assert!(shell_read_spec("sed -n '1,20p' a.rs | grep needle").is_none());
        assert!(shell_read_spec("sed -n '1,20p' a.rs | wc -l").is_none());
        assert!(shell_read_spec("sed -n '1,20p' a.rs > out.txt").is_none());
        assert!(shell_read_spec("sed -n '1,20p' a.rs; echo done").is_none());
        assert!(shell_read_spec("sed -n '1,20p' a.rs | tail -n 5").is_none());
    }

    #[test]
    fn given_a_sed_range_counted_or_truncated_by_a_pipeline_when_nudged_then_the_read_tool_still_answers_the_range()
     {
        for command in [
            "sed -n '10,20p' crates/a.rs",
            "sed -n '10,20p' crates/a.rs | cat -n",
            "sed -n '10,20p' crates/a.rs | nl -ba",
            "sed -n '10,20p' crates/a.rs | head -n 5",
            "sed -n '10,20p' crates/a.rs | cat -n | head -n 5",
            "sed -n '10,20p' crates/a.rs | tail -n 5",
            "sed -n '10,20p' crates/a.rs | tail -5",
            "sed -n '10,20p' crates/a.rs | wc -l",
            "cd /tmp/tree && sed -n '10,20p' crates/a.rs | wc -l",
        ] {
            let nudge = sed_range_nudge(command).unwrap_or_else(|| panic!("no nudge: {command}"));
            assert!(nudge.contains("offset 10, limit 11"), "{command}: {nudge}");
        }
        for command in [
            "sed -n '10,20p' crates/a.rs | grep needle",
            "sed -n '10,20p' crates/a.rs | wc -l a.rs",
            "sed -n '10,20p' crates/a.rs | tail -n +5",
            "sed -n '10,20p' crates/a.rs | tail -f",
            "sed -n '10,20p' crates/a.rs | tail other.rs",
            "sed -n '10,20p' crates/a.rs | wc -l; echo done",
            "sed -n '10,20p' *.rs | wc -l",
            "grep -n needle crates/a.rs | wc -l",
        ] {
            assert!(
                sed_range_nudge(command).is_none(),
                "a command that does not print a readable range was nudged: {command}"
            );
        }
    }

    #[test]
    fn given_a_whole_file_reader_then_it_records_from_line_one() {
        let spec = shell_read_spec("cat -n a.txt | head -n 20").unwrap();
        assert_eq!(spec.path, "a.txt");
        assert_eq!(spec.start, 1);
        assert_eq!(spec.sed_range, None);
        assert!(shell_read_spec("head -n 20 a.txt").is_some());
        assert!(shell_read_spec("head -n -5 a.txt").is_none());
        assert!(shell_read_spec("cat a.txt b.txt").is_none());
        assert!(shell_read_spec("cat *.rs").is_none());
        assert!(shell_read_spec("cat $FILE").is_none());
        assert!(shell_read_spec("cat ~/a.txt").is_none());
        assert!(shell_read_spec("cat -").is_none());
    }

    #[test]
    fn given_path_spellings_when_keyed_then_the_same_workspace_file_shares_a_key() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let absolute = root.join("a.txt");
        assert_eq!(read_path_key("a.txt", Some(root), &[]), "a.txt");
        assert_eq!(read_path_key("./a.txt", Some(root), &[]), "a.txt");
        assert_eq!(
            read_path_key(&absolute.to_string_lossy(), Some(root), &[]),
            "a.txt"
        );
        assert_eq!(
            read_path_key("a.txt", Some(root), &[root.to_string_lossy().into_owned()]),
            "a.txt"
        );
        assert_eq!(
            read_path_key("a.txt", Some(root), &["crates".to_string()]),
            "crates/a.txt"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_key_folds_its_separator_to_a_slash() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(
            read_path_key("a.txt", Some(root), &["crates".to_string()]),
            "crates/a.txt"
        );
        assert_eq!(
            read_path_key(r"crates\a.txt", Some(root), &[]),
            "crates/a.txt"
        );
    }

    #[test]
    fn given_a_shell_answer_when_counting_lines_then_the_exit_header_is_not_content() {
        assert_eq!(shell_output_lines("exit 0\nalpha\nbeta"), Some(2));
        assert_eq!(shell_output_lines("exit 0"), None);
        assert_eq!(
            shell_output_lines("exit 0\n… 10 bytes omitted …\nalpha"),
            None
        );
    }
}
