//! append --- every write the store makes, one record at a time.
//!
//! The wrappers here build the record and hand it to `write`, which stamps the
//! sequence, the clock and the topic the runner set, serializes it as one JSON
//! line and appends it under the journal's lock.

use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::entry::Entry;
use crate::store::{Result, Store, StoreError};

/// The wall clock in epoch milliseconds, stamped on every record the writer
/// appends. Zero when the clock is before the epoch, so a broken clock never
/// stops the log.
fn epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Store {
    /// Append one entry, returning the sequence number it was written at.
    pub fn append(&mut self, role: crate::entry::Role, content: impl Into<String>) -> Result<u64> {
        self.write(Entry::new(0, role, content))
    }

    /// Append the queue as it stands, for a resume to restore (ADR 29).
    pub fn append_queue(&mut self, snapshot: impl Into<String>) -> Result<u64> {
        self.write(Entry::new(0, crate::entry::Role::Queue, snapshot))
    }

    /// Append a message that carried pictures. A picture a human attaches to
    /// a row is evidence for the conversation, not just a mark on the screen:
    /// the reference goes into the log so the next request can carry the
    /// pixels and a fold still takes away only words.
    pub fn append_with_images(
        &mut self,
        role: crate::entry::Role,
        content: impl Into<String>,
        images: Vec<pearl_image::ImageRef>,
    ) -> Result<u64> {
        self.write(Entry::new(0, role, content).with_images(images))
    }

    /// Append an assistant message that asked for tools, with the calls it
    /// asked for, so a replay can answer them.
    pub fn append_asked(
        &mut self,
        calls: impl Into<String>,
        content: impl Into<String>,
    ) -> Result<u64> {
        self.write(Entry::asked(0, calls, content))
    }

    /// Append a tool message, saying which call it answers.
    pub fn append_answered(
        &mut self,
        call: impl Into<String>,
        content: impl Into<String>,
    ) -> Result<u64> {
        self.write(Entry::answered(0, call, content))
    }

    /// A tool answer that carried a picture. The log keeps the reference, so
    /// a replay can send the pixels again without a second copy of the file.
    pub fn append_answered_with_images(
        &mut self,
        call: impl Into<String>,
        content: impl Into<String>,
        images: Vec<pearl_image::ImageRef>,
    ) -> Result<u64> {
        self.write(Entry::answered(0, call, content).with_images(images))
    }

    /// Append the summary of a folded range, recording the range it covers so
    /// a resumed run can show the view without paying for it again.
    pub fn append_fold(
        &mut self,
        content: impl Into<String>,
        covers: crate::entry::Coverage,
    ) -> Result<u64> {
        self.write(Entry::fold(0, content, covers))
    }

    /// Append the mark that a conversation begins here.
    ///
    /// A launch writes one before its first request, so the view a model is
    /// shown starts at this run and not at the oldest thing the file holds.
    /// `--resume` is the one launch that writes none.
    ///
    /// `note` is what this launch was given and the log should remember: an
    /// empty string for a launch with nothing to say, which is what every
    /// log written before this parameter existed holds.
    pub fn append_launch(&mut self, note: impl Into<String>) -> Result<u64> {
        self.write(Entry::new(0, crate::entry::Role::Launch, note.into()))
    }

    /// Write one record and advance the sequence.
    /// Work from now on belongs to `topic`: the id of the topic, or `None`
    /// for the shared line.
    pub fn in_topic(&mut self, topic: Option<String>) {
        self.topic = topic;
    }

    /// Work from now on is spoken for `task`, the id of the row it is done for.
    pub fn in_task(&mut self, task: Option<String>) {
        self.task = task;
    }

    fn write(&mut self, mut entry: Entry) -> Result<u64> {
        if entry.topic.is_none()
            && !matches!(
                entry.role,
                crate::entry::Role::Queue | crate::entry::Role::Launch
            )
        {
            entry.topic = self.topic.clone();
            entry.task = self.task.clone();
        }
        let mut journal = self
            .journal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let seq = journal.next_seq;
        entry.seq = seq;
        if entry.at.is_none() {
            entry.at = Some(epoch_ms());
        }
        let mut line = serde_json::to_vec(&entry).map_err(|e| StoreError::Malformed {
            line: seq as usize,
            message: e.to_string(),
        })?;
        line.push(b'\n');
        journal.file.write_all(&line)?;
        journal.next_seq = seq + 1;
        Ok(seq)
    }
}
