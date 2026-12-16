//! cache --- when a row is told that the endpoint's prefix cache let go.
//!
//! A conversation that grows round by round rides the endpoint's prefix
//! cache: the cached share stays near the top and only the tail is billed
//! fresh. A cliff on a conversation that only grew means the prefix was
//! rewritten or the cache was evicted, which is the part a person can act on.
//! The rule is a small state machine per row, kept independent of the runner
//! so the thresholds and the once-per-row promise have one home.

/// The share at or above which a row is treated as riding its cache.
const HELD_AT: u8 = 70;
/// The share at or below which a fall becomes news.
const FELL_TO: u8 = 50;

/// One row's cache readings since its first request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheWatch {
    last: Option<u8>,
    told: bool,
}

impl CacheWatch {
    /// Watch one billed request. `grew` is whether the request added tokens to
    /// the conversation, `up` is billed prompt tokens and `cached` is how many
    /// the endpoint served from its cache.
    ///
    /// Returns `Some(percent)` once per row when a cache that had held falls
    /// off the cliff, and `None` otherwise. A first request, a request after a
    /// fold, and a row that never held cache are not falls.
    pub fn observe(&mut self, grew: bool, up: u32, cached: u32) -> Option<u8> {
        let pct = if up == 0 {
            100
        } else {
            (u64::from(cached) * 100 / u64::from(up)) as u8
        };
        let was = self.last.replace(pct);
        if !grew || up == 0 {
            return None;
        }
        let prev = was?;
        if prev <= HELD_AT || pct >= FELL_TO || self.told {
            return None;
        }
        self.told = true;
        Some(pct)
    }

    /// Whether this row has already been told its cache fell.
    pub fn told(&self) -> bool {
        self.told
    }
}
