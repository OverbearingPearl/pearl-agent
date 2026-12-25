//! fold --- a projection over the log, never a rewrite of it.
//!
//! Folding does not edit the log. It produces a view: a summary of
//! the old entries plus the recent ones kept verbatim. The log on disk stays
//! whole, so a resume reads the real history and the projection is recomputed,
//! not trusted. The queue lives outside this entirely and is never folded.
//!
//! The summary is itself an entry, appended with the range it covers. That is
//! what makes folding resumable: a second process reads the log, sees the
//! summary and the range behind it, and shows the view without asking a model
//! to write the same summary again.

use crate::entry::{Coverage, Entry, Role};

/// The entries a reader should see: the conversation the last launch began,
/// without what a fold entry later in the log stands in for. The log
/// itself is untouched.
pub fn view(entries: &[Entry]) -> Vec<Entry> {
    view_in(entries, None)
}

/// The entries one topic's conversation holds: its own, and the shared line.
///
/// The filter runs before coverage on purpose. A fold in one topic covers a
/// stretch of sequence numbers, and those numbers run across every topic in
/// the file, so asking what is covered first would let one topic's summary
/// swallow another topic's entries.
pub fn view_in(entries: &[Entry], topic: Option<&str>) -> Vec<Entry> {
    view_in_owned(entries, topic, &std::collections::HashMap::new())
}

/// The view of one topic, with each entry read where the task it was spoken for
/// sits now.
///
/// An entry belongs to a task, not to a folder: `owners` maps a task id to the
/// topic it is under at this moment, and the last word wins over the topic
/// stamped when the entry was written. Moving a finished task under another
/// topic therefore moves its record with it — the alternative is a
/// conversation that answers with entries it can no longer show.
pub fn view_in_owned(
    entries: &[Entry],
    topic: Option<&str>,
    owners: &std::collections::HashMap<String, String>,
) -> Vec<Entry> {
    view_in_owned_scoped(entries, topic, owners, None)
}

/// The view of one topic, limited to the rows a request may read.
///
/// `allowed` is the set of task ids at or above the row in hand on its own
/// line. A row written below it is a plan the human has not asked about yet,
/// and a row on another line is another conversation; neither belongs here.
pub fn view_in_owned_scoped(
    entries: &[Entry],
    topic: Option<&str>,
    owners: &std::collections::HashMap<String, String>,
    allowed: Option<&std::collections::HashSet<String>>,
) -> Vec<Entry> {
    let entries: Vec<Entry> = entries
        .iter()
        .filter(|entry| {
            keeps(
                entry.role,
                entry.task.as_deref(),
                entry.topic.as_deref(),
                topic,
                owners,
                allowed,
            )
        })
        .cloned()
        .collect();
    if allowed.is_some() {
        view_with(&entries, |entry| {
            cross_line(entry.task.as_deref(), entry.topic.as_deref(), topic, owners)
        })
    } else {
        view_of(&entries)
    }
}

/// Whether a kept record belongs to a different line's conversation than
/// `asked`. An explicit allowed set admits such rows on purpose -- a carrier
/// reads its source, a dispatch continuation reads the submodule rows it
/// dispatches -- but a fold summary only stands in for the conversation it was
/// written for. Coverage ranges run over global sequence numbers, so letting
/// this line's fold swallow a cross-line record would drop exactly the answer
/// the allowed set was meant to carry.
pub(crate) fn cross_line(
    task: Option<&str>,
    topic: Option<&str>,
    asked: Option<&str>,
    owners: &std::collections::HashMap<String, String>,
) -> bool {
    let own = task
        .and_then(|task| owners.get(task).map(String::as_str))
        .or(topic);
    match own {
        Some(own) => asked != Some(own),
        None => false,
    }
}

/// The topic a record is spoken for as the view reads it now: the topic its
/// task sits under at this moment, else the one it was written under.
///
/// `owners` is what makes moving a finished task under another topic move its
/// record with it, rather than leaving a conversation answering with entries it
/// can no longer show.
pub fn here(
    task: Option<&str>,
    topic: Option<&str>,
    owners: &std::collections::HashMap<String, String>,
) -> Option<String> {
    task.and_then(|task| owners.get(task).cloned())
        .or_else(|| topic.map(str::to_string))
}

