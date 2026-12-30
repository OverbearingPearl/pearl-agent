# Known issues and pointers

This page records the verified results of the read-only audits carried on
line `pearl-agent-10`: why a row typed on a workline is auto-dispatched back
to the same repository's baseline, and what breaks on Windows. It is a pointer
index — every item names where the behaviour lives and what remains open.
Line numbers are as of `727db96e`; the auto-dispatch item below is fixed, the
Windows items remain open.

## Auto-dispatch moved a workline row to its own repository's baseline (fixed)

A task started on a workline whose text contained the repository's own basename
was moved to the baseline of that same repository.

- The UI rule is that a human task on a baseline forks a workline and places
  the row there: `crates/pearl-ui/src/app/picker.rs:1336`, `:1527-1542`, `:1568`.
- Before a row runs, the runner enters auto-routing when the row carries no
  dispatch provenance: `crates/pearl-runner/src/runner.rs:1356-1362`.
- The candidate loop skips worklines and the origin line by id, but does not
  skip the baseline of the origin line's own repository:
  `crates/pearl-runner/src/runner.rs:1387-1398`.
- `names_repo` matches the declared name, directory basename or path at ASCII
  identifier boundaries; CJK neighbours count as boundaries:
  `crates/pearl-git/src/submodule.rs:45`, `:204-210`. Text such as
  `windows环境下使用pearl-agent` therefore names the `pearl-agent` baseline.
- One target moves the row through `dispatch_to_line`, which writes the
  `dispatch_group`, `dispatch_origin` and `dispatch_lineage` and moves the row:
  `crates/pearl-runner/src/runner.rs:1518-1527`,
  `crates/pearl-core/src/queue.rs:1018-1069`.
- `dispatch_to_line` returns `Ok` without moving when the target is already in
  the lineage (`crates/pearl-core/src/queue.rs:1043`), but the runner still
  writes the "moved row to line:..." notice
  (`crates/pearl-runner/src/runner.rs:1532-1540`), so the notice can claim a
  move that did not happen.

Fixed in `crates/pearl-runner/src/runner.rs`: both the existing-baseline scan
and the repository discovery now skip a baseline whose repository is the origin
line's repository, so naming the workline's own repository keeps the row on
that workline. The single-target dispatch now reads the row's line after the
move before announcing it, so a structural no-op no longer writes "moved row
to line..." and no longer switches the checkout to a line the row never
reached. `crates/pearl/tests/git-safety-tests.rs` pins the workline ->
own-baseline case in
`given_a_workline_row_naming_its_own_repository_when_it_runs_then_it_stays_on_the_workline`.

## Windows support gaps

All items are open. A claim marked *(needs Windows run)* comes from reading
the source and needs a runtime check before it is treated as a measurement.

### Functional — P0

1. **The confined shell is Git Bash, but MSYS tools cannot start inside the
   sandbox.** `crates/pearl-runner/src/tools.rs:155-232` finds Git Bash on
   Windows, while `crates/pearl-sandbox/src/lib.rs:463-476` documents that
   MSYS `cat`, `grep` and `sed` die in the loader with `0xC0000142`. The
   prompts at `crates/pearl-runner/src/prompts.rs:74-150` still teach Unix
   commands. *(needs Windows run)*
2. **`startup_refusal` is not wired into product code.** It exists at
   `crates/pearl-sandbox/src/lib.rs:463` but only sandbox tests call it;
   `crates/pearl-runner/src/tools.rs:1088-1098` checks only `denied_program`
   and `refusal`, so loader failures surface as bare negative exit codes.
