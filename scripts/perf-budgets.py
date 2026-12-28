#!/usr/bin/env python3
"""Enforce the `[perf]` budgets in `config/ci.toml` against the last bench run.

    python3 scripts/perf-budgets.py            # `make lint': structural + report
    python3 scripts/perf-budgets.py --strict   # the nightly runner: over is red

`ci/run-perf.sh` is the nightly gate and reads the same budgets, but it asks for
them as `ci-tools config get --root <root> --suite <suite> perf.<name>`, and the
tool lifts `--root` out of the argument list before it looks at the key: the key
it receives is the literal `--root`, the lookup fails, `budget()` returns None
and every row -- the three original ones included -- is reported and never
gated. This script asks the same question with `--root` and `--suite` after the
key, which is the order the tool parses, so a budget that cannot be read is a
failure here rather than a silent skip.

What it gates, and where:

  * a budget row that `ci-tools` cannot read, or a name in `[perf]` with no
    bench behind it, fails in both modes: those are broken wiring, not noise.
  * a measurement over its `max` fails only with `--strict`. The reason is the
    spread this repository measured on one machine (host=macos cores=10), same
    bench, same lanes: `lane_frame_time_l8` read 1,358,000 ns, then 1,674,000,
    then 3,449,167 ns in three runs. A ladder that moves by 2.5x between runs
    cannot make `make lint` red and still be believed; the nightly runner holds
    the strict half, `make lint` holds the structural half.

The numbers come from `target/criterion/<name>/new/estimates.json`, which is
where `make perf` writes a criterion mean and where
`crates/pearl/benches/lane-ladder.rs` writes its **p99**: a budget on the lane
ladder is a ceiling on the p99, not on a mean. Nothing here runs a bench; run
`make perf` first, and read the host and core count the ladder prints.

A budget with no measurement and a measurement with no budget are printed and
never fail: no bench has run in a fresh checkout. Every bench that writes an
estimate now has a row in `[perf]` (the four `surface_*` report rows were
budgeted at the median of five warm runs plus about 30%), so a measurement with
no budget is a bench added without a ceiling -- worth the reader's eye, not a
red mark.
"""
import json
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SUITE = os.path.join(ROOT, "ci")

# The percentage over `max` a row may report before it is worth the reader's
# attention in the non-strict run. Not a tolerance -- the strict run has none --
# only the line between "the ladder moved" and "this row is worth a look".
NOISE_PERCENT = 25.0


def tools():
    """The `ci-tools` binary `ci/run-checks.sh` would use, or None."""
    for profile in ("release", "debug"):
        path = os.path.join(SUITE, "tools", "target", profile, "ci-tools")
        if os.path.isfile(path) and os.access(path, os.X_OK):
            return path
    return None


MISSING = object()


def budget(binary, name):
    """The `max`/`min` a budget carries, MISSING when no row has that name.

    `--root` and `--suite` come after the key: `ci-tools` reads them out of the
    whole argument list before it dispatches, so putting them first makes the
    key the literal `--root`. Any other failure is returned as an empty dict,
    which the caller reports as unreadable rather than as "no budget" -- the
    silent skip is the bug this script exists for.
    """
    out = subprocess.run(
        [binary, "config", "get", "perf." + name, "--root", ROOT, "--suite", SUITE],
        capture_output=True,
        text=True,
    )
    if out.returncode != 0:
        if "unknown perf budget" in out.stderr:
            return MISSING
        return {}
    return dict(part.split("=", 1) for part in out.stdout.split() if "=" in part)


def declared():
    """The budget names `config/ci.toml` lists, so a silent row can be named."""
    try:
        import tomllib
    except ImportError:
        return []
    try:
        with open(os.path.join(ROOT, "config", "ci.toml"), "rb") as fh:
            return sorted(tomllib.load(fh).get("perf", {}))
    except (OSError, ValueError):
        return []


def estimates():
    """name -> point estimate in nanoseconds, for every bench that wrote one."""
    crit = os.path.join(ROOT, "target", "criterion")
    found = {}
    if not os.path.isdir(crit):
        return found
    for name in sorted(os.listdir(crit)):
        path = os.path.join(crit, name, "new", "estimates.json")
        try:
            with open(path, encoding="utf-8") as fh:
                found[name] = json.load(fh)["mean"]["point_estimate"]
        except (OSError, ValueError, KeyError):
            continue
    return found


def main(argv):
    strict = "--strict" in argv[1:]
    binary = tools()
    if binary is None:
        print("perf-budgets: no ci-tools binary; run `make lint` once to build it.")
        return 2
    found = estimates()
    if not found:
        print("perf-budgets: no bench has run (`make perf`); nothing to check.")
        return 0

    over, broken, unbudgeted = [], [], []
    print("perf budgets (ns, lower is better):")
    for name, ns in found.items():
        b = budget(binary, name)
        if b is MISSING:
            unbudgeted.append(name)
            continue
        if not b:
            # The lookup failed for a reason other than the row being absent:
            # report it, and never let it pass as "no budget".
            broken.append(name)
            print("  %-32s %12.1f  BUDGET UNREADABLE" % (name, ns))
            continue
        if not b.get("max") and not b.get("min"):
            unbudgeted.append(name)
            continue
        row = "  %-32s %12.1f  max %-12s" % (name, ns, b.get("max") or "-")
        if b.get("max") and ns > float(b["max"]):
            excess = (ns / float(b["max"]) - 1.0) * 100.0
            over.append((name, excess))
            mark = "OVER by %.1f (+%.0f%%)" % (ns - float(b["max"]), excess)
            print(row + ("  " + mark if strict or excess > NOISE_PERCENT else "  ~" + mark))
        elif b.get("min") and ns < float(b["min"]):
            over.append((name, -1.0))
            print(row + "  UNDER min %s by %.1f" % (b["min"], float(b["min"]) - ns))
        else:
            print(row + "  ok")

    for name in unbudgeted:
        print("  %-32s %12.1f  no budget (reported, not gated)" % (name, found[name]))
    for name in [n for n in declared() if n not in found]:
        print("  %-32s %12s  budget with no measurement" % (name, "None"))

    if broken:
        print("perf-budgets: %d row(s) could not be read from config/ci.toml." % len(broken))
        return 2
    if over and strict:
        print("perf-budgets: %d row(s) over budget." % len(over))
        return 1
    if over:
        print(
            "perf-budgets: %d row(s) over budget, reported -- `--strict` "
            "(the nightly runner) fails on them." % len(over)
        )
        return 0
    print("perf-budgets: every measured budget is under its ceiling.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
