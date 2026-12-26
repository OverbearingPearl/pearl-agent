//! pearl-settings --- the knobs the human may set while the work runs.
//!
//! Settings, the candidate catalog and the dialect ladder live here: none of
//! them is part of the queue's state machine, and keeping them out of
//! pearl-core leaves the queue as state and nothing else.

pub mod catalog;
pub mod dialect;
mod settings;

pub use catalog::Candidate;
pub use dialect::Dialect;
pub use settings::{
    DEFAULT_LANES, DEFAULT_TTL, DEFAULT_WINDOW, Effort, Flow, INFINITY, Keys, MAX_LANES, MAX_TTL,
    MAX_WINDOW, Settings,
};
