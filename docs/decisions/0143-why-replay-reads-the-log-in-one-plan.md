# 143. Why replay reads the log in one plan

Date: 2026-12-22

## Status

Accepted

## Context

Every request rebuilds its wire conversation from the task's log entries, and
`replay` did it in four passes: one to find the newest system entry, one to
collect answered call ids, one to parse every `calls` field and collect asked
ids, and a last pass that parsed every `calls` field again to build the
messages. The borrowed path then cloned the text it could have borrowed. A
400-round history took 112,187 ns in `runner_replay_history`, and a resume paid
the same work once more through `replay_owned`.

The rules themselves were not in question: reasoning and queue entries are
dropped, only the newest system entry survives, an assistant call with no
answer is removed while its prose is kept, and a tool result whose call is not
in the view is left out (ADR 86).

## Options considered

- **Cache the replay result beside the log.** Rejected: the log is append-only
  and a request reads a bounded tail, so a cache would be a second copy of the
  log's own truth and one more thing to invalidate.
- **Have callers pass a pre-parsed log.** Rejected: it moves a local cost into
  every reader's API and makes the log's shape the caller's problem.
- **Build one small plan, then walk the entries once.** The plan records the
  newest system sequence, which call ids were answered, which were asked, and
  each entry's parsed calls by index; the message pass then parses nothing and
  clones only the text that survives into a message. Chosen.

## Decision

1. `ReplayPlan::build(&[Entry])` makes one pass and records `newest_system`,
   the `answered` and `asked` sets, and `parsed: Vec<(usize, Vec<ToolCall>)>`.
   Each `calls` JSON is parsed once, here.
2. `replay` and `replay_owned` share the plan and one message pass. Borrowed
   replay reads `entry.content` and clones only what enters a message; owned
   replay moves the surviving strings. `skipped` keeps the role and old-system
   rules in one place.
3. The filtering rules do not change, and a story pins `replay` against
   `replay_owned` and pins the stale-system and unanswered-call outcomes.

## Consequences

- `runner_replay_history` falls from 112,187 ns to 28,830 ns, and a request no
  longer parses tool-call JSON twice.
- The messages are byte-identical to the old replay; the borrowed and owned
  paths agree on the same plan.
- The plan holds one history's call vectors for the length of the replay, the
  same data the old last pass parsed anyway.

Cost: replay is still linear in the task history and still called per request;
the pass got cheaper, not shorter. A history that grows to tens of thousands
of entries still walks all of them to build the messages.
