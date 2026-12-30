# Targets and check wiring this project adds to the shared suite.
#
# The Makefile ends with `-include config/targets.mk' and `ci/' is a subtree a
# pull replaces wholesale, so anything of ours that has to run with `make lint'
# is attached here instead.

# The [perf] budgets are enforced by `ci/run-perf.sh` now (ci-rust 76fd948:
# the tool reads its key in any argument order and an unreadable budget fails
# the gate). `make perf-check` runs it nightly; `make perf` prints the table.
# The local `perf-budgets` target and scripts/perf-budgets.py were retired
# with that pull.
