# Targets and check wiring this project adds to the shared suite.
#
# The Makefile ends with `-include config/targets.mk' and `ci/' is a subtree a
# pull replaces wholesale, so anything of ours that has to run with `make lint'
# is attached here instead: `lint: perf-budgets' below is what makes
# `make lint' run perf-budgets before it runs the suite's own checks.

.PHONY: perf-budgets help-extra

HELP_EXTRA = help-extra

# The [perf] budgets of config/ci.toml, checked here and not in ci/run-perf.sh:
# that script asks `ci-tools config get --root ... perf.<name>', the tool takes
# `--root' for itself before it reads the key, and every budget is therefore
# reported and skipped. Nightly is also the only place `make perf-check' runs,
# while a ceiling nothing enforces is a number in a comment. The script reads
# the estimates `make perf' last wrote and fails on a row that is over.
# Two of those three are defects in the suite, not policy here: docs/ci-upstream.md
# carries them as entries 1 and 2, and entry 3 is why `[size] skip' repeats the
# suite's block-comment patterns. Delete this target when 1 and 2 land upstream.
lint: perf-budgets

perf-budgets:
	@bash -euc 'source ci/lib/util.sh; ci_tools_bin "$$PWD/ci" >/dev/null; exec python3 scripts/perf-budgets.py'

help-extra:
	@echo "make perf-budgets      enforce the [perf] budgets on the last bench run (also in lint)"
