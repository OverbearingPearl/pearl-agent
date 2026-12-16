//! pearl-runner --- the loop that moves the queue across the wire.
//!
//! The queue is the subject; the runner is only the hand that carries each task
//! to the model and writes the answer into the log. Steering lands at the
//! round boundary, and nothing is forgotten because the queue outlives context.

pub mod facts;
pub mod ground;
pub mod runner;
pub mod spawn;
pub mod tools;

pub use pearl_runtime::{LaneWait, WriteGuard, WriteLane};

/// The line claims a fleet of one launch shares.
pub type LineClaims = pearl_runtime::LineClaims<pearl_core::NodeId>;
pub use pearl_sandbox::{Network, Policy};
pub use runner::{Runner, RunnerError, replay};
pub use spawn::{Spawned, SubagentPool};
pub use tools::ToolRegistry;
