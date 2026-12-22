//! Which verbs a task can take, in one place.

use crate::node::NodeState;
use crate::{NodeId, QueueError};

/// A move the human can make on one task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    /// Say something to a task that is running, without stopping it.
    Steer,
    /// Put different words where the task's words are.
    Rewrite,
    /// Stop a live task and take it off the queue.
    Cancel,
    /// Stop a live task where it is, keeping its place.
    Hold,
    /// Let a stopped task go on.
    Run,
    /// Take a settled task off the list.
    Drop,
    /// Start a settled task again, with the words it already has.
    Retry,
    /// Let every stopped row go on again.
    Start,
}

fn settled(state: NodeState) -> bool {
    matches!(
        state,
        NodeState::Done | NodeState::Failed | NodeState::Cancelled
    )
}

impl Verb {
    pub fn accepts(self, state: NodeState, held: bool) -> bool {
        use NodeState::*;
        match self {
            Verb::Steer => matches!(state, Queued | Running | Paused | AwaitingInput),
            Verb::Rewrite => matches!(state, Queued | Running | Paused | AwaitingInput),
            Verb::Cancel => !settled(state),
            Verb::Hold => matches!(state, Queued | Running),
            Verb::Run => state == Paused || (state == Queued && held),
            Verb::Drop => settled(state),
            Verb::Retry => settled(state),
            Verb::Start => !settled(state),
        }
    }

    pub fn expected(self) -> &'static str {
        match self {
            Verb::Steer => "a queued, running, paused or waiting row",
            Verb::Rewrite => "a queued, running, paused or waiting row",
            Verb::Cancel => "a queued, running, paused or waiting row",
            Verb::Hold => "a queued or running row",
            Verb::Run => "a paused or held row",
            Verb::Drop => "a finished row",
            Verb::Retry => "a finished row",
            Verb::Start => "a row that has not settled",
        }
    }

    pub fn wrong_state(self, id: NodeId, state: NodeState) -> QueueError {
        QueueError::WrongState {
            id,
            found: state,
            expected: self.expected(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_verb_names_a_state_it_accepts() {
        use NodeState::*;
        for verb in [
            Verb::Steer,
            Verb::Rewrite,
            Verb::Cancel,
            Verb::Hold,
            Verb::Run,
            Verb::Drop,
            Verb::Retry,
            Verb::Start,
        ] {
            let states = [
                Queued,
                Running,
                AwaitingInput,
                Paused,
                Done,
                Failed,
                Cancelled,
            ];
            let live = states.iter().any(|s| verb.accepts(*s, false));
            let stopped = verb.accepts(Queued, true) != verb.accepts(Queued, false);
            assert!(live || stopped, "{verb:?} would never be offered");
        }
    }
}
