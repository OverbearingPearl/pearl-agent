//! pearl-log --- the append-only log and the conversation projection over it.
//!
//! History is an append-only JSONL log with one writer; a kill and reopen finds
//! it where it stopped. A view is a projection over that log, never a rewrite,
//! so the real history is always recoverable and the task queue is never part
//! of the conversation.

pub(crate) mod append;
pub mod entry;
pub(crate) mod index;
pub(crate) mod lease;
pub(crate) mod reader;
pub mod state;
pub mod store;
pub(crate) mod view;

pub use entry::{Entry, Role};
pub use index::forget_index;
pub use pearl_context::{Meter, estimate_text};
pub use state::{State, StateLog, state_path};
pub use store::{Store, StoreError};
pub use view::view;
