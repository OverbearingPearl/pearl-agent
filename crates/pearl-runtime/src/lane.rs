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
use std::sync::{Arc, Mutex};

/// What the claims need from a queue: which row is next on a free line, and
/// which line a row belongs to. Implemented by the queue so the runtime owns
/// the locking without depending on the queue's vocabulary.
pub trait LineQueue {
    /// The task identity.
    type Id: Copy + Eq + Hash;

    /// The next runnable row whose line is not in `busy`.
    fn next_queued_except(&self, busy: &[Option<Self::Id>]) -> Option<Self::Id>;

    /// The line this row runs on.
    fn line_of(&self, id: Self::Id) -> Option<Self::Id>;
}

/// The lines a launch has in flight. A runner claims one row at a time, and
/// holds its line until that row settles; another runner can then take a row
/// from a different line without either of them hearing about the other's
/// conversation.
pub struct LineClaims<I> {
    busy: Arc<Mutex<HashSet<Option<I>>>>,
}

impl<I> Clone for LineClaims<I> {
    fn clone(&self) -> Self {
        Self {
            busy: Arc::clone(&self.busy),
        }
    }
}

impl<I> Default for LineClaims<I> {
    fn default() -> Self {
        Self {
            busy: Arc::new(Mutex::new(HashSet::new())),
        }
    }
}

impl<I: fmt::Debug> fmt::Debug for LineClaims<I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        f.debug_struct("LineClaims").field("busy", &*busy).finish()
    }
}

impl<I> LineClaims<I> {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashSet<Option<I>>> {
        self.busy.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl<I: Copy + Eq + Hash> LineClaims<I> {
    /// Take the first runnable row whose line nobody holds. Selection and the
    /// claim are one act under one lock, so two runners cannot be handed the
    /// same line.
    pub fn take<Q: LineQueue<Id = I>>(&self, queue: &Q) -> Option<I> {
        let mut busy = self.lock();
        let held: Vec<Option<I>> = busy.iter().copied().collect();
        let id = queue.next_queued_except(&held)?;
        busy.insert(queue.line_of(id));
        Some(id)
    }

    /// Whether some line has work nobody holds. A serving runner uses this to
    /// sleep instead of spinning when the queue is empty or every line is in
    /// flight; it does not claim anything.
    pub fn has_free<Q: LineQueue<Id = I>>(&self, queue: &Q) -> bool {
        let busy = self.lock();
        let held: Vec<Option<I>> = busy.iter().copied().collect();
        queue.next_queued_except(&held).is_some()
    }

    /// Whether a line is claimed by a worker right now.
    pub fn is_held(&self, line: Option<I>) -> bool
    where
        I: Copy + Eq + Hash,
    {
        self.lock().contains(&line)
    }

    /// Claim one named line -- the default line when a merge is ready to run
    /// and no root row holds it. Selection and the claim are one act.
    pub fn claim(&self, line: Option<I>) -> bool
    where
        I: Copy + Eq + Hash,
    {
        let mut busy = self.lock();
        if busy.contains(&line) {
            return false;
        }
        busy.insert(line);
        true
    }

    /// Hand the line back when the row settles or fails.
    pub fn put(&self, line: Option<I>) {
        self.lock().remove(&line);
    }
}
