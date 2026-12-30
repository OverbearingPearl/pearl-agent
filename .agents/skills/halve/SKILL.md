---
name: halve
description: Re-establish the baseline from the current state, then halve code volume, latency, startup time, resource use, jank, token cost, the JSONL log and `make test` time on every platform, Windows included, with docs, glossary and tests updated in the same pass.
---

# Halve the system

Use when the task asks for a whole-system efficiency pass: half the code, cost,
startup wait, test time and resources, twice the speed and smoothness, a smaller
log. Every axis is a promise with a number behind it, Windows included; a
Windows user must not pay for a Unix win.

## 1. Re-establish the baseline first

Measure the tree as it stands now; do not trust an older report or a remembered
number. Record the command and number for each axis:

- **Code volume**: tracked lines, files and per-crate lines, **production and
  test lines apart** (§4); `make size` for what each module costs and repeats,
  plus `git ls-files '*.rs' | xargs wc -l` grouped by crate.
- **Speed**: `ttft`, `tpot` (`gen_ms / down`), whole-answer time and rounds per
  row, from `Cost` in the log and the telemetry the surface reads; state the
  sample rows. `make perf` prints the hot path means.
- **Startup**: process start to the first frame the person can act on -- cold,
  warm, and reopen or resume of an existing log -- with the wall time of the
  same tree and the launch path's phase marks when it has them.
- **Resources**: steady and peak RSS, open handles, spikes during a row and
  across a reopen or long idle.
- **Smoothness**: key-to-screen latency, frame time and dropped frames while
  rows run, read at one lane and at the ceiling (`MAX_LANES`, 8); a mean hides
  the tail, so give p50 and p99. No key may wait behind git, disk or the model.
- **Concurrency**: the lane ladder 1/2/4/8 from one queue and one log on one
  host, with the core count stated -- throughput per step, and beside it frame
  time, key-to-screen p99, dropped frames, RSS, handles, threads and log bytes
  added per lane, and the wait on each shared lock (log append, index, git
  facts, queue, line claims). A reading taken at one lane does not stand for
  the fleet.
- **Token cost**: `up`, `down`, `cached` and the cache-hit share per row and
  per round, from the log.
- **JSONL size**: bytes and entry count for the same recorded work, with the
  index and state journal beside it.
- **Checks**: `make lint` state.
- **Test time**: `time make test` wall time and passed count on the same host
  after a warm build, median of repeated runs, saying whether nextest ran. Name
  the slowest stories and the per-crate split from
  `cargo nextest run --workspace --timings` so the baseline points at the few
  minutes worth cutting; record build time separately when the gate spends most
  of its minutes compiling.

State the platform, sample, build and tree beside every number; `None` is
unmeasured, never zero. Measure per platform where it differs: Windows process
starts, git and filesystem metadata cost more, so a Unix reading does not stand
in for a Windows one. If an axis has no meter yet, build the smallest reading
first and put it in the baseline; keep the baseline in a scratch note, and read
every later number against it.

## 2. Targets, all at once

Halve production code volume (§4 -- test lines move the other way), test time,
startup and resource use; raise speed, smoothness and token cost by half
(`ttft`, `tpot`, whole-answer time, key-to-screen latency, frame time); shrink
the JSONL log for the same work. Story count stays at or above baseline, the
gate stays green, no leaks or short-lived spikes, no jank tolerated -- at one
lane and at the ceiling alike, since a target met only on an idle screen is not
met.

One axis moving at the expense of another does not count, and a number won on
macOS or Linux by making Windows slower, later or smaller is not a win.
Re-measure after each round against the baseline, and close the ratchet (§3)
on the numbers the round reached.

### Code volume

- Abstract hard: functions, combinators, traits, macros. A new crate for the
  macros is fine if it keeps the code short; dense enough that a reader needs a
  map is fine, it must be short.
- One class of mechanism, one home: collapse duplicate mechanisms into one
  shared implementation before shortening either, so a reader learns one way,
  not a menu.
- Delete before compressing: unused `pub` items, dead paths, a second copy of a
  walk or helper. Remove unused `pub` items in the same commit as a minor bump.
