//! split --- one typed message broken into the rows it plainly asks for.
//!
//! A person can type two or three requests in one draft. Sending them all
//! through one row makes one context, one ceiling and one answer carry every
//! one of them; splitting them into separate rows is cheap when the boundary
//! is already written down. This module reads only the shape of the text --
//! list markers, line breaks, semicolons and explicit "then/also" joins -- so
//! deciding to split costs no model round and never asks the endpoint what the
//! text means.
//!
//! It is deliberately conservative: fenced code and ambiguous prose stay one
//! row. A split is a convenience, not a claim to have understood the topic.

/// The most rows one typed message becomes. Beyond this the remainder stays
/// together in the last row, so a pasted book cannot flood the queue.
pub const MAX_SPLIT_TASKS: usize = 8;

/// What one draft breaks into, and how sure the reading is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split {
    /// The rows the draft becomes; the whole text as one entry when it does
    /// not split.
    pub tasks: Vec<String>,
    /// `true` when the boundary was read off a shape or a joining word rather
    /// than a bare separator the author typed. Several lines, a marked list,
    /// or a `然后` / `then` join can all be read as one instruction with an
    /// aside; only `;` / `；` was written as an explicit boundary, so a caller
    /// may ask before acting on a guess.
    pub guessed: bool,
}

/// Read `text` for the independent tasks its own punctuation and structure
/// already separate, and say which reading found them.
pub fn split_draft(text: &str) -> Split {
    let text = text.trim();
    if text.is_empty() {
        return Split {
            tasks: Vec::new(),
            guessed: false,
        };
    }
    // A code fence is part of one task; cutting it would leave the rows with
    // half a program.
    if text.contains("```") {
        return Split {
            tasks: vec![text.to_string()],
            guessed: false,
        };
    }
    let by_lines = split_on_lines(text);
    let (parts, guessed) = if by_lines.len() >= 2 {
        (by_lines, true)
    } else {
        split_on_separators(text)
    };
    let mut clean: Vec<String> = parts
        .into_iter()
        .map(|part| tidy(&part))
        // A stray separator or bare list marker left at a draft's edge names
        // no task: a row of nothing would sit in the queue asking for words.
        .filter(|part| carries_words(part))
        .collect();
    if clean.len() < 2 {
        return Split {
            tasks: vec![text.to_string()],
            guessed: false,
        };
    }
    if clean.len() > MAX_SPLIT_TASKS {
        let rest = clean.split_off(MAX_SPLIT_TASKS - 1);
        clean.push(rest.join("\n"));
    }
    Split {
        tasks: clean,
        guessed,
    }
}

/// Break `text` into the independent tasks its own punctuation and structure
/// already separate. A text with no clear boundary comes back unchanged.
pub fn split_tasks(text: &str) -> Vec<String> {
    split_draft(text).tasks
}

/// Split when the draft already has one task on each non-empty line or under
/// its own list marker. A short lead-in ending in a colon (`请做两件事：`) is
/// not itself a task and is dropped, not repeated on every child.
fn split_on_lines(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.len() < 2 {
        return vec![text.to_string()];
    }
    let marked = lines
        .iter()
        .filter(|line| list_body(line).is_some())
        .count();
    let all_taskish = lines.iter().all(|line| looks_like_task(line));
    if marked < 2 && !all_taskish {
        return vec![text.to_string()];
    }
    let mut out = Vec::with_capacity(lines.len());
    for (at, line) in lines.iter().enumerate() {
        let body = list_body(line).unwrap_or(line).trim();
        if at == 0 && marked >= 2 && is_lead_in(body) {
            continue;
        }
        if !body.is_empty() {
            out.push(body.to_string());
        }
    }
    if out.len() < 2 {
        vec![text.to_string()]
    } else {
        out
    }
}

/// Split a single line where the author put a semicolon or an explicit
/// "then/also" join between two instructions. The join itself is cut away;
/// the punctuation belongs to neither child. Returns whether any cut came
/// from a joining word rather than a bare separator the author typed.
fn split_on_separators(text: &str) -> (Vec<String>, bool) {
    let mut out = Vec::new();
    let mut rest = text.trim();
    let mut guessed = false;
    loop {
        // `to_ascii_lowercase` changes only ASCII bytes, so byte offsets in
        // the folded copy are the same offsets in the original.
        let lowered = rest.to_ascii_lowercase();
        let Some((at, cut, join)) = first_separator(rest, &lowered) else {
            break;
        };
        guessed |= join;
        let left = rest[..at].trim();
        if !left.is_empty() {
            out.push(left.to_string());
        }
        rest = rest[at + cut..].trim_start();
        if rest.is_empty() {
            break;
        }
    }
    if !rest.is_empty() {
        out.push(rest.to_string());
    }
    (out, guessed)
}

