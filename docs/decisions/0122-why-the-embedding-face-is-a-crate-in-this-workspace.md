# 122. Why the embedding face is a crate in this workspace

Date: 2026-12-18

## Status

Accepted

## Context

`pearl-jira` is the first scenario host to embed PEARL instead of opening the
queue surface. It needs one run: open a log, write the runtime statement plus
its own skill, place one task, run it, and read a structured result. Before
this record it assembled that from five published crates and copied the glue
that lived in the `pearl` binary crate. The binary crate's library also pulls
the TUI, clipboard and balance stack, so it is not the face a headless host
should depend on, and every new host would copy the same glue again.

`pearl-runner` and `pearl-core` stay the engine; the gap is a small boundary
between the engine and a host: ground, restore, queue snapshot, spoken answer
and structured outcome, with an external key so an event redelivered by the
host is one row.

## Options considered

- **Keep assembling from the low-level crates in every host.** No new crate,
  but the glue drifts per host and every internal signature change breaks each
  of them separately.
- **Put the face in a new `pearl-lib` repository.** A second release stream for
  a crate that must move in lockstep with `pearl-runner` and `pearl-core`, and
  no independent product to justify its own repository.
- **Make the `pearl` binary package the library.** It drags the TUI and the
  surface's dependencies into a headless host, and the binary's helpers are
  shaped around the CLI's resume/fresh flags.
- **A thin `pearl-host` crate in this workspace.** Chosen. Same repository,
  same version and publish order as the engine; depends on the engine crates
  and not on the TUI; the `pearl` binary delegates its shared glue to it.

## Decision

Add `crates/pearl-host` in this workspace, published with the rest of the
family at the same version. It exposes `ground` / `ground_with`,
`restore_queue`, `keep`, `spoken`, `place_once`, and the one-run face:
`RunRequest` (root, log, model, launch mark, extra system instructions,
task, optional external key, policy, network) and
`run_once(provider, request) -> RunOutcome`. `RunOutcome` carries the task id,
state, answer, error, token counts, rounds, wait and changed paths.

`pearl-core` gains an optional external `key` on `Request` and `Node`, kept in
the snapshot, plus `find_by_key` and `place_once`. The `pearl` binary delegates
`ground`, `restore_queue`, `keep` and `spoken` to `pearl-host`; its TUI and
CLI logic stay where they are. Scenario hosts depend on `pearl-host` for the
run and still pick their own wire through `pearl-protocols`.

No TUI, approval UI, workflow engine or Jira concept enters the crate, and no
host bundles the `pearl` binary.

## Consequences

A scenario host writes its own evidence bundle, calls one `run_once`, and
reads structured fields instead of scraping prose. The shared glue has one
copy, and a change to the log or queue contract lands in one crate.

The family gains one more crate to version and publish. A host that needs
behaviour outside `RunRequest` still reaches for the underlying crates until
the face grows, and that growth is the thing to keep small: the face is a
boundary, not a framework.

Cost: another crate in the workspace and its release in dependencies' order;
the `pearl` binary keeps a thin wrapper layer while callers migrate, and
`pearl-host`'s public surface is now a compatibility promise for every host
that embeds it.
