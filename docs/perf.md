# Measuring PEARL

Three meters, each answering one question, and the baseline this repository
had on 2026-12-22 before any work to halve the numbers below. Run all three
from the workspace root.

## 1. Hot path — `make perf`

`crates/pearl-runner/benches/hot-path.rs` and
`crates/pearl-ui/benches/key-to-screen.rs` are `harness = false` benches that
write `target/criterion/<name>/new/estimates.json` themselves, so
`ci/run-perf.sh` reads them like any criterion run. Criterion is not vendored
here, which is why the timing loop is the bench's own.

| Bench | What it times |
|---|---|
| `runner_replay_history` | a 400-round task history rebuilt into wire messages |
| `queue_place_request` | placing one request in an empty queue |
| `surface_key_to_screen` | one key press plus a full 140x32 draw over 40 settled rows |

Baseline (release, this machine):

    queue_place_request       1 398 ns
    runner_replay_history    91 241 ns
    surface_key_to_screen   268 746 ns

Budget via `[perf.<bench>] max = <ns>` in `config/ci.toml`, enforced by
`make perf-check`.

## 2. Token cost — `scripts/token-cost.py`

Sums every `bill` entry of a log: prompt tokens up, the cached share of them,
completion tokens down, the thinking share, and the wall time waited.

    python3 scripts/token-cost.py pearl-log.jsonl

Baseline over `pearl-log.jsonl` (6 136 lines, 1 363 bills, 16 unreadable):

    prompt   up         28 276 997  (cached 26 544 128, 93.9%)
    answer   down          998 080  (thinking 726 718)
    wait     ms         15 780 237  over 1 363 rounds
    total tokens        29 275 077

93.9% of the prompt is cache, so a change in the prompt is read against the
6.1% that was new, not the whole sum.

## 3. Log size

    git ls-files '*.rs' | xargs wc -l    # owned lines
    ls -l pearl-log.jsonl                # bytes on disk

Baseline: 32 093 Rust lines across 103 files; `pearl-log.jsonl` 6 715 640
bytes over 5 980 entries.
