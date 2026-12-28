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
//! Three things the block says before its moves count. It opens with
//! `left:`, the one thing the message asked for that the answer did not do --
//! a row that has nothing left to name has no block to write, so a model that
//! would pad the block has to name a gap it cannot name. A `need:` line says
//! whether the work must continue (`need: yes`, the default when the line is
//! absent) or the task is delivered and the moves are optional polish
//! (`need: no`): the surface still offers a `need: no` move to a human, while
//! an automatic continuation leaves it as an offer instead of opening a row
//! for work nobody asked for. And every move carries one of four kinds, so
//! three offers are told apart by what taking one costs rather than by their
//! order. A kind the block repeats is read once, on the first move that wears
//! it: the repeat is dropped, and the block still offers the keys it got
//! right.

/// The most moves a block may name: the surface has three keys, and a fourth
/// line in the block is a move with nothing to press.
pub const MOST: usize = 3;

/// What a block opens with: a fence tagged `next`, so a model writing code in
/// another fence cannot make one by accident, and an answer that quotes the
/// block as an example is read as the example it is.
pub const FENCE: &str = "```next";

/// The word a block has to open with, before its moves count as an offer.
pub const LEFT: &str = "left:";

/// The word a block writes to say whether its moves must be taken or are
/// optional; a block without it keeps the meaning it always had and needs the
/// move.
pub const NEED: &str = "need:";

/// The kinds a move can be, and the whole list: what taking one asks of the
/// human's tree, in the order the words are offered. `fix` writes, `check`
/// runs, `read` looks, `commit` lands -- the four acts a row can still have
/// left.
pub const KINDS: [&str; 4] = ["fix", "check", "read", "commit"];

/// The tag the fence carries, as the reader compares it: the first word after
/// the backticks, since a model told to end with a "next block" writes
/// ` ```next block ` and read whole that is no tag the reader knows.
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

/// Whether a block says the work must continue or its moves are optional.
///
/// A block written before the line existed carries no `need:` and keeps the
/// meaning it had: the move is needed. `need: no` is how the model says the
/// task is delivered while still offering the polish a human may press for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Need {
    /// The work must continue; the default when the block names no `need:`.
    #[default]
    Yes,
    /// The task is delivered and the moves are optional polish.
    No,
}

/// What a block offers: the gap it named, whether its moves are needed, and
/// the moves it would make.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Offer {
    /// The line under `left:`, empty when there is no block.
    pub left: String,
    /// What the block says about whether the work must continue.
    pub need: Need,
    /// The moves, in the order the model put them.
    pub moves: Vec<Move>,
}

impl Offer {
    pub fn is_empty(&self) -> bool {
        self.moves.is_empty()
    }

    /// Whether the block says the work must continue; a block that was never
    /// read, or one that carried no `need:` line, needs its move.
    pub fn needed(&self) -> bool {
        self.need == Need::Yes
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
        None => (answer, Offer::default()),
    }
}

