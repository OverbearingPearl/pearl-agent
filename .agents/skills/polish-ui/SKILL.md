---
name: polish-ui
description: Audit and iteratively polish a keyboard-driven UI interaction surface -- routing, focus, targeting, drafts, overlays, pickers, rendering and edge cases -- one tested commit at a time without regressing speed, resources or token cost, lifting every generic UI component into `pearl-tui` instead of keeping it in `pearl-ui`.
---

# Polish the interaction surface

Use when the task asks to find and fix UI interaction bugs, rough edges,
surprising focus, lost drafts, overlay mistakes, or UX regressions in a
keyboard-driven interface. Loop: audit the matrix, prove each defect with a
test, make the smallest fix, update the words that moved, commit, repeat.

## 1. Anchor in the user's real work

Write down the user and context in one paragraph before inspecting code
(derive one from the product if none is given, and keep it fixed). For a coding
TUI:

- The user is keyboard-first, protective of flow; losing typed words or focus is
  worse than an extra key.
- Work is concurrent: several lines or tasks run at once, and the user switches
  between them without stopping the others.
- The tree is a git superproject with submodules; the launch root may be the
  superproject or a submodule. Never make the user think about topology until
  they must.
- The UI thread must stay instant: no git, disk, network or model call on a
  keypress.

Apply four flow-protection tests to every interaction:

1. **No lost input.** Typed words and staged pictures survive a refusal, a row
   settling, a list closing or a put-down draft.
2. **No surprise.** Focus moves only when the action requires it; markers show
   where new work lands; nothing merges or undoes silently.
3. **Fewer keys, no ambiguity.** The common path is one key; defaults are lazy;
   an unsupported action refuses at the key.
4. **Read-only until it matters.** Opening a list, reader or picker invents no
   state and changes no queue; every action leaves visible feedback.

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
documented deliberate behavior; to change one, update its ADR, docs and tests
explicitly.

## 3. Sweep the whole interaction matrix

For each row ask: what does this key do, what changes in state, what reaches the
glass, and what happens on refusal, repeat, resize, empty input or a hidden
target? Record only reproducible defects.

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
- Fork/new-line rules: lazy names and worktrees, `L` as the only way to fork,
  and `a` always landing on the line under the cursor, running or not.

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

- Reads never mutate: no `DerefMut`, default creation, revision bump, or cloning
  whole rows or lines just to inspect.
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

Every fix leaves these untouched or better:

- No UI-thread wait on git, disk, network or model.
- No per-frame allocations or clones: prefer borrows and read-only accessors
  (`with_task`, `has_line`, `default_line_if_any`); key list caches on revision,
  scope, width and clock; never rebuild view-id vectors each tick. Never clone
  image bytes or large staged payloads; if a clean fix seems to need a clone, add
  a read-only core accessor and prove it.
- No hidden model call; keep prompts, help and notices short; no verbose text on
  the system path.
- A read path added gets a read-only cache-key test asserting the queue revision
  did not change.

## 5. Lift what is generic into pearl-tui

A fix that makes a piece of interaction reusable, or that matches an existing
generic helper, is not finished when the pixels move: the generic part belongs
in the `pearl-tui` repository, never copied across screens or grown inside
`pearl-ui` (ADR 140).

Ask of every fix: does this helper know about queues, rows, verbs, lines, prices
or telemetry? If not, it is a candidate for `pearl-tui` (`pearl-input` for draft
and completion). Triggers to look for while polishing:

- A component that is already general but sits in `pearl-ui`: windowed
  choosers (`pearl_tui::Chooser`), flash markers (`Flash`), column widths,
  drawer scroll caches and clamp arithmetic, list padding and truncation, mark
  and style constants, key-chord normalization, overlay close rules.
- `crates/pearl-ui/src/tables.rs`, `paint.rs`, `terminal_copy.rs`, `snapshot.rs`
  -- generic rendering, copy and frame-reading helpers that only need geometry,
  styles and text.
- Anything you are about to duplicate in a second place, or a private helper
  `pearl-keys-playground` or another screen would want.

Rules for the extraction (they are part of the same commit line):

- The generic module keeps only geometry, fitting, marks, style, host and text
  -- it depends on `pearl-terminal`, ratatui, crossterm and unicode crates,
  never on `pearl-core`, `pearl-git`, `pearl-cost` or the queue (ADR 140).
- Land the module in the `pearl-tui` checkout first, then bump this workspace's
  `pearl-tui`/`pearl-input` revision in `Cargo.toml` and `Cargo.lock`, and
  re-export it from `pearl-ui` so product code keeps its module path
  (`pub use pearl_tui::...`; see `crates/pearl-ui/src/lib.rs`).
