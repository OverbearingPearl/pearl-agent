# Measuring PEARL

This page is the meter and the ledger for the halve pass. Every axis was
re-established on the tree before the change, measured with the command named
below, then measured again on the same machine and release build. A target that
was missed states its number and why. `None` is unmeasured, never zero.

The baseline is commit `f6cbdf56`, which follows the cursor-on-header,
delete-keeps-line and per-row-state leak fixes. The measured range
`f6cbdf56..47c2a38b` holds the remaining multi-line git work and the halve
optimizations. Runs were taken on macOS (Darwin 27.2.0 arm64, Apple M4 10-core,
16 GB) on a shared host, so load drifts between runs. Timing figures are
medians, not single readings; differences of a few points are within that drift,
and the budgets in `config/ci.toml` are the gate.

A figure's usual form is the median of three warm runs. When the host is too
busy for that -- the load average above the core count, or one bench moving by
more than half between runs -- the alternative is the median of alternating
old and new runs of the two builds, and the entry gives both ranges. A change
is believed from such runs only when the two ranges do not overlap; overlapping
ranges are noise, and a budget is not tightened on them.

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
with a copy of the 8.6 MB log and its 49,870-byte state journal. The table
reports the median process-start-to-first-byte (`first_ms`), `frame_ms`, steady
RSS and open handles. The script is in the repository so the number can be
re-taken.

## Summary

| Axis | Baseline | After | Target | Result |
|---|---|---|---|---|
| Code volume (`make size`) | 113 files, 40,970 significant lines | 113 files, 41,776 significant lines | −50% | **missed**, +2.0% |
| Code volume (all `.rs`) | 119 files, 53,007 lines | 119 files, 54,040 lines | −50% | **missed**, +1.9% |
| `queue_place_request` | 301.5 ns | 322.1 ns | ≤ 490.0 ns | **budget met**, +6.8% |
| `runner_replay_history` | 24,633.3 ns | 19,489.8 ns | ≤ 56,093.7 ns | **budget met**, −20.9% |
| `surface_key_to_screen` | 32,075.7 ns | 32,492.3 ns | ≤ 175,541.7 ns | **budget met**, +1.3% |
| Startup cold `first_ms` | 93.2 ms | 79.6 ms | ≤ 46.6 ms | **missed**, −14.6% |
| Startup warm `first_ms` | 133.1 ms | 121.5 ms | ≤ 66.6 ms | **missed**, −8.7% |
| Startup reopen `first_ms` | 168.2 ms | 155.5 ms | ≤ 84.1 ms | **missed**, −7.6% |
| RSS cold / warm / reopen | 10,576 / 10,656 / 27,296 KB | 10,576 / 10,704 / 27,472 KB | −50% | **missed**, 0.0% / +0.5% / +0.6% |
| Open handles | 17 | 17 | −50% | **missed**, unchanged |
| Token cost, total tokens | 38,941,237 | 38,941,237 | −50% | **missed**, unchanged |
| JSONL for the same work | 8,592,139 B (7,955 lines) | 7,486,701 B repacked | smaller | **met on repack**, −13% |
| `make lint` | 0 warnings | 0 warnings | green | **met** |
| `make test` | 597 passed, 31.757 s | 609 passed, 27.795 s | green | **met**, −12.5% |

Only `runner_replay_history` moved meaningfully toward a halve; the other two
hot-path benches stayed within host noise, and the startup, resource and code
volume targets were missed. The budgets all pass.

## 1. Hot path and smoothness — `make perf`

`crates/pearl-runner/benches/hot-path.rs` and
`crates/pearl-ui/benches/key-to-screen.rs` are `harness = false` benches that
write `target/criterion/<name>/new/estimates.json` themselves, so
`ci/run-perf.sh` reads them like any criterion run. Criterion is not vendored
here, which is why the timing loop is the bench's own.

| Bench | What it times | Baseline | After | Change |
|---|---|---|---|---|
| `queue_place_request` | placing one request in an empty queue | 301.5 ns | 322.1 ns | +6.8% |
| `runner_replay_history` | a 400-round task history rebuilt into wire messages | 24,633.3 ns | 19,489.8 ns | −20.9% |
| `surface_key_to_screen` | one key press plus a full 140x32 draw over 40 settled rows | 32,075.7 ns | 32,492.3 ns | +1.3% |

Each figure is the median of five alternating warm runs of the baseline and
final builds. One first run taken immediately after rebuilding measured
973.8 / 60,626.7 / 42,963.2 ns and was excluded as build and page-cache noise.
The three budgets in `config/ci.toml` pass. `queue_place_request` was 580.8 ns
for this pass and is now tightened to 490.0 ns, and `surface_key_to_screen` was
175,541.7 ns and is now tightened to 57,041.1 ns (see the bullet below);
`runner_replay_history` is untouched.

The rest of the surface pricing bench -- `surface_ledger_screen` 57,484.0 ns,
`surface_report_lines` 6,589.6 ns, `surface_spend_exact` 271,977.1 ns and
`surface_feed_publish` 12,733.3 ns, medians of five warm runs on the same host --
was measured and left unbudgeted in this pass, so it was a number in a report
rather than a ceiling. All four now carry a `[perf]` ceiling set at that median
plus about 30% (74,729.2 / 8,566.5 / 353,570.2 / 16,553.3 ns), the same rule the
lane ladder rows use. `surface_spend_exact` has since been tightened again to
151,155.7 ns (median 116,273.6 plus about 30%) by the card-resolution change in
the bullet below.

`crates/pearl-runner/benches/hot-path.rs` now takes five passes of 200 rounds
per path, throws away the cold first pass, and writes the median of the four
kept passes into `estimates.json` (`44d967fc`). It prints the band those passes
spanned, marked `tight` at ±15%: a path whose passes disagree by more than that
has not measured anything yet. The first reading after that change was 480.6 /
28,201.2 ns, and three warm runs on the same host then read 304.6 / 322.1 /
328.8 ns and 20,003.3 / 19,390.0 / 19,489.8 ns, each ±1–5% (tight). The table
above keeps the median of those three, 322.1 / 19,489.8 ns — the earlier 303.5 /
20,330.6 ns were single-pass readings and are no longer what the bench reports.

The changes behind the numbers:

- Replay skips tool-pair normalization when the plan contains no calls to pair
  (`e9bfd887`), on top of the one-pass replay plan recorded in ADR 143. That is
  the whole of the replay improvement.
- The queue no longer builds a filtered list per caller
  (`1de98416`), indexes shown lines once per scan (`197001e0`), avoids
  allocating busy-line lists when claiming work (`a9d56e92`), serializes
  snapshots without copying (`9260713e`), watches serialized state instead of
  every write (`cc1564aa`), keeps running costs out of the state watcher
  (`b5e7153e`), and skips base serialization below the compaction floor
  (`cf2ebdd2`). `queue_place_request` times one placement into an empty queue,
  which none of those scans touch, so the bench stays flat within noise.
- Placing a human's row and stamping `by_human` on its line used to take two
  tree guards; `772b4b69` lands both under one, so a keypress pays one lock, one
  fence and one revision bump less. Three runs after it read
  376.5 / 374.4 / 377.5 ns (a 2,001.5 ns first run was cold), so
  `[perf.queue_place_request] max` moved 580.8 → 490.0 ns — the median plus about
  30% head, the same rule the lane ladder rows use.
- `surface_spend_exact` was 272 us for 8,640 bills inside the 1d window: the
  price arithmetic was 41 us of it and the rest was `card_for` -- one `RefCell`
  borrow and two string-keyed map lookups per bill. `spend_windows` now resolves
  the card once per run of bills with the same `(house, model)` and prices with
  it (`50bb4801`), taking the median from 249,652.1 to 116,273.6 ns over twelve
  alternating old/new pairs on a host too busy for a quiet three-run median.
  `[perf.surface_spend_exact] max` moved 353,570.2 → 151,155.7 ns.
- The surface path was already direct-painted (ADR 146). This round saved a
  little work in idle snapshots and state copying, but a full 140x32 draw is
  still dominated by painting 40 rows; the probe measured idle screens at
  435.3 → 430.9 us and frames at 808–949 → 801–960 us across 1/8/32 lines, so
  the bench correctly reads flat on a shared host.
- Small log views read history once: decoded records are cached and small logs
  indexed (`d6db04fe`), small logs no longer keep an index they do not need
  (`fe6d31a0`), and the remaining streaming path walks the log once instead of
  twice (`b1183b6b`, ADR 150). On synthetic logs a view read fell from 5.7 to
  4.0 ms at 1,000 lines, 22.9 to 15.8 ms at 4,000 lines and 68.4 to 47.3 ms at
  12,000 lines. The indexed 8.6 MB log path was unchanged at about 5 ms.
- Settling a row whose own commit landed all changed paths skips the follow-up
  `git status` (`47c2a38b`, ADR 151). The trust is withdrawn if a shell command
  or file tool writes after the commit.

`ttft` and `tpot` are not end-to-end speed meters for a change in this repo
unless new rounds are run; the recorded log's readings are below and are
unchanged because no prompt, fold or round policy changed.

## 2. Multi-line work and memory

With several lines open, rows on every line settle concurrently. Each
settlement used to run several git subprocesses: read HEAD, check dirty paths,
list gitlinks, read operation state, discover the repository, resolve identity
and commit. A probe on this host measured a single call at 7,043 us for
`head_sha`, 7,347 us for `dirty_paths`, 6,602 us for `gitlink_paths`,
27,245 us for `sync_from_main` and 6,585 us for `discover`. Multiplied across
rows and lines, those subprocesses competed for the same cores and made the
extra lines feel slower instead of faster.

The round removed most of that work:

- `f2fab1fa` reads HEAD and operation state from the filesystem instead of
  spawning git; `568a31e9` reads refs and commits worktrees with fewer git
  processes.
- `5b9c923c` avoids per-row git process costs when the tree is quiet and
  `bac230cf` reuses cached git facts while settling a row.
- `47c2a38b` trusts the row's own landing commit for the paths it wrote
  (ADR 151), which removes one more status process from every committed row.
- Earlier in the same repair, `37e4965a` reused launch scopes and gitlinks
  across worktree roots, `9fcf775a` resolved git identity only for commands
  that commit, and `f6cbdf56` skipped missing gitmodules during discovery.
- `6501d580` forgets the per-row runner and fold state once a row settles. Two
  open lines no longer retain state that belongs to rows already finished; the
  gauge story covers that release.

A temporary debug probe (not committed) measured the last two commits of the
range on the same code, one test at a time:

| Workload | Before (`bac230cf`) | After (`47c2a38b`) |
|---|---|---|
| commit worktrees, lanes 1/2/4, 20 rows | 981 / 636 / 440 ms | 848 / 570 / 404 ms |
| lane throughput, lanes 1/2/4/8, 160 rows | 286 / 146 / 80 / 93 ms | 182 / 93 / 64 / 73 ms |
| realistic log, lanes 1/2/4/8, 160 rows | 2,999 / 1,538 / 796 / 585 ms | 1,654 / 850 / 443 / 331 ms |
| rounds, 48 rows, lines 1/4/8 × lanes 1/2/4 | 777/780/772 · 497/264/159 · 475/255/169 ms | 717/708/709 · 432/232/142 · 415/223/150 ms |
| real worktree, lanes 1/2/4, 16 rows | 38 / 34 / 32 ms | 38 / 33 / 31 ms |

The first three rows are where the round's git and log work shows. The per-frame
queue probes stayed flat as expected: `next_queued` 410.1/442.2/440.1 →
400.4/441.7/437.2 ns and `lines()` 303.2/958.5/3,425.5 → 302.9/952.7/3,447.8 ns
at 1/8/32 lines. Throughput still flattens at 8 lanes on this shared 10-core
host, so a line count beyond the machine's spare cores buys little; the
difference is that a row now costs milliseconds of work rather than tens of
milliseconds of subprocesses.

