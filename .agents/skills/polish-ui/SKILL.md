---
name: polish-ui
description: Audit and iteratively polish a keyboard-driven UI interaction surface -- routing, focus, targeting, drafts, overlays, pickers, rendering and edge cases -- one tested commit at a time without regressing speed, resources or token cost.
---

# Polish the interaction surface

Use when the task asks to find and fix UI interaction bugs, rough edges, surprising
focus, lost drafts, overlay mistakes, or UX regressions in a keyboard-driven
interface. Treat it as a loop: audit the whole matrix, prove each defect with a
test, make the smallest fix, update the words that moved, commit, and repeat.

## 1. Anchor in the user's real work

Write down the user and context in one paragraph before inspecting code. For a
coding TUI:

- The user is keyboard-first, lazy about ceremony, and protective of flow. Losing
  typed words or focus is worse than an extra key.
- Work is concurrent: several lines or tasks run at once, and the user switches
  between them without stopping the others.
- The tree is a git superproject with submodules; the launch root may be the
  superproject or a submodule. Never make the user think about topology until
  they must.
- The UI thread must stay instant: no git, disk, network or model call on a
  keypress.

If the user has not supplied such a scenario, derive one from the product and
keep it fixed for the pass.

Apply four flow-protection tests to every interaction:

1. **No lost input.** Typed words and staged pictures survive a refusal, a row
   settling, a list closing or a put-down draft.
2. **No surprise.** Focus moves only when the action requires it; markers show
   where new work will actually land; nothing merges or undoes silently.
3. **Fewer keys, no ambiguity.** The common path is one key; defaults are lazy;
   an unsupported action refuses at the key instead of silently doing something
   else.
4. **Read-only until it matters.** Opening a list, reader or picker must not
   invent state or change the queue; every action leaves visible feedback.

## 2. Contracts first, opinions second

Read before editing:

- `AGENTS.md`, `docs/keys.md`, `docs/architecture.md`, `docs/glossary.md`, and
  relevant `docs/decisions/*.md`.
- The current test file for the surface and nearby story tests.
- The code at each layer: key normalization and routing, command acceptance,
  focus/target resolution, state mutation, drawing and caches.

Make a short contract list: which keys are intentionally silent, which refusals
keep a picker or list open, what `C-c`/`q`/`Esc` mean, how `a`/`i` place rows,
what may mutate a queue, and what must never create a line. Never "fix" a
documented deliberate behavior; if one must change, update its ADR, docs and
tests explicitly.

## 3. Sweep the whole interaction matrix

For every row below ask four questions: what does this key do, what changes in
state, what reaches the glass, and what happens on refusal, repeat, resize, empty
input or a hidden target? Record only reproducible defects.

### A. Key routing and chords

- Every printed key exists; every working key is printed; help, CLI help and
  docs agree.
- Bare vs Ctrl/Alt/Super/Meta/shift and IME; resolve the style map
  (Plain/Vim/Emacs) at the edge.
- Prefixes (Emacs `C-x`, Vim pending `g`) cancel on unrelated keys and never
  fall through to product actions.
- Early returns and mouse wheel clear half-typed chords.
- Overlays own their keys; "any other key closes" is exact; modifier variants
  do not trigger overlay commands.
- Arrows/Home/End/PageUp/PageDown remain available where documented.
- Mouse wheel scrolls only designated panes, closes a modal first, and never
  moves focus or acts as a click.

### B. Focus, targeting and views

- Separate cursor row, focused visible row, default/active line, and the actual
  landing target for a new row.
- Filtered-out rows are not action targets; a hidden row's report is not shown.
- Switching All/Running keeps the cursor on its row/line if visible, else the
  first visible row; an empty view has nothing actionable.
- Opening a picker, view or overlay is read-only: no default line invented, no
  queue revision bump.
- Picker navigation wraps/pages/jumps; Enter acts on the highlighted row; an
  empty chosen line remains visible after selection.
- Moving rows changes membership only; running rows refuse; same-row is a no-op;
  refusals leave the picker open.
- Fork/new-line rules: lazy names and worktrees, busy auto-fork, cautious mode,
  and submodule routing precedence.

### C. Drafts, questions and media

- Human-typed rows stay held until released; resume never releases held-typed
  rows.
- Aimed commands only target rows that accept them; refusal happens at the key
  and keeps words and pictures.
- When a row settles or changes state under a draft, keep the words, keep the
  draft, and explain the refusal.
- A put-down draft is inert to paste, completion, picture keys and product keys.
- Staged pictures never clone bytes; labels renumber; a bad label keeps the
  picker armed with retry text; Esc/other-key behavior is exact.
- Empty clipboard and missing clipboard tool produce honest, distinct messages.

### D. Overlays, readers and pickers

- Overlays are exclusive; define the close/cancel keys and the "any other key"
  path.
- Store drawn page/total from the frame that reached the glass; clamp before
  applying a delta and after; a resize must not swallow the first move.
- Opening or closing clears cached totals, offsets and stale notices.
- Long lists cap with a truthful count; tiny or zero heights do not panic or
  hide the only action.
- Picker filters handle modifiers, no-match states and refusals; a refusal stays
  visible when the picker is reopened.

### E. Queue and state integrity

- Reads never mutate: no `DerefMut`, no default creation, no revision bump, no
  whole-row or line clones just to inspect.
- One queue, one lock, one source of truth for placement and transitions; UI
  and core `Verb::accepts` agree.
- Per-line serial behavior and cross-line concurrency stay unchanged.
- Superproject/submodule: no gitlink staging, fail clearly if the launch root is
  not a repo top level, lazy worktrees.

### F. Rendering and feedback

- Markers mean exactly one thing (`*` = landing target, `›` = cursor row); no
  stale active-line marker.
