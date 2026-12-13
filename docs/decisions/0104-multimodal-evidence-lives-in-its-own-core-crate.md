# 104. Multimodal evidence lives in its own core crate

Date: 2026-12-14

## Status

Accepted

## Context

A picture is not text. It has no caret in `pearl-text`, no mode in
`pearl-emacs` or `pearl-vim`, and no place in a `Buffer` whose undo stacks hold
`(String, usize)`. It is evidence a row keeps: a fold writes a text page and
cannot summarize pixels, a log must hold a reference rather than the bytes,
and the wire needs the bytes only for the request that carries them.

Putting the shapes in `pearl-provider` would make the log and the surface
depend upward on an adapter, against the layer arrows. Putting them in
`pearl-core` would make the queue crate own a wire-adjacent vocabulary that
will grow past images. No existing crate is the right home.

## Options considered

- Add image fields to `pearl-text`'s buffer and a `Command::Attach` verb to the
  editor crates. Rejected: images are not characters, the row owns them, and
  four published editor-family crates would pay for a PEARL-only feature.
- Define the types in `pearl-provider`. Rejected: `pearl-log` sits below
  adapters and would have to import upward.
- Put them in `pearl-core` as another module. Rejected: the queue crate should
  not become the home of every future modality.
- A new crate in the core layer, depended on by core, log, provider, runner
  and surface. Chosen.

## Decision

`pearl-image` is a core-layer crate. It owns `ImageRef` (the row/log/surface
fact: label, name, path, MIME, size, fingerprint, conservative token estimate)
and `ImagePart` (the outbound bytes). The log stores references. The provider
serializes parts into an OpenAI-compatible content array only when a message
carries them. The runner bridges references to bytes at request time. The
surface stages pictures on the draft and attaches them to the row on submit.

An image never enters a `carry` page and is never added to a billed token
count by PEARL: the endpoint's `usage` remains the only invoice.

## Consequences

The queue, log, provider and surface share one vocabulary without an upward
import. A fold can replace the words around a picture without losing the
picture. A new modality gets a home without changing the queue or the editor
crates.

Cost: one more published crate at the workspace version, one more row in the
layer table, and a request-time read of each referenced file. A missing or
changed file is a visible refusal, not a silent omission.