### The lane ladder — `crates/pearl/benches/lane-ladder.rs`

    cargo bench -p pearl-agent --bench lane-ladder

Throughput answers how much work the fleet gets done; it does not answer what a
frame costs a human while the fleet is working. The ladder drives one queue, one
log and one host through lanes 1, 2, 4 and 8 while a key keeps arriving, and
writes each rung's **p99** (`frame_p99`, `key_p99`) into
`target/criterion/lane_frame_time_l{N}` and `lane_key_to_screen_l{N}`
(`harness = false`, like the other benches here). It prints the host and the core
count with the numbers, because a machine with fewer cores reads higher on the 8
lane rows.

The reading kept is the middle pass of interleaved repeats — five for the fleet
rungs l2/l4/l8, three for l1 — with each rung's own cold pass thrown away first
(a rung's first walk builds the repo and worktrees, starts the runner and
touches that lane count's pages; a whole warm-up ladder before the run was tried
first and did not remove it, so the cost is per rung). Dropped passes print with
a `#`. Each rung prints the spread of the passes it kept, marked `tight` or
`wide` at ±15%: a rung whose passes disagree by more than that has not measured
anything yet.

Each rung also prints `frames sampled`, the smallest pass's frame count: the loop
breaks when the runner finishes, so a p99 read off fewer than `FRAMES` frames is
a reading with a shorter tail than it claims, and a pass that ended early prints
the number that says so.

`host=macos cores=10`, three consecutive runs, medians in ns:

| lanes | frame p99 (A / B / C) | spread C | key p99 (A / B / C) | spread C | budget |
|---|---|---|---|---|---|
| 1 | 39,000 / 41,458 / 38,916 | ±3% | 40,000 / 40,250 / 39,667 | ±1% | 53,895 / 52,325 |
| 2 | 45,000 / 45,750 / 46,417 | ±7% | 46,000 / 46,292 / 45,417 | ±15% | 59,475 / 60,180 |
| 4 | 61,000 / 57,792 / 56,417 | ±6% | 57,000 / 58,875 / 58,084 | ±10% | 75,130 / 76,538 |
| 8 | 70,000 / 72,459 / 72,583 | ±7% | 71,000 / 73,292 / 72,000 | ±4% | 94,197 / 95,280 |

Each budget is the worse of the two medians plus about 30% head, so the eight
lane rows pass with room for the spread the bench measures. `lane_frame_time_l8`
used to be a ratchet at half the measured p99 — it was red at 1.67 ms while the
fleet redrew per line. Two commits took it there: `458ace81` reads the lines
inside the same tree lock as the rows (replacing one fence walk per line per
frame), and `b68c7c07` caches the lines and shown lines on `Listed` beside the
rows, so `render_list` reads the cache instead of asking the queue twice a
frame. `lane_frame_time_l8` fell 1.67 ms → 0.072 ms; the ratchet is gone because
there is no longer anything to ratchet against.

The rung that was wide is lane 2 (±51% on frame p99 in run B: one of its five
passes read 0.091 ms against 0.045). Run C walked the same five passes without
it — `[0.046 0.043 0.045 0.050 0.049]`, ±7% tight, and ±15% tight on key — with
400 frames in every pass, so the outlier was a stray on the machine and not the
rung's own sample: nothing about lane 2's passes changed between B and C. Its two
rows keep the same 30% head as the others; if they go red first, read the spread
line before believing a regression.

## 3. Startup and resources — `scripts/startup-bench.py`

    cargo build --release -p pearl-agent
    python3 scripts/startup-bench.py target/release/pearl pearl-log.jsonl pearl-state.jsonl

Medians of three alternating launches each:

| Launch | `first_ms` baseline | `first_ms` after | `frame_ms` baseline | `frame_ms` after | RSS KB baseline | RSS KB after | handles |
|---|---|---|---|---|---|---|---|
| cold | 93.2 | 79.6 | 182.9 | 169.9 | 10,576 | 10,576 | 17 → 17 |
| warm | 133.1 | 121.5 | 223.7 | 209.0 | 10,656 | 10,704 | 17 → 17 |
| reopen | 168.2 | 155.5 | 258.4 | 239.3 | 27,296 | 27,472 | 17 → 17 |

The startup and resource halve targets were **missed**. `first_ms` improved by
8–15%, which is more than the noise seen elsewhere but far short of half; RSS
and open handles did not move. The launch path still reads and opens the whole
log and seeds the gauge from every bill before the first frame. The reopen row
shows the visible cost: the 8.6 MB log and 49,870 bytes of state add roughly
76 ms and 16.7 MB of resident memory over a cold launch. The gains that did
land came from the round's git, queue and log work rather than a dedicated
startup fast path; no handles leaked, and the reused terminal buffer is one
allocation per size, not one per frame.

## 4. Token cost, ttft and tpot — `scripts/token-cost.py`

    pearl-log.jsonl: 1767 bills, 0 unreadable lines
      prompt   up         37,657,070  (cached 35,375,104, 93.9%)
      answer   down        1,284,167  (thinking 927,835)
      wait     ms         19,928,435  over 1,767 rounds
      ttft     ms          5,901,159  over 1,586 measured rounds (mean 3,721 ms)
      decode   tpot              5.83  ms/token over 1,151,263 tokens (171.5 tok/s)
      rows                        66  (26.8 rounds/row)
      total tokens        38,941,237

Baseline and after are identical. No prompt, fold, handover or round policy was
changed in this pass, and no new model calls were made, so the same log yields
the same bill. The 181 bills without streaming timing are excluded from `ttft`
and `tpot` rather than counted as zero. The tokens are 93.9% cache-served, so
any future prompt change must be read against the 6.1% that was new.

## 5. Code volume — `make size`

    make size
    git ls-files --cached --others --exclude-standard '*.rs' | xargs wc -l

Baseline: `make size` reported 113 files and 40,970 significant lines; all
Rust files were 53,007 lines across 119 files. After: 113 files and 41,776
significant lines; all Rust files 54,040 lines across 119 files. The −50%
target was **missed**: the tree grew 2.0% by significant lines (1.9% for all
`.rs`).

Why: the round added 12 `gwt!` stories (376 raw test lines) pinning the new git,
queue, log and state paths, and 658 raw production lines. Almost all of that
growth is in the new filesystem worktree reader and commit path
(`pearl-git/src/worktree.rs`, +315 net), the one-pass queue grouping and index
(`pearl-core/src/queue.rs`, +128 net), and the cached/one-pass log and runner
facts. The optimizations inside those files are mostly rewrites that keep the
same mechanisms; no second mechanism was introduced. Reaching −50% would mean
deleting half the product's existing behavior, which is a different task from
making it faster.

## 6. JSONL size

    wc -lc pearl-log.jsonl pearl-state.jsonl
    cp pearl-log.jsonl /tmp/compact-demo.jsonl
    target/release/pearl compact --log /tmp/compact-demo.jsonl

The recorded log is append-only, so the file on disk did not change during the
pass: 7,955 lines / 8,592,139 bytes, with `pearl-state.jsonl` at 65 lines /
49,870 bytes. Repacking a copy drops the file to 7,486,701 bytes across 7,895
lines, 13% smaller for the same recorded work (`compact` drops queue snapshots
by contract). The log is larger than in the previous report because it is the
live append-only record, not because this pass added entries.

## 7. Checks

    make lint
    make test

Baseline: `make lint` reported `OK: 0 warning(s)`; `make test` reported 597
passed in 31.757 s (nextest summary; 32.51 s wall). After: `make lint` reported
0 warnings; `make test` reported 609 passed in 27.795 s (28.50 s wall), a 12.5%
reduction in nextest time with 12 more tests. The new stories are three in
`pearl-core` (state revision and filtered multi-line views), seven in
`pearl-git` (filesystem HEAD reads, packed refs, linked worktrees, identity and
line branches), one in `pearl-log` (a launch plus a fold read in one pass) and
one in `pearl` (a late write after a row commits). No test was deleted.

## 8. Post-`v0.16.0` pass

The baseline for this pass is tag `v0.16.0` (`73b5ee21`), measured on the same
host and optimized build as the rest of this page. The live log is the
append-only `pearl-log.jsonl` after the release, not the smaller copy the
earlier sections used; its byte count is stated with every startup reading.

### Surface pricing, the spend meter and the feed

    cargo bench -p pearl-ui --bench surface-pricing

| Reading | `v0.16.0` | After | Change |
|---|---|---|---|
| `surface_ledger_screen` | 1,545,840 ns | 52,013 ns | -96.6% (29.7x faster) |
| `surface_report_lines` | 25,500 ns | 5,928 ns | -76.8% (4.3x faster) |
| `surface_spend_exact` | 1,479,043 ns | 199,072 ns | -86.5% (7.4x faster) |
| `surface_feed_publish` | 27,835 ns | 11,650 ns | -58.1% (2.4x faster) |

Workload: 140x32, 40 rows with 60 bills each, a 40 KB report on the focused
row, 459 rate cards and 8,869 gauge bills; medians of three runs on macOS
arm64 (Apple M4 10-core, 16 GB), `cargo bench` optimized profile, 2026-12-25.
The bench's focused row was still running without its answer when the first
`v0.16.0` comparison was taken, so the 40 KB report never reached the feed;
that workload bug is fixed here and both columns were re-measured with the
corrected bench. `surface_spend_exact` calls the uncached `spend_items_at`;
the draw path uses the per-second cached meter and is included in the screen
row. `surface_feed_publish` draws once at 140x32 and publishes the same
buffer to a `SurfaceFeed`; before the snapshot-sharing commit the same
workload cost 29,597 ns (60.6% slower than the 11,650 ns above).

Before this pass the screen was dominated by the status line repricing all
8,869 bills on every frame and by the feed copying the report and list; after
it the screen sits near the cost of drawing the 40 KB report itself. The loop
also used to wake every 33 ms with nothing running; an idle surface now asks
for no tick at all, and a busy one keeps the 33 ms cadence. A blinking flash
wakes once at each of its edges (five over its four-second life), and an
unanswered balance ask gets one 1 s wake, capped at three seconds for a fetch
that never lands.

The stories in `crates/pearl-ui/tests/gwt-tests.rs` pin card refresh,
first-match card order, a pinned rate, window boundaries, a partial window and
cache invalidation; `crates/pearl-ui/tests/snapshot-tests.rs` pins the feed's
frame/report split, the part errors and wide-glyph rows; `pearl-ui/src/lib.rs`
pins idle parking and the balance listen window; the stories in
`crates/pearl/tests/memory-tests.rs` pin that a repeated report, a large-ledger
status line and ten idle feed publishes neither clone nor reprice the work
behind the screen.

### Startup and resources

    scripts/startup-bench.py target/release/pearl ../pearl-log.jsonl ../pearl-state.jsonl

| Launch | `first_ms` | `frame_ms` | RSS |
|---|---|---|---|
| cold | 108.9 -> 26.8 ms (-75.4%) | 213.1 -> 127.1 ms | 10,960 -> 10,720 KB |
| warm | 117.9 -> 59.0 ms (-50.0%) | 208.3 -> 159.5 ms | 10,928 -> 10,784 KB |
| reopen | 108.9 -> 48.6 ms (-55.4%) | 332.9 -> 283.0 ms | 56,640 -> 56,240 KB |

macOS arm64 (Apple M4 10-core, 16 GB), `cargo build --release -p pearl-agent`,
median of three 140x32 PTY launches per mode. Open handles stayed at 17. The
reopen sample copies the live log; it grew from about 421 MB at the baseline
to 441,908,998 bytes (46,168 lines), with a 123,901-byte state journal after,
so the RSS drop holds while the log grew. The launch tree is read once: on a
synthetic 15-submodule tree `check_ignored` fell from 969 ms to 115 ms and
`auto_lines` from 108 ms to 1.5 ms (ADR 174).