- Respect the layers: a `use` only points down `config/ci.toml`; a new crate
  needs its row there and its README in the same commit.

### Speed

- **Process**: remove needless intervention -- forced steps, extra rounds,
  ceremonial calls, checks nobody asked for.
- **Multi-round**: improve the round loop and what passes between rounds
  (handover, steering, compaction boundary), so each round starts from what the last
  established.
- **Context compression**: the model-derived window, the fixed 90% / 20k
  threshold, summary checkpoints, tail retention, bounded tool output and their
  algorithm; the log stays append-only and the transcript is archived before a
  summary replaces older history.
- **BDD/TDD execution**: run the right level at the right time, with the right
  frequency, scope and technique. Narrow per-change stories (`gwt!` in
  `crates/<unit>/tests/`); the whole `make test` before settling; never re-run
  the world every round.

### Test time

The same wall clock as `make test`, start to last line, including the build the
gate pays for. Cut the work, never the coverage.

- **Measure at story level first**: the slowest stories and per-crate build
  split name the few minutes worth cutting; a suite waiting on one test binary,
  fixture or lock is not sped up by revisiting fast stories.
- **Remove waiting**: replace fixed sleeps, polling and retry backoff with a
  condition wait, channel or controlled clock; a timeout fails fast, it does not
  pace. A story waiting for an event waits on the event.
- **Share expensive setup**: build a repository, log, home directory, binary or
  price catalog once per test binary (fixture, `OnceLock`, seed copied on write)
  and let each story take the state it needs. Never re-walk the workspace or
  rebuild the tree per story.
- **Parallelise the suite**: a cap or serial override for one platform throttles
  the others -- `.config/nextest.toml` caps every platform for Windows process
  startup. Scope caps per platform or test group, bind ports to 0, give each
  story its own temp directory, split a long-tail binary into parallel groups.
  Keep a global lock only for a shared machine resource.
- **Compile less for the gate**: fewer test-only crates and targets, lighter
  test dependencies, nothing generated on the rebuild path, one shared build.
  Time the gate warm and from a build; it pays both.
- **Never buy time with coverage**: no story deleted, skipped, ignored,
  weakened or left out of the gate; no timeout shortened until a loaded machine
  flakes. Add needed stories first; keep the passed count at or above baseline.

### Startup

The launch path does only what the first frame needs; the rest is a promise kept
by the loop.

- **Paint first, then load.** The first frame is the screen the person can act
  on; an early blank terminal is not it. Config, log restore, index, catalogs,
  git state and price data either arrive before the first frame because it
  cannot be drawn without them, or load on a worker after it.
- **Read the tail, not the world.** Reopening restores the screen from the
  index or snapshot instead of replaying the whole log, scanning the whole tree
  or re-validating every entry; a normal launch skips work only broken or fresh
  state needs.
- **One process, one pass.** No extra shell-out, duplicate version/config probe
  or repeated directory walk before the first frame. Cache, invalidate by
  timestamp, run independent work concurrently.
- **Measure cold and warm.** Cold after a rebuild, warm from cache, and reopen of
  an existing log, each stated separately. A startup win that moves work onto
  the first keypress or first row has only moved the wait and fails smoothness.

### Prompt

Release a strong model's own capability instead of scripting it; mini-swe-agent
and freehand show the shape: one loop, one general tool where one will do, a
purely descriptive runtime statement, and the model decides the rest. Every
departure answers a measured failure, not a fear.

- **Describe the runtime, never prescribe the strategy.** It says what the loop
  is, where the work stands, what the policy allows, where conventions live
  (`AGENTS.md`, `.agents/skills/*/SKILL.md`) and how an answer ends. It carries
  no plan, move list, workflow, reading strategy or reminder; conventions are
  named by path, read when the task calls for them, never pasted into the
  prefix. Keep the statement byte-stable for the life of a log.
- **Two fixed profiles, chosen by row kind.** Normal (`a`/`i`) rows port FreeHand
  verbatim: FreeHand's prompt, editable `transcript.json`, product tools plus
  bash, a status line after every turn, and a reply without tools as the end.
  Oneshot (`o`) rows port mini-swe-agent verbatim: one bash tool, JSON
  observations, format-error retries and the submission sentinel. Measure each
  profile separately; never reintroduce hidden round nudges, mode switches or
  automatic ceiling continuations.
