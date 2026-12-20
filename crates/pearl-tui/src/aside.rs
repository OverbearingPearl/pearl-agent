//! aside --- a side question that is not work.
//!
//! An aside is the `/btw` move: a quick question asked while the queue runs,
//! answered against the log as read-only context. It is a single loose
//! node outside the tree: the scheduler never dispatches it, it has no
//! children, and nothing about it enters the log. It lives on the
//! surface until dismissed.
//!
//! An aside carries the moment it was asked, because the waiting is the whole
//! of what the surface can show while the model thinks: a line that says
//! `asking` and never changes is indistinguishable from a line that has frozen.

use std::time::{Duration, Instant};

use pearl_core::Cost;

/// Where an aside is in its short life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsideState {
    /// The question is with the model.
    Asking,
    /// The answer came back.
    Answered,
    /// The ask failed; the reason is in `answer`.
    Failed,
}

/// A side question and its answer, held outside the queue.
// `Instant` has no `Eq`, so an aside is compared, not sorted or hashed.
#[derive(Debug, Clone, PartialEq)]
pub struct Aside {
    pub question: String,
    pub answer: Option<String>,
    pub state: AsideState,
    /// When the question went out. Kept so the surface can count the wait
    /// rather than only announcing it.
    pub began: Option<Instant>,
    /// What the ask was billed, once it has been.
    ///
    /// An aside is charged like any other round and enters no log, so this is
    /// the only figure that can tell the money apart from a number in a total:
    /// the line that shows the answer is the one line that can also show what
    /// it cost.
    pub cost: Option<Cost>,
}

/// What an aside refused to do.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AsideError {
    #[error("aside is {0:?}, not Asking")]
    NotAsking(AsideState),
}

impl Aside {
    /// A fresh question, on its way to the model.
    pub fn new(question: impl Into<String>) -> Self {
        Self {
            question: question.into(),
            answer: None,
            state: AsideState::Asking,
            began: Some(Instant::now()),
            cost: None,
        }
    }

    /// How long the question has been out. `None` for an aside built without a
    /// clock behind it, so a surface that never counted says nothing rather
    /// than saying zero.
    pub fn elapsed(&self) -> Option<Duration> {
        self.began.map(|began| began.elapsed())
    }

    /// True while the model still has the question.
    pub fn is_asking(&self) -> bool {
        self.state == AsideState::Asking
    }

    /// Settle the aside with its answer. Only an asking aside can be answered.
    pub fn answer(&mut self, text: impl Into<String>) -> Result<(), AsideError> {
        if self.state != AsideState::Asking {
            return Err(AsideError::NotAsking(self.state));
        }
        self.answer = Some(text.into());
        self.state = AsideState::Answered;
        Ok(())
    }

    /// Settle the aside with a failure reason.
    pub fn fail(&mut self, why: impl Into<String>) -> Result<(), AsideError> {
        if self.state != AsideState::Asking {
            return Err(AsideError::NotAsking(self.state));
        }
        self.answer = Some(why.into());
        self.state = AsideState::Failed;
        Ok(())
    }

    /// True once the aside has an answer or a failure.
    pub fn is_settled(&self) -> bool {
        self.state != AsideState::Asking
    }

    /// The whole aside as a document for the read screen: the question, the
    /// answer whole (without the moves' block), and the bill when there was
    /// one. The one-line summary on the surface is a shortening of this; a
    /// long or many-lined answer is read here where it has room to wrap.
    pub fn document(&self) -> String {
        let mut doc = format!("btw: {}\n", self.question.trim_end());
        match self.state {
            AsideState::Asking => {
                doc.push_str("\n(asking the model...)\n");
            }
            AsideState::Answered => {
                doc.push('\n');
                doc.push_str(pearl_core::next::split(self.answer.as_deref().unwrap_or("")).0);
                doc.push('\n');
                if let Some(cost) = &self.cost {
                    doc.push_str(&format!("\nbilled: {}\n", cost.describe()));
                }
            }
            AsideState::Failed => {
                doc.push('\n');
                doc.push_str(&format!(
                    "failed: {}\n",
                    self.answer.as_deref().unwrap_or("")
                ));
            }
        }
        doc
    }
}