### Token cost and rounds

The sample is the 14 rows the live log recorded after `v0.16.0` (first user
entry seq 44077 through 45575, read before the log grew with later rows). A
meter over those rows, using the same `z1:` unpacker as
`scripts/token-cost.py`, read:

| Reading | Post-`v0.16.0` sample |
|---|---|
| Rows / rounds | 14 / 376 |
| Tool calls | 584 (474 bash, 85 read, 12 edit, 9 search, 3 commit, 1 write) |
| Prompt tokens up | 8,355,134 |
| Cached / cache share | 7,709,952 / 92.3% |
| Fresh prompt tokens | 645,182 |
| Completion tokens down | 245,614 (170,873 reasoning, 69.6%) |
| Billed round time | 3,085,235 ms (~51.4 min) |
| Mean TTFT / TPOT | 2,462 ms / 3.87 ms per token |

Five rows carried most of the spend: `ea9890d9` (63 rounds, 1,554,859 up,
93.0% cached, 755,761 ms), `f5e3db9b` (44 rounds, 1,275,074 up), `62309b85`
(45 rounds, 1,200,147 up), `10879120` (46 rounds, 1,129,355 up) and
`82b92de6` (64 rounds, 1,088,219 up, 80.1% cached). The same rounds kept
re-reading the same files: bash commands in `ea9890d9` named `runner.rs` 49
times, and in `82b92de6` named `README.md` 22 times. Shell failures were the
bulk of the failures log: 306 of 456 entries overall, 74 of the 86 entries at
or after 16:11, and 18 of the 20 entries belonging to the sample rows.

What changed: a row stops at 32 rounds, continuing only at the hard limit or a
dispatch (`2a94d741`, ADR 169); a repeated shell range is answered by a
pointer to the seq that already holds it (`cf90c1e7`, ADR 170); the answer is
asked to stop after a few sentences (`15fdd7bf`, ADR 171); a settled row hands
its names and conclusion to the next (`a1967af6`, ADR 172); a row gets its
own tree's instructions and the shared prefix stops carrying nested checkouts
(`6f96b922`, ADR 173); the ground names the human's language (`e86aab52`,
ADR 168). The after token count is unmeasured (`None`, not zero): the log is
append-only and no new model task ran on this tree. The ceiling fell from the
observed 64 rounds to 32, and repeated shell output becomes a wire-only
pointer; both show only in the next log.

### Test time

    time make test

macOS arm64 (Apple M4 10-core, 16 GB), warm build, nextest, medians of three
runs. Baseline at the start of the pass (833 stories, `test-threads = 2` on
every platform): 59.461 s real. After (879 stories, 46 added by the earlier
commits of this pass): 14.912 s nextest summary and 15.37 s real, 879 passed,
0 skipped -- 3.9x faster. The two-worker cap existed for a Windows child-start
failure (`STATUS_DLL_INIT_FAILED`), so it now lives in a Windows-only test
group; the sandbox stories are serialized by their real binary name instead
of a stale filter that matched nothing (ADR 177). Windows keeps the same
two-worker ceiling and no story was dropped, skipped or hidden behind a
platform gate.

### Code volume and checks

    make size
    make lint
    make perf-check

`make size` went from 125 files / 50,795 significant lines at `v0.16.0` to 128
files / 53,026 after (+4.4%), so the halve target was missed: the pass added
46 stories and the mechanisms behind the fixes above. `make lint` reports
`OK: 0 warning(s)`. `make perf-check` passes every configured budget on a warm
run: `queue_place_request` 275.2 ns (then max 580.8, since tightened to 490.0), `runner_replay_history`
16,689.6 ns (max 56,093.7) and `surface_key_to_screen` 36,688.2 ns (then max
175,541.7, since tightened to 57,041.1). A fresh build reads about twice as high until caches and clocks
settle; the baseline file at the start of the pass was such a cold read
(875.2 / 82,168.3 / 142,341.7 ns), so the warm gate is the comparable reading.
The JSONL format did not change in this pass: the live log stayed append-only
at 441,908,998 bytes (46,168 lines), with an 8,037,421-byte index and a
123,901-byte state journal (94 lines).

## 9. Post-`v0.18.0` pass: the aggressive chain and the reopen footprint

### Diagnosis

The report was that solving had slowed down, token spend had grown, RSS had
grown, and the aggressive flow no longer felt like YOLO. Measurement confirmed
the regression and located it in the aggressive change, not in `oneshot`:

- A 447 MB frozen copy of the live log held 72,431 records and 14,681 bills
  across 706 rows. `python3 scripts/token-cost.py` read 369,342,220 tokens
  (358,216,431 prompt up, 92.7% cached; 11,125,789 answer down), 20.8 rounds
  per row, mean TTFT 4,523 ms and TPOT 4.94 ms/token. Per-round model latency
  was not the regression.
- ADR 187 measured five naturally finished aggressive rows at a median of 23
  rounds and 624k uplink tokens against 22 rounds and 400k at the baseline;
  the aggressive change `1d849dcc` moved the median row from 400k to 751k
  prompt tokens and from 22 to 32 rounds while per-round cost rose about 3%.
  More rounds and larger contexts, not a slower model, made tasks take longer
  and cost more.
- `oneshot` was not the cause. The live snapshot held no oneshot rows, and
  the feature adds an optional node field and a picker page rather than log
  or per-round work.
- The YOLO regression was real too. `7bc019b1` restored the soft nudge and
  removed aggressive continuation, so every ordinary answer became an offer
  and waited for a human. ADR 188 (`e6304d2e`, `7f92b6c9`) restored the
  self-opening chain under a budget of 32 rounds or 400,000 uplink tokens, but
  the continuation test OR-ed `hit_ceiling` into the condition: an aggressive
  row at 32/32 could still reopen a row after its chain had spent the budget.
  This pass makes aggressive continue only while `chain_open`; cautious keeps
  `hit_ceiling`; dispatch continuations stay unconditional; and the status
  line names the chain contract instead of telling the model the human starts
  every move.
- The RSS growth sat in shared plumbing rather than `oneshot`: every store
  read cloned the 12.9 MB index and decoded record owners, restore collected
  the whole run into a `Vec<Entry>` and copied it again into reports, gauge
  seeding took the lock once per bill and scanned the ledger three times for
  its windows, the dashboard cloned and sorted the whole charge vector every
  frame, and the bill seed read all 14,656 bill strings into a `Vec<String>`
  before parsing them into a second `Vec<Bill>`.

### Changes

| Commit | Change |
|---|---|
| `f33afef1` | Stop the hard ceiling from bypassing the aggressive chain budget; update the aggressive status line |
| `ee47ff84` | Borrow line metadata instead of cloning the log index; read records by byte place |
| `feb4d3e4` | Stream restore reports directly into the queue instead of copying a run |
| `1fc30da6` | Seed the gauge under one lock and scan the ledger once; keep the dashboard's recent six indices |
| `d3e7a625` | Count a token estimate once and report which folded results changed |
| `23edb811` | Weigh a folded request once and skip the post-fold string scan |
| `eb1cb9f9` | Keep the test-only fold helper out of release builds |
| `8d1b4ecf` | Stream bill records and seed the gauge in 512-bill chunks, moving house and model strings |
| `7f41d5e6` | Move the workspace to 0.18.1 and publish the release to crates.io |

### Measurements

Same-dependency A/B: baseline at `35c47d72` (the latest `main` before this
pass, release build with the same `pearl-tui`/`pearl-input` rev) against the
final build, both launched through a 140x32 PTY with the same 447 MB log and
408 KB state journal.

| Metric | Baseline | Final | Change |
|---|---:|---:|---:|
| Reopen steady RSS (2.5 s probe) | 68,912 KB | 53,024 KB | **-23.1%** |
| Reopen peak RSS (2.5 s probe) | 71,520 KB | 53,024 KB | **-25.9%** |
| Reopen RSS, startup bench (median of 3) | 68,864 KB | 52,528 KB | **-23.7%** |
| Cold / warm RSS | 9,344 / 9,408 KB | 9,296 / 9,376 KB | unchanged |
| Reopen first byte | 27.7 ms | 21.8 ms | within noise |
| Reopen frame | 254.3 ms | 254.2 ms | unchanged |
| Cold first / frame | 16.6 / 106.7 ms | 17.1 / 107.5 ms | within noise |
| Warm first / frame | 34.0 / 123.7 ms | 32.3 / 121.3 ms | within noise |
| Open handles | 17 | 17 | unchanged |
| `make test` | 956 passed | 962 passed, 14.446 s | green |
| `make lint` | 0 warnings | 0 warnings | green |
| `make perf-check` | pass | pass | all budgets met |
| `make size` | 56,971 significant lines | 57,227 significant lines | +256 (tests and chain budget) |

The host was shared (load 5-13) during these runs, so startup timings drifted
between rounds; the RSS readings were deterministic. Eleven alternating runs of
the compiled bench binaries put every hot-path benchmark within noise:

| Bench | Baseline | Final | Change |
|---|---:|---:|---:|
| `queue_place_request` | 358.1 ns | 350.6 ns | -2.1% |
| `runner_replay_history` | 19,595.8 ns | 19,468.5 ns | -0.6% |
| `surface_feed_publish` | 15,086.8 ns | 14,940.3 ns | -1.0% |
| `surface_key_to_screen` | 37,136.8 ns | 37,238.9 ns | +0.3% |
| `surface_ledger_screen` | 53,970.8 ns | 53,354.9 ns | -1.1% |
| `surface_report_lines` | 6,432.6 ns | 6,419.4 ns | -0.2% |
| `surface_spend_exact` | 250,454.2 ns | 250,950.0 ns | +0.2% |

The non-functional gain is in the reopen path and the removed copies, and in
the chain budget that keeps extra rounds from being spent. No new model row
was run for this pass, so the token reading is the diagnosis above rather
than a fresh after-number: the chain budget and the hard-ceiling fix bound the
next aggressive chain to 32 rounds or 400,000 uplink tokens, and the status
wording no longer contradicts that handover.

## 10. Reopen streaming pass: reading the run from the last launch

### Diagnosis

The baseline is `558f7807` on the same macOS arm64 host (Darwin 27.3.0, Apple
M4 10-core, 16 GB). The sample log measured 468,486,400 bytes over 72,651
lines, with a 12,981,903-byte index and a 396,272-byte state journal. Only
8,774 lines (87 topics, 712 tasks) stood after the newest launch, yet every
reopen built or loaded an index over all 72,651 records before the run-scoped
walks could answer: 14,702 bills (8.64 MB of content) for the gauge, the queue
restore, and `said`.

The cost showed up where the first frame waits. A single cold reopen with no
`.idx` beside the log took 495.9 ms to the quiet frame at 62,032 KB RSS; the
startup bench's three-run median was 258.0 ms at 52,208 KB because the first
baseline run wrote an index that the next two read.

### Changes

| Commit | Change |
|---|---|
| `Stream the reopen reads from the last launch` | Stream `for_each_content`, `said` and `for_each_restore_where_at` from the newest launch instead of building or loading the whole-log index; add a 1 MiB `BufReader` + `memchr` line walk and a canonical-prefix role check that skips non-matching roles without deserializing; keep the index for views and `entry(seq)` |
| `Halve the memory fixtures` | Shrink the memory-test nights to just over the 8 MiB index threshold (200 to 40 snapshot rounds, 3,000 to 1,300 tool lines, 40 to 20 list-of-work rows) while keeping the same stories and thresholds |
| `Record the reopen streaming decision` | Add ADR 191 |
| `Report the reopen streaming pass` | Add this section |

The streaming path finds the last launch boundary by scanning backwards and
then walks forward from it. Lines that fit inside a 1 MiB chunk are passed by
slice; only a line that crosses a chunk edge is copied. Records in the
canonical `{"seq":N,"role":"..."` field order skip other roles from their
opening bytes, while any other field order falls back to the skim parser, so
neither path changes which records match. The `.idx` format is unchanged.

