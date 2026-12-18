# Project Instructions

## Dependencies

- `pearl-provider` (with its `pearl-openai-chat-completions`,
  `pearl-openai-responses`, `pearl-anthropic-messages`,
  `pearl-gemini-generate-content`, and `pearl-protocols` crates), the
  `pearl-money` workspace (`pearl-price`, `pearl-balance`, `pearl-money`),
  `pearl-clipboard`, `pearl-gwt`, `pearl-text`, `pearl-emacs`, and
  `pearl-vim` are external repositories. Change one there first, then update this workspace's
  dependency revision and `Cargo.lock`.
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

## ADRs

- Location: `docs/decisions/NNNN-kebab-title.md`; numbering lock
  `.adr-sequence.lock`; `decisions.md` is generated.
- Create with `scripts/adr new "Title"`.
- Format: `# N. Title`, `Date: YYYY-MM-DD`, `## Status`, `## Context`,
  `## Options considered`, `## Decision`, `## Consequences` ending with `Cost:`.
- Status: Proposed / Accepted / Deprecated / Superseded by / Amended by.
- Read an existing ADR covering an area before changing it.

## Commands

- `make lint` (must be green)
- `make test`
- `cargo publish --dry-run` before publishing
