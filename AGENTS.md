# Project Instructions

## Dependencies

- `pearl-provider` (its protocol crates and `pearl-protocols`), the
  `pearl-money` workspace (`pearl-price`, `pearl-balance`, `pearl-money`),
  `pearl-clipboard`, `pearl-gwt`, `pearl-text`, `pearl-emacs` and `pearl-vim`
  are external repositories. Change one there first, then update this
  workspace's dependency revision and `Cargo.lock`.
- Business crates depend only on `pearl-provider`; executables select a
  protocol through `pearl-protocols`.
- `config/ci.toml` declares the layers of this repository's crates only.

## Tests

- Stories use `gwt!` from `pearl-gwt`, in `crates/<unit>/tests/`.
- `rstest` is for fixtures and `#[case]` tables.
- `crates/pearl-runner/tests/` drives the queue as a program;
  `crates/pearl/tests/` drives the product (a key pressed, a screen rendered, a
  line read back).
- Story requirements and conventions are in `docs/testing.md`.
- While iterating, run the narrowed suite (`cargo nextest run -p <crate>` or a
  single test name). Run the full `make test` once per line before handing it
  back, not after every edit; a suite that was green is reused until another
  `.rs` file changes.
- A change that only bumps a dependency revision or `Cargo.lock` is verified
  with `cargo check --locked`; a docs-only change needs no test run.

## Layers and publishing

- `config/ci.toml` `[layers]` maps every crate to a layer.
- The `layer-order` check fails a `use` against the arrows; a new crate needs a
  row in the same commit.
- Publish in `layers.order`, bottom first.

## READMEs

- `README.md` and `README.zh-CN.md` stay in sync, same commit, section for section.
- Each opens with a centred language switch, the current language in bold and the
  other linked: `<b>English</b> · <a href="README.zh-CN.md">简体中文</a>`.
- `docs/` and this file are English only.

## Versions

- A breaking change bumps the minor for the whole workspace, not one crate
  (Cargo strips `path` dependencies when packaging).
- Remove unused `pub` items before a minor bump, in the same commit.

## System prompts

- Every system prompt, prompt template and tool description the model sees
  lives in `crates/pearl-runner/src/prompts.rs`; do not inline prompt text in
  logic modules.
- A change to any prompt byte must update the golden files under
  `crates/pearl-runner/tests/golden/` and be recorded by an ADR (new or
  amending [213](docs/decisions/0213-remove-flow-modes-and-port-freehand-and-mini-swe-agent-verbatim.md)
  or [214](docs/decisions/0214-make-context-compression-fixed-and-model-derived-and-split-line-and-submodule-modules.md)),
  stating why the prompt moved away from its FreeHand / mini-swe-agent source.
- Prompt changes that could alter model behaviour should be confirmed with the
  user before being accepted, rather than merged on a passing test alone.

## ADRs

- Location: `docs/decisions/NNNN-kebab-title.md`; numbering lock
  `.adr-sequence.lock`; `decisions.md` is generated.
- Create with `scripts/adr new "Title"`.
- Format: `# N. Title`, `Date: YYYY-MM-DD`, `## Status`, `## Context`,
  `## Options considered`, `## Decision`, `## Consequences` ending with `Cost:`.
- Status: Proposed / Accepted / Deprecated / Superseded by / Amended by.
- Read an existing ADR covering an area before changing it.

## Debugging the UI

- `pearl render --log <log> --width 100 --height 30 [--part all|screen|report|list]`
  prints a restored log's screen without a terminal or the log lease; run it
  against a running PEARL's log to see a change.
- `pearl_ui::snapshot(app, width, height)` and `snapshot_text` render the same
  reading in memory; `pearl_ui::SurfaceFeed` is what the `surface` host tool
  reads after each drawn frame.

## Commands

- `make lint` (must be green)
- `make test`
- `cargo publish --dry-run` before publishing