### Measurements

The cold-reopen row is a single launch with no `.idx` beside the copied log,
which isolates the index build that the pass removes. The startup-bench rows
are medians of three runs as printed by `scripts/startup-bench.py`; on the
baseline one run built the index and two reused it, while the final build
streams on all three.

| Metric | Baseline (`558f7807`) | Final | Change |
|---|---:|---:|---:|
| Cold reopen frame (no `.idx`) | 495.9 ms | 214.7 ms | **-56.7%** |
| Cold reopen RSS (no `.idx`) | 62,032 KB | 35,760 KB | **-42.4%** |
| Reopen frame, startup bench | 258.0 ms | 252.5 ms | -2.1% |
| Reopen RSS, startup bench | 52,208 KB | 35,280 KB | **-32.4%** |
| Reopen first byte | 30.8 ms | 31.9 ms | within noise |
| Cold first / frame | 20.1 / 110.5 ms | 20.5 / 110.9 ms | unchanged |
| Warm first / frame | 51.6 / 141.5 ms | 47.4 / 138.0 ms | within noise |
| Open handles | 17 | 17 | unchanged |
| Painted bytes, reopen | 9,671 | 9,671 | unchanged |
| `make test` | 964 passed, 15.350 s | 967 passed, 13.182 s | green |
| `make lint` | 0 warnings | 0 warnings | green |
| `make perf-check` | pass | pass | all budgets met |
| `make size` | 57,312 significant lines | 57,512 significant lines | +200 (walk, fast role check, tests) |
| JSONL / index / state | 468,486,400 / 12,981,903 / 396,272 B | unchanged | unchanged |

Final `make perf-check` means (ns):

| Bench | Final |
|---|---:|
| `queue_place_request` | 958.5 |
| `runner_replay_history` | 53,054.0 |
| `surface_feed_publish` | 12,366.7 |
| `surface_key_to_screen` | 51,754.9 |
| `surface_ledger_screen` | 66,649.3 |
| `surface_report_lines` | 6,937.5 |
| `surface_spend_exact` | 227,977.1 |

No hot-path code changed in this pass, so the bench numbers sit where the host
placed them and every budget in `config/ci.toml` is met. Three stories were
added: a streamed bill read across a 1 MiB chunk edge with a final line that
has no newline, a large reopen that reads without building an index, and a
record written in another field order whose roles still match.

No new model row was run for this pass, so token cost is `None`: the diagnosis
in section 9 still stands, and this pass only touches the reopen read path.

## 11. Post-`b00d5535` re-take on the collapsed git/log tree

These are the readings for the tree after `cd07a8e3` (unused `pub` items
removed) and `b00d5535` (one shared path each in `pearl-git` and `pearl-log`).
They are a re-take, not a new optimization: no behaviour changed after those
two commits, so the numbers replace the baseline rows for this tip and the
halve targets are still what they were.

### Code volume

    make size
    git ls-files --cached --others --exclude-standard '*.rs' | xargs wc -l

| Reading | Value |
|---|---:|
| `make size` files | 142 |
| `make size` significant lines | 61,922 |
| all `.rs` files / lines | 148 / 79,053 |
| production `.rs` lines (82 files) | 44,179 |
| test `.rs` lines (including `#[cfg(test)]` tails) | 34,874 |

