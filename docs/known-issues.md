# Known issues and pointers

This page records the verified results of the read-only audits carried on
line `pearl-agent-10`: why a row typed on a workline is auto-dispatched back
to the same repository's baseline, and what breaks on Windows. It is a pointer
index — every item names where the behaviour lives and what remains open.
Line numbers are as of `727db96e` unless an item says otherwise; the
auto-dispatch item below is fixed, and the Windows items record which of them
the later Windows work closed.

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

The line that audited these wrote them as open. Items marked **fixed** below
have since been changed in the tree; the rest are still open. A claim marked
*(needs Windows run)* comes from reading the source and needs a runtime check
before it is treated as a measurement.

### Functional — P0

1. **Fixed: the confined shell was Git Bash, whose MSYS tools cannot start in
   the sandbox.** The normal row now runs `cmd /C <script>` with the command
   in a `.cmd` file beside the capture, one path with no external shell,
   matching ADR 19; `write_windows_script` (`crates/pearl-runner/src/tools.rs`)
   adds `chcp 65001` so the capture is UTF-8, and `oneshot_bash` writes the
   same kind of script. The POSIX `bash -lc` path is unchanged.
2. **Fixed: `startup_refusal` is wired into product code.** The non-zero exit
   path in `tools.rs` and the oneshot path both ask
   `pearl_sandbox::startup_refusal(rc)` now, and the Windows refusal table
   carries German, French, Spanish, Korean and Russian phrases.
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
6. **Fixed: a long command can overflow the Windows environment block.**
   Commands no longer travel in `__PEARL_COMMAND`; the Windows path writes
   them to a `.cmd` file, so the environment block no longer carries the
   command text.
7. **Fixed: oneshot rows ran `cmd /C` under a bash prompt.** `uname` returns
   the standard library's constants on Windows
   (`crates/pearl-runner/src/oneshot.rs`), and `oneshot_bash` writes a `.cmd`
   script instead of passing the command through `cmd /C`'s argv, so an
   8191-character command line is no longer the ceiling.
8. **Fixed: output was decoded as UTF-8 lossy.** `decode_output`
   (`crates/pearl-runner/src/tools.rs`) asks the OEM code page through
   `MultiByteToWideChar` before falling back to `from_utf8_lossy`, and folds
   CRLF to LF on that platform alone.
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
    case-sensitive; only `.git` gets a case-insensitive check (`:417`). Glob
    segments now fold ASCII case on Windows
    (`crates/pearl-tools/src/search.rs`), and `strip_root` keeps the original
    spelling of the tail (`crates/pearl-tools/src/paths.rs`).
15. **External editor launch.** `crates/pearl-ui/src/external.rs:19-26` splits
    `$EDITOR` on whitespace and `:107` spawns the program directly, so quoted
    paths and `.cmd` shims such as Windows `code` fail; `:30-31` recommends
    `code --wait` anyway.
16. **Fixed in the external crates: clipboard and terminal keys.** The Windows
    clipboard is asked through the Win32 API (`pearl-clipboard`), and the
    terminal probe reports the console's keys as carrying their own modifiers
    (`pearl-terminal`), so the editors' Ctrl/Alt letter bindings are back.
    `crates/pearl-ui/src/terminal_copy.rs:64-69` still only recognises
    `Apple_Terminal` as OSC 52 blind, so legacy conhost can swallow a copy; a
    picture paste still starts `powershell` once.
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

20. **Core stories are partly gated off Windows.** `ignore-tests` and
    `worktree-tests` in `pearl-git` now run on Windows, with the three stories
    that need a POSIX hook script carrying `#[cfg(unix)]`; still switched off
    whole are `crates/pearl-git/tests/{ignore-fast-path,launcher-env}-tests.rs`,
    `crates/pearl-runner/tests/{worktree,lane}-tests.rs`,
    `crates/pearl/tests/{git-safety,edit-conflict}-tests.rs`, and individual
    Unix-only cases in `crates/pearl-runner/tests/tools-tests.rs:111-155` and
    `crates/pearl/tests/default-model-tests.rs:113`. Sandbox stories on Windows
    drive `cmd /C` (`crates/pearl-sandbox/tests/sandbox-tests.rs:37-57`).
21. **Documentation drift.** `docs/safety.md:7-8` promises "nothing for you to
    install", but a row's shell is `cmd` and the picture clipboard still starts
    PowerShell; ADR 18 describes drive-root read grants the code skips;
    `crates/pearl-sandbox/src/windows.rs:690-694` says PATH, Node and the Rust
    toolchain directories are granted, while `program_dir_uncached`
    (`:779-829`) grants only the spawned program's directory and Git siblings.
22. **Nothing above has been run on a real Windows machine by this line.** The
    Windows branches compile for `x86_64-pc-windows-msvc`
    (`pearl-tools`, `pearl-sandbox`, `pearl-git`, `pearl-clipboard`), but the
    AppContainer acceptance of a batch file, the Job Object kill of a `cmd`
    tree and the console's key events are reasoned from the code, not observed.