- **Give the model an editable transcript and one explicit compression
  checkpoint.** The model may rewrite what it carries; at the fixed 90% / 20k
  line the runner writes one structured summary, keeps the newest tail and
  archives the old transcript. After each turn the model sees one short status
  line -- turn, context size, tokens with the cached share, cost, elapsed --
  appended last so every earlier byte stays cached. A finished row travels as
  one handover line.
- **Keep the tool surface small and the loop honest.** One general tool (`bash`)
  where it will do; each tool description is a sentence. Results return verbatim
  within a bound: output truncated once at the wire edge (head and tail, full
  text in the log), never rewritten between rounds. An error to the model names
  the fault and the shape of a valid call, not the procedure around it. The
  ending is unambiguous: a reply calling no tool ends the row, or an explicit
  finish call where the protocol requires one.
- **Guarantee in the runtime what the prompt would otherwise ask for.**
  Budgets, round limits, timeouts, retries, the sandbox, bounded output, a safe
  summary fallback and an honest bill belong in the loop. A nudge added after a
  failed run is in the wrong place: remove the failure or enforce the guarantee.
  A prompt rule is paid every turn and cannot be trusted to hold.
- **Measure a prompt change against the baseline.** Compare rounds, outcome,
  token cost, cache-hit share and wall time before and after. The shortest prompt
  that gets the same result wins: delete a sentence and show it was needed before
  adding one. Keep facts the model cannot see; drop sentences that tell a strong
  model how to think.

### Resources

- No leaks and no transient spikes: stream rather than buffer whole, bound a
  result once at the wire edge, release caches and buffers when a row settles,
  do not walk a tree or copy a file for a command that does not need it.
- Measure peak and steady: a lower average with a higher peak has not passed.

### Smoothness

- Nothing on the UI thread waits on git, disk, the network or a model.
- Cache row layout, update incrementally, run clocks at whole seconds, redraw
  only what changed.
- A keypress paints before anything else is done.
- **Input is more than a cursor move.** A `j` through the list is one key of one
  mode; the stall a person feels while the fleet runs is a keystroke in the
  draft (edit, wide glyphs, a long word wrapped at the caret), a paste or a
  burst of keys inside one frame, a scroll and a mouse wheel, and a resize. Read
  the tail of each: a keystroke that only moves the cursor has no editor, no
  layout and no draft write behind it, so a key-to-screen number from `j` alone
  does not stand for typing.
- **A burst drains in one frame, not one frame each.** Time N keys arriving
  inside one frame: they coalesce into one redraw and the last key's key-to-
  screen is the reading. Count the keys still pending and how long the queue
  took to empty, so a backlog behind the fleet is a number, not a feeling.

### Concurrency

One line in flight is the easy case; the ceiling is eight (`MAX_LANES`), and a
number won at one lane has not been measured. Hold every axis at the ceiling,
not throughput alone.

- **The glass does not multiply with the fleet.** Eight live lanes each on a
  clock of their own is eight redraws where one will do; coalesce a frame that
  several rows changed and key the redraw on what the glass shows, not on who
  wrote. Frame time and dropped frames at 8 lanes stay at the 1-lane reading.
- **The keyboard never queues behind the fleet.** Key-to-screen latency is read
  at 8 lanes and reported as p99: a person typing while eight rows stream is
  the case the target is for. Read it for the keys of §2 Smoothness -- a draft
  keystroke, a paste burst, a scroll -- not for a cursor move alone, and read
  the dropped frames beside it: a frame that never drew is the stall the p99
  of a drawn frame hides.
- **One shared cost, named.** The log append, the index, the git fact cache,
  the queue and the line-claims lock are each taken per row, per round or per
  frame; measure the wait on each at 8 lanes rather than guessing. Selection
  and the claim stay one act, and a claim follows its row when it changes line.
- **Fairness is measurable.** State the longest wait from ready to claimed at 8
  lanes: a line with work waits a bounded time, and one busy line cannot hold
  the gate while the others starve.
