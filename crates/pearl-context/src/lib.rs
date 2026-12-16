//! pearl-context --- context compression and prefix-cache policy.
//!
//! The policy is separate from the log schema and the runner loop: folding an
//! older output to a line, bounding the work in hand by weight, and watching
//! the endpoint's cache share are pure decisions over values. Keeping them
//! here lets the log and the runner share one rule without either owning it.

pub mod cache;
pub mod fold;
pub mod tokens;

pub use cache::CacheWatch;
pub use fold::{Budget, Fold, Folded, KEEP_RESULTS, RESULT_STEP, fold_results};
pub use tokens::{Meter, estimate_text};