- A retitle, state change or notice change never leaves old words on a
  same-size screen.
- Wide glyphs clear covered trailing cells; truncation and padding preserve the
  grid.
- An empty queue, line or group has useful copy and never fabricates work.
- Notices name the exact target and clear when the action or prompt is
  superseded.
- Counts and denominators match what is actually shown.

## 4. Protect performance, resources and token cost

Every fix must leave these untouched or better:

- No UI-thread wait on git, disk, network or model.
- No per-frame allocations or clones. Prefer borrows and read-only accessors
  (`with_task`, `has_line`, `default_line_if_any`); key list caches on revision,
  scope, width and clock; never rebuild view-id vectors each tick.
- Never clone image bytes or large staged payloads.
- No hidden extra model call; keep prompts, help and notices short; do not add
  verbose text to the system path.
- A read-only cache-key test belongs wherever a read path is added, asserting the
  queue revision did not change.

If the clean fix seems to need a clone, add a read-only core accessor instead and
prove it.

## 5. One defect, one test, one commit

1. Reproduce as a failing test before editing. UI behavior goes in
   `crates/pearl-ui/tests/queue-interaction-tests.rs` (or the surface's own test
   file), using `gwt!` and `rstest` where the repo's conventions call for them.
   Core state goes in `crates/pearl-core/tests/`; product-level flows in
   `crates/pearl/tests/`.
2. Assert what the person observes: rendered line, mode, notice, focus, draft
   preserved, picker still open.
3. Fix at the single source of truth, not with one-off key checks.
4. Run the single test, then the whole binary (Rust test filters take only one
   argument), then adjacent suites.
5. Format touched Rust with `rustfmt --edition 2024`.
6. Commit only that fix and only the paths you changed. Never `git add .` or
   `git commit -a` when other work lines may share the tree.
7. If a promise moved, update every copy in the same commit: in-app help, CLI
   help, `docs/keys.md`, `docs/architecture.md`, `docs/glossary.md`, an ADR when
   the mechanism changes, and `README.md` plus `README.zh-CN.md` together and
   section-for-section.

If a suspicion cannot be reproduced and no contract requires a change, leave it
alone and report it as unverified rather than inventing a patch.

## 6. Verification recipe

Run from the repo root:

```sh
git status --short
make lint
make test
cargo test -p pearl-ui --test queue-interaction-tests
cargo test -p pearl-ui --test contract-tests
cargo test -p pearl-ui --test gwt-tests
cargo test -p pearl-core --test queue-tests
```

Start long suites detached (log file plus exit file) and poll them; never let a
30-second tool timeout kill a run. Quote shell text containing backticks. On
macOS, in-place `sed` is `sed -i ''`. Finish only when lint is green, the full
suite is green, and the working tree is clean.

## 7. Where this codebase hides bugs

Queue-panel mental model:

- `App::target_line_if_any()` is the landing target for new tasks, line-picker
  marking, forking and submodule routing. Never mark or route from a stale
  `active_line`.
- `App::focused()` respects `focus_scope()`; the Running view hides rows that are
  not running, so a hidden row is never an action target.
- `Queue::default_line_if_any()`, `has_line()` and `with_task()` are read-only.
  Only mutating queue methods may create `main` or bump the revision.
- Drawers cache what actually reached glass: `read_page`/`read_total`,
  `help_page`/`help_total`, `telemetry_page`/`telemetry_total`. Clamp against
  those before and after every scroll move.
- Drafts distinguish held human input, aimed commands and a put-down draft.
  `Verb::accepts` is the core truth for which row states accept which command.

Use these as high-yield inspection points, not as an assumption that they are
already fixed:

- `crates/pearl-ui/src/app/keys.rs` -- route order, modifier guards, chords,
  mouse handling, draft and input handling.
- `crates/pearl-ui/src/app/mod.rs` -- `focus_scope`, `focused`,
  `target_line_if_any`, `display_line`, `carry_cursor`, mode and overlay state.
- `crates/pearl-ui/src/app/picker.rs` -- line picker, row moves, fork and
  submodule routing, view switches.
- `crates/pearl-ui/src/view.rs`, `surface.rs`, `paint.rs` -- list caches,
  markers, overlay cache freshness, wide glyphs.
- `crates/pearl-core/src/queue.rs`, `verb.rs` -- read-only access, revisions,
  `Verb::accepts`, view ordering.
- `crates/pearl-ui/src/app/status.rs`, `telemetry.rs` -- drawer caches, scroll
  clamps, help and CLI text.
- `docs/keys.md`, `docs/architecture.md`, `docs/glossary.md`, `README*.md` --
  drift from working keys.

High-yield failure patterns seen in practice:

- wheel events not clearing modal or picture state; half-typed chords leaking
  into overlay scroll;
- modified symbols or Tab triggering commands; advertised Vim page keys missing;
  Emacs prefix completions falling through;
- a picker opened on an empty queue creating a line, or selecting an empty line
  leaving it hidden behind an old filter;
- row or count reads cloning or bumping revision; a reader opening on a
  filtered-out row;
- scroll offsets cached against an older width or height; first move swallowed
  after resize;
- a refusal dropping typed words or pictures instead of keeping them retryable;
- stale `active_line` markers after routing changes; empty line groups omitted
  from the All view;
- wide glyphs leaving stale cells; notices or help text surviving a state change.

## 8. Definition of done

- Each changed behavior is pinned by a test that failed before the fix.
- No intentional contract changed silently.
- Help, docs, glossary, ADRs and both READMEs match the new behavior.
- Lint and full tests pass; no revision bump, clone, allocation or UI-thread wait
  regressed.
- Fixes are separate commits; the working tree is clean.
- The final answer lists each defect, its user impact, the fix, its test and
  commit.
