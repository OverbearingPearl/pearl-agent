//! carry --- where a finished answer says the work belongs.
//!
//! One line's answer often ends by naming work that lives in another line's
//! worktree: a sibling crate, a playground, a second checkout. The queue has
//! nowhere to put that knowledge unless a human goes looking for it, so this
//! module reads the answer and says which other lines it points at.
//!
//! It reads words, not intent: a path-like token that lands in another line's
//! worktree is one target, and nothing here starts anything. An offer is only
//! a proposal the surface may hand to `Queue::carry_to`; the row it opens stays
//! held until a human presses `␠`, so a wrong guess costs one keystroke rather
//! than a round.

use crate::next;
use crate::{Line, Node, NodeId};

/// How much of a title an offer keeps, in characters.
const ROOM: usize = 160;

/// A line an answer points at, and the one line a carrier would open there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// The line whose worktree the answer names.
    pub line: NodeId,
    /// That line's name, as the surface draws it.
    pub name: String,
    /// The carrier's title: the gap the answer names, or the row's own title.
    pub title: String,
}

/// The other lines `node`'s answer points at, every one of them.
///
/// The order is where the answer mentions them, so the first line the answer
/// named is the first offer the human is asked about. A line whose worktree
/// contains another offered line's worktree is dropped as the shorter reading
/// of the same mention: `/r/crates` says nothing new once `/r/crates/tui` is
/// already one of the targets.
pub fn offers(node: &Node, lines: &[Line]) -> Vec<Offer> {
    let Some(answer) = node.result.as_deref() else {
        return Vec::new();
    };
    let own = node.line;
    let mut hits: Vec<Hit<'_>> = Vec::new();
    for token in tokens(answer) {
        let mut best: Option<Hit<'_>> = None;
        for line in lines {
            if Some(line.id) == own {
                continue;
            }
            let Some(matched) = lands(&token, line) else {
                continue;
            };
            let strength = matched * line.worktree_path().map_or(0, str::len);
            if best.is_none_or(|held| strength > held.strength) {
                best = Some(Hit { line, strength });
            }
        }
        if let Some(hit) = best
            && !hits.iter().any(|held| held.line.id == hit.line.id)
        {
            hits.push(hit);
        }
    }
    // The longer path wins when two offered lines nest: the shorter is the
    // same mention read with less said.
    let kept: Vec<Hit<'_>> = hits
        .iter()
        .copied()
        .filter(|hit| {
            !hits.iter().any(|other| {
                let other_path = other.line.worktree_path().unwrap_or_default();
                let hit_path = hit.line.worktree_path().unwrap_or_default();
                other_path.len() > hit_path.len() && under(other_path, hit_path)
            })
        })
        .collect();
    let title = title(node.result.as_deref(), &node.title);
    kept.into_iter()
        .map(|hit| Offer {
            line: hit.line.id,
            name: hit.line.name.clone(),
            title: title.clone(),
        })
        .collect()
}

/// The title a carrier opened for `answer` carries: the gap the answer named in
/// its next block, and the row's own title when there is no block. One line,
/// cut to something a queue row can draw.
pub fn title(answer: Option<&str>, fallback: &str) -> String {
    let gap = answer
        .map(|text| next::split(text).1.left)
        .map(|left| crate::one_line(&left))
        .unwrap_or_default();
    let said = if gap.is_empty() {
        crate::one_line(fallback)
    } else {
        gap
    };
    let short: String = said.chars().take(ROOM).collect();
    if short.trim().is_empty() {
        String::from("carried by hand")
    } else {
        short
    }
}

#[derive(Clone, Copy)]
struct Hit<'a> {
    line: &'a Line,
    strength: usize,
}

/// One word of the answer that could name a place.
struct Token<'a> {
    text: &'a str,
    /// Whether the model wrote the word inside backticks: a plain word between
    /// backticks is a name, not prose that happens to spell it.
    quoted: bool,
}

