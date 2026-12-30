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
