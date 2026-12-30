# 216. Add a hidden developer help that lists hidden launch items

Date: 2026-12-30

## Status

Accepted

## Context

Several launch items are hidden from `pearl --help`: the `queue`, `render` and
`usage` subcommands, and the developer-gated `--no-sandbox` switch (ADR 203).
Hidden keeps them out of the product surface, but a developer working on PEARL
had no single place to discover what the binary accepts: the source and the
ADRs were the only map. That is a poor answer to "what can I launch with?" and
invites guessing flags from memory or shell history.

## Options considered

- **Leave them documented only in the source and ADRs.** Rejected: a developer
  reading the binary's help is the natural first move, and an empty answer there
  teaches nothing.
- **List hidden items in the public help.** Rejected: the public help is the
  product surface, and the reason these items are hidden stays true.
- **A normal visible subcommand `pearl dev-help`.** Rejected: it would advertise
  itself to users and become part of the product surface it is meant to sit
  behind.
- **A hidden `--dev-help` flag rendered by clap with every `hide = true` item
  made visible.** Chosen: one extra spelling beside `--help`, the same command
  surface, and no second hand-maintained list to drift.

## Decision

`pearl --dev-help` is a hidden top-level flag, itself marked `hide = true`. It
returns `Plan::DevHelp`; `main` prints `pearl_agent::dev_help()`, which builds
clap's command for `Cli`, clears `hide` on every argument and subcommand, adds
a one-line developer-help preamble, and renders the help. Public `--help`
stays unchanged and keeps hidden items out.

The developer help lists all commands and flags, including `queue`, `render`,
`usage`, `--no-sandbox` and `--dev-help` itself. `--no-sandbox` is still gated
by `no_sandbox_allowed` (debug build or `PEARL_DEV=1`); being listed is not a
grant.

## Consequences

A developer can read every launch item from the binary without opening the
source, and the list cannot drift because clap renders it from the same
definitions the parser uses. Tests assert that hidden items stay out of public
help and appear in developer help.

The flag is discoverable from the source or binary strings, like the items it
lists; that is accepted because it only prints help and grants nothing.

Cost: one hidden flag and one `Plan` variant, and the developer help inherits
clap's rendering, including `--no-sandbox`'s long public-flag description.
