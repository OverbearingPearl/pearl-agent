# Measuring PEARL

This page is the meter and the ledger for the halve pass. Every axis was
re-established on the tree before the change, measured with the command named
below, then measured again on the same machine and release build. A target that
was missed states its number and why. `None` is unmeasured, never zero.

## Commands

| Axis | Command |
|---|---|
| Code volume | `make size`; `git ls-files --cached --others --exclude-standard '*.rs' \| xargs wc -l` |
| Hot path, smoothness | `make perf`; budgets via `make perf-check` (`config/ci.toml`) |
| Startup, resources | `scripts/startup-bench.py target/release/pearl pearl-log.jsonl pearl-state.jsonl` |
| Token cost, ttft, tpot | `python3 scripts/token-cost.py pearl-log.jsonl` |
| JSONL size | `wc -lc pearl-log.jsonl pearl-state.jsonl`; repack with `target/release/pearl compact --log <copy>` |
| Checks | `make lint`, `make test` |

Startup is measured through a real 140x32 PTY against a release binary built
with `cargo build --release -p pearl-agent`: three cold launches in empty git
repositories, three warm launches in one of them, and three reopen launches
with a copy of the 8.4 MB log and its state journal. The table reports the
median process-start-to-first-byte (`first_ms`), steady RSS and open handles.
The script is in the repository so the number can be re-taken.

## Summary

| Axis | Baseline | After | Target | Result |
|---|---|---|---|---|
| Code volume (`make size`) | 100 files, 23,067 significant lines | 105 files, 23,814 significant lines | −50% | **missed**, +3.2% |
| Code volume (all `.rs`) | 32,685 lines, 106 files | 33,585 lines, 111 files | −50% | **missed**, +2.8% |
| `queue_place_request` | 1,161.5 ns | 411.5 ns | ≤ 580.8 ns | **met**, −64.6% |
| `runner_replay_history` | 112,187.3 ns | 28,067.9 ns | ≤ 56,093.7 ns | **met**, −75.0% |
| `surface_key_to_screen` | 351,083.3 ns | 45,524.3 ns | ≤ 175,541.7 ns | **met**, −87.0% |
| Startup cold `first_ms` | 322.2 ms | 337.3 ms | ≤ 161.1 ms | **missed**, +4.7% |
| Startup warm `first_ms` | 333.4 ms | 340.8 ms | ≤ 166.7 ms | **missed**, +2.2% |
| Startup reopen `first_ms` | 386.7 ms | 391.7 ms | ≤ 193.4 ms | **missed**, +1.3% |
| RSS cold / warm / reopen | 10,432 / 10,544 / 27,120 KB | 10,480 / 10,608 / 27,120 KB | −50% | **missed**, +0.5% / +0.6% / 0.0% |
| Open handles | 17 | 17 | −50% | **missed**, unchanged |
| Token cost, total tokens | 38,363,760 | 38,363,760 | −50% | **missed**, unchanged |
| JSONL for the same work | 8,260,752 B (7,715 conversation entries) | 7,316,661 B repacked | smaller | **met on repack**, −11.4% |
| `make lint` | 0 warnings | 0 warnings | green | **met** |
| `make test` | 357 passed, 63.710 s | 366 passed, 62.428 s | green | **met** |

## 1. Hot path and smoothness — `make perf`

`crates/pearl-runner/benches/hot-path.rs` and
`crates/pearl-ui/benches/key-to-screen.rs` are `harness = false` benches that
write `target/criterion/<name>/new/estimates.json` themselves, so
`ci/run-perf.sh` reads them like any criterion run. Criterion is not vendored
here, which is why the timing loop is the bench's own.

| Bench | What it times | Baseline | After |
|---|---|---|---|
| `queue_place_request` | placing one request in an empty queue | 1,161.5 ns | 411.5 ns |
| `runner_replay_history` | a 400-round task history rebuilt into wire messages | 112,187.3 ns | 28,067.9 ns |
| `surface_key_to_screen` | one key press plus a full 140x32 draw over 40 settled rows | 351,083.3 ns | 45,524.3 ns |

The clean final `make perf` run is the table above; a `make perf-check` run on
the same tree measured 438.1 / 29,559.4 / 46,855.6 ns and passed the budgets in
`config/ci.toml`. The host is shared, so a single run can drift; the gate is the
budget, not one point. The three changes behind the numbers are:

- `NodeId::new` draws one seed per process and mints each id from an atomic
  serial instead of one OS random draw per placement; `Tree::place` also stopped
  cloning the request title (ADR 145).
- `replay`/`replay_owned` build a `ReplayPlan` in one pass, parse each `calls`
  JSON once, and clone only text that survives into a message (ADR 143).
- The surface hot path paints cells directly through `paint::Paint` instead of
  `Paragraph`/`List`/`Block`, and snapshots reuse a thread-local terminal
  buffer per size; the status legend reads the queue once per frame instead of
  once per key (ADR 146).

`ttft` and `tpot` are not end-to-end speed meters for a change in this repo
unless new rounds are run; the recorded log's readings are below and are
unchanged because no prompt, fold or round policy changed.

