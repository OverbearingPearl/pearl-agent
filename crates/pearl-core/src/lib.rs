//! pearl-core --- the task queue at the heart of PEARL.
//!
//! A persistent, editable tree of work the agent drives and the human shapes.
//! The queue lives outside the model's context, so a task the human asked for
//! survives fold and resume; the single-focus flat view keeps the human's
//! attention single-threaded while the tree executes in parallel underneath.
//!
//! The queue's vocabulary lives here too: nodes, verbs, settings, the ledger
//! of tokens a round spent. A number a vendor publishes about money is not
//! part of that vocabulary; balances and rate cards live in `pearl-money`.

pub mod catalog;
pub mod cost;
pub mod dialect;
pub mod event;
pub mod gauge;
pub mod id;
pub mod next;
pub mod node;
pub mod plan;
pub mod queue;
pub mod scheduler;
pub mod settings;
pub mod verb;

/// The one mark that separates fields on every line the surface draws, from
/// the header to the bottom row to a one-line report. A single column, so a
/// row spends two fewer columns per field than a spaced dot did. U+2219 is
/// East Asian Neutral: unlike a spaced middle dot it stays one column even in
/// a Chinese terminal, which is what keeps `fit`'s column count true to the
/// glass. One constant because one meaning must have one spelling.
pub const FIELD_SEP: &str = "\u{2219}";

pub use catalog::Candidate;
pub use cost::{Bill, Cost, one_line, tokens};
pub use dialect::Dialect;
pub use event::Event;
pub use gauge::{Charge, Gauge};
pub use id::NodeId;
pub use node::{Form, Frame, Node, NodeState, Position, Report, Request, Steering};
pub use plan::Plan;
pub use queue::{Queue, QueueError};
pub use scheduler::Scheduler;
pub use settings::{Effort, Keys, Settings};
pub use verb::Verb;
