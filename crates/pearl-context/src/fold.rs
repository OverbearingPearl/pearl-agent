//! fold --- the policy that shortens older tool outputs on the wire.
//!
//! The log keeps every output whole (ADR 7); this is the projection a request
//! carries instead: the newest outputs are work in hand, the older ones become
//! a line saying what was there and where the whole of it can be asked for
//! again. The seam moves in whole groups so a prefix cache stays paid for.

use crate::tokens::Meter;

/// How many of the newest tool outputs a request carries whole.
pub const KEEP_RESULTS: usize = 12;

/// How many outputs the fold line takes at a time.
pub const RESULT_STEP: usize = 16;

/// The most of a folded output's first line that is kept. A shell result
/// opens with the operation's handle, which is how the model asks to undo it;
/// the rest of that line is the output itself.
const HEAD_CHARS: usize = 60;

/// Below this an output is cheaper to carry than to describe.
const KEEP_BYTES: usize = 200;

/// The share of the fold point the work in hand may weigh.
///
/// Without a weight the tail is bounded by a count alone, and a count is not a
/// size: twelve outputs of forty kilobytes each is a tail bigger than the fold
/// point, so the fold buys nothing, the request is refused for length, and the
/// fallback drops whole rounds from the front -- the one path in which a
/// request really loses words. A quarter is the largest share that still leaves
/// the folded conversation visibly smaller than the point it was folded at.
const TAIL_SHARE: u32 = 4;

/// The least the work in hand may weigh, so a small window still carries the
/// output it has just asked for.
const TAIL_FLOOR: u32 = 1_000;

/// What the tail of a request may weigh, in the meter's scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    tokens: u32,
}

impl Budget {
    /// The allowance that follows from a fold point.
    pub fn of(at: u32) -> Self {
        Self {
            tokens: (at / TAIL_SHARE).max(TAIL_FLOOR),
        }
    }

    /// How much the newest outputs, carried whole, may weigh between them.
    pub fn tokens(&self) -> u32 {
        self.tokens
    }
}

/// The rule one fold follows: how many outputs the work in hand may hold, how
/// often the line it leaves them above may move, and what that tail may weigh.
///
/// These three numbers are one decision and are kept in one place for that
/// reason. The line position is priced in cache misses -- bytes before it are
/// the prefix an endpoint charges a tenth for, so it moves once every `step`
/// rounds and not once a round. The tail is not priced that way at all: it sits
/// after the line, where every round writes new bytes, so trimming it costs no
/// hit and can be decided afresh on each request. Splitting the same three
/// numbers between this crate and its callers is what let a tail be bounded by
/// a count while nothing bounded it by a weight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fold {
    keep: usize,
    step: usize,
    tail: Budget,
    meter: Meter,
}

impl Fold {
    /// The rule for a conversation folded at `at`, in the meter's scale.
    pub fn new(keep: usize, step: usize, at: u32) -> Self {
        Self {
            keep,
            step: step.max(1),
            tail: Budget::of(at),
            meter: Meter::new(),
        }
    }

    /// The same rule, weighed in the provider's scale rather than in
    /// characters: a budget in tokens is only a budget if the count is in
    /// tokens.
    pub fn metered(mut self, meter: Meter) -> Self {
        self.meter = meter;
        self
    }

    /// What the work in hand may weigh.
    pub fn tail(&self) -> Budget {
        self.tail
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
/// The newest outputs are carried whole, as many as the tail budget allows and
/// never more than `keep`: they are the work in hand, and a round that cannot
/// be shown the output it has just asked for has nothing to answer from. Of the
/// older ones only whole groups of `step` are folded, so the line they are
/// folded at moves once every `step` rounds instead of every round -- that is
/// what a prefix cache is paid for, and a line that moved every round would
/// rewrite the middle of the conversation and make everything after it a miss.
///
/// `part` answers, for one message, whether it is an output at all, what it
/// weighs, and where the whole of it can be asked for again (ADR 79); `text`
/// reaches the one field that changes. The conversation is a copy either way:
/// the log keeps every output whole, and a human reading the file finds what
/// the command actually printed (ADR 7).
pub fn fold_results<T>(
    messages: &mut [T],
    part: impl Fn(&T) -> Option<(Option<u64>, &str)>,
    text: impl Fn(&mut T) -> &mut String,
    fold: &Fold,
) -> Folded {
    // Read once, then write: a budget cannot be spent before it is known what
    // everything in the tail weighs, and reading is what this pass is for.
    let mut found: Vec<(usize, u32, Option<u64>)> = Vec::new();
    for (at, message) in messages.iter().enumerate() {
        if let Some((address, body)) = part(message) {
            found.push((at, fold.meter.tokens(body), address));
        }
    }
    // The work in hand: the newest outputs, whole, while the budget allows.
    // Walking from the newest keeps the tail contiguous, which is what makes
    // the fold line a line rather than a scatter of holes.
    let mut whole = 0usize;
    let mut carried = 0u32;
    for (_, weight, _) in found.iter().rev() {
        if whole >= fold.keep {
            break;
        }
        // The newest output is carried whatever it weighs. The budget bounds
        // the tail; it does not take away the answer to the question just
        // asked, and a stub of it is what an endpoint would refuse to answer.
        if whole > 0 && carried.saturating_add(*weight) > fold.tail.tokens() {
            break;
        }
        carried = carried.saturating_add(*weight);
        whole += 1;
    }
    // Where the line sits. Two rules, and the larger wins.
    //
    // The first is the seam: of the outputs older than the work in hand, only
    // whole groups of `step` are folded, so the line moves once every `step`
    // rounds and the bytes before it stay the ones an endpoint has already
    // charged a tenth for.
    //
    // The second is the tail's weight. A tail over its budget is folded at
    // once, with no regard for the seam: a line that waited for the next group
    // would carry a request past the point it was folded at, and that request
    // is refused for length and loses its oldest rounds to the fallback. The
    // cache is not what this rule trades against, because the bytes it changes
    // are the ones just after the line, and the smaller the tail it leaves,
    // the smaller the miss it causes.
    let older = found.len().saturating_sub(whole);
    let group = older / fold.step * fold.step;
    let take = if whole < fold.keep { older } else { group };
    let mut folded = 0;
    for (at, _, address) in found.iter().take(take) {
        let body = text(&mut messages[*at]);
        if body.len() <= KEEP_BYTES {
            continue;
        }
        *body = stub(body, *address);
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
