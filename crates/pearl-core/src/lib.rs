//! pearl-core --- the task queue at the heart of PEARL.
//!
//! A persistent, editable tree of work the agent drives and the human shapes.
//! The queue lives outside the model's context, so a task the human asked for
//! survives fold and resume; the single-focus flat view keeps the human's
//! attention single-threaded while the tree executes in parallel underneath.
//!
//! The queue's vocabulary lives here too: nodes, verbs, settings, the ledger
//! of tokens a round spent. A number a vendor publishes about money is not
//! part of that vocabulary: costs and bills live in `pearl-cost`, the window
//! gauge in `pearl-gauge`, and the human's knobs in `pearl-settings`.
//!
//! `one_line` is the one text helper this crate keeps: the queue's notes are
//! one line by contract, whichever crate renders them.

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

pub mod event;
pub mod id;
pub mod next;
pub mod node;
pub mod plan;
pub mod queue;
pub mod scheduler;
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
pub use node::{
    Form, Frame, MergeRequest, Node, NodeState, Position, Report, Request, Steering, Worktree,
};
pub use plan::Plan;
pub use queue::{ViewRows, Queue, QueueError, Resumed};
pub use scheduler::Scheduler;
pub use verb::Verb;