/// The first structural separator in `text`: its byte offset, its byte
/// length, and whether it is a joining-word guess rather than a bare
/// separator the author typed. A word join is matched before the bare
/// punctuation it starts with, so `；然后` is cut whole rather than leaving
/// `然后` at the head of the next row. A mark inside a quotation, a code span
/// or one word splits nothing.
fn first_separator(text: &str, lowered: &str) -> Option<(usize, usize, bool)> {
    const JOINS: [&str; 20] = [
        "，然后",
        "。然后",
        "；然后",
        ",然后",
        ".然后",
        "，另外",
        "。另外",
        "；另外",
        "，此外",
        "。此外",
        "；此外",
        "，同时",
        "。同时",
        "；同时",
        "，还有",
        "。还有",
        "；还有",
        "，接着",
        "。接着",
        "；接着",
    ];
    const EN_JOINS: [&str; 24] = [
        ", and then ",
        ". and then ",
        "; and then ",
        ", then ",
        ". then ",
        "; then ",
        ", also ",
        ". also ",
        "; also ",
        ", additionally ",
        ". additionally ",
        "; additionally ",
        ", meanwhile ",
        ". meanwhile ",
        "; meanwhile ",
        ", plus ",
        ". plus ",
        "; plus ",
        ", next ",
        ". next ",
        "; next ",
        ", afterwards ",
        ". afterwards ",
        "; afterwards ",
    ];
    let mut in_backtick = false;
    let mut in_double = false;
    let mut in_single = false;
    for (at, ch) in text.char_indices() {
        match ch {
            '`' => {
                in_backtick = !in_backtick;
                continue;
            }
            '"' => {
                in_double = !in_double;
                continue;
            }
            '“' => {
                in_double = true;
                continue;
            }
            '”' => {
                in_double = false;
                continue;
            }
            // A single quotation mark around a word encloses punctuation the
            // author is talking about, not a boundary between instructions.
            '\'' => {
                in_single = !in_single;
                continue;
            }
            _ => {}
        }
        if in_backtick || in_double || in_single {
            continue;
        }
        // A join carries punctuation of its own, so it is matched before the
        // bare mark it starts with: `；然后` is cut whole instead of leaving
        // `然后` at the head of the next row.
        let tail = &text[at..];
        for join in JOINS {
            if tail.starts_with(join) {
                return Some((at, join.len(), true));
            }
        }
        let tail = &lowered[at..];
        for join in EN_JOINS {
            if tail.starts_with(join) {
                return Some((at, join.len(), true));
            }
        }
        if ch == ';' || ch == '；' {
            // An ASCII mark glued to ASCII word characters on both sides
            // (`a;b`, `foo;bar`, `src/a;b`) is a character of one token --
            // code, a flag, a path -- rather than a boundary between two
            // clauses. Chinese is written without spaces, so `；` splits
            // whatever stands next to it.
            let word = |c: Option<char>| {
                c.is_some_and(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '\\')
                })
            };
            if ch == ';' {
                let before = text[..at].chars().next_back();
                let after = text[at + ch.len_utf8()..].chars().next();
                if word(before) && word(after) {
                    continue;
                }
            }
            return Some((at, ch.len_utf8(), false));
        }
    }
    None
}