- **Per-lane cost stays flat.** RSS, handles, threads and log bytes added per
  lane do not grow with the lane count; a cache shared across lines (launch
  scope, worktree roots, catalogs, plans) is read, never rebuilt per lane.
- **Cache-hit share is read at 8 lanes.** Interleaved lines evict each other's
  prompt prefix at the provider, so a share read from one line does not stand
  for a fleet: report cached share per lane and across them.
- **The curve is the reading.** Report lanes 1/2/4/8 as a curve with the core
  count beside it, on each platform. Flattening is a host limit to state; a
  1-lane win bought with an 8-lane regression is not a win.

### Token cost

- **Raise the cache-hit share**: keep a byte-stable prefix, append rather than
  rewrite, keep the compaction seam deliberate and archived, keep volatile text
  (status line, timestamp) at the end.
- **Reduce upload**: send less history, bound tool output tighter, carry a
  finished row as one handover line instead of replaying its rounds.
- **Reduce download**: prompt for concise answers and fewer ceremonies, no
  prescribed plan or move list, close a row when the work is done.

### JSONL log size

- Keep the log append-only; replay projects settled rows to handovers, never edits the source.
- Pack large text, store references instead of duplicating blobs, keep the index
  separate; each entry carries only what a reader needs.
- Compare bytes for the same work, not a log that now records less.

### Windows

Windows is a shipped platform, not an afterthought; its process start, git and
filesystem calls are the slowest of the three, so hold and measure the same
targets there.

- **Batch git and process work.** A `CreateProcess` costs tens of milliseconds
  and Git for Windows adds shell startup and index refresh on every call; a
  per-row, per-key or per-frame git probe is a visible wait. Prefer one git call
  that answers everything (one `status --porcelain=v2` plus `rev-parse`), cache
  it, invalidate by timestamp, and keep git off the startup path and UI thread.
- **Pay nothing before the first frame.** Antivirus scans fresh binaries and
  files, directory walks are slower, and a rebuild or version/config probe costs
  more than elsewhere. Do one pass, cache it, defer the rest to a worker.
- **Scope platform overrides, never lift Windows limits.** When Windows forces a
  setting -- `.config/nextest.toml` runs every platform at `test-threads = 2`
  because Windows child starts hit `STATUS_DLL_INIT_FAILED` -- put the cap behind
  a Windows-only override or test group rather than throttling every platform,
  and never raise the Windows cap to chase a Unix number. Keep `cfg(windows)`
  and `cfg(unix)` branches small and covered on the side that runs them.
