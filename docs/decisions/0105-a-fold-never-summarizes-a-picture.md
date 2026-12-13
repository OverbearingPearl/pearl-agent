# 105. A fold never summarizes a picture

Date: 2026-12-14

## Status

Accepted

## Context

A fold asks the model to write a text page for the rounds it will no longer
carry. The page has a weight test against the words it replaces; a picture
encoded as base64 would lose that test immediately and would still be a
description, not pixels, once the request was rebuilt.

PEARL already keeps facts that a page cannot carry -- a plan, a price, a
question -- on the row, rebuilt into each request by the host. A picture is
the same kind of fact, only larger.

## Options considered

- Put a data URL in the `carry` block. Rejected: too heavy for the fold's
  weight test, and a text summary of an image is not the image.
- Keep every picture in every request. Rejected: a long row would spend its
  window re-sending the same screenshots and fold too late.
- Drop pictures from folded rounds and let the model ask again. Rejected:
  a missing picture is invisible unless the host says so.
- Keep references on the row, says what went missing, and let the human or a
  later tool reattach by label. Chosen.

## Decision

The log stores `ImageRef` beside the entry that carried the picture. A fold
replaces words only: a page never contains image bytes. Every request is
weighed with the pictures it carries, so a row full of screenshots folds
before it fills the window. When a referenced file is missing or changed,
the rebuilt message names it; no picture disappears silently.

An image leaves the readable tail like any other entry. Its label remains
on the row, so a later turn can name it and send the pixels again.

## Consequences

A fold saves text without losing evidence, and a person can still point at
`图1` after the words around it have been summarized.

Cost: one more field in a log entry, a file read at request-build time, and
a visible sentence when the file is gone.
