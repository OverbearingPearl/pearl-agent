---
name: halve
description: Re-establish the baseline from the current state, then halve code volume, latency, startup time, resource use, jank, token cost, the JSONL log and `make test` time on every platform, Windows included, with docs, glossary and tests updated in the same pass.
---

# Halve the system

Use when the task asks for a whole-system efficiency pass: half the code, half
the cost, half the startup wait, half the test time, half the resources, twice
the speed and smoothness, a smaller log. Every axis is a promise with a number
behind it, not a direction. The promise holds on Windows as well as on macOS
and Linux; a Windows user must not pay for a Unix win.

## 1. Re-establish the baseline first

Measure the tree as it stands now. Do not trust an older report or a remembered
number. Record the command and the number for each axis:

- **Code volume**: tracked lines, files and per-crate lines; `make size` for
  what each module costs and repeats, plus
  `git ls-files '*.rs' | xargs wc -l` grouped by crate.
- **Speed**: `ttft`, `tpot` (`gen_ms / down`), whole-answer time and rounds per
  row, from `Cost` in the log and the telemetry the surface reads. State the
  sample rows. `None` is unmeasured, never zero. `make perf` prints the hot
  path means.
- **Startup**: from process start to the first frame the person can act on --
  a cold launch, a warm launch, and a reopen or resume of an existing log --
  with the wall time of the same tree and the launch path's own phase marks
  when it has them. State the sample, the build and the tree; `None` is
  unmeasured, never zero.
- **Resources**: steady and peak RSS, open handles, spikes while a row runs and
  across a reopen or a long idle.
- **Smoothness**: key-to-screen latency, frame time and dropped frames while
  rows run; no key may wait behind git, disk or the model.
- **Token cost**: `up`, `down`, `cached` and the cache-hit share per row and
  per round, from the log.
- **JSONL size**: bytes and entry count for the same recorded work, and the
  index and state journal beside it.
- **Checks**: `make lint` state.
- **Test time**: `time make test` -- wall time and passed count on the same
  host after a warm build, with the sample stated (median of repeated runs; say
  whether nextest ran). Name the slowest stories and the per-crate split from
  `cargo nextest run --workspace --timings` so the baseline points at the few
  minutes that can actually be cut. Record build time separately from test time
  when the gate spends most of its minutes compiling.
- **Platforms**: take each axis per platform where it differs -- Windows beside
  macOS and Linux -- and write the platform and sample next to every number.
  Windows git, process starts, filesystem metadata and antivirus scans cost
  more, so a Unix reading does not stand in for a Windows one.

If an axis has no meter yet, build the smallest reading first and put it in the
baseline. Keep the baseline in a scratch note; every later number is read
against it.

## 2. Targets, all at once

1. **Code volume −50%**.
2. **Speed +50%**: `ttft`, `tpot`, whole-answer time, and anything else the
   work waits on.
3. **Test time −50%**: `make test` from start to the last line, with the story
   count no lower than the baseline and the whole gate still green.
4. **Startup −50%**: cold launch, warm launch and reopen, from process start
   to the first frame the person can act on.
5. **Resource use −50%**: no memory leaks, no short-lived spikes, a low level
   kept throughout.
6. **Smoothness +50%**: no jank is tolerated at all.
7. **Token cost −50%**.
8. **JSONL log smaller**: cut its size further for the same work.

One axis moving at the expense of another does not count, and a number won on
macOS or Linux by making Windows slower, later or smaller is not a win.
Re-measure after each round of change and compare against the baseline.

### Code volume

- Abstract hard: functions, combinators, traits, macros. A new crate for the
  macros is fine if that is what keeps the code short. The code may become
  dense enough that a reader needs a map; it must be short.
- One class of mechanism, one home. Do not let the same kind of mechanism be
  scattered around with several shapes. Collapse duplicate mechanisms into one
  shared implementation before shortening either, so a reader learns one way,
  not a menu.
- Delete before compressing: unused `pub` items, dead paths, a second copy of a
  walk or a helper. Remove unused `pub` items in the same commit as a minor
  bump.
- Respect the layers: a `use` only points down `config/ci.toml`; a new crate
  needs its row there and its README in the same commit.

### Speed

Means include, but are not limited to:

- **Process**: remove needless intervention -- forced steps, extra rounds,
  ceremonial calls, checks nobody asked for.
- **Multi-round**: improve the round loop and what passes between rounds
  (handover, steering, fold boundary), so each round starts from what the last
  established.
- **Context compression**: fold policy, seam stability, tail budget, bounded
  tool output and the algorithm behind them; a fold is a projection, never a
  second model call.
