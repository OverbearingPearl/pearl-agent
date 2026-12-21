//! next --- the moves an answer ends with, and the block that carries them.
//!
//! An answer is read to find out what to do with it. The model ends every
//! answer a human will read with a fenced block that names what is still open
//! and the moves it would make next, and the surface offers each move on its
//! own key: the human presses the key and the sentence is in the line they send
//! from, to edit, to send, or to drop.
//!
//! The block is not part of the answer. `split` takes it out, so a copy of an
//! answer is the words the model meant, the report draws the moves as keys
//! rather than as a code block nobody can press, and an answer that ends
//! without a block is read as it stands: a move nobody offered costs nothing.
//!
//! Two things the block has to say before its moves count. It opens with
//! `left:`, the one thing the message asked for that the answer did not do --
//! a row that has nothing left to name has no block to write, so a model that
//! would pad the block has to name a gap it cannot name. And every move carries
//! one of four kinds, so three offers are told apart by what taking one costs
//! rather than by their order.

/// The most moves a block may name: the surface has three keys, and a fourth
/// line in the block is a move with nothing to press.
pub const MOST: usize = 3;

/// What a block opens with: a fence tagged `next`, so a model writing code in
/// another fence cannot make one by accident, and an answer that quotes the
/// block as an example is read as the example it is.
pub const FENCE: &str = "```next";

/// The word a block has to open with, before its moves count as an offer.
pub const LEFT: &str = "left:";

/// The kinds a move can be, and the whole list: what taking one asks of the
/// human's tree, in the order the words are offered. `fix` writes, `check`
/// runs, `read` looks, `commit` lands -- the four acts a row can still have
/// left.
pub const KINDS: [&str; 4] = ["fix", "check", "read", "commit"];

/// The tag the fence carries, as the reader compares it.
const TAG: &str = "next";

/// One move a block names: what taking the key puts in the draft, and which of
/// `KINDS` the model called it, when it called it anything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Move {
    /// One of `KINDS`, or `None` for a line the model wrote without a kind.
    pub kind: Option<&'static str>,
    /// The sentence with its kind and its list marker taken off.
    pub said: String,
}

/// What a block offers: the gap it named, and the moves it would make.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Offer {
    /// The line under `left:`, empty when there is no block.
    pub left: String,
    /// The moves, in the order the model put them.
    pub moves: Vec<Move>,
}

impl Offer {
    pub fn is_empty(&self) -> bool {
        self.moves.is_empty()
    }
}

/// The answer without its block, and the offer it made.
///
/// Only the last block counts, and only when nothing but blank lines follows
/// it: a block with prose after it is the model talking about moves rather
/// than offering them, and then the answer keeps its words -- a document that
/// happens to show the block still reads as the document.
///
/// A block that does not open with `left:` and something after it is no offer
/// either, and for the same reason: the words the model could not say about
/// what was left are the words that make the moves worth a key. Its lines stay
/// in the answer, where the human can read them as the text they are.
pub fn split(answer: &str) -> (&str, Offer) {
    match block(answer) {
        Some((start, _, offer)) => (answer[..start].trim_end(), offer),
        None => (
            answer,
            Offer {
                left: String::new(),
                moves: Vec::new(),
            },
        ),
    }
}

