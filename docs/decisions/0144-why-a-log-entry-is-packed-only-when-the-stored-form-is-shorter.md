# 144. Why a log entry is packed only when the stored form is shorter

Date: 2026-12-22

## Status

Accepted

## Context

Large entry text is stored as `z1:` followed by the base64 of a gzip stream.
The packer compared the *deflate stream* length with the plain text: if
`gz.len() < s.len()` it kept the packed form. Base64 expands four bytes for
every three, and the marker adds three more, so a deflate stream up to a
quarter smaller than the text can still produce a stored string longer than
the text it replaced. The live log carried 61 entries stored longer than their
plain content, 17,797 bytes of text that paid to become bigger.

## Options considered

- **Raise the size threshold.** Rejected: compressibility is a property of the
  content, not of its length; a barely-compressible 300-byte title and a
  repetitive 300-byte tool result behave differently at the same size.
- **Stop packing.** Rejected: large repetitive answers and tool output are the
  bulk of the log and do compress well.
- **Compare the final stored string with the plain text and keep the shorter.**
  Chosen.

## Decision

`pack` builds the full `z1:<base64>` envelope and keeps it only when
`packed.len() < s.len()`; otherwise it returns the plain text. `unpack` already
treats a missing `z1:` prefix as plain, and a corrupt envelope still falls back
to the original, so old and new entries read the same way.

## Consequences

- A log entry can never be stored larger than its plain text.
- Existing logs are not rewritten on read (the log is append-only). `pearl
  compact` repacks entries it rewrites; on a copy of the recorded log it goes
  from 8,422,099 to 7,316,661 bytes (13% smaller, including the 161,347 bytes of
  queue snapshots that compact drops by contract).
- The barely-compressible fixture in `crates/pearl-log/tests/halve-tests.rs`
  failed before the guard and passes after it.

Cost: the envelope is now always encoded before the comparison, so a
compressible entry pays one discardable allocation when the result turns out
longer than the plain text. That is one allocation per large write, against the
old behavior of writing bytes that could never be read back cheaper.