- **BDD/TDD execution**: run the right level at the right time, with the right
  frequency, scope and technique. Narrow per-change stories (`gwt!` in
  `crates/<unit>/tests/`); the whole `make test` before settling; never re-run
  the world every round.

### Test time

The same wall clock as `make test`, from start to the last line, including the
build the gate pays for. Cut the work, never the coverage.

- **Measure at story level first**: the slowest stories and the per-crate build
  split name the few minutes worth cutting. A suite that waits on one test
  binary, one fixture or one lock is not made faster by revisiting the fast
  stories.
- **Remove waiting**: replace fixed sleeps, polling loops and retry backoff with
  a condition wait, a channel or a controlled clock; a timeout is for failing
  fast, not for pacing. A story waiting for an event waits on the event.
- **Share expensive setup**: build a repository, log, home directory, binary or
  price catalog once per test binary (fixture, `OnceLock`, seed copied on write)
  and let each story take the state its assertion needs. Never re-walk the
  workspace or rebuild the same tree per story.
- **Parallelise the suite**: read the scheduler before the code. A thread cap or
  serial override chosen for one platform throttles the others -- this repo's
  `.config/nextest.toml` runs every platform at `test-threads = 2` for Windows
  process startup; scope such a cap per platform or per test group, bind ports
  to 0, give each story its own temp directory, and split a binary whose long
  tail serialises the run into groups that can go side by side. Keep a global
  lock only where the story claims a shared machine resource.
- **Compile less for the gate**: fewer test-only crates and targets, lighter
  test dependencies, nothing generated on the gate's rebuild path, one shared
  build. Time the gate warm and from a build; it pays both.
- **Never buy time with coverage**: no story deleted, skipped, ignored,
  weakened or left out of the gate; no timeout shortened until a loaded machine
  flakes. Add the stories the change needs first, and keep the passed count at
  or above the baseline.

### Startup

The same number as speed, read from process start: the launch path only does
what the first frame needs, and the rest is a promise kept by the loop.

- **Paint first, then load.** The first frame is the screen the person can act
  on; a blank terminal drawn early is not it. Config, log restore, index,
  catalogs, git state and price data either arrive before the first frame
  because the frame cannot be drawn without them, or load on a worker after
  it.
- **Read the tail, not the world.** Reopening restores the view the screen
  shows from the index or snapshot instead of replaying the whole log, scanning
  the whole tree or re-validating every entry. A normal launch skips work only
  a broken or fresh state needs.
- **One process, one pass.** No extra shell-out, duplicate version or config
  probe, or repeated directory walk before the first frame. Cache what was
  computed, invalidate by timestamp, and do independent work concurrently.
- **Measure cold and warm.** Cold after a rebuild, warm from cache, and reopen
  of an existing log, each stated separately. A startup win that moves work
  onto the first keypress or the first row has only moved the wait, and fails
  the smoothness target.

### Prompt

Write the prompt to release a strong model's own capability instead of scripting
it. mini-swe-agent and freehand show the shape: one loop, one general tool where
one will do, a purely descriptive runtime statement, and the model decides the
rest. Treat that as the default; every departure answers a measured failure, not
a fear.

- **Describe the runtime, never prescribe the strategy.** The statement says
  what the loop is, where the work stands, what the policy allows, where the
  project keeps its conventions (`AGENTS.md`, `.agents/skills/*/SKILL.md`) and
  how an answer ends. It carries no plan, move list, workflow, reading strategy
  or reminder. Conventions and skills are named by path and read when the task
  calls for them, never pasted into the prefix. Freehand's system prompt is
  seven descriptive lines; the model fills the rest. Keep the statement
  byte-stable for the life of a log.
- **Let the model manage its own context; keep only a meter at the tail.** The
  model may rewrite what it carries; a fold is a projection, never a second
  model call. After each turn it sees one short status line -- turn, context
  size, tokens with the cached share, cost, elapsed -- appended last so every
  byte before it stays cached. A finished row travels as one handover line.
- **Keep the tool surface small and the loop honest.** One general tool
  (`bash`) where it will do; each tool description is a sentence. Results come
  back verbatim within a bound: output is truncated once at the wire edge (head
  and tail, the full text kept in the log), never rewritten between rounds. An
  error to the model names the fault and the shape of a valid call, not the
  procedure around it. The ending is unambiguous: a reply that calls no tool
  ends the row, or an explicit finish call where the protocol requires one.
- **Guarantee in the runtime what the prompt would otherwise have to ask for.**
  Budgets, round limits, timeouts, retries, the sandbox, bounded output, a safe
  fold fallback and an honest bill belong in the loop. A nudge or reminder
  added after a failed run is in the wrong place: remove the failure from the
  request or enforce the guarantee. A prompt rule is paid on every turn and
  cannot be trusted to hold.
