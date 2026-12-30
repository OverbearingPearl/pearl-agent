//! pearl-runner --- the loop that moves the queue across the wire.
//!
//! The queue is the subject; the runner is only the hand that carries each task
//! to the model and writes the answer into the log. Steering lands at the
//! round boundary, and nothing is forgotten because the queue outlives context.

mod compaction;
mod drive;
pub mod facts;
mod flows;
pub mod ground;
mod oneshot;
mod progress;
mod prompts;
pub mod replay;
pub mod runner;
mod settle;
pub mod tools;

/// The line claims a fleet of one launch shares.
pub type LineClaims = pearl_runtime::LineClaims<pearl_core::NodeId>;
pub use drive::{cleanup_empty_lines, sweep_empty_lines, sweep_merge_requests};
pub use pearl_sandbox::{Network, Policy};
pub use replay::replay;
pub use runner::{Runner, RunnerError, SurfaceRead};
pub use tools::ToolRegistry;