/// Where the block that ends the answer begins and ends, and what it offers.
fn block(answer: &str) -> Option<(usize, usize, Offer)> {
    let mut found: Option<(usize, usize, usize)> = None;
    let mut inside: Option<&str> = None;
    let mut opened = 0;
    let mut body = 0;
    let mut at = 0;
    for line in answer.split_inclusive('\n') {
        // A model that wraps the block in a quote still wrote a block: the
        // `> ` is prose dressing, not part of the fence, and leaving it on
        // made the whole block render as a quotation nobody can press.
        let said = unquoted(line);
        match inside {
            Some(tag) => {
                if said.starts_with("```") {
                    if tag == TAG {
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
    if inside == Some(TAG) {
        found = Some((opened, answer.len(), answer.len()));
    }
    let (start, end, body_end) = found?;
    if !answer[end..].trim().is_empty() {
        return None;
    }
    let told = lines_of(&answer[body.min(end)..body_end.min(end)]);
    let mut it = told.into_iter();
    let left = left_of(&it.next()?)?;
    let mut need = Need::Yes;
    let mut rest: Vec<String> = Vec::new();
    for line in it {
        match need_of(&line) {
            Some(found) => need = found,
            None => rest.push(line),
        }
    }
    let moves: Vec<Move> = apart(rest.into_iter().map(|line| move_of(&line)))
        .into_iter()
        .take(MOST)
        .collect();
    Some((start, end, Offer { left, need, moves }))
}

/// One move per kind, in the order the model put them: two offers of one kind
/// are two lines the surface draws alike, and the human cannot tell which key
/// costs what. The first line wearing a kind keeps it and the repeats are
/// dropped -- the block still offers its keys, where refusing it would lose
/// the moves the model got right to punish the one it wrote twice.
fn apart(moves: impl Iterator<Item = Move>) -> Vec<Move> {
    let mut kept: Vec<Move> = Vec::new();
    for mv in moves {
        if let Some(kind) = mv.kind
            && kept.iter().any(|kept| kept.kind == Some(kind))
        {
            continue;
        }
        kept.push(mv);
    }
    kept
}

/// The gap a block's first line names, if it names one: the text after
/// `left:`, which has to say something to be a gap.
fn left_of(line: &str) -> Option<String> {
    let said = undressed(line);
    let head = said.get(..LEFT.len())?;
    if !head.eq_ignore_ascii_case(LEFT) {
        return None;
    }
    let left = said[LEFT.len()..].trim();
    (!left.is_empty()).then(|| left.to_string())
}

/// The worth a `need:` line states, if the line is one. Any word other than
/// `no`, `false` or `optional` needs the move, so a misspelt value cannot
/// silently turn required work into an offer; a line wearing `need:` is never
/// a move, whatever follows the colon.
fn need_of(line: &str) -> Option<Need> {
    let said = undressed(line);
    let rest = said
        .get(..NEED.len())?
        .eq_ignore_ascii_case(NEED)
        .then(|| &said[NEED.len()..])?;
    let value = rest.trim().trim_end_matches('.').to_ascii_lowercase();
    Some(if matches!(value.as_str(), "no" | "false" | "optional") {
        Need::No
    } else {
        Need::Yes
    })
}

/// One move, read off its line: the kind the model put in front, and the
/// sentence the key puts in the draft.
///
/// A word before a colon that is not one of `KINDS` is part of the sentence:
/// the kinds are a closed list, so a colon in what the model meant to say
/// cannot turn the sentence into a kind nobody can draw.
fn move_of(line: &str) -> Move {
    let said = undressed(line);
    if let Some((word, rest)) = said.split_once(':') {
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

/// The characters a model reaches for when it dresses a word: a kind written
/// `` `fix:` `` or `**fix:**` is the same kind wearing a font, and read with
/// the font still on, it is neither a kind nor a sentence a key would send.
const DRESSING: [char; 3] = ['`', '*', '_'];

/// The colon a keyboard set to a wide layout puts where `left:` and the kinds
/// are written with an ASCII one, and which no reader takes for a colon.
const WIDE_COLON: char = '：';

/// One line of a block as the reader compares it: the dressing taken off the
/// word at its head, and a wide colon made the one the reader looks for.
///
/// The dressing wraps the word and its colon together -- `` `fix:` ``,
/// `**fix:**` -- so the run before the colon comes off the word, the same run
/// comes off the head of the sentence, and a sentence that opened inside
/// dressing loses the close at its end. Nothing else is touched: an
/// underscore inside a sentence is the model's own markdown, and it stays
/// where the model wrote it.
fn undressed(line: &str) -> String {
    let said: String = line.trim().replace(WIDE_COLON, ":");
    let Some((head, rest)) = said.split_once(':') else {
        return said.trim_matches(DRESSING).trim().to_string();
    };
    let head = head.trim();
    let opens = head.chars().take_while(|c| DRESSING.contains(c)).count();
    let closes = head
        .chars()
        .rev()
        .take_while(|c| DRESSING.contains(c))
        .count();
    let word = head.trim_matches(DRESSING).trim();
    let mut tail = rest.trim();
    for _ in 0..opens + closes {
        let Some(first) = tail.chars().next().filter(|c| DRESSING.contains(c)) else {
            break;
        };
        tail = &tail[first.len_utf8()..];
    }
    let tail = tail.trim();
    let tail = if opens > 0 || closes > 0 {
        tail.trim_end_matches(DRESSING).trim()
    } else {
        tail
    };
    format!("{word}:{tail}")
}

/// The tag a fence line opens, if it opens one: `None` for the lines inside a
/// block that are not fences, and `Some("")` for a fence with no tag.
///
/// Only the first word counts: the words after it are the model naming what it
/// wrote, and ` ```next block ` is the block the statement asks for.
fn opens(said: &str) -> Option<&str> {
    let opened = said.strip_prefix("```")?.trim();
    Some(opened.split_whitespace().next().unwrap_or(""))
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

/// One line with any blockquote markers taken off, trimmed.
fn unquoted(line: &str) -> &str {
    let mut said = line.trim();
    while let Some(rest) = said.strip_prefix('>') {
        said = rest.trim_start();
    }
    said
}

/// One line of a block with its list marker taken off.
fn markerless(line: &str) -> String {
    let said = unquoted(line);
    let said = ["- ", "* ", "+ "]
        .iter()
        .find_map(|marker| said.strip_prefix(marker))
        .unwrap_or(&said);
    let digits = said.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0
        && let Some(rest) = said[digits..].strip_prefix(['.', ')'])
    {
        return rest.trim().to_string();
    }
    said.trim().to_string()
}
