//! pearl-runner --- the loop that moves the queue across the wire.
//!
//! The queue is the subject; the runner is only the hand that carries each task
//! to the model and writes the answer into the log. Steering lands at the
//! round boundary, and nothing is forgotten because the queue outlives context.

pub mod facts;
pub mod ground;
pub mod lane;
pub mod runner;
pub mod spawn;
pub mod tools;

pub use lane::{LaneWait, LineClaims, WriteGuard, WriteLane};
pub use pearl_sandbox::{Network, Policy};
pub use runner::{Runner, RunnerError, replay};
pub use spawn::{Spawned, SubagentPool};
pub use tools::ToolRegistry;
