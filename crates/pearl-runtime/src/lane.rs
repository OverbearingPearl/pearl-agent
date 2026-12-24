//! lane --- one worker per work line.
//!
//! A work line is one serial conversation: rows on a line run one at a time,
//! and the default line is the launch directory on its current branch. Each
//! line owns a git worktree, so lines do not contend for a writer; only the
//! line itself is claimed, so two workers cannot be handed the same line at
//! once. The claims are a handle like the queue, so forked runners share one
//! answer.

use std::collections::HashSet;
use std::fmt;
use std::hash::Hash;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// What the claims need from a queue: which row is next on a free line, and
/// which line a row belongs to. Implemented by the queue so the runtime owns
/// the locking without depending on the queue's vocabulary.
pub trait LineQueue {
    /// The task identity.
    type Id: Copy + Eq + Hash;

    /// The next runnable row whose line is not in `busy`.
    fn next_queued_except(&self, busy: &HashSet<Option<Self::Id>>) -> Option<Self::Id>;

    /// The line this row runs on.
    fn line_of(&self, id: Self::Id) -> Option<Self::Id>;
}

/// The rows a launch has in flight. A runner claims one row at a time, and
/// holds the row's line until it settles; another runner can then take a row
/// from a different line without either of them hearing about the other's
/// conversation.
///
/// Claims are keyed by row, not by a snapshot of its line. A row may be
/// auto-routed to another line while it runs; its claim follows the row, so
/// the line it left is free at once and the line it moved to is protected.
pub struct LineClaims<I> {
    /// The claimed row identities. Busy lines are read from the queue's
    /// current line for each row, never cached here.
    busy: Arc<Mutex<HashSet<I>>>,
    /// How many lines may be held at once. The fleet may start more workers
    /// than this; the gate keeps the live count at the human's setting and
    /// lets a status-bar change take effect without restarting the launch.
    limit: Arc<AtomicUsize>,
}

impl<I> Clone for LineClaims<I> {
    fn clone(&self) -> Self {
        Self {
            busy: Arc::clone(&self.busy),
            limit: Arc::clone(&self.limit),
        }
    }
}

impl<I> Default for LineClaims<I> {
    fn default() -> Self {
        Self {
            busy: Arc::new(Mutex::new(HashSet::new())),
            limit: Arc::new(AtomicUsize::new(usize::MAX)),
        }
    }
}

impl<I: fmt::Debug> fmt::Debug for LineClaims<I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        let limit = self.limit.load(Ordering::Relaxed);
        f.debug_struct("LineClaims")
            .field("busy", &*busy)
            .field("limit", &limit)
            .finish()
    }
}

impl<I> LineClaims<I> {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashSet<I>> {
        self.busy.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Set how many lines may be in flight. A running fleet reads this on
    /// every poll, so a lower limit stops new claims and a higher one lets
    /// idle workers take rows again.
    pub fn set_limit(&self, limit: usize) {
        self.limit.store(limit.max(1), Ordering::Relaxed);
    }

    /// How many lines the claims allow at once.
    pub fn limit(&self) -> usize {
        self.limit.load(Ordering::Relaxed)
    }
}

impl<I: Copy + Eq + Hash> LineClaims<I> {
    /// The lines currently held by claimed rows, read through the queue so a
    /// row that changed lines carries its claim with it.
    fn busy_lines<Q: LineQueue<Id = I>>(&self, queue: &Q, busy: &HashSet<I>) -> HashSet<Option<I>> {
        busy.iter().map(|id| queue.line_of(*id)).collect()
    }

    /// Take the first runnable row whose line nobody holds. Selection and the
    /// claim are one act under one lock, so two runners cannot be handed the
    /// same line.
    pub fn take<Q: LineQueue<Id = I>>(&self, queue: &Q) -> Option<I> {
        let mut busy = self.lock();
        if busy.len() >= self.limit.load(Ordering::Relaxed) {
            return None;
        }
        let lines = self.busy_lines(queue, &busy);
        let id = queue.next_queued_except(&lines)?;
        busy.insert(id);
        Some(id)
    }

    /// Whether some line has work nobody holds. A serving runner uses this to
    /// sleep instead of spinning when the queue is empty or every line is in
    /// flight; it does not claim anything.
    pub fn has_free<Q: LineQueue<Id = I>>(&self, queue: &Q) -> bool {
        let busy = self.lock();
        if busy.len() >= self.limit.load(Ordering::Relaxed) {
            return false;
        }
        let lines = self.busy_lines(queue, &busy);
        queue.next_queued_except(&lines).is_some()
    }

    /// Hand the row back when it settles or fails. Releasing by row identity
    /// means a claim cannot leak if the row moved to another line while it
    /// ran.
    pub fn put(&self, id: I) {
        self.lock().remove(&id);
    }

    /// Whether another claimed row currently sits on the same line as `id`.
    /// Called after a running row is auto-routed to a new line: if the answer
    /// is true, the caller defers the row instead of running two rows on one
    /// line at once.
    pub fn line_is_held_by_other<Q: LineQueue<Id = I>>(&self, queue: &Q, id: I) -> bool {
        let target = queue.line_of(id);
        let busy = self.lock();
        busy.iter()
            .any(|other| *other != id && queue.line_of(*other) == target)
    }
}
