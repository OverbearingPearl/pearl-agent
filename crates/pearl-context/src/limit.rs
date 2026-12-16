//! limit --- one tool result bounded once, never rewritten later.
//!
//! An old output rewritten on every round breaks the exact prefix a provider
//! caches. The answer is to truncate a large result once, at the edge of the
//! wire, and keep those bytes identical on every replay. The log still keeps
//! the whole output; only the view is bounded.

/// The most characters of one tool result the model carries.
///
/// The middle is removed, leaving the head and the tail: a command's first
/// lines name what ran and its last lines name what failed. The bound is
/// applied from the first request that includes the result, so no later round
/// rewrites it.
pub const OUTPUT_LIMIT: usize = 24_000;

/// Bound one tool result to `OUTPUT_LIMIT` characters, keeping head and tail.
pub fn truncate_output(content: &str) -> String {
    truncate_middle(content, OUTPUT_LIMIT)
}

/// Bound text to `limit` characters, keeping half from each end.
pub fn truncate_middle(text: &str, limit: usize) -> String {
    let count = text.chars().count();
    if count <= limit {
        return text.to_string();
    }
    let head = limit / 2;
    let tail = limit - head;
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(count - tail).collect();
    let removed = count - limit;
    format!("{start}\n[... {removed} chars truncated ...]\n{end}")
}
