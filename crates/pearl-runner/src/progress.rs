//! progress --- keep the human told while a normal row works quietly.
//!
//! A thinking model can spend a dozen tool rounds in silence: its reasoning
//! is not replayed on the next request (ADR 155) and tool output is not a
//! progress report. FreeHand's interactive sessions solve the same problem by
//! asking for one short, user-facing sentence beside a tool call, and by
//! reminding a row that has gone quiet. The reminder rides the next request
//! rather than starting one of its own.

use std::time::{Duration, Instant};

/// How many consecutive replies with no words to the human earn a reminder.
pub(crate) const SILENT_RESPONSES: usize = 5;
/// How long the human may go without a sentence before a reminder is due.
pub(crate) const SILENT_SECONDS: u64 = 60;
/// The most reminders one stretch of silence may earn.
pub(crate) const MAX_REMINDERS: usize = 3;

/// The note the harness adds when a normal row has gone quiet. It rides the
/// existing next request, so it never spends a round of its own.
pub(crate) const PROGRESS_REMINDER: &str = "[harness] The user hasn't heard from you in a while. As you continue, keep them updated when there's something to tell: a finding, a change of plan, or a blocker. One short sentence is enough; don't narrate internal deliberation or invent progress. If work remains, include the update with your next tool call in the same response.";

/// One row's silence budget. Tool output and reasoning are not user-facing
/// progress; only assistant prose resets it.
#[derive(Debug)]
pub(crate) struct Reminder {
    since: Instant,
    silent: usize,
    sent: usize,
}

impl Reminder {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            since: now,
            silent: 0,
            sent: 0,
        }
    }

    /// Record what the model wrote beside its tool calls. Empty or blank
    /// prose is silence; a sentence resets both the wait and the reminder
    /// budget, so a row that starts talking is left alone again.
    pub(crate) fn observe(&mut self, said: &str, now: Instant) {
        if said.trim().is_empty() {
            self.silent += 1;
        } else {
            self.since = now;
            self.silent = 0;
            self.sent = 0;
        }
    }

    /// The reminder to carry on the next request, when the row has been
    /// quiet for five replies or a minute and has reminders left.
    pub(crate) fn note(&mut self, now: Instant) -> Option<&'static str> {
        if self.silent == 0 || self.sent >= MAX_REMINDERS {
            return None;
        }
        if self.silent < SILENT_RESPONSES
            && now.duration_since(self.since) < Duration::from_secs(SILENT_SECONDS)
        {
            return None;
        }
        self.sent += 1;
        self.silent = 0;
        self.since = now;
        Some(PROGRESS_REMINDER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_silent_replies_earn_one_reminder() {
        let start = Instant::now();
        let mut reminder = Reminder::new(start);
        for _ in 0..SILENT_RESPONSES {
            assert_eq!(reminder.note(start), None);
            reminder.observe("", start);
        }
        assert_eq!(reminder.note(start), Some(PROGRESS_REMINDER));
        assert_eq!(reminder.note(start), None, "one silence, one reminder");
    }

    #[test]
    fn a_minute_of_silence_earns_a_reminder_before_five_replies() {
        let start = Instant::now();
        let later = start + Duration::from_secs(SILENT_SECONDS);
        let mut reminder = Reminder::new(start);
        reminder.observe("   ", start);
        assert_eq!(reminder.note(start), None);
        assert_eq!(reminder.note(later), Some(PROGRESS_REMINDER));
    }

    #[test]
    fn a_sentence_resets_the_silence_and_the_budget() {
        let start = Instant::now();
        let later = start + Duration::from_secs(SILENT_SECONDS);
        let mut reminder = Reminder::new(start);
        reminder.observe("looking at the endpoint", start);
        assert_eq!(reminder.note(later), None);
        reminder.observe("", later);
        assert_eq!(reminder.note(later), Some(PROGRESS_REMINDER));
    }

    #[test]
    fn silence_stops_reminding_after_three_notes() {
        let start = Instant::now();
        let mut now = start;
        let mut reminder = Reminder::new(start);
        for _ in 0..MAX_REMINDERS {
            now += Duration::from_secs(SILENT_SECONDS);
            reminder.observe("", now);
            assert_eq!(reminder.note(now), Some(PROGRESS_REMINDER));
        }
        now += Duration::from_secs(SILENT_SECONDS);
        reminder.observe("", now);
        assert_eq!(reminder.note(now), None);
    }
}
