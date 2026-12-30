# What `ci/` asks its upstream for

`ci/` is a `git subtree` of ci-rust: a pull replaces it wholesale, and
`config/targets.mk` and `scripts/` are where a project's own wiring lives. This
page lists what this repository had to work around and what came of it, so the
next pull has the evidence at hand instead of a re-derivation.

## Landed in ci-rust 9e1d11a

The last two open items were asked upstream and came back:

- `[size]` takes `max-lines` and `max-large`, `[coverage]` takes
  `min-percent`, and the gated forms are `make size-check` and
  `make coverage-check` (they report unless a ceiling is set). The CI size and
  coverage actions call the `-check` forms.
- `scripts/adr` is now `ci/adr.sh`, shared by every project that pulls the
  suite; this repository's copy is deleted and its docs point at
  `ci/adr.sh`.

## Landed in ci-rust 76fd948

The three defects this repository carried local workarounds for were fixed
upstream and pulled in:

1. `ci-tools config get --root <root> --suite <suite> perf.<name>` read the
   key as `--root` — the global flags were lifted before the subcommand was
   dispatched. Fixed in `tools/src/main.rs` (global pairs are stripped from the
   subcommand's argument list, so flags may come first or last).
2. `budget()` treated any non-zero exit as "no budget", so a broken lookup
   was a silent green gate. Fixed in `run-perf.sh`: only `unknown perf budget:
   <name>` means no budget; anything else fails the gate.
3. `[size] skip` in `config/ci.toml` replaced the suite's list instead of
   extending it, and `templates/ci.toml` showed a shorter default than
   `config.toml` carries. Fixed in `tools/src/config.rs` (skip lists extend)
   and the template comment now says so.

Also landed and adopted here:

- `[perf.<name>] metric = "mean" | "p99"` (the lane ladder rows are `p99`),
  `--estimates-only`, `dbg!` banned by default, `policy` checking `[perf]`
  and `skip` shape, `env -u GIT_DIR -u GIT_WORK_TREE` in the Makefile template,
  `ci_tools_bin` in `run-coverage.sh`.

Consequences in this repository: `scripts/perf-budgets.py`, the `perf-budgets`
target in `config/targets.mk`, and the extra `perf budgets` step in
`.github/workflows/perf.yml` are gone (`make perf-check` is the gate), and
`config/ci.toml` no longer repeats the `dbg!` ban or the `[size] skip` list.

## Still open

Nothing outstanding from this repository. Both smaller items above landed in
ci-rust 9e1d11a.