/// Where the block that ends the answer begins and ends, and what it offers.
fn block(answer: &str) -> Option<(usize, usize, Offer)> {
    // The last block that closed, as (where the fence line begins, where the
    // block ends, where its body ends).
    let mut found: Option<(usize, usize, usize)> = None;
    // The fence we are inside, if any, and where the one we are collecting
    // opened: a `next` block inside a `rust` block is a sample of one.
    let mut inside: Option<&str> = None;
    let mut opened = 0;
    let mut body = 0;
    let mut at = 0;
    for line in answer.split_inclusive('\n') {
        let said = line.trim();
        match inside {
            Some(tag) => {
                if said.starts_with("```") {
                    if tag == TAG {
                        // The closing line begins at `at`, so the body ends
                        // there: the fence is the frame, not the words.
                        found = Some((opened, at + line.len(), at));
                    }
                    inside = None;
                }
            }
            None => {
                if let Some(tag) = opens(said) {
                    inside = Some(tag);
                    opened = at;
                    body = at + line.len();
                }
            }
        }
        at += line.len();
    }
    // A block the answer never closed still names the moves: the model ran out
    // of words, not the human out of keys.
    if inside == Some(TAG) {
        found = Some((opened, answer.len(), answer.len()));
    }
    let (start, end, body_end) = found?;
    // Anything but blank lines after the block is the answer going on, and the
    // block was part of its prose.
    if !answer[end..].trim().is_empty() {
        return None;
    }
    let told = lines_of(&answer[body.min(end)..body_end.min(end)]);
    let mut it = told.into_iter();
    // The gap first: a block that cannot name one is not an offer.
    let left = left_of(&it.next()?)?;
    let moves = it.map(|line| move_of(&line)).take(MOST).collect();
    Some((start, end, Offer { left, moves }))
}

/// The gap a block's first line names, if it names one: the text after
/// `left:`, which has to say something to be a gap.
fn left_of(line: &str) -> Option<String> {
    let said = line.trim();
    // A line that does not open with the ASCII marker may be any text at
    // all, Chinese included: slicing at a byte count would land inside a
    // character and take the whole surface down with a malformed block.
    let head = said.get(..LEFT.len())?;
    if !head.eq_ignore_ascii_case(LEFT) {
        return None;
    }
    let left = said[LEFT.len()..].trim();
    (!left.is_empty()).then(|| left.to_string())
}

/// One move, read off its line: the kind the model put in front, and the
/// sentence the key puts in the draft.
///
/// A word before a colon that is not one of `KINDS` is part of the sentence:
/// the kinds are a closed list, so a colon in what the model meant to say
/// cannot turn the sentence into a kind nobody can draw.
fn move_of(line: &str) -> Move {
    if let Some((word, rest)) = line.split_once(':') {
        let word = word.trim().to_ascii_lowercase();
        let rest = rest.trim();
        if let Some(kind) = KINDS.iter().find(|kind| **kind == word)
            && !rest.is_empty()
        {
            return Move {
                kind: Some(kind),
                said: rest.to_string(),
            };
        }
    }
    Move {
        kind: None,
        said: line.to_string(),
    }
}

/// The tag a fence line opens, if it opens one: `None` for the lines inside a
/// block that are not fences, and `Some("")` for a fence with no tag.
fn opens(said: &str) -> Option<&str> {
    let opened = said.strip_prefix("```")?;
    // A closing fence carries no tag, and neither does a tag written with a
    // space after the backticks.
    Some(opened.trim())
}

/// The lines a block's body names, with the markers taken off.
///
/// A block is read as one thing per line whether the model numbered them or
/// not: the number is the order, and `1.` typed into the draft would be the
/// list syntax arriving as part of the sentence.
fn lines_of(body: &str) -> Vec<String> {
    body.lines()
        .map(markerless)
        .filter(|line| !line.is_empty())
        .collect()
}

/// One line of a block with its list marker taken off.
fn markerless(line: &str) -> String {
    let said = line.trim();
    let said = ["- ", "* ", "+ ", "> "]
        .iter()
        .find_map(|marker| said.strip_prefix(marker))
        .unwrap_or(said);
    // `1.` and `1)` alike.
    let digits = said.bytes().take_while(u8::is_ascii_digit).count();
    // `3 moves are left` is a sentence that begins with a number, not a marker:
    // the digits only count when a dot or a bracket follows them.
    if digits > 0
        && let Some(rest) = said[digits..].strip_prefix(['.', ')'])
    {
        return rest.trim().to_string();
    }
    said.trim().to_string()
}
