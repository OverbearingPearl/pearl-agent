# 140. Why the generic TUI toolkit is a repository of its own

Date: 2026-12-21

## Status

Accepted. Amends [27](0027-why-the-editors-are-crates-of-their-own.md).

## Context

`pearl-tui` had grown into a 12k-line crate that mixed a reusable terminal
toolkit (geometry, display fitting, markdown marks, styles, the host loop)
with PEARL's product surface (queue list, report, keys, telemetry, pickers)
and depended on `pearl-core`, `pearl-cost`, `pearl-gauge`, `pearl-settings`,
`pearl-price`, `pearl-balance`, `pearl-tools`, `pearl-sandbox`, `pearl-image`
and `pearl-clipboard`. No other screen could use the toolkit without taking
the whole product with it, and `pearl-keys-playground` had reimplemented its
own loop and layout around `pearl-terminal`.

## Options considered

- **Keep the monolith `pearl-tui`.** No other screen could reuse the toolkit
  without taking the product dependencies with it; rejected.
- **Split modules inside the same crate.** The dependency boundary would stay
  blurred and the toolkit would still ship with Pearl; rejected.
- **Put the generic toolkit and input layer in their own repository, with the
  product surface in `pearl-ui`.** Chosen.


## Decision

1. A new repository `pearl-tui` holds two crates:
   - `pearl-tui`: `frame`, `fit`, `marks`, `style`, `host` (`Host` trait +
     `run` loop, `Quiet` backend, cursor parking, event log) and `testkit`.
     It depends only on `pearl-terminal`, ratatui, crossterm and
     unicode-width.
   - `pearl-input`: `draft` (buffer layout, caret placement, marks/search)
     and `completion` (filesystem path offers) over `pearl-text` and
     `pearl-vim`.
2. The product surface moves to a workspace crate `pearl-ui`, which keeps the
   old module paths for product code, re-exports the generic modules, and
   implements `pearl_tui::Host` for PEARL's `App` (the runner halt door, the
   screen feed, deferred copy/save/files work and the place thread stay in
   `pearl-ui`).
3. `pearl-keys-playground` depends on `pearl-tui` and runs on
   `pearl_tui::run`; `pearl-agent` depends on `pearl-ui`. `pearl-jira` has no
   TUI.

## Consequences

- `pearl-tui` and `pearl-input` depend only on `pearl-terminal` and general
  terminal crates; `pearl-keys-playground` runs on the shared host loop.
- PEARL's product surface, runner hooks and telemetry stay in `pearl-ui`; the
  product depends on the toolkit, never the other way around.
- The generic modules are re-exported from `pearl-ui`, so product code and
  stories kept their module paths.

Cost: two repositories and a cross-repository dependency have to be released in
step, and the split moved files and ownership out of the agent repository.
