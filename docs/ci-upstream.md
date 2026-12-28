# What `ci/` asks its upstream for

`ci/` is a `git subtree` of ci-rust: a pull replaces it wholesale, and
`config/targets.mk` and `scripts/` are where a project's own wiring lives. Two
things this repository had to work around are therefore *defects in the suite*,
not project policy, and `scripts/perf-budgets.py` exists only because the first
one is still there. This page holds those entries so the next pull has the
evidence at hand instead of a re-derivation.

Each entry states the symptom, the one command that reproduces it, and the
shape the ask takes.

## 1. `ci/run-perf.sh` asks for a budget with the flags first

`ci/run-perf.sh` reads a budget as

    ci-tools config get --root <root> --suite <suite> perf.<name>

and `ci/tools/src/main.rs` lifts `--root` (and `--suite`) out of the argument
list with `flag()` before it dispatches on the subcommand, so `config::cli`
receives the key `--root`. The lookup fails with `unknown config key: --root`,
`budget()` turns that into `None`, and the loop `continue`s past the row. Every
budget in `[perf]` is reported and never gated, and the exit code is 0.

Reproduce, in a checkout that has `[perf]` budgets:

    $ ci/tools/target/debug/ci-tools config get perf.lane_frame_time_l8 --root . --suite ci
    max=94197 min=                                   # rc=0
    $ ci/tools/target/debug/ci-tools config get --root . --suite ci perf.lane_frame_time_l8
    ci-tools: unknown config key: --root             # rc=2

**Ask.** Either pass the key first in `run-perf.sh` (the order the tool parses
today, which shows the pair working in the first of those two invocations), or
have `main.rs` strip flags only after a known subcommand is seen. The second
is the better fix: an argument order is not part of a CLI's contract unless the
tool says so, and a consumer cannot see the difference between "skip" and
"broken".

## 2. `budget()` cannot tell "no budget" from "could not read a budget"

In the gate loop of `ci/run-perf.sh`,

    b = budget(name)
    if not b:
        continue

`budget()` returns `None` on *any* non-zero exit, and the loop treats `None` as
"this bench has no budget". A broken lookup path, a missing `ci-tools` binary
at the expected path, and a malformed `[perf]` table are all indistinguishable
from an unconfigured bench — the gate passes with nothing checked. This is the
half that turns the first entry from a loud `unknown config key` into a silent
green run.

**Ask.** `ci-tools config get` already separates the two cases: no such budget
exits non-zero with `unknown perf budget: <name>` on stderr, anything else with
a different message. Have `budget()` return a sentinel for the first and raise
(or exit non-zero) for the second, and have the gate loop `continue` only on
the sentinel.

`scripts/perf-budgets.py` is this repository's stand-in until the two land: it
asks in the order the tool parses and treats an unreadable budget as a failure
rather than a skip.

## 3. A `skip` list in `config/ci.toml` replaces the suite's list

`config/ci.toml` is deep-merged over `ci/config.toml` (README: "deep-merged over
`ci/config.toml`"), and `ci/tools/src/config.rs` implements that as

    /// Recursively overlay `over` onto `base`; tables merge, everything else wins.

so a project that sets `[size] skip` to filter `//` comments loses the suite's
own two block-comment patterns, `^/\*` and `^\*`, and `make size` counts every
line of a `/* ... */` header as significant. The project has to repeat the
suite's patterns to keep them, which is a rule it cannot see from its own file.

Evidence: adding the two patterns back to `config/ci.toml` moved `make size`
from 61,448 to 61,390 significant lines, exactly the 58 lines under `crates/`
that match them.

There is a second half: `ci/templates/ci.toml` shows the default as
`skip = ["^//", "^use ", "^#\\["]`, while `ci/config.toml` actually carries
`skip = ["^//", "^/\\*", "^\\*", "^use ", "^#\\["]`. A project that copies the
template's line to configure `skip` silently drops two patterns the suite
counts on.

**Ask.** Either merge arrays for `skip` (and say so in a comment), or state in
`ci/templates/ci.toml` beside the `skip` line that the list replaces the
default and must repeat it — and print the effective list from a `ci-tools
config env` so a project can read what it actually got.

## Related asks, smaller

- `run-perf.sh` reads `mean.point_estimate`, which is a criterion mean. A
  `harness = false` bench may write something else there — this repository
  writes the **p99** — so the unit a budget caps is not stated anywhere the
  suite owns. A `metric = "mean" | "p99"` key in `[perf.<name>]`, or a comment
  saying the field is read verbatim, would fix it.
- A lint-time run has no reason to start a bench; `run-perf.sh` offers only
  "measure then read". An `--estimates-only` mode would let `make lint` read
  the last `target/criterion` run without the suite growing a project check.
- `make size` and `make coverage` are reports with no budget mechanism; a
  project that wants a ceiling has to write its own check, as this one did.
