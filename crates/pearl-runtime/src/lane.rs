//! lane --- one writer of the trunk and one worker per work line.
//!
//! A work line may read while another writes; it may not write at the same
//! time. The decision is made where the write is about to happen, inside the
//! tool call, rather than before the row starts: a row's intent is not known
//! at dispatch, and a pause there would throw the round away and pay for it
//! again. The lane is a handle like the queue and the ledger, so a runner can
//! fork without losing the one promise that has to be shared.

use std::collections::HashSet;
use std::fmt;
use std::hash::Hash;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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

/// What the write lane needs from a queue: where the waiting row says why it
/// waits, and whether the human has taken the row away.
pub trait LaneQueue {
    /// The task identity.
    type Id: Copy + Eq;

    /// Tell the row it is waiting for the lane, naming who holds it.
    fn note_waiting(&self, id: Self::Id, by: &str);

    /// Whether the row is still running.
    fn is_running(&self, id: Self::Id) -> bool;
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

    /// Hand the line back when the row settles or fails.
    pub fn put(&self, line: Option<I>) {
        self.lock().remove(&line);
    }
}

/// Why a wait on the lane ended without it. One fact the row can read: a key
/// ended the wait.
///
/// `TimedOut` is kept for the callers that name it and is no longer produced
/// by `acquire`: a bound that ended a wait was a round the model paid for to
/// ask the same thing again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaneWait {
    /// The row is no longer running: the human stopped or held it.
    Cancelled,
    /// Never produced by `acquire`; a wait goes on while the row runs.
    TimedOut(Duration),
}

impl fmt::Display for LaneWait {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => write!(f, "the row is no longer running"),
            Self::TimedOut(at) => write!(f, "waited {at:?} for the write lane"),
        }
    }
}

/// The one write lane of a launch. What it holds is the row that has the
/// lane, named so the row waiting can say who it is waiting for.
#[derive(Debug, Clone, Default)]
pub struct WriteLane {
    held: Arc<Mutex<Option<String>>>,
}

/// The lane while a tool call holds it. Dropping the guard hands the lane on;
/// a call that fails before it writes cannot keep the trunk locked.
#[derive(Debug)]
#[must_use = "dropping the guard releases the write lane"]
pub struct WriteGuard {
    lane: WriteLane,
}

impl WriteLane {
    pub fn new() -> Self {
        Self::default()
    }

    /// Who is writing now, if anyone. A row waiting names this in the report;
    /// without a name it would look like a hung runner.
    pub fn holder(&self) -> Option<String> {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Wait for the lane, saying in the row's report that the wait is on, and
    /// leaving only when the human takes the row away. The row stays `Running`
    /// throughout: the round is in its tool call, and nothing is re-sent when
    /// the lane arrives.
    ///
    /// `said_every` is how often the row says again who holds the lane, not how
    /// long the row is willing to wait. A wait that gave up at a bound handed
    /// the round back to the model as a failed call, and the only call the
    /// model could make was the same one again: three rounds in a row were
    /// bought to be told the same sentence, sixty thousand tokens for not one
    /// byte written. A writer stuck on a human question is a wait the human
    /// ends by taking the row away, not one the clock ends.
    pub async fn acquire<Q: LaneQueue>(
        &self,
        queue: &Q,
        id: Q::Id,
        who: impl Into<String>,
        said_every: Duration,
    ) -> Result<WriteGuard, LaneWait> {
        let who = who.into();
        let mut said_at: Option<Instant> = None;
        loop {
            {
                let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
                if held.is_none() {
                    *held = Some(who.clone());
                    return Ok(WriteGuard { lane: self.clone() });
                }
                let due = match said_at {
                    Some(at) => at.elapsed() >= said_every,
                    None => true,
                };
                if due {
                    let by = held.as_deref().unwrap_or("another line");
                    queue.note_waiting(id, by);
                    said_at = Some(Instant::now());
                }
            }
            if !queue.is_running(id) {
                return Err(LaneWait::Cancelled);
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn release(&self) {
        *self.held.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

impl Drop for WriteGuard {
    fn drop(&mut self) {
        self.lane.release();
    }
}
