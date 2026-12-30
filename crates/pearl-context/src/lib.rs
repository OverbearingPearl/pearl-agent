//! pearl-context --- context bounds, compression policy and prefix-cache watch.
//!
//! The policy is separate from the log schema and the runner loop: which
//! window a model has, where compression starts, how its size is estimated,
//! and when a row is told its endpoint cache fell. Keeping the rules
//! deterministic and independent of any surface is what lets the product and
//! the loop agree without either owning the other.

pub mod cache;
pub mod tokens;
pub mod window;

pub use cache::CacheWatch;
pub use tokens::{Meter, estimate_text};
pub use window::{
    COMPRESSION_PERCENT, ContextBudget, DEFAULT_WINDOW, SAFETY_TOKENS, context_window,
    context_window_for_model, window_from_overflow,
};