/// Whether one record belongs in the view of `asked`.
///
/// This is the filter a streaming reader applies to a line before it decides
/// to hold it, so it is stated once here: a reader that skipped records and a
/// view that dropped them may not drift apart.
pub fn keeps(
    role: Role,
    task: Option<&str>,
    topic: Option<&str>,
    asked: Option<&str>,
    owners: &std::collections::HashMap<String, String>,
    allowed: Option<&std::collections::HashSet<String>>,
) -> bool {
    if NOT_MESSAGES.contains(&role) {
        return false;
    }
    // An explicit allowed set is the request's whole context. It may name rows
    // on another line -- a carrier's source, or a continuation reading the
    // submodule rows it dispatched -- whose entries carry that line's topic, so
    // membership decides before topic isolation runs. Fold summaries stay
    // topic-isolated below: their coverage ranges run over global sequence
    // numbers and must not swallow another line's interleaved records.
    if role != Role::Fold
        && let Some((task, allowed)) = task.zip(allowed)
    {
        return allowed.contains(task);
    }
    // `here` owns its answer for callers that need a String; a view filters
    // every line and needs only the comparison, so it borrows the owner here
    // rather than allocating a topic per record.
    let own = task
        .and_then(|task| owners.get(task).map(String::as_str))
        .or(topic);
    match (own, asked) {
        (Some(own), Some(topic)) => own == topic,
        (None, _) => true,
        (Some(_), None) => false,
    }
}

/// The ranges the log's summaries stand in for, gathered once.
///
/// Asking every entry to scan every other entry was quadratic in the length
/// of the run.
pub fn folds<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Vec<(u64, Coverage)> {
    entries
        .into_iter()
        .filter_map(|e| e.covers.map(|c| (e.seq, c)))
        .collect()
}

/// Whether a summary later in the log stands in for the record at `seq`.
///
/// A summary counts only for records written before it: the fold was taken
/// over what existed then, and folds after it may cover a wider stretch.
pub fn covered(seq: u64, folds: &[(u64, Coverage)]) -> bool {
    folds.iter().any(|(_, c)| c.first <= seq && seq <= c.last)
}

/// The ranges a view's summaries stand in for, asked once per entry.
///
/// Asking `covered` per entry is a scan of every fold for every line, which is
/// the one cost in a read that grows with both numbers at once: a night of
/// work folds a hundred times, and the log it folded is tens of thousands of
/// lines. Built once, the same question is a binary search.
#[derive(Debug, Default, Clone)]
pub struct Covered {
    /// Sorted by `first`, disjoint, and merged where they touch.
    ranges: Vec<(u64, u64)>,
}

impl Covered {
    /// Build from the folds a skim found, in any order.
    pub fn of(folds: &[(u64, Coverage)]) -> Self {
        let mut ranges: Vec<(u64, u64)> = folds.iter().map(|(_, c)| (c.first, c.last)).collect();
        ranges.sort_unstable();
        let mut merged: Vec<(u64, u64)> = Vec::with_capacity(ranges.len());
        for (first, last) in ranges {
            match merged.last_mut() {
                Some(open) if first <= open.1.saturating_add(1) => {
                    open.1 = open.1.max(last);
                }
                _ => merged.push((first, last)),
            }
        }
        Self { ranges: merged }
    }

    /// Whether a summary already stands in for this record.
    pub fn holds(&self, seq: u64) -> bool {
        let at = self.ranges.partition_point(|(first, _)| *first <= seq);
        at > 0 && seq <= self.ranges[at - 1].1
    }

    /// How many ranges there are, after merging.
    pub fn len(&self) -> usize {
        self.ranges.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }
}

/// The roles no view carries: the human's list and the keys they pressed are
/// the surface's state, never a message (ADR 29). Named once so the reader that
/// skips them and the view that drops them cannot drift apart.
pub const NOT_MESSAGES: &[Role] = &[Role::Queue, Role::Bill, Role::Usage];

fn view_of(entries: &[Entry]) -> Vec<Entry> {
    view_with(entries, |_| false)
}

/// The same projection, with the caller telling which entries came from
/// another line through an explicit allowed set. Those entries are kept whole:
/// a fold on this line cannot stand in for talk it did not summarize.
fn view_with(entries: &[Entry], cross_line: impl Fn(&Entry) -> bool) -> Vec<Entry> {
    let entries = conversation(entries);
    let kept: Vec<&Entry> = entries
        .iter()
        .filter(|entry| !NOT_MESSAGES.contains(&entry.role))
        .collect();
    let folds = folds(kept.iter().copied());
    let gone = Covered::of(&folds);
    let mut shown: Vec<Entry> = kept
        .iter()
        .filter(|e| cross_line(e) || !gone.holds(e.seq))
        .map(|e| (*e).clone())
        .collect();
    shown.sort_by_key(Entry::accounts_from);
    shown
}

/// The stretch of the log the last launch began.
///
/// A log is every run in a directory, and a request is one
/// conversation. A log written before the launch mark existed has no marker of
/// where a run started, so it is the conversation it holds.
fn conversation(entries: &[Entry]) -> &[Entry] {
    match entries.iter().rposition(|e| e.role == Role::Launch) {
        Some(at) => &entries[at + 1..],
        None => entries,
    }
}