/// The body of a line after one list marker, or `None` when it has none.
/// Bullets, `1.`, `1)`, `1、`, `(1)` and the circled numerals all count.
fn list_body(line: &str) -> Option<&str> {
    let text = line.trim_start();
    for marker in ["- ", "* ", "• ", "· ", "– ", "— "] {
        if let Some(rest) = text.strip_prefix(marker) {
            let rest = rest.trim();
            if !rest.is_empty() {
                return Some(rest);
            }
        }
    }
    let mut chars = text.char_indices();
    if let Some((_, ch)) = chars.next()
        && ('①'..='⑳').contains(&ch)
    {
        let rest = text[ch.len_utf8()..].trim_start_matches([' ', '.', '、', ')', '）']);
        if !rest.is_empty() {
            return Some(rest);
        }
    }
    for (open, close) in [('(', ')'), ('（', '）')] {
        if let Some(after) = text.strip_prefix(open) {
            let digits = after.chars().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0
                && let Some(rest) = after[digits..].strip_prefix(close)
            {
                let rest = rest.trim_start();
                if !rest.is_empty() {
                    return Some(rest);
                }
            }
        }
    }
    let digits = text.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 {
        let after = &text[digits..];
        if let Some(mark) = after.chars().next()
            && matches!(mark, '.' | ')' | '、' | ':' | '：')
        {
            let rest = &after[mark.len_utf8()..];
            // `1.5` and `12:30` are values, not list numbers: a marker needs
            // whitespace or a word after it.
            if rest
                .chars()
                .next()
                .is_some_and(|c| c.is_whitespace() || c.is_alphabetic())
            {
                let rest = rest.trim_start();
                if !rest.is_empty() {
                    return Some(rest);
                }
            }
        }
    }
    None
}

/// Whether one non-listed line still reads like a whole instruction rather
/// than a line a long paragraph happened to wrap onto.
fn looks_like_task(line: &str) -> bool {
    if list_body(line).is_some() {
        return true;
    }
    let text = line.trim();
    if text.chars().count() < 4 {
        return false;
    }
    if text.ends_with(['，', ',', '、', '：', ':', '（', '(', '—', '-']) {
        return false;
    }
    !text.starts_with(['，', ',', '、', '）', ')', '。', '.', '；', ';'])
}

/// A short introduction before a marked list, not an instruction of its own.
fn is_lead_in(text: &str) -> bool {
    let text = text.trim();
    text.ends_with([':', '：']) && text.chars().count() <= 40
}

/// Whether a split piece says anything -- a letter, a digit or a CJK
/// character. A lone `-`, `•`, `。` or `；` left at a draft's edge or between
/// two separators is not a task; putting it in its own row would ask the
/// human to read a queue row that names nothing.
fn carries_words(part: &str) -> bool {
    part.chars().any(|c| c.is_alphanumeric())
}

