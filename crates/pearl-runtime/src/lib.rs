//! pearl-runtime --- the execution and coordination layer.
//!
//! The queue decides what may happen and the runner decides how one row is
//! carried; this crate owns what lies between them: how state is shared
//! between the surface and the workers, how a work line is claimed and its
//! trunk written one at a time, how workers are started and stopped, and how
//! background snapshots wait without spinning. It carries no queue semantics
//! of its own, so the core stays synchronous and deterministic.

pub mod lane;
pub mod route;
pub mod shared;
pub mod watch;
pub mod worker;

pub use lane::{LineClaims, LineQueue};
pub use route::{current_endpoint, with_endpoint};
pub use shared::Shared;
pub use watch::watch;
pub use worker::{IDLE_POLL, Worker, WorkerError, run_lanes, serve, serve_lanes};