3. **Windows read grants are much narrower than "writes only" implies.** The
   drive-root loop at `crates/pearl-sandbox/src/windows.rs:353-357` tests
   `Path::new(&drive).parent().is_some()`, which is false for `C:\`, so the
   drive root is never granted. Existing files are readable only under the
   workspace, `%TEMP%`, Cargo caches and the spawned program's directories
   (`crates/pearl-sandbox/src/windows.rs:358-391`, `:766-829`); the Rust
   toolchain home, user-installed tools and global git config are outside them.
   ADR 18 (`docs/decisions/0018-why-the-sandbox-bounds-writes-and-not-reads.md`)
   says reads are open.
4. **The Windows default grants no loopback.** `Network::Loopback` maps to an
   empty capability list at `crates/pearl-sandbox/src/windows.rs:62-68`;
   `--allow-network` maps to `Network::Any` / `internetClient` only
   (`crates/pearl/src/lib.rs:269-270`, `crates/pearl-sandbox/src/windows.rs:65`),
   which opens the internet but still not loopback.
5. **Background jobs do not survive a tool call.** The job object is
   kill-on-close (`crates/pearl-sandbox/src/windows.rs:340`,
   `impl Drop for WinChild` at `:145`), while `BASH_ABOUT`
   (`crates/pearl-runner/src/prompts.rs:247`) tells the model to use
   `nohup CMD > LOG 2>&1 &`.
6. **A long command can overflow the Windows environment block.** Commands up
   to 30,000 UTF-16 code units travel in `__PEARL_COMMAND`
   (`crates/pearl-runner/src/tools.rs:236-263`); the whole environment block is
   limited to 32,767 characters, and `PATH` already occupies part of it.
7. **Oneshot rows run `cmd /C` under a bash prompt.** The Windows branch is at
   `crates/pearl-runner/src/tools.rs:1150`, the prompt examples are bash at
   `crates/pearl-runner/src/prompts.rs:75-150`, and `uname` is spawned at
   `crates/pearl-runner/src/oneshot.rs:65-79`. `cmd /C` also has an 8191
   character command-line limit with no file fallback. *(needs Windows run)*
8. **Output is decoded as UTF-8 lossy.** `crates/pearl-runner/src/tools.rs:127-129`
   replaces OEM-code-page `cmd` output and UTF-16LE PowerShell output with
   replacement characters. The localized Windows refusal phrases are UTF-8
   literals at `crates/pearl-sandbox/src/lib.rs:418-423`, so a GBK code page
   cannot match them. *(needs Windows run)*
9. **Text file tools only read UTF-8.** `crates/pearl-tools/src/fs.rs:121`,
   `:173`, `:186` use `read_to_string`; UTF-16 files saved by PowerShell or
   older Windows editors are rejected, and UTF-8 writes normalize line endings.
10. **Git path output is quoted for non-ASCII names.** `conflict_paths`,
    `unmerged_paths`, `staged_paths` and the commit path diff call git without
    `-z` or `core.quotepath=false`:
    `crates/pearl-git/src/worktree.rs:745`, `:799`, `:814`, `:1061`;
    `git()` (`crates/pearl-git/src/worktree.rs:79-81`) adds neither.
    `submodule.rs:261-263` also splits `git config --get-regexp` output on
    whitespace, truncating submodule paths with spaces.

### Experience, reliability and safety — P1

11. **Model-visible Windows paths use backslashes**, which break when copied
    into Git Bash; examples include `crates/pearl-tools/src/fs.rs:29-32` and
    the worktree name built at `crates/pearl-git/src/worktree.rs:1414`.
12. **Long paths.** Linked worktrees sit beside the repository as
    `.pearl-line-<repo>-<slug>` (`crates/pearl-git/src/worktree.rs:1403-1414`);
    `core.longpaths` is neither set nor checked.
13. **`confine` is lexical.** `crates/pearl-tools/src/fs.rs:23-55` checks
    components only; NTFS junctions and symlinks can point outside the
    workspace for the in-process file tools.
14. **Case-insensitive filesystem assumptions.** `SKIP_DIRS` and the name
    comparisons at `crates/pearl-tools/src/scope.rs:17-25`, `:56` are
    case-sensitive; only `.git` gets a case-insensitive check (`:417`).
15. **External editor launch.** `crates/pearl-ui/src/external.rs:19-26` splits
    `$EDITOR` on whitespace and `:107` spawns the program directly, so quoted
    paths and `.cmd` shims such as Windows `code` fail; `:30-31` recommends
    `code --wait` anyway.
16. **Clipboard and terminal fallbacks.** The Windows clipboard reads/writes
    each spawn PowerShell (external `pearl-clipboard` repository);
    `crates/pearl-ui/src/terminal_copy.rs:64-69` only recognises
    `Apple_Terminal` as OSC 52 blind, so legacy conhost can swallow a copy;
    the terminal probe is Unix-only in the external `pearl-terminal` crate.
17. **Per-worktree AppContainer profiles and ACEs accumulate.** A profile SID is
    derived from the workspace path (`crates/pearl-sandbox/src/windows.rs:501`,
    `:351`), so every workline pays the grant walk
    (`crates/pearl-sandbox/src/windows.rs:358-391`) again; nothing calls
    `DeleteAppContainerProfile` or removes the ACEs written to `%TEMP%`, Cargo
    caches and program directories. `grant_path` always sets inheritable access
    (`crates/pearl-sandbox/src/windows.rs:729`) and `inherit: false` only marks
    the DACL protected (`:737-742`). See ADR 47
    (`docs/decisions/0047-why-a-windows-grant-names-a-program-and-not-a-tree.md`).
18. **Windows file replacement.** `crates/pearl-log/src/store.rs:154` renames
    directly; `crates/pearl-log/src/index.rs:215-223` and
    `crates/pearl-log/src/state.rs:433-441` fall back to remove-then-rename, and
    `file_identity` returns `(0, 0)` off Unix
    (`crates/pearl-log/src/index.rs:238-241`). The lease check uses PID
    probing on Windows (`crates/pearl-log/src/lease.rs:77`).
19. **Performance has no Windows gate.** CI's perf job runs on
    Ubuntu only (`.github/workflows/ci.yml:145-146`); the lane benchmark reports
    no thread count on Windows (`crates/pearl/benches/lane-ladder.rs:599-602`);
    the UI already polls git at 15 ticks on Windows against 5 elsewhere
    (`crates/pearl-ui/src/lib.rs:278`). CI notes seconds-long process creation
    on Windows (`.github/workflows/ci.yml:96-101`).

### Tests and documentation — P2

20. **Core stories are gated off Windows.**
    `#![cfg(not(windows))]` covers
    `crates/pearl-git/tests/{worktree,ignore,ignore-fast-path,launcher-env}-tests.rs`,
    `crates/pearl-runner/tests/{worktree,lane}-tests.rs`,
    `crates/pearl/tests/{git-safety,edit-conflict}-tests.rs`, and individual
    Unix-only cases in `crates/pearl-runner/tests/tools-tests.rs:111-155` and
    `crates/pearl/tests/default-model-tests.rs:113`. Sandbox stories on Windows
    drive `cmd /C` (`crates/pearl-sandbox/tests/sandbox-tests.rs:37-57`), so
    Git Bash and MSYS tools are untested.
21. **Documentation drift.** `docs/safety.md:7-8` promises "nothing for you to
    install", but ordinary rows need Git for Windows and the clipboard needs
    PowerShell; ADR 18 describes drive-root read grants the code skips;
    `crates/pearl-sandbox/src/windows.rs:690-694` says PATH, Node and the Rust
    toolchain directories are granted, while `program_dir_uncached`
    (`:779-829`) grants only the spawned program's directory and Git siblings.
    The `windows-sys` `Win32_Globalization` feature in
    `crates/pearl-runner/Cargo.toml:36` has no user in the sources.