/// Trim the separator punctuation a split left at a child's edge.
fn tidy(part: &str) -> String {
    let mut text = part.trim();
    if let Some(body) = list_body(text) {
        text = body.trim();
    }
    text.trim_matches(|c: char| c.is_whitespace() || matches!(c, '，' | ',' | '；' | ';'))
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_instruction_is_left_whole() {
        assert_eq!(
            split_tasks("这个 oneshot 为什么报错 400"),
            vec!["这个 oneshot 为什么报错 400"]
        );
    }

    #[test]
    fn lines_become_one_task_each() {
        assert_eq!(
            split_tasks("修 oneshot bug\n深挖 Windows 问题"),
            vec!["修 oneshot bug", "深挖 Windows 问题"]
        );
    }

    #[test]
    fn a_marked_list_drops_its_lead_in_and_numbers() {
        assert_eq!(
            split_tasks("请做两件事：\n1. 修 oneshot bug\n2. 深挖 Windows 问题"),
            vec!["修 oneshot bug", "深挖 Windows 问题"]
        );
        assert_eq!(
            split_tasks("- 修 oneshot bug\n- 深挖 Windows 问题"),
            vec!["修 oneshot bug", "深挖 Windows 问题"]
        );
    }

    #[test]
    fn a_then_join_splits_into_two_rows() {
        assert_eq!(
            split_tasks("修改oneshot的bug，然后深挖windows的问题。对于后者提供解决方案即可"),
            vec![
                "修改oneshot的bug",
                "深挖windows的问题。对于后者提供解决方案即可"
            ]
        );
    }

    #[test]
    fn a_separator_at_either_end_never_becomes_a_row() {
        // A separator the human left at the start or end of the draft is
        // punctuation, not a task: no row may open for it.
        assert_eq!(
            split_tasks("修 oneshot bug；深挖 Windows 问题；"),
            vec!["修 oneshot bug", "深挖 Windows 问题"]
        );
        assert_eq!(
            split_tasks("；修 oneshot bug；深挖 Windows 问题"),
            vec!["修 oneshot bug", "深挖 Windows 问题"]
        );
        assert_eq!(
            split_tasks("修 oneshot bug；；深挖 Windows 问题"),
            vec!["修 oneshot bug", "深挖 Windows 问题"]
        );
        // Only a separator is not a task list at all; the draft stays whole.
        assert_eq!(split_tasks("；"), vec!["；"]);
        assert_eq!(split_tasks("；修 oneshot bug"), vec!["；修 oneshot bug"]);
    }

    #[test]
    fn a_bare_marker_line_never_becomes_a_row() {
        assert_eq!(
            split_tasks("- 修 oneshot bug\n-\n- 深挖 Windows 问题"),
            vec!["修 oneshot bug", "深挖 Windows 问题"]
        );
        assert_eq!(
            split_tasks("请做两件事：\n1. 修 oneshot bug\n2. 深挖 Windows 问题\n-"),
            vec!["修 oneshot bug", "深挖 Windows 问题"]
        );
        assert_eq!(
            split_tasks("请做两件事：\n1. 修 oneshot bug\n2. 深挖 Windows 问题\n。"),
            vec!["修 oneshot bug", "深挖 Windows 问题"]
        );
    }

    #[test]
    fn a_semicolon_splits_two_commands() {
        assert_eq!(
            split_tasks("修 oneshot bug；深挖 Windows 问题"),
            vec!["修 oneshot bug", "深挖 Windows 问题"]
        );
    }

    #[test]
    fn a_joining_word_is_a_guess_while_a_bare_semicolon_is_not() {
        let semi = split_draft("修 oneshot bug；深挖 Windows 问题");
        assert_eq!(semi.tasks, vec!["修 oneshot bug", "深挖 Windows 问题"]);
        assert!(
            !semi.guessed,
            "a separator the author typed was treated as a guess"
        );

        let joined = split_draft("修 oneshot bug，然后深挖 Windows 问题");
        assert_eq!(joined.tasks, vec!["修 oneshot bug", "深挖 Windows 问题"]);
        assert!(joined.guessed, "a joining word was acted on without asking");

        let english = split_draft("fix the parser, then audit the installer");
        assert_eq!(english.tasks, vec!["fix the parser", "audit the installer"]);
        assert!(
            english.guessed,
            "an English join was acted on without asking"
        );
    }

    #[test]
    fn a_semicolon_join_cuts_the_joining_word_with_it() {
        // The join is one separator: the word that made it a join does not
        // head the row that follows.
        assert_eq!(
            split_tasks("修 oneshot bug；然后深挖 Windows 问题"),
            vec!["修 oneshot bug", "深挖 Windows 问题"]
        );
        assert_eq!(
            split_tasks("修 oneshot bug；另外看看 view.rs"),
            vec!["修 oneshot bug", "看看 view.rs"]
        );
    }

    #[test]
    fn a_mark_inside_a_word_or_a_quotation_splits_nothing() {
        // A mark inside a token or a quotation the author is talking about is
        // a character of the draft rather than a boundary between two tasks.
        assert_eq!(
            split_tasks("在 tools.rs 里 grep -n 'foo;bar' 看看"),
            vec!["在 tools.rs 里 grep -n 'foo;bar' 看看"]
        );
        assert_eq!(
            split_tasks("跑一下 grep -n \"a;b\" src/main.rs"),
            vec!["跑一下 grep -n \"a;b\" src/main.rs"]
        );
        assert_eq!(
            split_tasks("为什么 `let a = 1; let b = 2;` 是两条语句"),
            vec!["为什么 `let a = 1; let b = 2;` 是两条语句"]
        );
    }

    #[test]
    fn a_fenced_code_block_stays_one_row() {
        let text = "修这个函数：\n```rust\nlet a = 1; let b = 2;\n```";
        assert_eq!(split_tasks(text), vec![text]);
    }

    #[test]
    fn a_wrapped_paragraph_stays_one_row() {
        let text = "修复这个问题，\n因为它在运行过程中会反复触发同一个错误。";
        assert_eq!(split_tasks(text), vec![text]);
    }

    #[test]
    fn an_overflowing_list_keeps_the_tail_in_the_last_row() {
        let text = (1..=10)
            .map(|n| format!("- task {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let split = split_tasks(&text);
        assert_eq!(split.len(), MAX_SPLIT_TASKS);
        assert!(split.last().unwrap().contains("task 9"));
        assert!(split.last().unwrap().contains("task 10"));
    }
}
