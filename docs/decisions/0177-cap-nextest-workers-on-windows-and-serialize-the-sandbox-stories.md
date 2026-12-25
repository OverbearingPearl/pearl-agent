# 177. Cap nextest workers on Windows and serialize the sandbox stories

Date: 2026-12-25

## Status

Accepted.

## Context

`.config/nextest.toml` capped the whole suite at `test-threads = 2` because
on Windows a runner starting too many child processes at once saw
`STATUS_DLL_INIT_FAILED` (0xc0000142). That reason is Windows-only, but the
cap applied to every platform: on the 10-core macOS arm64 host the warm
`make test` baseline took 59.461 s wall for 833 stories, mostly waiting on
the two-worker cap.

The same file also carried a stale serialization rule:
`filter = "test(pearl-tools::sandbox-tests)"`. The sandbox stories live in
the `pearl-sandbox` crate as the `sandbox-tests` binary, so the filter
matched no test at all. Those stories rewrite the shared temp directory's
ACL for a fresh AppContainer; running two at once can lose the grant another
story made. On Windows the missing rule also lets sandbox tests compete with
the rest of the suite under the two-worker cap.

## Options considered

- **Keep `test-threads = 2` everywhere.** One setting, but it throttles a
  Unix developer's machine for a Windows child-start failure. Rejected.
- **Raise the Windows cap.** Would bring back the DLL-init failures the cap
  exists to prevent. Rejected.
- **Put the cap in a Windows-only test group and name the real sandbox
  binary.** Leaves Windows at two workers while every other platform keeps
  its own parallelism. Chosen.

## Decision

1. Remove `test-threads` from `[profile.default]`; non-Windows runs use
   nextest's default worker count. `fail-fast` and `slow-timeout` stay as
   they were.
2. Add `[test-groups.windows-threads] max-threads = 2` and a
   `[[profile.default.overrides]]` with `filter = "not(binary(sandbox-tests))"`,
   `platform = 'cfg(windows)'` and `test-group = "windows-threads"`. The
   platform expression is nextest's own `cfg(...)` form; the cap is never
   raised on Windows.
3. Fix the sandbox override to `filter = "binary(sandbox-tests)"` and keep
   `threads-required = "num-cpus"`, so those stories claim the whole machine
   one at a time on every platform. The Windows group excludes the sandbox
   binary, so the two mechanisms do not overlap.

## Consequences

On macOS arm64 (Apple M4 10-core, 16 GB), warm `make test` with nextest
running went from 833 passed / 59.461 s real at the pass baseline to 879
passed / 14.912 s nextest summary (15.37 s real, median of three runs) at
the end of the pass: 3.9x faster wall time with 46 more stories. Windows
still runs at two workers outside the sandbox binary, and the sandbox
stories now actually serialize.

`cargo nextest show-config test-groups` parses the file cleanly. A copy with
`cfg(windows)` changed to `cfg(unix)` confirms the group matches every test
binary except `pearl-sandbox::sandbox-tests`. No story is deleted, skipped
or hidden behind a platform predicate.

Cost: one test-group and one `cfg(windows)` override in the test config.
The sandbox filter names the test binary, so a rename has to update the
filter; the Windows branch is exercised by CI rather than the local host.