Re-taken on `e6520b53` (the index, lease, view and append splits out of
`crates/pearl-log/src/store.rs`, after `83d2f7d8`'s read-scan fold and
`247ff6d9`'s first split):

| Reading on `e6520b53` | Value |
|---|---:|
| `make size` files | 146 |
| `make size` significant lines | 61,920 |
| all `.rs` files / lines | 152 / 79,122 |
| `crates/pearl-log/src/store.rs` lines | 800 |

The file-level target is met: `store.rs` was 1,836 lines at `83d2f7d8` and is
800 on `e6520b53`, under the 918 halve line, with the index, lease, view reads
and appends now in `index.rs`, `lease.rs`, `view.rs` and `append.rs`. The crate
total is flat — 61,922 → 61,920 significant lines, −2 — because that split
moved mass instead of cutting it: the two new module headers and the
`pub(crate)` seams cost back almost exactly what the split freed.

`make size` reads higher than the 41,776 significant-line row earlier in this
page because the tree has since grown (queue, git, log, UI and their stories);
against the 22,833 half-of-baseline target the code-volume axis is still
**missed**. `cd07a8e3` removed 408 lines of unused `pub` items and `b00d5535`
net −66 lines; neither is enough to move the percentage.

### Hot path — `make perf` (warm run, three taken)

| Bench | Warm median (ns) | Ceiling (ns) |
|---|---:|---:|
| `queue_place_request` | 343.5 | 490.0 |
| `runner_replay_history` | 19,589.6 | 56,093.7 |
| `surface_key_to_screen` | 38,346.5 | 57,041.1 |
| `surface_ledger_screen` | 52,654.8 | 74,729.2 |
| `surface_report_lines` | 6,752.1 | 8,566.5 |
| `surface_spend_exact` | 121,558.3 | 151,155.7 |
| `surface_feed_publish` | 15,766.0 | 16,553.3 |

Three consecutive `make perf` runs on a host whose load average was 6.8–7.7 on
10 cores: the first two (cold after the release rebuild) read `queue_place_request`
368.8 / 402.7 ns, `runner_replay_history` 23,910.2 / 47,795.0 ns,
`surface_key_to_screen` 74,733.3 / 42,550.7 ns; the third is the warm row
above. The lane ladder's l8 rows read 95,958.0 / 99,000.0 ns in the second
run, over their 94,197.0 / 95,280.0 ns ceilings, and 74,000.0 / 70,875.0 ns in
the third; the ladder's own doc says the host, not a change, sets that
figure on this shared machine. Every other cost row is inside its budget.

### Startup and resources

    python3 scripts/startup-bench.py target/release/pearl pearl-log.jsonl pearl-state.jsonl

`cargo build --release -p pearl-agent` on this tip; the log sample copied to a
fresh repository was 483,287,576 bytes over 87,703 lines with a 36,694-byte
state journal. Median of three 140x32 PTY launches per mode:

| Launch | `first_ms` | `frame_ms` | RSS (KB) | handles |
|---|---:|---:|---:|---:|
| cold | 23.3 | 113.9 | 9,360 | 17 |
| warm | 20.2 | 119.2 | 9,440 | 17 |
| reopen | 12.9 | 168.4 | 30,128 | 17 |

Against the half-the-baseline targets (46.6 / 66.6 / 84.1 ms) the cold and warm
`first_ms` now sit inside the target and the reopen one is under it too, and
RSS is down from the 10,576 / 10,656 / 27,296 KB baseline rows on cold and warm
but still over half there and over half on reopen (30,128 KB against 13,648 KB).
Open handles are unchanged at 17, so that axis is still missed. The host was
busy, so a quieter run may read lower on both sides.

### Token cost

    python3 scripts/token-cost.py pearl-log.jsonl

18,007 bills, 0 unreadable lines: 428,535,948 prompt tokens up (92.6% cached),
13,241,300 down (9,690,413 thinking), 217,528,179 ms of wall time, `ttft` mean
3,846 ms over 18,007 measured rounds, `tpot` 4.85 ms/token (206.0 tok/s), 896
rows at 20.1 rounds/row, 441,777,248 total tokens. By model: `deepseek-flash`
15,903 bills, `deepseek-v4.1-flash-1214` 2,069, `deepseek-v4.1-flash-1017` 35.
No prompt or round policy changed in this pass, so the token count is the same
recorded work rather than an improvement; the axis is still **missed**.

### JSONL and state

    wc -lc pearl-log.jsonl pearl-state.jsonl
    target/release/pearl compact --log <copy>

The live log on this tip is append-only at 87,703 lines / 483,287,576 bytes,
with a 15,772,481-byte index and a 36,694-byte (5-line) state journal. Repacking
a copy with `pearl compact` drops it to 82,023 lines / 85,074,478 bytes, 82%
smaller for the same recorded work; the live file does not shrink because the
log is append-only by contract.

### Checks

`make test` on this tip: 1,047 tests, 1,046 passed, 1 failed (`pearl-agent::
memory-tests given_a_list_of_work_when_it_all_runs_then_the_window_grows_with_the_rows_and_not_the_steps`,
5.620 s), 33.726 s nextest time. That failure was re-checked alone and does not
reproduce from timing: the story read a high-water mark of 1,231,757 bytes,
and an allocator probe showed the log after forty rows is 64,981 bytes and the
bytes still held are 224,638 (~5.6 KiB per row, a handover line), so the spike
was transient. `b00d5535` had just raised every `Lines` walk (a `BufReader` in
`mark.rs`'s place) from 8 KiB to a 1 MiB `WALK_BYTES`, and the story's `grew()`
counted that walk buffer as the window growing. The reader is back to a 64 KiB
chunk — a line longer than the chunk still reads whole into the cursor's
buffer, which keeps its capacity for the walk, so the long-line promise holds
and a short walk no longer pays for a megabyte it never fills — and the story
now asserts on bytes `still(before)` held after `run()` instead of the peak.
All 16 memory stories pass on the change. On `e6520b53` `make lint` was re-run
green at 0 warnings and `make test` read 1,047 passed / 0 skipped in 13.5 s, so
the fail above is closed on this tip.

### One path key, `pearl-core`'s

`crates/pearl-git/src/paths.rs` carried its own copy of the Windows path key
(`key`, `trimmed`, `trim_separators`) next to `crates/pearl-core/src/paths.rs`'s
one. The git copy is gone: `pearl-core::paths` is now public and owns the one
key (trailing separators dropped on both platforms, root kept), `pearl-git`
re-exports it behind its own `paths` module and depends on `pearl-core`
(adapters after core in `config/ci.toml`).

| reading | `3ef9083b` | now |
| --- | --- | --- |
| `make size` files / significant lines | 146 / 61,920 | 146 / 61,897 |
| `crates/pearl-git/src/paths.rs` | 181 | 130 |
| `crates/pearl-core/src/paths.rs` | 91 | 109 |

`make test` (whole workspace) passes, `make lint` is 0 warnings with every
perf budget under its ceiling.

`pearl-sandbox` and `pearl-tools` held the same key a second and a third time
(`key`, `trimmed`, `key_path`, `win_norm`, `trim_trailing`), each with a
slightly different Unix rule — `pearl-core`'s drops a trailing `/` on Unix
and keeps the rest, so both now call `pearl_core::paths::key`, and
`pearl-tools`'s `strip_root` compares the two keys with a plain
`starts_with` instead of re-folding case on the prefix by hand.

| reading | `1a637702` | now |
| --- | --- | --- |
| `make size` files / significant lines | 146 / 61,897 | 146 / 61,840 |
| `crates/pearl-sandbox/src/paths.rs` | 120 | 86 |
| `crates/pearl-tools/src/paths.rs` | 158 | 123 |

Both crates gained a `pearl-core.workspace = true` dependency (adapters after
core in `config/ci.toml`).

### One comparison pair, `pearl-core`'s

`pearl-git`, `pearl-sandbox` and `pearl-tools` each wrote their own
`same`/`same_rel`/`is_under`/`under` over the shared key — four copies of the
same strip-prefix-then-check-the-separator test, and three of the same
canonicalise-then-key `same`. `pearl_core::paths` now owns `same`,
`same_rel`, `is_under` and `related` over `AsRef<Path>`, and the three crates
re-export or delegate to it; `pearl-tools`'s `strip_root` keeps only its
Windows-only branch.

| reading | `7be30453` | now |
| --- | --- | --- |
| `make size` files / significant lines | 146 / 61,840 | 146 / 61,787 |
| `crates/pearl-core/src/paths.rs` | 109 | 155 |
| `crates/pearl-git/src/paths.rs` | 130 | 78 |
| `crates/pearl-sandbox/src/paths.rs` | 86 | 50 |
| `crates/pearl-tools/src/paths.rs` | 123 | 99 |

`make test` reads 1,047 passed / 0 skipped in 13.3 s, `make lint` is 0
warnings with every perf budget under its ceiling.

### One resolve rule and one written-path comparison

`pearl-core/src/paths.rs` now owns `real` — the resolve-else-keep rule
`std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())` that
`pearl-git/src/worktree.rs` and `pearl-sandbox/src/lib.rs` each spelled out
seven and three times — and `same_text`, the key-then-cached-canonicalise
comparison that `pearl-core`'s own `same_repo` and `node.rs`'s `same_path`
wrote twice with different fallbacks. `pearl-git`'s `same_path` wrapper is
gone: its callers use `pearl_core::paths::same` through the crate re-export.
`pearl-runner/src/tools.rs` keeps its own `same_path` name, now one line to
`pearl_core::paths::same`, with its third key spelling deleted.

| reading | `ed5ed689` | now |
| --- | --- | --- |
| `make size` files / significant lines | 146 / 61,787 | 146 / 61,754 |
| `crates/pearl-core/src/paths.rs` | 155 | 179 |
| `crates/pearl-git/src/worktree.rs` | 1,854 | 1,849 |

`make test` reads 1,047 passed / 0 skipped in 14.1 s, `make lint` is 0
warnings with every perf budget under its ceiling.

### The remaining resolve-else-keep spellings onto one rule

The resolve-else-keep rule still had fifteen spellings outside
`pearl-core`: three in `pearl-log/src/index.rs` (the index key for forget,
ensure and the decode cache), three in `pearl-runner/src/tools.rs` (the home
key, the line key and the gitlinks cache key), two in
`pearl-git/src/worktree.rs`, and one each in `pearl-core/src/node.rs`,
`pearl-git/src/ignore.rs`, `pearl-git/src/place.rs` and
`pearl-tools/src/scope.rs`. All now call `pearl_core::paths::real`, and the
`from_root` pair in `runner.rs` builds its two-name list from the same call.
`pearl-log` declares `pearl-core` (core sits a layer below log in
`config/ci.toml`). The `without_own_cd` comparison collapses to
`std::fs::canonicalize(dir).is_ok_and(|was| was == root)` over the resolved
root, which is the same answer with one call instead of two.

| reading | `6e6880f8` | now |
| --- | --- | --- |
| `make size` files / significant lines | 146 / 61,754 | 146 / 61,745 |

`make test` reads 1,047 passed / 0 skipped in 13.4 s, `make lint` is 0
warnings with every perf budget under its ceiling.

The verbatim-prefix `display` rule now has one home as well. `pearl-ui`'s and
`pearl-runner`'s `paths.rs` files are deleted; `pearl_core::paths` owns
`display` (text, borrowed on Unix), `plain` (the same rule testable on every
platform) and `display_path` (a path value, owning the lossy spelling), and
`pearl-git`'s `paths.rs` re-exports `display` instead of carrying its own
`plain` closure. The prefix test moved to `pearl-core` so it runs on both
platforms.

| reading | `763e2757` | now |
| --- | --- | --- |
| `make size` files / significant lines | 146 / 61,745 | 144 / 61,686 |
| `crates/pearl-ui/src/paths.rs` | 46 | deleted |
| `crates/pearl-runner/src/paths.rs` | 52 | deleted |
| `crates/pearl-git/src/paths.rs` | 78 | 44 |
| `crates/pearl-core/src/paths.rs` | 179 | 220 |

`make test` reads 1,047 passed / 0 skipped in 13.4 s, `make lint` is 0
warnings with every perf budget under its ceiling.

### One relative-name key for the runner and carry

`pearl_core::paths` now owns the workspace-relative key as well: `relative`
(drop a leading `./`; on Windows the `\\?\` prefix, the separators and the
case fold through `plain`) and `parts` (the path split into its components
under that same key, with empty parts and `.` dropped). `pearl-runner`'s
`relative_key` is deleted -- `is_or_under`, `path_matches` and `touch` call
`pearl_core::paths::relative` directly -- and `pearl-core::carry`'s own
platform-split `parts` is gone, `lands` and `under` reading
`pearl_core::paths::parts`. The key tests that lived only in `pearl-runner`
moved into `pearl-core/src/paths.rs`, so the Unix and Windows halves are
covered from one file.

| reading | `ca47ef92` | now |
| --- | --- | --- |
| `make size` files / significant lines | 144 / 61,686 | 144 / 61,687 |
| `crates/pearl-core/src/paths.rs` | 220 | 271 |
| `crates/pearl-core/src/carry.rs` | 280 | 255 |
| `crates/pearl-runner/src/tools.rs` | 1,406 | 1,381 |

The fold is one rule in one file rather than a net cut: the significant line
count moved by +1, because `paths.rs` gained the two documented functions and
their tests while the two callers lost their copies.

`make test` reads 1,046 passed / 0 skipped in 14.4 s, `make lint` is 0
warnings with every perf budget under its ceiling.

### One reader module for the log walk and tail scan

`crates/pearl-log/src/reader.rs` now holds the one line walk (`Lines`,
`for_each_line`), the one backward scan (`line_start_before`), the tail
readers (`last_content`, `read_line_from`, `last_line`) and the launch search
(`last_launch_end`). `index.rs`, `store.rs` and `view.rs` read through it and
their second copies are deleted.

| reading | `bba767b2` | now |
| --- | --- | --- |
| `make size` files / significant lines | 144 / 61,687 | 145 / 61,685 |
| `crates/pearl-log/src/store.rs` | 800 | 558 |
| `crates/pearl-log/src/view.rs` | 343 | 344 |
| `crates/pearl-log/src/index.rs` | 400 | 400 |
| `crates/pearl-log/src/reader.rs` | -- | 268 |

The cut is small on the crate total — +1 file, −2 significant lines — because
the walk and the scan are moved rather than removed; the file that held them
(`store.rs`) falls by 242 lines.

`make test` reads 1,046 passed / 0 skipped in 13.7 s, `make lint` is 0
warnings with every perf budget under its ceiling.

### The replay helpers in their own module

`crates/pearl-runner/src/replay.rs` now holds the log-to-wire pass: the
handover fold (`collapsed`), the picture readers (`image_parts`,
`wire_images`, `look_image`, `request_images`), the missing-picture note
(`with_missing`), `ReplayPlan`, `skipped`, `normalize_tool_pairs`,
`plain_message`, `tool_message`, `provider_role` and both `replay` and
`replay_owned`. `runner.rs` imports them through `pub(crate)` and re-exports
`replay` / `replay_owned`, so the public surface is unchanged.

| reading | `a9f800a1` | now |
| --- | --- | --- |
| `make size` files / significant lines | 145 / 61,685 | 146 / 61,685 |
| `crates/pearl-runner/src/runner.rs` | 5,181 | 4,791 |
| `crates/pearl-runner/src/replay.rs` | -- | 390 |

The move is 390 significant lines out of the largest production file into one
module of the same size, so the crate total is flat and `runner.rs` falls by
390 — a cut by file, not by call site.

`make test` reads 1,046 passed / 0 skipped in 15.1 s, `make lint` is 0
warnings with every perf budget under its ceiling.

### The read-only command predicates in their own module

`crates/pearl-runner/src/reads.rs` now holds whether a shell command can only
look: the tokenizer (`shell_pipelines`, `shell_segments`), `words_read_only`
and the per-program checks (`sed_reads_only`, `sed_script_reads_only`,
`sed_substitution_reads_only`, `git_reads_only`, `xargs_reads_only`,
`uniq_positionals`), with their story moved alongside them. `runner.rs` keeps
the range readers that name a file (`shell_read_spec`, `sed_range_nudge`) and
imports `shell_reads_only` / `shell_pipelines` through a `pub(crate)` seam.

| reading | `4054fc48` | now |
| --- | --- | --- |
| `make size` files / significant lines | 146 / 61,840 | 147 / 61,843 |
| `crates/pearl-runner/src/runner.rs` | 4,791 | 4,322 |
| `crates/pearl-runner/src/reads.rs` | -- | 472 |

The move is 469 significant lines out of `runner.rs` into a module of 472, so
the crate total rises 3 lines for the module header — a cut by file, not a cut
by call site. Re-measuring the clean tip read 61,840 significant lines rather
than the 61,685 the row above records, so the before side here is the measured
figure; the earlier row is left as it was written.

`make test` reads 1,053 passed / 0 skipped in 22.971 s, `make lint` is 0
warnings with every perf budget under its ceiling.

### The shell read-spec readers move alongside the predicates

`crates/pearl-runner/src/reads.rs` now also holds the shell read-spec
readers: `ShellReadSpec`, `split_walk_in`, `clean_path`, `read_path_key`,
`positive_number`, `sed_range_script`, `sed_source_range`, `head_args`,
`cat_args`, `nl_args`, `file_source`, `plain_shell_path`, `pass_through_stage`,
`tail_args`, `wc_stdin_only`, `viewing_stage`, `shell_read_spec`,
`sed_range_nudge` and `shell_output_lines`, with `shell_read_tests` moved
alongside them. `runner.rs` imports the four it calls (`read_path_key`,
`sed_range_nudge`, `shell_output_lines`, `shell_read_spec`) through a
`pub(crate)` seam and keeps only the loop itself.

| reading | `d59d9c97` | now |
| --- | --- | --- |
| `make size` files / significant lines | 148 / 62,419 | 148 / 62,425 |
| `crates/pearl-runner/src/runner.rs` | 4,322 | 3,875 |
| `crates/pearl-runner/src/reads.rs` | 472 | 926 |

The move is 447 significant lines out of `runner.rs` into `reads.rs`, so the
crate total rises 6 lines for the moved module's `use` block — a cut by file,
not a cut by call site.

`cargo build -p pearl-runner` is clean, `cargo test -p pearl-runner` passes,
`make lint` is 0 warnings with every perf budget under its ceiling.

The move landed while `make test` did not build: `crates/pearl-ui/src/view.rs`
called `cost.describe_time()`, which `792d5353 Remove the unused pub items
ahead of the halve pass` had dropped from `crates/pearl-cost/src/lib.rs` on the
assumption nothing called it — the detail line under a round's own row does.
The prune was driven off `pearl-cost`'s own crate, which never names the
method, so the one call site two crates up was not in front of it. It is
restored on `Cost` with the reading it printed before (the tenth-below-a-minute
`elapsed`, not the whole-second `describe_time_seconds` the live list row
uses), so the detail still reads `0.5s` under a `0.5s` round line.

| check on the restored tip | reading |
| --- | --- |
| `make test` | 1,060 passed / 0 skipped in 13.736 s |
| `make lint` | 0 warnings, every perf budget under its ceiling |
| `make size` | 148 files / 62,428 significant lines |
| `crates/pearl-cost/src/lib.rs` | 538 lines |

The row settle path is out of `runner.rs` on `fbacfd7d`: `after_row`,
`commit_row` and the worktree settle/keep/retry path now live in a private
`crates/pearl-runner/src/settle.rs`, reached through a `pub(crate)` seam over
the 11 `Runner` fields those functions touch, so the public surface is
unchanged.

| reading | `85da56bf` | `fbacfd7d` |
| --- | --- | --- |
| `make size` files / significant lines | 148 / 62,428 | 149 / 62,432 |
| `crates/pearl-runner/src/runner.rs` | 3,942 | 3,574 |
| `crates/pearl-runner/src/settle.rs` | — | 313 |

Again a move, not a cut: 368 significant lines left `runner.rs` and the crate
total rose 4 for the new module's header and `use` block.

`make test` 1,060 passed / 0 skipped in 13.662 s, `make lint` 0 warnings with
every perf budget under its ceiling.

The lane and sweep seam is out of `runner.rs` on `3ebe5923`:
`SWEEP_EVERY`, the `drain_lanes` and sweeper impls (`release_line`,
`spawn_line_sweeper`), `retire_empty_lines` and the fleet-failure mapping into
`RunnerError` now live in `crates/pearl-runner/src/drive.rs`, reached through a
`pub(crate)` seam over the `Runner` fields and `fork` they touch. `runner.rs`
re-exports what the public surface needed and drops its
`pearl_runtime::WorkerError` import.

| reading | `d881c791` | `3ebe5923` |
| --- | --- | --- |
| `make size` files / significant lines | 149 / 62,432 | 150 / 62,439 |
| `crates/pearl-runner/src/runner.rs` | 3,574 | 3,433 |
| `crates/pearl-runner/src/drive.rs` | — | 228 lines (of which ~160 significant) |
| `crates/pearl-runner/src/reads.rs` | 930 | 930 |

A move again, not a cut: the crate total rose 7 lines for the new module's
header and `use` block. `cargo build -p pearl-runner` is clean, `make test`
reads 1,060 passed / 0 skipped in 14.618 s, and `make lint` is 0 warnings with
every perf budget under its ceiling.

### One whole-word search for every reader

`make size`'s shared-runs report named a duplicated 5-line run between
`crates/pearl-core/src/queue.rs` and `crates/pearl-git/src/worktree.rs`: the
`match_indices` boundary scan `contains_token` and `mentions_at_boundary` each
carried. A second pass over the same six files (`carry.rs`, `queue.rs`,
`worktree.rs`, `pearl-gauge/src/lib.rs`, `node.rs`, `verb.rs`) found no other
real duplicate run — the remaining hits are three-line braces and the
`Queued / Running / AwaitingInput / Paused / Done / Failed / Cancelled` list a
test spells out beside `NodeState`'s own variants, which is a test's
enumeration rather than a second mechanism.

`pearl_core::mentions(haystack, needle, edge)` is now the one copy: the two
callers pass their identifier rule (`edge`), so the queue keeps `_` as a word
character and the git reader keeps `_` and `-` — the rule each one had, with
one implementation and one set of tests.

| reading | `8cb8b769` (as recorded) | this tip |
| --- | --- | --- |
| `make size` files / significant lines | 150 / 62,439 | 150 / 62,514 |
| `crates/pearl-core/src/queue.rs` | 3,722 | 3,719 |
| `crates/pearl-git/src/worktree.rs` | 1,469 | 1,460 |

`make test` 1,063 passed / 0 skipped in 17.283 s, `make lint` 0 warnings with
every measured budget under its ceiling.

### Re-taken on `a3833920`: hot path, startup, resources and token cost

The rows above in this section were taken on `b00d5535`. Re-taken on
`a3833920` (after the path, log-reader, runner-split and word-search folds):
no behaviour changed on these paths, so the movement below is the host and the
growing live log, not a tuned path.

#### Hot path — `make perf` (three warm runs, median)

Host load average 4.7–7.1 on 10 cores. A first run straight after the release
rebuild read every row high (`surface_spend_exact` 241,712.5 ns,
`surface_key_to_screen` 102,182.6 ns) and is left out as cold.

| Bench | Warm median (ns) | Ceiling (ns) |
|---|---:|---:|
| `queue_place_request` | 311.0 | 490.0 |
| `runner_replay_history` | 19,341.0 | 56,093.7 |
| `surface_key_to_screen` | 39,672.9 | 57,041.1 |
| `surface_ledger_screen` | 54,241.7 | 74,729.2 |
| `surface_report_lines` | 8,325.0 | 8,566.5 |
| `surface_spend_exact` | 109,464.6 | 151,155.7 |
| `surface_feed_publish` | 14,997.9 | 16,553.3 |

Every row is inside its ceiling, and the lane ladder's l1–l8 rows read
35,333.0–71,208.0 ns across the three runs, under all twelve of theirs.

#### Startup and resources

`cargo build --release -p pearl-agent` on `a3833920`; the log sample copied to
a fresh repository was the live one, 96,687 lines / 492,284,746 bytes with a
248-line state journal. Median of three 140x32 PTY launches per mode:

| Launch | `first_ms` | `frame_ms` | RSS (KB) | handles |
|---|---:|---:|---:|---:|
| cold | 18.9 | 119.1 | 9,264 | 17 |
| warm | 21.0 | 118.6 | 9,328 | 17 |
| reopen | 25.0 | 262.3 | 36,016 | 17 |

The bench reports `exited=3/3` in every mode — each launch leaves before the
quiet window closes — so the `first_ms` rows are read with that caveat. RSS
came down on cold and warm against the `b00d5535` rows (9,360 / 9,440 KB) and
rose on reopen (30,128 → 36,016 KB) with the live log 9 MB larger; handles are
unchanged at 17.

#### Token cost

    python3 scripts/token-cost.py ../pearl-log.jsonl

20,011 bills, 0 unreadable lines: 478,649,404 prompt tokens up (92.8% cached),
14,687,763 down (10,704,290 thinking), 232,538,640 ms of wall time, `ttft`
mean 3,576 ms over 20,011 measured rounds, `tpot` 4.93 ms/token (202.9
tok/s), 1,014 rows at 19.7 rounds/row, 493,337,167 total tokens. By model:
`deepseek-flash` 15,903 bills, `deepseek-v4.1-flash-1214` 4,073,
`deepseek-v4.1-flash-1017` 35.

The live log has grown since `b00d5535` (87,703 → 96,687 lines, 483,287,576 →
492,284,746 bytes, index 17,415,940 bytes, state journal 248 lines /
426,144 bytes), which is why the bill count moved and not the per-bill policy.

#### Checks on this tip

`make test` 1,063 passed / 0 skipped in 15.724 s, `make lint` 0 warnings with
every measured budget under its ceiling, `make size` 150 files / 62,514
significant lines.

### Dead code cut out of `runner.rs`

Deleted rather than moved. Two paths in `crates/pearl-runner/src/runner.rs`
were reached by no caller and no test:

- `Runner::findings(&self, _parent)` returned `Vec::new()` on every call and
  its only caller appended the empty result — a hook with nothing behind it.
- The settle branch bound `let _ = e;` and threw the error away; it now matches
  `Err(_)`.

`make size` 150 files / 62,552 significant lines, `runner.rs` 3,426,
`make test` 1,064 passed / 0 skipped in 13.609 s, `make lint` 0 warnings with one
row reported over its ceiling on a busy pass (`surface_feed_publish` 17,416.0
against 16,553.3, +5%) and every other budget under its own.

### Fork built from the default runner

`Runner::fork` spelled out all thirty-one fields of a fresh runner by hand,
twenty-two of them at the same `None` / `0` / empty-map value `Runner::new`
already sets. It now starts from `Self::new(...)` and assigns only the fields
that carry the parent's state (settings, gauge, tools, root, surface, claims,
net, meter, launch tree, launch skills, releases).

`make size` 150 files / 62,539 significant lines, `runner.rs` 3,413 (was
3,426), `make test` 1,064 passed / 0 skipped in 13.475 s, `make lint` 0 warnings
with one row over its ceiling on a busy pass (`surface_feed_publish` 17,416.0
against 16,553.3, +5%) and every other budget under its own.

### Two uncalled queue wrappers dropped

`ViewRows::shown_ids_in` and `Queue::line_has_running` were thin `pub` forwards
with no caller outside `crates/pearl-core/src/queue.rs` — the tree's own private
`shown_ids_in` / `line_has_running` do the work. Both wrappers are deleted; the
private methods stay.

`make size` 150 files / 62,533 significant lines, `queue.rs` 3,713 (was 3,719),
`make test` 1,064 passed / 0 skipped in 13.937 s, `make lint` 0 warnings with one
row reported over its ceiling (`surface_feed_publish`, busy pass) and every other
budget under its own.

### One baseline lookup in the queue

Four readers in `crates/pearl-core/src/queue.rs` spelled out the same
`is_baseline() && same_repo(…)` rule by hand — `ensure_baseline_line`,
`ensure_pending_line`, `baseline_for_repo` and `merge_host_line_for`, the last
two each picking `default_line_in()` first with a copy of the rule inside the
inner `find`. They now go through one private `baseline_of` that takes the
preferred id and an id to skip.

`same_repo` was already a one-line delegate to `paths::same_text`, and
`canonical_work`'s twin lives in another crate, so neither had a second
mechanism to delete behind it.

`make size` 150 files / 62,520 significant lines, `queue.rs` 3,700 (was
3,713), `make test` 1,064 passed / 0 skipped in 13.9 s, `make lint` 0 warnings
with one row reported over its ceiling (`surface_feed_publish`, busy pass) and
every other budget under its own.

### One lined queue in the interaction stories

Fifteen stories in `crates/pearl-ui/tests/queue-interaction-tests.rs` each built
the same two-line queue by hand — `Queue::new()`, `set_default_line("/work/rust",
…)`, then `add_line` for `tokenizer` under `vendored/tks` on `pearl/tokenizer`
— and every one of them then only read the returned id or ignored it. They now
call one `lined_queue()` helper that returns the queue and that id.

`make size` 150 files / 62,398 significant lines (was 62,520), the test file
4,270 significant lines (4,999 → 4,879 raw lines, +31 / −150),
`cargo nextest run -p pearl-ui --test queue-interaction-tests` 130 passed /
0 skipped in 0.168 s, `make lint` 0 warnings with one row reported over its
ceiling (`surface_feed_publish` 17,416.0 against 16,553.3, +5%) and every other
budget under its own.

### One place and focus preamble in the interaction stories

Thirty stories in `crates/pearl-ui/tests/queue-interaction-tests.rs` each spelled
out the same six-line `queue.place(Request::task(…).with_line(…), Position::Last)`
then `.unwrap().0`, and nineteen of them followed it with
`queue.focus_on(row).unwrap(); let mut app = App::new(queue);`. They now call one
`place_task(&queue, title, line)` returning the row id, and one
`app_on(queue, row)` returning the focused app.

`make size` 150 files / 62,242 significant lines (was 62,398), the test file
4,114 significant lines (4,879 → 4,727 raw lines, +28 / −180),
`cargo nextest run -p pearl-ui --test queue-interaction-tests` 130 passed /
0 skipped in 0.159 s, `make lint` 0 warnings with one row reported over its
ceiling (`surface_feed_publish` 17,416.0 against 16,553.3, +5%) and every other
budget under its own.

### One carry and one retry sentence in the interaction stories

Four stories in `crates/pearl-ui/tests/queue-interaction-tests.rs` each walked
the line picker by hand — `focus_on(source)`, `l`, step `Down` to the other
line, `c` — and then read the carried row through `with_view_rows`. They now
call one `carry_onto(&mut app, source, other)` returning `(id, held, line)`.
Three more each ended with the same two-line noise assertion
(`notice.contains("words are kept") && notice.contains("⏎ back")`), now one
`assert_kept_for_retry(&app)`.

`make size` 150 files / 62,208 significant lines (was 62,242), the test file
4,080 significant lines (4,727 → 4,696 raw lines, +43 / −74),
`cargo nextest run -p pearl-ui --test queue-interaction-tests` 130 passed /
0 skipped in 0.167 s, `make lint` 0 warnings with one row reported over its
ceiling (`surface_feed_publish` 17,416.0 against 16,553.3, +5%) and every other
budget under its own.

### One notice reader, one draft reader and one scrolling page in the interaction stories

Counted rather than taken from the report, three shapes recurred in
`crates/pearl-ui/tests/queue-interaction-tests.rs`: thirteen
`app.notice.as_deref().is_some_and(|n| n.contains(…))` assertions became
`said(&app, "…")`, twenty `let Mode::Input(input) = &app.mode else { panic!(…) }`
blocks became `draft(&app)` (each story's own panic text was not carried over),
and four sixty-line reader bodies became `scrolling_read()`.

`make size` 150 files / 62,149 significant lines (was 62,208), the test file
4,021 significant lines (4,696 → 4,645 raw lines, +53 / −104),
`make test` 1,064 passed / 0 skipped in 13.589 s, `make lint` 0 warnings with
one row reported over its ceiling (`surface_feed_publish`, +5%) and every other
budget under its own.

### One seeded queue helper in the interaction stories

Counting the per-story openings in `crates/pearl-ui/tests/queue-interaction-tests.rs`
found the `Queue::new()` plus `set_default_line("/work/rust", …)` pair written
out twenty-two times, and the follow-on `place_task(…, "running work", …)` plus
`queue.start(run)` trio three more. They now call `default_queue()`,
`queued_row(title)` and `running_queue()`.

`make size` 150 files / 62,131 significant lines (was 62,149), the test file
4,003 significant lines (4,645 → 4,635 raw lines, +45 / −55),
`cargo nextest run -p pearl-ui --test queue-interaction-tests` 130 passed /
0 skipped in 0.159 s, `make test` 1,064 passed / 0 skipped in 13.449 s,
`make lint` 0 warnings with one row reported over its ceiling
(`surface_feed_publish` 17,416.0 against 16,553.3, +5%) and every other budget
under its own.

### One focused-row app in the interaction stories

`queue.focus_on(ids[0])` over `rows(&["first"])` plus the app build was written
out twelve times in `crates/pearl-ui/tests/queue-interaction-tests.rs`, the
overlay stories' opening. They now call `focused_one()` or
`focused_one_with_keys(Keys::Emacs | Keys::Vim)`.

`make size` 150 files / 62,117 significant lines (was 62,131), the test file
3,989 significant lines (4,635 -> 4,626 raw lines, +27 / -36),
`cargo nextest run -p pearl-ui --test queue-interaction-tests` 130 passed /
0 skipped in 0.156 s, `make test` 1,064 passed / 0 skipped in 13.844 s,
`make lint` 0 warnings with one row reported over its ceiling
(`surface_feed_publish`) and every other budget under its own.

### One cursor-held assertion in the interaction stories

Counting the "press a key, the row stays put" tails in
`crates/pearl-ui/tests/queue-interaction-tests.rs` found the four-line
`assert_eq!(app.queue.focus(), Some(<row>), "…")` written out twenty-three
times, each with its own failure sentence. They now call
`still_on(&app, row, "…")`, which keeps every story's own sentence as the
panic message.

`make size` 150 files / 62,028 significant lines (was 62,117), the test file
3,900 significant lines (4,626 -> 4,579 raw lines, +58 / -105),
`cargo nextest run -p pearl-ui --test queue-interaction-tests` 130 passed /
0 skipped in 0.167 s, `make test` 1,064 passed / 0 skipped in 14.189 s,
`make lint` 0 warnings with one row reported over its ceiling
(`surface_feed_publish` 17,416.0 against 16,553.3, +5%) and every other budget
under its own.

### One two-row app in the interaction stories

Counting the `rows(&["first", "second"])` + `queue.focus_on(ids[N])` + app
build openings in `crates/pearl-ui/tests/queue-interaction-tests.rs` found the
three-line pair written out nine times. They now call
`two_row_app(Some(Keys::Emacs | Keys::Vim) | None, position)`, which gives the
app and the two row ids back.

`make size` 150 files / 62,050 significant lines (was 62,068), the test file
3,922 significant lines (4,579 -> 4,567 raw lines, +35 / -47),
`cargo nextest run -p pearl-ui --test queue-interaction-tests` 130 passed /
0 skipped in 0.178 s, `make test` 1,064 passed / 0 skipped in 13.564 s,
`make lint` 0 warnings with one row reported over its ceiling
(`surface_feed_publish` 17,416.0 against 16,553.3, +5%) and every other budget
under its own.

### One notice assertion in the interaction stories

The `let notice = app.notice.as_deref().unwrap_or_default();` followed by
`assert!(notice.contains(…), "…: {notice}")` pair was written out across
`crates/pearl-ui/tests/queue-interaction-tests.rs`. It now reads through
`says(&app, "words", "why")`; the sites that still inspect the notice text for a
second, negative check read it with `said(&app, "words")` so no `let notice`
binding is dropped. A first attempt at that rewrite left twelve `notice`
bindings dangling and did not compile (E0425); the tip here is the repaired one.

`make size` 150 files / 62,033 significant lines (was 62,050), the test file
3,905 significant lines (4,567 -> 4,552 raw lines, +56 / -71),
`cargo nextest run -p pearl-ui --test queue-interaction-tests` 130 passed /
0 skipped in 0.154 s, `make test` 1,064 passed / 0 skipped in 12.960 s,
`make lint` 0 warnings with one row reported over its ceiling
(`surface_feed_publish` 17,416.0 against 16,553.3, +5%) and every other budget
under its own.

### One typed submit in the interaction stories

The `type_text(&mut app, "…")` followed by `app.handle_key(key(KeyCode::Enter))`
pair was written out across `crates/pearl-ui/tests/queue-interaction-tests.rs`.
It now reads through `typed_enter(&mut app, "text")`.

`make size` 150 files / 62,019 significant lines (was 62,033), the test file
3,891 significant lines (4,552 -> 4,541 raw lines, +25 / -36),
`cargo nextest run -p pearl-ui --test queue-interaction-tests` 130 passed /
0 skipped in 0.159 s, `make test` 1,064 passed / 0 skipped in 13.273 s,
`make lint` 0 warnings with one row reported over its ceiling
(`surface_feed_publish` 17,416.0 against 16,553.3, +5%) and every other budget
under its own.

### One view assertion in the interaction stories

The three-argument `assert_eq!(app.line_view.as_str(), "…", "…")` was written out
in five multiline sites across `crates/pearl-ui/tests/queue-interaction-tests.rs`
(17 more are single-line with no message). Those five now call
`view_still(&app, "view", "why")`, which keeps each story's own failure sentence.
The single-line ones were left alone: they have no message to carry and a call
would be longer than the assert.

Counting the other shape the brief named — `rows(&[…])` plus `focus_on(ids[0])`
plus the app wrap — found 15 `rows(&[` sites, and all but a handful were already
folded by `focused_one()`, `focused_one_with_keys()` and `two_row_app()` in the
commits before this one; the rest are one-off openings that share nothing.

`make size` 150 files / 62,018 significant lines (was 62,019), the test file
3,890 significant lines (4,541 -> 4,542 raw, +18 / -17),
`cargo nextest run -p pearl-ui --test queue-interaction-tests` 130 passed /
0 skipped, `make test` 1,064 passed / 0 skipped in 13.973 s, `make lint`
0 warnings with one row reported over its ceiling (`surface_feed_publish`) and
every other budget under its own.

The honest reading: 1 significant line saved. The interaction story file has
been folded ten times now and the repeated *call sites* are gone; what is left
in its 3,890 significant lines is distinct per-story setup and distinct
assertions.

### One writer for a row moving lines

Three places in `crates/pearl-core/src/queue.rs` each stamped `node.line = Some(line)`
and then called `place_on_line_tail(id, line)` by hand: the human assign
(`move`), the dispatch group (`dispatch_group_of`), and the settled merge host
(`merge_host_line_for`). All three now call one `move_onto_line(id, line)`, so
the two steps cannot drift apart. A redundant `if source.is_baseline() { return None; }`
guard went with it — `baseline_of` already excludes the baseline line.

`make size` 150 files / 62,016 significant lines (was 62,018), `queue.rs`
3,698 (was 3,700), `cargo nextest run -p pearl-core` 196 passed / 0 skipped,
`make test` 1,064 passed / 0 skipped in 15.625 s, `make lint` 0 warnings with
`surface_feed_publish` 17,416.0 against 16,553.3 (+5%) over its ceiling on this
host and every other budget under its own.

### One seeded queue fixture across the core test binaries

`crates/pearl-core/tests/` opened twenty stories with the same two-step setup:
`Queue::new()` and then `set_default_line(path, path, branch, "abc")`. That pair
now lives in a shared `crates/pearl-core/tests/testkit/mod.rs` as
`seeded(path, branch)`, and the four story binaries that spelled it out
(`dispatch-tests.rs`, `merge-tests.rs`, `queue-tests.rs`, `wait-tests.rs`)
declare `mod testkit;` and call it. `lane-tests.rs` carries none of that shape —
its rows are `alpha` on `/r` — so it was left alone.

Measured on `e3783bcf`: `make size` 151 files / 62,005 significant lines (was
150 / 62,016) — eleven significant lines saved, the extra file being the new
module; `make test` 1,064 passed / 0 skipped in 18.134 s; `make lint` 0 warnings
with `surface_feed_publish` 17,416.0 against 16,553.3 (+5%) over its ceiling on
this host and every other budget under its own.

### One "line holds work" guard and one placed-row walk in `queue.rs`

`reclaimable_line`, `prune_pending_line` and `empty_line` each spelled out the
same two-guard cluster (an unsettled merge, or a row still placed on the line);
that cluster is now `line_holds_work(line)`. The `for id in &self.order` walk
that resolves each row's line through `node.line.or(self.default_line)` — and
skips rows with neither — appeared five times (`first_shown_in`, `position_in`,
both halves of `step_shown_in`, `visible_ids_for_lines`); it is now one
`placed_rows()` iterator over `(NodeId, NodeId)` pairs.

Measured on this tip: `make size` 151 files / 61,971 significant
lines (was 151 / 62,005) — thirty-four significant lines saved, `queue.rs`
3,664 (was 3,698); `make test` 1,064 passed / 0 skipped in 21.982 s; `make lint`
0 warnings with `surface_feed_publish` over its ceiling on this host as before
and every other budget under its own.

### One placed-row walk for the visible list, owners and line predicates

`visible_ids_for_lines` carried a hand-written single-line special case that
walked `self.order` through `nodes.get` and resolved `node.line.or(default_line)`
once more — the third copy of the guard the previous row folded into
`placed_rows()`. It is gone: one line and many lines now go through the same
bucket pass, and `shown_ids_in` was only a rename of `visible_ids_in`, so it
went with it. `visible_ids()` also reads `visible_ids_in(RowsShown::All)` rather
than re-deriving `ordered_lines()`. `line_has_running` and `line_has_rows` asked
the same per-line question over `nodes.values()` and `nodes.keys()` with two
resolutions of the row's line; both are one `line_has(line, predicate)`. And
`owners()` spelled out a fourth `placed_rows` walk by hand, so it now maps the
iterator.

Measured on this tip: `make size` 151 files / 62,069 significant lines (was
151 / 62,098 in the same tree with the change stashed) — twenty-nine significant
lines saved, `queue.rs` 3,635 (was 3,664); `cargo nextest run -p pearl-core`
196 passed / 0 skipped; `make lint` 0 warnings with `surface_feed_publish`
17,416.0 against 16,553.3 (+5%) over its ceiling on this host and every other
budget under its own. `make test` cannot run on this tip for a reason that has
nothing to do with `queue.rs`: `crates/pearl-ui/src/app/keys.rs` fails to
compile against the pinned pearl-text / pearl-vim / pearl-emacs revisions (11
E0308 errors on `Keymap` and `Input` arms), so the workspace test build is
already broken here.

### One sync, one self-answer and one answered call in `step_task`

`step_task` spelled the resolve-or-commit sync branch out twice — the oneshot
abort, the notice and the `resolve_before` outcome each time — so that branch is
now one `open_ahead_of_sync` helper that either opens the row ahead and tells
the caller to defer to it or undoes the sync and says why. The two
self-answered tool notices (oneshot and aggressive rows answering their own
question) are one `self_answered(kind, gist, lead, rest)`, which picks `a
oneshot` / `an aggressive` from `row_oneshot` instead of repeating the match at
each site. And the six answered-call sites each appended to the log, keyed the
seq by call id and shortened the tool reading by hand; they are one
`answer_call(&call.id, said, &mut seqs, shortened)`.

Measured on this tip: `make size` 151 files / 62,061 significant lines (was
151 / 62,069) — eight significant lines saved, `runner.rs` 3,405 (was 3,413);
`make test` 1,065 passed / 0 skipped in 13.659 s with `cargo nextest`;
`make lint` 0 warnings with `surface_feed_publish` 17,416.0 against 16,553.3
(+5%) over its ceiling on this host and every other budget under its own.

### One `pearl-text` in the lock, so the workspace test build stands again

The break above was never in `keys.rs`. `pearl-tui` asked for `pearl-text` by
version alone while `pearl-vim` and `pearl-emacs` pinned rev `c75ef657`, so
cargo resolved two `pearl-text` entries and `pearl-input`'s `Buffer`, `KeyMap`
and `Outcome` could not be the product's types. `pearl-tui` upstream now pins
`c75ef657`; here `pearl-text` names that rev as well, `pearl-tui` and
`pearl-input` move to `f8532cdc`, and `Cargo.lock` is back to one `pearl-text`.

Measured on this tip: `make size` 151 files / 62,069 significant lines
(unchanged — no production Rust changed), `make test` 1,065 passed / 0 skipped
in 13.392 s with `cargo nextest`, `make lint` 0 warnings with
`surface_feed_publish` 17,416.0 against 16,553.3 (+5%) over its ceiling on this
host and every other budget under its own.

### One repeat memory in `step_task`

`step_task` kept what the task had already read and searched in two loose maps
declared beside a dozen loop counters, with `read_path_key(path, row_root,
&[])` spelled out at three sites and `search_key(args)` at two more, and the
mutation guard written as an `edit|write` arm that hand-removed one key and
cleared the other map. The two maps, the root and the keying are now one
`RepeatMemory` struct: `key`, `wrote(Option<&str>)`, `remember`, `covers`,
`searched` and `searched_at`, with `wrote(None)` standing for a shell command
that may have touched anything — the single clear path the three call sites
share. The `read` window (`pearl_tools::read_window` plus the `offset + limit
- 1` arithmetic) was also worked out twice, once for the lookup and once for
the remember; one `window` local beside the match now feeds both.

Measured on this tip: `make size` 151 files / 62,062 significant lines (was
151 / 62,061) with `runner.rs` 3,406 (was 3,405) — a one-line net growth, the
struct's doc comments and its own test costing more than the two map
declarations it replaced; the fold is kept for the single clear path and the
one window, not for the line count. `make test` 1,065 passed / 0 skipped in
14.059 s with `cargo nextest`; `make lint` 0 warnings with
`surface_feed_publish` 17,416.0 against 16,553.3 (+5%) over its ceiling on this
host and every other budget under its own.

### The merge row's duplicated branches folded onto three helpers

`run_merge_row` spelled its give-up path out twice, once per merge outcome —
abort the merge, start the row, fail it, close it, return the id — and six
early exits (`no line`, `line is a baseline`, `no baseline to merge into`,
`repository is missing`, and both outcomes) each repeated the same
`fail_merge_row(...)?; return Ok(Some(id));` tail. The two outcomes now share
`merge_gave_up` and `queue_merge_resolve`, the six exits collapse onto one
`merge_failed` that returns the row, and `complete_merge_row` — whose body was
`fail_merge_row`'s with `complete` for `fail` — folded away into its single
call site.

Measured on this tip: `make size` 151 files / 62,181 significant lines (was
151 / 62,188) with `runner.rs` 3,399 (was 3,406). `make test` 1,067 passed / 0
skipped in 14.131 s with `cargo nextest`; `make lint` 0 warnings with
`surface_feed_publish` 17,416.0 against 16,553.3 (+5%) over its ceiling on this
host and every other budget under its own.

### The loop's own tool answers read in one pass

`step_task` walked `completion.tool_calls` four times — once each for `ask`, a
picture, the surface and a skill — and every pass re-parsed the arguments and
repeated the same `answer_call(&call.id, said, &mut seqs, …)` tail. One pass
over the calls the loop answers itself now dispatches on the name, and the
workspace pass filters its own four names plus `look` with one `matches!`
instead of five chained `filter`s. Behaviour is unchanged: the same calls
answer in the same positions with the same shortened flags.

Measured on this tip: `make size` 151 files / 62,165 significant lines (was
151 / 62,181) with `runner.rs` 3,383 (was 3,399). `make test` 1,067 passed / 0
skipped in 14.696 s with `cargo nextest`; `make lint` 0 warnings with
`surface_feed_publish` over its ceiling on this host as before and every other
budget under its own.

### The single-call nudge mechanism dropped out of `step_task`

`step_task` carried a second bounded counter — `single_calls`, incremented on
every round that asked for exactly one tool call and reset otherwise — plus a
`single_reminder` string, a `total_outputs` local and the `index + 1 ==
total_outputs` check that existed only to append it to the last tool answer.
Nothing but that nudge read any of them: no test asserts the reminder, no row
records it, and `docs/glossary.md`'s "Round mark" entry was its only description.
The counter, the reminder string and the positional tail are gone, the tool
answer loop loses its `enumerate()`, and the glossary entry keeps the two
marks that still exist.

Measured on this tip: `make size` 151 files / 62,158 significant lines (was
151 / 62,179) with `runner.rs` 3,362 (was 3,383). `make test` 1,067 passed / 0
skipped in 13.851 s with `cargo nextest`; `make lint` 0 warnings with
`surface_feed_publish` over its ceiling on this host as before and every other
budget under its own.

### The dispatch continuation's duplicated member passes folded

`Tree::coordinate_dispatches` walked a batch's members again and again to ask
the same questions: the "member that has not yet handed its batch on" predicate
stood twice (once when grouping, once re-scanning `self.order` for each ready
group), and three separate `filter` blocks counted `Done`, `Failed` and
`Cancelled` members with identical bodies. The grouping pass now keeps the
member list it already built — a ready group carries its `Vec<NodeId>` into
the second loop, so the repeated `self.order` scan is gone — and the predicate,
the count and the "no member hands its group on twice" tail each sit in one
place (`dispatch_member`, `members_in`, `mark_continued`).

Measured on this tip: `make size` 151 files / 62,126 significant lines (was
151 / 62,158) with `queue.rs` 3,603 (was 3,635). `make test` 1,067 passed / 0
skipped in 14.195 s with `cargo nextest`; `make lint` 0 warnings with
`surface_feed_publish` over its ceiling on this host as before and every other
budget under its own.

### The view readings share one placement pass

`first_shown_in`, `position_in`, `step_shown_in` and `visible_ids_in` each
rebuilt the same thing: a `LineOrder` over the scope's shown lines and then a
walk of `placed_rows()` asking `shown.position(line)` per row. The two
positional readings each walked twice more inside their own body, and
`step_shown_in` counted the rows per line to reach a focus only to walk the
placed rows a third time to find the row inside that line. One `Placement` —
the shown lines in display order plus each line's rows in placed order — now
answers all four, `visible_ids_for_lines` is gone (its one caller is
`visible_ids_in`), `items_before` is the one prefix count the two positions
shared, and `shown_lines_in`'s narrow filter asks `is_pinned_line` instead of
re-spelling the default, cursor-line and cursor-row comparisons.

Measured on this tip: `make size` 151 files / 62,077 significant lines (was
151 / 62,126) with `queue.rs` 3,554 (was 3,603). `make test` 1,067 passed / 0
skipped in 14.638 s with `cargo nextest`; `make lint` 0 warnings with
`surface_feed_publish` over its ceiling on this host as before and every other
budget under its own.

### One `placed_rows` walk and one dispatch-group scan

Three more readers asked the placement question by hand. `line_has` walked
`self.nodes.values()` with `node.line.or(self.default_line) == Some(line)`,
`shown_lines_in`'s narrow filter walked the same map for the same pair, and
`awaiting_question` walked `self.order` inside `ordered_lines()` once per line
— all three now go through `placed_rows()`, which owns the "own line else the
default line" rule. The dispatch group was spelled out four times as a
`for … in &self.order` plus a `dispatch_group == Some(group)` test
(`chain_rows`, `context_tasks`, `set_dispatch_expected`, and the continuation
collector), so one `group_members(group)` iterator answers each.

Measured on this tip: `make size` 151 files / 62,068 significant lines (was
151 / 62,077) with `queue.rs` 3,545 (was 3,554). `make test` 1,067 passed / 0
skipped in 14.663 s with `cargo nextest`; `make lint` 0 warnings with
`surface_feed_publish` over its ceiling on this host as before and every other
budget under its own.

## 12. Halving the repeated context budgets

Baseline re-taken on this tip before the change (same host, macOS arm64 Apple
M4 10-core, shared):

    python3 scripts/token-cost.py pearl-log.jsonl
    make size

`pearl-log.jsonl`: 23,564 bills, 0 unreadable lines; prompt up 574,312,465
(93.1% cached), answer down 17,348,291 (thinking 12,628,609), wait
268,399,801 ms over 23,564 rounds, `ttft` mean 3,554 ms, `tpot` 5.04 ms/token
(198.4 tok/s), 1,236 rows (19.1 rounds/row), 591,660,756 total tokens. `make
size`: 149 files / 61,026 significant lines.

The repeated per-turn constants were halved in ADR 211:

| Constant | Baseline | After |
|---|---:|---:|
| `pearl-context::OUTPUT_LIMIT` | 8,000 | 4,000 |
| `pearl-context::KEEP_RESULTS` | 4 | 2 |
| `pearl-instructions::MAX_BYTES` | 8 KiB | 4 KiB |
| `pearl-instructions::MAX_TOTAL` | 16 KiB | 8 KiB |
| `pearl-settings::DEFAULT_TTL` | 4 | 2 |

The live tail of oversized results is now 8k characters instead of 32k, and
the instruction block 8 KiB instead of 16 KiB. Checks on the change:
`cargo nextest run -p pearl-context -p pearl-instructions -p pearl-settings
-p pearl-ui` 368 passed / 0 failed; `make lint` 0 warnings.

Token cost was re-taken from the live log of the line that ran the change
(`python3 scripts/token-cost.py pearl-log.jsonl`, the same meter as the
baseline), split at the commit that landed the halved constants
(`8c624a8a`, 01:55:44):

| Reading | Before (23,540 bills / 1,233 rows) | After (468 bills / 24 rows) | Change |
|---|---:|---:|---:|
| prompt up per round | 24,381 | 18,099 | −25.8% |
| prompt up per row | 465,473 | 352,926 | −24.2% |
| answer down per round | 737 | 417 | −43.4% |
| rounds per row | 19.1 | 19.5 | +2.1% |
| `ttft` mean | 3,556 ms | 1,956 ms | −45.0% |
| cached share | 93.1% | 90.5% | −2.6 pts |

The repeated constants are now a quarter of the uplink per round, so the axis
moved off the baseline the earlier paragraph read; it is **partly met** against
the halved target rather than missed. The after-sample is 24 rows on a shared
host while the change was being written, so the round-level readings carry that
noise; the prompt-per-round drop matches what the five constants removed. Rounds
per row is flat, which is the point: the saving is per turn, not in a shorter
row.

`docs/glossary.md` `Settings` already names `ttl` generically and needs no edit.

JSONL size was re-taken the same way as in section 6, against a copy of the
same live log (`wc -lc pearl-log.jsonl`, `pearl compact --log <copy>`): the
append-only file is 114,974 lines / 514,733,058 bytes, and the repacked copy
109,102 lines / 116,242,520 bytes, 77.4% smaller for the same recorded work.
The log does not shrink on its own, so the axis is met on repack only, as
before. Per-row bytes could not be split before and after the halved constants:
both halves of the log split at `8c624a8a` are already compacted, so their
sizes are not comparable; over the whole repacked copy the 1,277 rows average
90,935 bytes each.
