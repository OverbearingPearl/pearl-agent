//! pearl-log --- the log, and folding as a projection over it.
//!
//! History is an append-only JSONL log with one writer; a kill and reopen finds
//! it where it stopped. A fold is a view over that log, never a rewrite, so
//! the real history is always recoverable and the task queue is never folded.
//!
//! The page a fold stands for is written by the round itself, as a `carry`
//! block, so this crate never asks a model for anything: it reads the page the
//! log already holds and hangs it over the range it covers.

pub(crate) mod append;
pub mod entry;
pub mod fold;
pub(crate) mod index;
pub(crate) mod lease;
pub(crate) mod reader;
pub mod state;
pub mod store;
pub(crate) mod view;

pub use entry::{Coverage, Entry, Role};
pub use fold::{Covered, view, view_in, view_in_owned, view_in_owned_scoped};
pub use index::forget_index;
pub use pearl_context::{Meter, estimate_text};
pub use state::{State, StateLog, state_path};
pub use store::{Store, StoreError};
