//! testkit --- the seeded queue the stories open with.
//!
//! One home for the `Queue::new()` + `set_default_line(...)` pair every story
//! file used to spell out, so a change to the default line's shape is one edit.

use pearl_core::Queue;

/// A queue whose default line is `path` on `branch` at `abc`.
pub fn seeded(path: &str, branch: &str) -> Queue {
    let q = Queue::new();
    q.set_default_line(path, path, branch, "abc");
    q
}