- **Paths, shells and handles differ.** Case-insensitive directories, long-path
  limits, `\` separators, `PATHEXT`/`.exe`, CRLF, `USERPROFILE` and `APPDATA`
  beside `HOME`, no `fork`, no POSIX signals, and a rename over an open file
  fails. Build paths with `Path`, close handles before rename or delete, quote
  for `cmd` as well as a POSIX shell, write the Windows spelling of a path or
  line ending in the story that depends on it.
- **Do not buy a number with Windows.** No story deleted, skipped, ignored or
  hidden behind `cfg(not(windows))` for a code-volume or test-time target; a
  Windows failure is a failure, not a quirk.

## 3. Close the ratchet

A number reached in one pass is a report until something holds it. Every axis
that moved lands a budget in `config/ci.toml` in the same commit, and
a check that reads it runs in `make lint` (wire it through `config/targets.mk`;
`ci/` is a replaced subtree, so the project's own checks live beside
`scripts/`). A budget with no check is a comment.

- **Budget the number reached, never the aspiration.** The ratchet sits at or
  just above the after reading on that host, so it holds and only tightens. A
  target that was missed gets no budget; say why it was missed instead.
- **Relax only with a reason in the same commit.** A quote in the commit
  message and a line in `docs/perf.md` saying what moved and by how much;
  otherwise a slow pass quietly raises the ceiling it was supposed to pass.
- **A nightly-only gate is not a ratchet.** `make perf-check` runs at night on
  one platform, so an axis budgeted only there is unguarded on the others and
  on every pull request. The lint-time check must run on every platform;
  timing taken on a shared runner carries its own ceiling, and a reading that
  only exists on one platform (see §5) is a gap, not a pass.
- **Keep the meter honest.** Each budget names the command, the platform and
  the workload (log bytes, lines, lanes) it was taken with, in
  `docs/perf.md`, so the next pass compares like with like.

## 4. Code volume: production lines down, tests up

One number for the tree makes the two halves fight: `make size` counts
significant lines across `crates/` with the tests in, so halving it means
deleting the stories §1 requires. Count the two apart and give them opposite
directions:

- **Production lines** (code outside `tests/` and outside any `#[cfg(test)]
  mod tests`): fall by half. This is the number the budget in
  `config/ci.toml` and the halve target are about, and the only one an
  abstraction has to earn.
- **Test lines**: no ceiling, no budget. They may rise as far as the stories
  need; a pass that shrinks them to win the total has bought a line count with
  coverage. Story count stays at or above baseline either way.
- **Print both** in `make size`'s reading (project-owned count if the shared
  report cannot split it) and in `docs/perf.md`'s table: baseline and after,
  two rows, two directions. A single combined figure in the report is
  incomplete.

## 5. One meter per axis and platform

Every axis is read on every platform it ships on. `None` is unmeasured, and a
platform row that is `None` means the target was not reached, not that it was
met on the three that ran.

| Axis | Linux | macOS | Windows |
|---|---|---|---|
| Code volume | `make size` split (§4) | same | same |
| Hot path, smoothness | `make perf` / `make perf-check` | same | same, `cargo bench` on Windows |
| Startup, resources | `scripts/startup-bench.py` | same | **`None`** (see below) |
| Token cost | `scripts/token-cost.py <log>` | same | same |
| JSONL size | `wc -lc` over the same recorded work | same | same |
| Concurrency, lanes 1/2/4/8 | lane ladder per §2, core count stated | same | same |
| Test time | `time make test` | same | same, medians of warm runs |
| Checks | `make lint` | same | same |

`scripts/startup-bench.py` is POSIX only: it drives the terminal through
`pty.openpty`, sizes it with `termios` and counts handles with `lsof`. A
Windows reading needs its own meter -- a ConPTY launch timed to the first frame
the person can act on, and a job object for RSS and open handles -- and until
that exists Windows startup and resource use are unmeasured.

- **Build the missing meter first**, then record it as the baseline: an axis
  marked `None` in §1 is the first thing the pass builds.
- **Fix the workload before comparing.** Reopen and RSS grow with the log, so
  a startup, resource or JSONL number carries the log bytes, entry count and
  lane count it was taken with. A smoothness, resource or token reading taken
  at one lane is not the fleet's; the ladder is the sample.
- **Repeat, alternate, take the median.** At least three runs, alternating
  baseline and after builds where both exist, and report the spread; one
  reading with the first run quietly dropped is not a measurement.

## 6. Docs, glossary and tests in the same change

- Update every claim the change moves per `AGENTS.md`, including
  `docs/architecture.md`, `docs/roadmap.md`, and `docs/perf.md` with the before
  and after number, command and platform/sample for every axis, test time
  included, and the lane ladder beside each smoothness, resource and token row;
  ADR (`scripts/adr new "Title"`) for each mechanism change.
- **Glossary** (`docs/glossary.md`) keeps up with the code: remove every term no
  longer used, add every new term and every term a reader must know, one word
  for one thing. When an ecosystem word would import a claim PEARL does not
  make, say what replaced it and why. A term in the tree with no glossary entry,
  or an entry with no term in the tree, leaves the change unfinished.
- **Tests**: add the stories the change needs. A story asserts what the person
  observes, fails without the feature, and has one `when`; cover each new meter
  and changed mechanism. A faster suite keeps every story and assertion: prove a
  test-time change with the before and after command, sample and count, not a
  smaller run.
- `make lint` and `make test` are green before the row settles.

## 7. Report the comparison

Give the baseline and the after number for every axis, with the command that
produced each; for test time state the sample, the passed count and whether
nextest ran. A target that was missed says its number and why; a target without
a measurement was not reached.