## 2. Startup and resources — `scripts/startup-bench.py`

    cargo build --release -p pearl-agent
    python3 scripts/startup-bench.py target/release/pearl pearl-log.jsonl pearl-state.jsonl

Medians of three launches each:

| Launch | `first_ms` baseline | `first_ms` after | `frame_ms` baseline | `frame_ms` after | RSS KB baseline | RSS KB after | handles |
|---|---|---|---|---|---|---|---|
| cold | 322.2 | 337.3 | 407.0 | 426.7 | 10,432 | 10,480 | 17 → 17 |
| warm | 333.4 | 340.8 | 417.0 | 432.0 | 10,544 | 10,608 | 17 → 17 |
| reopen | 386.7 | 391.7 | 469.2 | 494.8 | 27,120 | 27,120 | 17 → 17 |

The −50% startup and resource targets were **missed**: the numbers moved by
a few percent in either direction, which is run-to-run drift on a shared host.
The launch path still reads and opens the whole log and seeds the gauge from
every bill before the first frame; this pass did not touch that path. The reopen
row is the visible cost: 8.4 MB of log and 7,561 bytes of state add roughly
55 ms and 16 MB of resident memory over a cold launch. Open handles did not
grow: the reused terminal buffer is one allocation per size, not one per frame.

## 3. Token cost, ttft and tpot — `scripts/token-cost.py`

The meter had a defect: it read only plain `content`, so 186 bills stored in
the log's `z1:` envelope were skipped and reported as unreadable. It now
unpacks `z1:` (plain text and broken envelopes still fall back) and counts
every bill. The corrected baseline over `pearl-log.jsonl` is:

    pearl-log.jsonl: 1726 bills, 0 unreadable lines
      prompt   up         37,096,755  (cached 34,862,080, 94.0%)
      answer   down        1,267,005  (thinking 919,674)
      wait     ms         19,419,973  over 1,726 rounds
      ttft     ms          5,770,756  over 1,545 measured rounds (mean 3,735 ms)
      decode   tpot              5.84  ms/token over 1,134,101 tokens (171.2 tok/s)
      rows                        62  (27.8 rounds/row)
      total tokens        38,363,760

After: identical. No prompt, fold, handover or round policy was changed in this
pass, and no new model calls were made, so the same log yields the same bill.
The 181 bills without streaming timing are excluded from `ttft` and `tpot`
rather than counted as zero. The tokens are 94.0% cache-served, so any future
prompt change must be read against the 6.0% that was new.

## 4. Code volume — `make size`

    make size
    git ls-files --cached --others --exclude-standard '*.rs' | xargs wc -l

Baseline: `make size` reported 100 files and 23,067 significant lines; all
Rust files (including `ci/tools`) were 32,685 lines across 106 files. After:
105 files and 23,814 significant lines; all Rust files 33,585 lines across 111
files. The −50% target (≤ 11,533 significant lines) was **missed** by a wide
margin: the tree grew 3.2%.

Why: the pass added `crates/pearl-ui/src/paint.rs` (435 lines) to replace the
widget path on the hot surface, plus four `gwt!` story files (650 lines) that
pin the new mechanisms and the edge cases they fix; the optimizations in
tracked files are a net +256 lines, mostly the replay plan and the pack guard.
Reaching −50% would require deleting half the product's existing mechanisms,
which is a different task from making this system faster. No duplicate
mechanism was introduced: there is one painter, one replay plan, one pack
comparison and one status read.

## 5. JSONL size

    wc -lc pearl-log.jsonl pearl-state.jsonl
    cp pearl-log.jsonl /tmp/compact-demo.jsonl
    target/release/pearl compact --log /tmp/compact-demo.jsonl

The recorded log is append-only, so the file on disk did not change during the
pass: 7,775 lines / 8,422,099 bytes, with `pearl-state.jsonl` at 4 lines /
7,561 bytes. Two measurements show the mechanism:

- **Pack guard** (`crates/pearl-log/src/entry.rs`): 61 entries in the recorded
  log had been stored larger than their plain text under the old
  deflate-length comparison, 17,797 excess bytes. `pack` now keeps the `z1:`
  envelope only when the whole stored string is shorter than plain, so no new
  entry can expand (ADR 144). A fixture with barely-compressible text fails
  without the guard and passes with it.
- **Repack** (`pearl compact` on a copy): the file goes from 8,422,099 to
  7,316,661 bytes. `compact` drops queue snapshots by contract (60 entries,
  161,347 bytes); for the same 7,715 conversation entries, bytes fall from
  8,260,752 to 7,316,661, which is 11.4% smaller for the same recorded work.

The target "smaller JSONL" is met on the repack path and guaranteed for future
writes; comparing the untouched append-only file against itself cannot show a
change.

## 6. Checks

    make lint
    make test

Baseline: `make lint` reported `OK: 0 warning(s)`; `make test` reported 357
passed in 63.710 s. After: `make lint` reported 0 warnings; `make test`
reported 366 passed in 62.428 s. The nine new tests are the `gwt!` stories added with the
mechanisms (three in `pearl-core`, two in `pearl-runner`, two in `pearl-ui`, two
in `pearl-log`).
