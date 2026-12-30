//! cache --- when a row is told that the endpoint's prefix cache let go.
//!
//! A conversation that grows round by round rides the endpoint's prefix
//! cache: the cached share stays near the top and only the tail is billed
//! fresh. A cliff on a conversation that only grew means the prefix was
//! rewritten or the cache was evicted, which is the part a person can act on.
//! The rule is a small state machine per row, kept independent of the runner
//! so the thresholds and the once-per-row promise have one home.

/// Below this many cached tokens a drop is too small to be worth telling.
const MIN_WATCHED_CACHED: u32 = 1_024;
/// A cached prefix is considered lost when it keeps less than four fifths of
/// what the previous request had served.
const LOST_STEP_DENOM: u32 = 5;
/// Allow for tokenizer chunk boundaries when comparing two cached counts.
const LOST_SLACK: u32 = 256;

/// One row's cache readings since its first request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheWatch {
    last: Option<(u32, u32)>,
    told: bool,
}

impl CacheWatch {
    /// Watch one billed request. `grew` is whether the request added tokens to
    /// the conversation, `up` is billed prompt tokens and `cached` is how many
    /// the endpoint served from its cache.
    ///
    /// Returns `Some(percent)` once per row when previously cached tokens are
    /// no longer served, and `None` otherwise. A growing tail lowers the cached
    /// share without losing the prefix, so the share alone is not a fall. A
    /// first request and a row that never held cache are not falls.
    pub fn observe(&mut self, grew: bool, up: u32, cached: u32) -> Option<u8> {
        let pct = if up == 0 {
            100
        } else {
            (u64::from(cached) * 100 / u64::from(up)) as u8
        };
        let prev = self.last.replace((up, cached));
        if !grew || up == 0 || self.told {
            return None;
        }
        let (_, prev_cached) = prev?;
        if prev_cached < MIN_WATCHED_CACHED {
            return None;
        }
        let floor = prev_cached
            .saturating_sub(prev_cached / LOST_STEP_DENOM)
            .saturating_sub(LOST_SLACK);
        if cached >= floor {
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
