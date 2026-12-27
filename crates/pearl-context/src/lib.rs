//! pearl-context --- context bounds and prefix-cache policy.
//!
//! The policy is separate from the log schema and the runner loop: how much
//! of one tool result the model sees, how its size is estimated, and when a
//! row is told its endpoint cache fell. Keeping the bound deterministic and
//! one-shot is what lets the request prefix stay byte-identical across rounds.

pub mod cache;
pub mod fold;
pub mod limit;
pub mod tokens;

pub use cache::CacheWatch;
pub use fold::{Fold, Folded, KEEP_RESULTS, RESULT_STEP, fold_results, fold_results_at};
pub use limit::{OUTPUT_LIMIT, truncate_middle, truncate_output};
pub use tokens::{Meter, estimate_text};