/// How many trailing components of `line`'s worktree head the token, if they
/// do: the whole path, or the shortest suffix of it the token starts with.
/// Baselines have no worktree and are never carrier targets.
fn lands(token: &Token<'_>, line: &Line) -> Option<usize> {
    let path = parts(line.worktree_path()?);
    if path.is_empty() {
        return None;
    }
    let parts = parts(token.text);
    if parts.is_empty() {
        return None;
    }
    for take in (1..=path.len().min(parts.len())).rev() {
        if path[path.len() - take..] == parts[..take] {
            // A bare word that only happens to spell a directory name is prose
            // ("main", "crates"); a path, a name with a hyphen, or a name the
            // model put in backticks is a mention of that place.
            let spelled = token.quoted
                || token.text.contains('/')
                || (cfg!(windows) && token.text.contains('\\'))
                || token.text.contains('-')
                || token.text.contains('_');
            if take == path.len() || spelled {
                return Some(take);
            }
            return None;
        }
    }
    None
}

/// The components of a path a mention may name, with the platform's spelling
/// rules applied. On Unix `/` is the only separator and case is part of the
/// name; on Windows both separators count, case folds and `\\?\` is dropped,
/// because that is how the same place can be written in an answer.
fn parts(text: &str) -> Vec<String> {
    #[cfg(windows)]
    {
        crate::paths::key(text)
            .split('\\')
            .filter(|part| !part.is_empty() && *part != ".")
            .map(str::to_string)
            .collect()
    }
    #[cfg(not(windows))]
    {
        text.trim_start_matches("./")
            .trim_start_matches('/')
            .trim_end_matches('/')
            .split('/')
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect()
    }
}

/// Whether `outer` reads as the same path with more of it said.
fn under(outer: &str, inner: &str) -> bool {
    #[cfg(windows)]
    {
        let outer = parts(outer);
        let inner = parts(inner);
        !inner.is_empty() && outer.len() > inner.len() && outer.starts_with(&inner)
    }
    #[cfg(not(windows))]
    {
        outer.len() > inner.len()
            && outer.ends_with(inner)
            && outer.as_bytes()[outer.len() - inner.len() - 1] == b'/'
    }
}

/// The words and backticked spans of an answer, in the order they appear.
fn tokens(answer: &str) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at < answer.len() {
        let c = answer[at..]
            .chars()
            .next()
            .expect("a char at a char boundary");
        if c == '`'
            && let Some(end) = answer[at + 1..].find('`')
        {
            let text = &answer[at + 1..at + 1 + end];
            if !text.is_empty() && !text.contains(char::is_whitespace) {
                out.push(Token { text, quoted: true });
            }
            at += end + 2;
            continue;
        }
        if c.is_whitespace() || is_break(c) {
            at += c.len_utf8();
            continue;
        }
        let start = at;
        while at < answer.len() {
            let c = answer[at..]
                .chars()
                .next()
                .expect("a char at a char boundary");
            if c.is_whitespace() || (is_break(c) && !drive_colon(answer, at)) {
                break;
            }
            at += c.len_utf8();
        }
        let text = if cfg!(windows) {
            answer[start..at].trim_end_matches(['.', '/', '\\', '。'])
        } else {
            answer[start..at].trim_end_matches(['.', '/', '。'])
        };
        if !text.is_empty() {
            out.push(Token {
                text,
                quoted: false,
            });
        }
    }
    out
}

/// Whether the colon at `at` belongs to a Windows drive letter, as in
/// `C:\work`, rather than ending a clause the way prose uses a colon.
fn drive_colon(answer: &str, at: usize) -> bool {
    if !cfg!(windows) || !answer[at..].starts_with(':') {
        return false;
    }
    matches!(answer[at + 1..].chars().next(), Some('/') | Some('\\'))
}

/// What ends a word without being part of it: the marks prose puts around a
/// path rather than inside one. `/` is not here -- it is the path itself.
fn is_break(c: char) -> bool {
    matches!(
        c,
        ',' | ';'
            | ':'
            | '('
            | ')'
            | '['
            | ']'
            | '{'
            | '}'
            | '"'
            | '\''
            | '|'
            | '<'
            | '>'
            | '，'
            | '；'
            | '：'
            | '（'
            | '）'
            | '“'
            | '”'
            | '、'
            | '。'
    )
}
