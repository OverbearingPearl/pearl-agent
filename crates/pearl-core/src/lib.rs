//! pearl-core --- the task queue at the heart of PEARL.
//!
//! A persistent, editable flat list of work the agent drives and the human
//! shapes. Rows belong to fixed work lines; the queue lives outside the
//! model's context, so a task the human asked for survives resume and context
//! compression.
//!
//! The queue's vocabulary lives here too: nodes, verbs, settings, the ledger
//! of tokens a round spent. A number a vendor publishes about money is not
//! part of that vocabulary: costs and bills live in `pearl-cost`, the window
//! gauge in `pearl-gauge`, and the human's knobs in `pearl-settings`.
//!
//! `one_line` is the one text helper this crate keeps: the queue's notes are
//! one line by contract, whichever crate renders them. `mentions` is the one
//! whole-word search every reader shares, so a name is read the same way by
//! the queue, the git reader and the host.

/// One note, on one line. Every run of whitespace becomes one space, which
/// keeps the words apart without claiming any the text did not have.
pub fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    out
}

/// Whether `needle` appears in `haystack` as a whole word rather than as the
/// middle of a longer one. `edge` says which characters belong to the word, so
/// `foo.py` matches inside `scripts/foo.py` but not inside `barfoo.py`, and a
/// reader that treats `-` as part of a name does not match inside one.
pub fn mentions(haystack: &str, needle: &str, edge: impl Fn(char) -> bool) -> bool {
    if needle.is_empty() {
        return false;
    }
    haystack.match_indices(needle).any(|(at, _)| {
        let before = haystack[..at].chars().next_back();
        let after = haystack[at + needle.len()..].chars().next();
        !before.is_some_and(&edge) && !after.is_some_and(&edge)
    })
}

pub mod carry;
pub mod event;
pub mod id;
pub mod line;
pub mod node;
pub mod paths;
pub mod plan;
pub mod queue;
pub mod scheduler;
pub mod split;

pub use split::{Split, split_draft, split_tasks};
pub mod verb;

/// The one mark that separates fields on every line the surface draws, from
/// the header to the bottom row to a one-line report. Two columns: `⋮` with a
/// space after it, none before. The trailing space is what keeps the next
/// field from touching the mark; the leading space was spent on the columns
/// a long header needs for its readings. `⋮` (U+22EE) is East Asian Neutral,
/// so the mark itself is one column in every terminal and `fit`'s budget is
/// true to the glass. One constant because one meaning must have one spelling.
pub const FIELD_SEP: &str = "\u{22ee} ";

pub use event::Event;
pub use id::NodeId;
pub use line::Line;
pub use node::{FailKind, Frame, Node, NodeState, Position, Report, Request, Steering};
pub use plan::Plan;
pub use queue::{
    ForkAt, Queue, QueueError, Resumed, RowsShown, ViewRows, WaitReason, canonical_work, same_repo,
};
pub use scheduler::Scheduler;
pub use verb::Verb;
