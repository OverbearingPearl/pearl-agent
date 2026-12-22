//! plan --- what a row says its work will cost, before it spends it.
//!
//! A request is a sentence, and its price is not in the sentence: "move the
//! cursor mark" is one edit in one file, and "make it look right" can be an
//! afternoon. The row that reads the request can tell which it is, roughly,
//! and the first moment the human can say whether they want to pay for it is
//! before anything is spent rather than after a wall has stopped a run.
//!
//! The estimate is a promise for the human to compare with what the row
//! actually spends. It is not a gate and never pauses the work: a row that
//! writes it beside its first tool call starts at once, and a row that omits
//! it is simply unpriced.

use std::fmt;

/// What a row says its work will cost.
///
/// Rounds and minutes are what the human feels; tokens are what they pay. The
/// three are kept together because an estimate of one is not an estimate: a
/// run can be short and expensive (a wide window re-sent twice) or long and
/// cheap (a hundred rounds of one file).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Plan {
    pub rounds: u32,
    pub tokens: u32,
    pub minutes: u32,
    /// True when the harness priced the row from the settled rows before it
    /// because the row itself never said. The number is still a promise the
    /// human can hold the row to; it is marked so nobody reads it as the
    /// row's own word.
    #[serde(default, skip_serializing_if = "not_estimated")]
    pub estimated: bool,
}

fn not_estimated(estimated: &bool) -> bool {
    !*estimated
}

impl Plan {
    pub fn new(rounds: u32, tokens: u32, minutes: u32) -> Self {
        Self {
            rounds,
            tokens,
            minutes,
            estimated: false,
        }
    }

    /// The price the harness puts on a row that named none: the median of the
    /// rows settled before it, marked as the guess it is.
    pub fn estimate(rounds: u32, tokens: u32, minutes: u32) -> Self {
        Self {
            rounds,
            tokens,
            minutes,
            estimated: true,
        }
    }

    /// The estimate a row's first answer carries, if it carries one at all.
    ///
    /// The block is fenced and named so that it can be read without guessing
    /// at prose: a line ```plan, three lines of price, then a closing fence.
    /// A number says what it counts, in either order -- `rounds: 2` and
    /// `2 rounds` are the same sentence to a person, and the first model to
    /// write a price here wrote the second, so the reader takes both. The three
    /// may share a line, because one did: `rounds: 3, tokens: 25k, minutes: 3`
    /// is how a row wrote its price while the reader was taking one pair per
    /// line, and the row settled unpriced. Anything else on those lines is
    /// ignored, and a block missing a number is no estimate: half a price is
    /// not a price the human can decide on.
    pub fn parse(text: &str) -> Option<Self> {
        let mut inside = false;
        let mut rounds = None;
        let mut tokens = None;
        let mut minutes = None;
        for line in text.lines() {
            let line = line.trim();
            if !inside {
                if line == "```plan" || line.starts_with("```plan ") {
                    inside = true;
                }
                continue;
            }
            if line.starts_with("```") {
                break;
            }
            let mut last: Option<u32> = None;
            let mut wanting: Option<&str> = None;
            for word in line.split(|c: char| c == ':' || c.is_whitespace() || c == ',') {
                let word = word.trim().trim_end_matches('.');
                if word.is_empty() {
                    continue;
                }
                let kind = match word.to_ascii_lowercase().trim_end_matches('s') {
                    "round" => Some("round"),
                    "token" => Some("token"),
                    "minute" | "min" => Some("minute"),
                    _ => None,
                };
                let Some(word_kind) = kind else {
                    match count(word) {
                        Some(number) => match wanting.take() {
                            Some(kind) => {
                                said(kind, number, &mut rounds, &mut tokens, &mut minutes)
                            }
                            None => last = Some(number),
                        },
                        None => {}
                    }
                    continue;
                };
                match last.take() {
                    Some(number) => said(word_kind, number, &mut rounds, &mut tokens, &mut minutes),
                    None => wanting = Some(word_kind),
                }
            }
        }
        Some(Self::new(rounds?, tokens?, minutes?))
    }

    /// Remove every ```plan block from an answer, leaving the words around it.
    /// The block is the row's price, not its answer; it belongs on the row and
    /// in the report above the rounds, not in the prose the human reads.
    pub fn strip(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut inside = false;
        for line in text.split_inclusive('\n') {
            let said = line.trim();
            if inside {
                if said.starts_with("```") {
                    inside = false;
                }
                continue;
            }
            if said == "```plan" || said.starts_with("```plan ") {
                inside = true;
                continue;
            }
            out.push_str(line);
        }
        let mut clean = String::with_capacity(out.len());
        let mut newlines = 0usize;
        for ch in out.trim().chars() {
            if ch == '\n' {
                newlines += 1;
                if newlines > 2 {
                    continue;
                }
            } else {
                newlines = 0;
            }
            clean.push(ch);
        }
        clean
    }
}

/// File one number under the thing it counts.
fn said(
    kind: &str,
    number: u32,
    rounds: &mut Option<u32>,
    tokens: &mut Option<u32>,
    minutes: &mut Option<u32>,
) {
    match kind {
        "round" => *rounds = Some(number),
        "token" => *tokens = Some(number),
        _ => *minutes = Some(number),
    }
}

/// A count as a person writes it: `12`, `60k`, `1,200`, `1_500`.
///
/// A price is an estimate, and a row that knows it is one says so: `~26k`
/// is a price the human can read and was one a reader threw away. The mark
/// before the number, and a word like `about` or `approx` before that, are
/// how a person says "roughly", not part of the count.
fn count(value: &str) -> Option<u32> {
    let mut word: String = value
        .split_whitespace()
        .next()?
        .trim_matches(rough_mark)
        .replace(['_', ','], "");
    for hedge in ["about", "approx", "roughly", "around", "circa"] {
        if let Some(rest) = word.to_ascii_lowercase().strip_prefix(hedge) {
            word = rest.trim_matches(rough_mark).to_string();
            break;
        }
    }
    let word = word.as_str();
    let (digits, scale) = match word.chars().last()? {
        'k' | 'K' => (&word[..word.len() - 1], 1_000u32),
        'm' | 'M' => (&word[..word.len() - 1], 1_000_000u32),
        _ => (word, 1u32),
    };
    let number: u32 = digits.parse().ok()?;
    number.checked_mul(scale)
}

/// The marks a person puts in front of a number they are guessing at.
fn rough_mark(c: char) -> bool {
    matches!(c, '~' | '≈' | '∼')
}

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "~{} rounds, ~{} tokens, ~{} min",
            self.rounds,
            pearl_cost::tokens(self.tokens),
            self.minutes
        )?;
        if self.estimated {
            write!(f, " (estimated from settled rows)")?;
        }
        Ok(())
    }
}
