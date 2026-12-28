//! fold --- the policy that shortens older tool outputs on the wire.
//!
//! The log keeps every output whole (ADR 7); this is the projection a request
//! carries instead: the newest outputs are work in hand, the older ones become
//! a line saying what was there and where the whole of it can be asked for
//! again. The seam moves in whole groups so a prefix cache stays paid for.

use crate::tokens::Meter;

/// How many of the newest tool outputs a request carries whole: the default
/// the knob starts from, so the fold and the settings agree.
pub const KEEP_RESULTS: usize = 2;

/// How many outputs the fold line takes at a time.
pub const RESULT_STEP: usize = 8;

/// The most of a folded output's first line that is kept. A shell result
/// opens with the operation's handle, which is how the model asks to undo it;
/// the rest of that line is the output itself.
const HEAD_CHARS: usize = 60;

/// Below this an output is cheaper to carry than to describe.
const KEEP_BYTES: usize = 200;

/// The rule one fold follows: how many outputs the work in hand may hold and
/// how often the line it leaves them above may move.
///
/// Both numbers are one decision and are kept in one place for that reason.
/// The line position is priced in cache misses -- bytes before it are the
/// prefix an endpoint charges a tenth for, so it moves once every `step`
/// rounds and not once a round. The tail is bounded by the count of outputs it
/// holds, not by a second token budget (ADR 148): the fold point is the only
/// weight in the loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fold {
    keep: usize,
    step: usize,
    meter: Meter,
}

impl Fold {
    /// The rule for a conversation: keep the newest `keep` outputs whole and
    /// fold their older ones in groups of `step`.
    pub fn new(keep: usize, step: usize) -> Self {
        Self {
            keep,
            step: step.max(1),
            meter: Meter::new(),
        }
    }

    /// The same rule, weighed in the provider's scale rather than in
    /// characters: a count in tokens is only a count if the meter says so.
    pub fn metered(mut self, meter: Meter) -> Self {
        self.meter = meter;
        self
    }
}

/// What one fold did: how many outputs it shortened, and what it left whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Folded {
    /// How many outputs became a line.
    pub folded: usize,
    /// How many of the newest were carried whole.
    pub whole: usize,
    /// What those carried whole weigh, in the meter's scale.
    pub carried: u32,
}

/// Shorten the older outputs in a conversation to a line saying what was
/// there.
///
/// The newest `keep` outputs are carried whole: they are the work in hand, and
/// a round that cannot be shown the output it has just asked for has nothing to
/// answer from. Of the older ones only whole groups of `step` are folded, so
/// the line they are folded at moves once every `step` rounds instead of
/// every round -- that is what a prefix cache is paid for, and a line that
/// moved every round would rewrite the middle of the conversation and make
/// everything after it a miss (ADR 148).
///
/// `part` answers, for one message, whether it is an output at all and where
/// the whole of it can be asked for again (ADR 79); `text` reaches the one
/// field that changes. The conversation is a copy either way: the log keeps
/// every output whole, and a human reading the file finds what the command
/// actually printed (ADR 7).
pub fn fold_results<T>(
    messages: &mut [T],
    part: impl Fn(&T) -> Option<(Option<u64>, &str)>,
    text: impl Fn(&mut T) -> &mut String,
    fold: &Fold,
) -> Folded {
    fold_results_at(messages, part, text, fold, |_| {})
}

/// The same fold, telling the caller which messages it stubbed.
///
/// The runner needs those positions to blank the matching tool-call arguments
/// without walking the whole conversation afterwards and comparing every
/// result string against its copy.
pub fn fold_results_at<T>(
    messages: &mut [T],
    part: impl Fn(&T) -> Option<(Option<u64>, &str)>,
    text: impl Fn(&mut T) -> &mut String,
    fold: &Fold,
    mut stubbed: impl FnMut(usize),
) -> Folded {
    let mut found: Vec<(usize, u32, Option<u64>)> = Vec::new();
    for (at, message) in messages.iter().enumerate() {
        if let Some((address, body)) = part(message) {
            found.push((at, fold.meter.tokens(body), address));
        }
    }
    let total = found.len();
    let foldable = total.saturating_sub(fold.keep);
    // Below one whole step, the fold point is already over its line: fold
    // every older output rather than leave the request over budget. Above a
    // step, keep the seam moving in whole groups so a prefix cache survives.
    let take = if foldable < fold.step {
        foldable
    } else {
        foldable / fold.step * fold.step
    };
    let whole = total.saturating_sub(take);
    let carried: u32 = found
        .iter()
        .rev()
        .take(whole)
        .map(|(_, weight, _)| *weight)
        .sum();
    let mut folded = 0;
    for (at, _, address) in found.iter().take(take) {
        let body = text(&mut messages[*at]);
        if body.len() <= KEEP_BYTES {
            continue;
        }
        *body = stub(body, *address);
        stubbed(*at);
        folded += 1;
    }
    Folded {
        folded,
        whole,
        carried,
    }
}

/// What stands in for an output: how much was there, where the whole of it can
/// be asked for again, and the line it opened with. Derived from the output and
/// its address alone, so the same output always folds to the same bytes however
/// much later it is read.
fn stub(content: &str, address: Option<u64>) -> String {
    let lines = content.lines().count();
    let word = if lines == 1 { "line" } else { "lines" };
    let first = content.lines().next().unwrap_or_default();
    let mut head: String = first.chars().take(HEAD_CHARS).collect();
    if first.chars().count() > HEAD_CHARS {
        head.push('\u{2026}');
    }
    match address {
        Some(seq) => format!(
            "[folded: {} bytes, {lines} {word}] [seq {seq}] {head}",
            content.len()
        ),
        None => format!("[folded: {} bytes, {lines} {word}] {head}", content.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn given_fewer_than_a_step_older_outputs_when_folded_then_all_of_them_fold() {
        let mut messages: Vec<String> = (0..6)
            .map(|n| format!("result {n} {}", "x".repeat(300)))
            .collect();
        let fold = Fold::new(4, 8);

        let folded = fold_results(
            &mut messages,
            |m: &String| Some((Some(7), m.as_str())),
            |m: &mut String| m,
            &fold,
        );

        assert_eq!(
            folded.folded, 2,
            "the two older results fold below one step"
        );
        assert_eq!(folded.whole, 4);
        assert!(messages[0].contains("[seq 7]"));
        assert!(messages[1].contains("[seq 7]"));
        assert!(!messages[2].contains("[folded:"));
    }

    #[test]
    fn given_a_retrieved_output_when_it_folds_again_then_its_seq_survives() {
        let mut messages = vec![format!("retrieved {}", "y".repeat(400))];
        let fold = Fold::new(0, 8);

        let folded = fold_results(
            &mut messages,
            |m: &String| Some((Some(42), m.as_str())),
            |m: &mut String| m,
            &fold,
        );

        assert_eq!(folded.folded, 1);
        assert!(messages[0].starts_with("[folded:"));
        assert!(messages[0].contains("[seq 42]"));
    }
}
