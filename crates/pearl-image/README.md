# pearl-image

The family's multimodal evidence: a reference a row can keep, and the part a
request can carry.

A picture is not text. It has no caret, no foldable summary and no place in a
buffer. This crate names the two shapes an image takes in PEARL: `ImageRef`,
the row-held fact that survives fold and replay, and `ImagePart`, the bytes an
outbound request carries. It owns no terminal, no provider and no queue.

## In the family

- **Built on:** nothing.
- **Used by:** `pearl-core`, `pearl-log`, `pearl-provider`, `pearl-runner` and
  `pearl-tui`.
