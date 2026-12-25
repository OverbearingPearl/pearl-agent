# 174. Read the launch tree once before the first frame

Date: 2026-12-25

## Status

Accepted. Extends [167](0167-ping-pong-between-the-default-baseline-and-submodule-baselines.md)
and does not change the ignore rules or line semantics it names.

## Context

The surface cannot paint its first frame until launch has checked the tree: the
ignore check must ask git what `.gitignore` covers, the line chooser needs the
submodule list, and auto-provisioning needs each submodule's checked-out branch.
On a superproject with fifteen submodules those reads happened in the slowest
possible order.

`ignore::missing` started one `git check-ignore` process per rule per
repository -- eight processes for each of sixteen repositories, 128 git starts
before the terminal opened. It also walked the submodule tree once per
repository even though `worktree::repositories` already returns every nested
submodule in one walk, and it called `discover` (another git process) for each
directory. `main` then asked `worktree::repositories` a second time for the line
chooser and auto-line provisioning, and `auto_lines` called `discover` plus
`current_branch` for every submodule. On a synthetic fifteen-submodule tree the
phase marks read: `check_ignored` 969 ms, `app_built` another 7 ms, and
`auto_lines` 108 ms, 1,098 ms from process start to runner spawn. An empty
repository still paid about 54 ms for the ignore check alone.

## Options considered

- **Parse `.gitignore` in Rust.** Faster than git, but wrong for nested ignore
  files, global excludes, negation, and `.git/info/exclude`; rejected.
- **Check only the launch root and skip submodules.** Removes most of the cost
  but lets committed runtime files appear in submodule work lines; rejected.
- **Move the scan after the first frame.** The screen would paint sooner, but
  the line list and `.gitignore` prompt would change underneath the user; the
  first frame is supposed to be the list they can act on; rejected.
- **Ask git once per repository, walk the tree once, and read branches from
  disk.** Keeps git as the judge of ignore rules and checkout validity while
  collapsing the repeated work; chosen.

## Decision

1. `pearl_git::ignore::missing` asks one `git check-ignore --no-index --`
   with every probe for a repository, and reads the matched names from stdout.
   A command error still reports every rule missing, as the old per-probe
   `ignored` did. `ignored(repo, probe)` stays for a single question.
2. `missing` uses one `worktree::repositories` walk for the root and its nested
   submodules, filter to real checkouts with `is_checkout` (falling back to
   `discover`), and no longer recurses the tree a second time.
3. `main` computes `worktree::repositories(&root)` once and uses the same list
   for the line chooser and for `auto_lines`.
4. `worktree::branch_at` reads the branch from the checkout's `HEAD` through
   the existing filesystem reader and only falls back to `discover` when the
   layout is unusual. `auto_lines` uses it instead of starting git for each
   submodule.

## Consequences

The number of git processes paid before the first frame is one ignore call per
repository instead of eight, with one submodule walk and no per-submodule
branch lookup. Measured on the synthetic fifteen-submodule tree, `check_ignored`
fell from 969 ms to 115 ms and `auto_lines` from 108 ms to 1.5 ms; the empty
repository's ignore check fell from about 54 ms to 11 ms. The standard
`scripts/startup-bench.py` cold first paint on this host (macOS arm64, release
build, median of three 140x32 PTY launches) moved from 108.9 ms to 27.2 ms;
warm first paint from 117.9 ms to 59.7 ms. The reopen sample is a live log and
its size changed during the session, so its absolute first-paint reading is
reported in `docs/perf.md` with that caveat rather than as a fixed comparison.

Correctness is unchanged: git still decides every ignore rule, checkout
filtering still verifies the repository, and `branch_at` still reports the
short commit for a detached head. Git is still started for the batched ignore
question and for any layout the files cannot answer. No work moved to a
background thread, so the line list and prompt remain settled before the first
frame.

Cost: one batched git process per repository and one `.gitmodules` walk at
launch; a checkout whose layout the files cannot answer still starts git.