- `pearl-ui` keeps only the product half: the `Host` impl, the queue/report
  words, the naming, and the row or line that names a defect.
- Keep the layers straight: the toolkit sits below `product` in
  `docs/architecture.md` and `config/ci.toml`; the toolkit never imports up.
- A moved behavior keeps its story: the test moves with the module, and the
  product test still proves what the person sees on PEARL's screen.
- Record a mechanism change in an ADR (`docs/decisions/`) and update
  `docs/architecture.md` and the toolkit's README list of modules.

Extracting is not a licence to add scope: do it when the fix touches that
component or the generic helper already exists. Do not open a side quest of
moving unrelated code while a defect is unproven.

## 6. One defect, one test, one commit

1. Reproduce with a failing test first: UI behavior in
   `crates/pearl-ui/tests/queue-interaction-tests.rs` (or the surface's own test
   file) using `gwt!`/`rstest` where conventions call for them; core state in
   `crates/pearl-core/tests/`; product flows in `crates/pearl/tests/`.
2. Assert what the person observes: rendered line, mode, notice, focus, draft
   preserved, picker still open.
3. Fix at the single source of truth, not with one-off key checks.
4. Run the single test, the whole binary (Rust test filters take one argument),
   then adjacent suites.
5. Format touched Rust with `rustfmt --edition 2024`.
6. Commit only that fix and the paths you changed; never `git add .` or
   `git commit -a` when other work lines may share the tree.
7. If a promise moved, update every copy in the same commit: in-app and CLI
   help, `docs/keys.md`, `docs/architecture.md`, `docs/glossary.md`, an ADR for
   a mechanism change, and both READMEs section for section.

If a suspicion cannot be reproduced and no contract requires a change, leave it
and report it unverified rather than inventing a patch.

## 7. Verification recipe

Run from the repo root:

```sh
git status --short
make lint
make test
cargo test -p pearl-ui --test queue-interaction-tests
cargo test -p pearl-ui --test contract-tests
cargo test -p pearl-ui --test gwt-tests
cargo test -p pearl-core --test queue-tests
# when a change touched the toolkit or its revision:
cargo test -p pearl-tui -p pearl-input
```

Start long suites detached (log plus exit file) and poll; never let a 30-second
tool timeout kill a run. Quote shell text with backticks; on macOS, in-place
`sed` is `sed -i ''`. Finish only when lint and the full suite are green and the
tree is clean.

## 8. Where this codebase hides bugs

Queue-panel mental model:

- `App::target_line_if_any()` is the landing target for new tasks, line-picker
  marking, forking and submodule routing; never mark or route from a stale
  `active_line`.
- `App::focused()` respects `focus_scope()`; the Running view hides rows that
  are not running, so a hidden row is never an action target.
- `Queue::default_line_if_any()`, `has_line()` and `with_task()` are read-only;
  only mutating queue methods create `main` or bump the revision.
- Drawers cache what reached glass (`read_page`/`read_total`,
  `help_page`/`help_total`, `telemetry_page`/`telemetry_total`); clamp against
  those before and after every scroll move.
- Drafts distinguish held human input, aimed commands and a put-down draft;
  `Verb::accepts` is the core truth for which row states accept which command.

High-yield inspection points (not a claim that they are fixed):

- `crates/pearl-ui/src/app/keys.rs` -- routing, modifiers, chords, mouse,
  drafts, input.
- `crates/pearl-ui/src/app/mod.rs` -- `focus_scope`, `focused`,
  `target_line_if_any`, `display_line`, `carry_cursor`, mode/overlay state.
- `crates/pearl-ui/src/app/picker.rs` -- picker, row moves, fork/submodule
  routing, view switches.
- `crates/pearl-ui/src/view.rs`, `surface.rs`, `paint.rs` -- list caches,
  markers, overlay cache freshness, wide glyphs.
- `crates/pearl-core/src/queue.rs`, `verb.rs` -- read-only access, revisions,
  `Verb::accepts`, view ordering.
- `crates/pearl-ui/src/app/status.rs`, `telemetry.rs` -- drawer caches, scroll
  clamps, help and CLI text.
- `docs/keys.md`, `docs/architecture.md`, `docs/glossary.md`, `README*.md` --
  drift from working keys.

## 9. Definition of done

- Each changed behavior is pinned by a test that failed before the fix.
- No intentional contract changed silently.
- Help, docs, glossary, ADRs and both READMEs match the new behavior.
- Lint and full tests pass; no revision bump, clone, allocation or UI-thread wait
  regressed.
- Fixes are separate commits; the working tree is clean.
- A generic component that moved to `pearl-tui` was extracted in the toolkit
  repository, its revision bumped here, and its path re-exported from
  `pearl-ui`.
- The final answer lists each defect, its user impact, the fix, its test and
  commit.