- **Measure a prompt change against the baseline.** Compare rounds, outcome,
  token cost, cache-hit share and wall time before and after. The shortest
  prompt that gets the same result wins: delete a sentence and show it was
  needed before adding one. Keep facts the model cannot see; drop sentences
  that tell a strong model how to think.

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

### Token cost

Means include, but are not limited to:

- **Raise the cache-hit share**: keep a byte-stable prefix across requests,
  append rather than rewrite, keep the fold seam stable, keep volatile text
  (the status line, a timestamp) at the end.
- **Reduce upload**: send less history, bound tool output tighter, carry a
  finished row as one handover line instead of replaying its rounds.
- **Reduce download**: prompt for concise answers and fewer ceremonies, no
  prescribed plan or move list, close a row when the work is done.

### JSONL log size

- Keep the log append-only and folded as a projection, never edited.
- Pack large text, store references instead of duplicating blobs, keep the
  index separate, and make each entry carry only what a reader needs.
- Compare bytes for the same work, not a log that now records less.

### Windows

Windows is a shipped platform, not an afterthought. Its process start, git and
filesystem calls are the slowest of the three, so it is where a change aimed at
macOS or Linux quietly shows the person a stutter. Hold the same targets there
and measure them there.

- **Batch git and process work.** A `CreateProcess` costs tens of milliseconds
  and Git for Windows adds shell startup and index refresh on every call; a git
  probe per row, per key or per frame that looks free on Unix is a visible wait
  on Windows. Prefer one git call that answers everything (for example one
  `status --porcelain=v2` plus `rev-parse`), cache the answer, invalidate by
  timestamp, and keep git off the startup path and the UI thread.
- **Pay nothing before the first frame.** Antivirus scans fresh binaries and
  files, directory walks over many small files are slower, and a rebuild or a
  version/config probe costs more than it does elsewhere. Do one pass, cache it
  and defer the rest to a worker; a startup win that only moves work onto the
  first keypress fails smoothness on Windows.
- **Scope platform overrides, never lift Windows limits.** When Windows forces
  a setting -- this repo's `.config/nextest.toml` runs every platform at
  `test-threads = 2` because Windows child starts hit `STATUS_DLL_INIT_FAILED`
  -- put the cap behind a Windows-only override or test group instead of
  throttling every platform, and never raise the Windows cap to chase a Unix
  number. Keep `cfg(windows)` and `cfg(unix)` branches small and covered on the
  side that runs them.
- **Paths, shells and handles differ.** Case-insensitive directories, long-path
  limits, `\` separators, `PATHEXT`/`.exe`, CRLF, `USERPROFILE` and `APPDATA`
  beside `HOME`, no `fork`, no POSIX signals, and a rename over an open file
  fails. Build paths with `Path`, close handles before rename or delete, quote
  for `cmd` as well as a POSIX shell, and write the Windows spelling of a path
  or line ending in the story that depends on it.
- **Do not buy a number with Windows.** No story deleted, skipped, ignored or
  hidden behind `cfg(not(windows))` to reach a code-volume or test-time target;
  a Windows failure is a failure, not a quirk. Report the Windows sample and
  platform beside the others, and say `None` when it was not measured.

## 3. Docs, glossary and tests in the same change

- Update every claim the change moves: `README.md` and `README.zh-CN.md` in
  sync, section for section, same commit; `docs/architecture.md`;
  `docs/roadmap.md`; `docs/perf.md` with the before and after number, command
  and sample for every axis, test time included; an ADR (`scripts/adr new
  "Title"`) for each decision that changes a mechanism.
- **Glossary** (`docs/glossary.md`) keeps up with the code: remove every term
  no longer used, add every new term and every term a reader must know, one
  word for one thing. When the ecosystem's word would import a claim PEARL
  does not make, say what replaced it and why. A term in the tree with no
  glossary entry, or an entry with no term in the tree, leaves the change
  unfinished.
- **Tests**: add the stories the change needs. Stories use `gwt!` from
  `pearl-gwt` in `crates/<unit>/tests/`; a product-level promise gets a story
  in `crates/pearl/tests/`. A story asserts what the person observes, fails
  without the feature, and has one `when`. Cover each new meter and each
  mechanism you changed. `rstest` stays for fixtures and `#[case]` tables.
  A faster suite keeps every story and its assertion: a test-time change is
  proved by the before and after command, sample and count, not by a smaller
  run.
- `make lint` and `make test` are green before the row settles.

## 4. Report the comparison

Give the baseline and the after number for every axis, with the command that
produced each; for test time state the sample, the passed count and whether
nextest ran. A target that was missed says its number and why; a target
without a measurement was not reached.
