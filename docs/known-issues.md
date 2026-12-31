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
3. **Windows read grants are narrower than "writes only" implies, by decision.**
   The drive-root loop is gone: it tested `Path::new("C:\\").parent().is_some()`,
   which is false for a drive root, so it never granted anything, and ADR 47
   measured that a descriptor there walks the whole volume. A confined row now
   reads the system's trees through `ALL APPLICATION PACKAGES` plus the
   workspace, `%TEMP%`, Cargo caches, the named program's directory and the
   directories above it (`crates/pearl-sandbox/src/windows.rs`, `program_dir`).
   The Rust toolchain home, user-installed tools and global git config outside
   those are not readable. ADR 18 is amended on the Windows read side by ADR 243
   (`docs/decisions/0243-why-a-confined-windows-row-reads-its-toolchain-and-not-its-drive.md`).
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
9. **Fixed: text file tools read UTF-16.** `read_text`, `read_window`,
   `read_editable` and `write_editable` (`crates/pearl-tools/src/fs.rs`) decode
   a UTF-16 file that begins with a byte-order mark and put the same encoding
   back on a write; only a file whose first two bytes are a mark is read whole,
   so an ordinary file is still streamed. Unix still reads UTF-8 through
   `read_to_string`.
10. **Fixed: git path output was quoted for non-ASCII names.**
    `pearl_sandbox::git_command` passes `-c core.quotepath=false` and
    `-c core.longpaths=true` on Windows alone, so a Chinese file name reaches a
    tool call as itself instead of an octal escape; `submodule.rs` splits
    `git config --get-regexp` on one whitespace character, so a submodule path
    with a space is no longer truncated.

### Experience, reliability and safety — P1

11. **Model-visible Windows paths use backslashes**, which break when copied
    into Git Bash; examples include `crates/pearl-tools/src/fs.rs:29-32` and
    the worktree name built at `crates/pearl-git/src/worktree.rs:1414`.
12. **Long paths.** Linked worktrees sit beside the repository as
    `.pearl-line-<repo>-<slug>` (`crates/pearl-git/src/worktree.rs:1403-1414`).
    git is now told `core.longpaths=true` on Windows, but nothing checks the
    option against an existing user config and the Rust file tools still go
    through the ordinary path ceiling.
13. **Fixed: `confine` sees through a link.** On Windows `escapes_by_link`
    canonicalizes the nearest existing ancestor of the path and refuses one
    whose real path left the root, so an NTFS junction or symlink inside the
    workspace can no longer reach outside it. Unix keeps its exact path test.
14. **Fixed: the case rule follows the filesystem.** `skip_name` and
    `pearl_runtime` fold ASCII case on Windows (`crates/pearl-tools/src/scope.rs`),
    glob segments fold ASCII case there (`crates/pearl-tools/src/search.rs`),
    and `strip_root` keeps the original spelling of the tail
    (`crates/pearl-tools/src/paths.rs`). Unix keeps its case-exact match.
15. **Fixed: external editor launch.** `split_editor_line` honours a quoted
    programme path on Windows (`crates/pearl-ui/src/external.rs`), a `.cmd` or
    `.bat` shim on `PATH` is resolved to the shim itself, and both `.exe` and
    `.cmd` spellings of a known editor are recognised when deciding whether it
    needs `--wait`. Unix keeps the whitespace split.
16. **Fixed in the external crates: clipboard and terminal keys.** The Windows
    clipboard is asked through the Win32 API (`pearl-clipboard`), and the
    terminal probe reports the console's keys as carrying their own modifiers
    (`pearl-terminal`), so the editors' Ctrl/Alt letter bindings are back.
    `crates/pearl-ui/src/terminal_copy.rs` writes through the same Win32 API on
    Windows and treats a console without `WT_SESSION` as OSC 52 blind, so a
    copy lands in the clipboard instead of being swallowed. A picture paste
    still starts `powershell` once.
17. **Fixed: a policy that grants no write still reads its workspace.**
    `windows.rs` granted the root only under `WorkspaceWrite`, so a `ReadOnly`
    or `ScratchOnly` row could not open the tree it was launched to read; the
    root is now granted read (not write) under the other policies too.
    `grant_path` also frees the security descriptor and the new ACL it
    allocates on every path out. See ADR 245.
18. **Per-worktree AppContainer profiles and ACEs still accumulate.** A profile
    SID is derived from the workspace path (`crates/pearl-sandbox/src/windows.rs:544`),
    so every workline pays the grant walk again; nothing calls
    `DeleteAppContainerProfile` or removes the ACEs written to `%TEMP%`, Cargo
    caches and program directories. The grant itself is fixed: `grant_path`
    writes an inheriting ACE only when asked and never marks the DACL
    protected, so a grant can add access and not take it away, and
    `already_granted` compares the inheritance flag. See ADR 47 and ADR 243.
19. **Fixed: Windows file replacement.** `pearl_log::store::replace_path` uses
    `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH` on
    Windows, so a reader sees the old file or the new one and never a gap;
    `index.rs` and `state.rs` go through it. `file_identity` reads the volume
    serial and file index through `GetFileInformationByHandle` on Windows and
    keeps `(0, 0)` for "unknown", so the index cache no longer rebuilds on
    every read. The lease check uses PID
    probing on Windows (`crates/pearl-log/src/lease.rs:77`).
20. **Performance has no Windows gate.** CI's perf job runs on
    Ubuntu only (`.github/workflows/ci.yml:145-146`); the lane benchmark reports
    no thread count on Windows (`crates/pearl/benches/lane-ladder.rs:599-602`);
    the UI already polls git at 15 ticks on Windows against 5 elsewhere
    (`crates/pearl-ui/src/lib.rs:278`). CI notes seconds-long process creation
    on Windows (`.github/workflows/ci.yml:96-101`).

### Tests and documentation — P2

21. **Core stories are partly gated off Windows.** `ignore-tests` and
    `worktree-tests` in `pearl-git` now run on Windows, with the three stories
    that need a POSIX hook script carrying `#[cfg(unix)]`; still switched off
    whole are `crates/pearl-git/tests/{ignore-fast-path,launcher-env}-tests.rs`,
    `crates/pearl-runner/tests/{worktree,lane}-tests.rs`,
    `crates/pearl/tests/{git-safety,edit-conflict}-tests.rs`, and individual
    Unix-only cases in `crates/pearl-runner/tests/tools-tests.rs:111-155` and
    `crates/pearl/tests/default-model-tests.rs:113`. Sandbox stories on Windows
    drive `cmd /C` (`crates/pearl-sandbox/tests/sandbox-tests.rs:37-57`).
22. **Documentation drift.** `docs/safety.md:7-8` still promises "nothing for you
    to install", but a row's shell on Windows is `cmd` and the picture clipboard
    still starts PowerShell. The two ADR conflicts are closed: ADR 18 is amended
    on the Windows read side and ADR 47 is completed, both by
    [ADR 243](decisions/0243-why-a-confined-windows-row-reads-its-toolchain-and-not-its-drive.md),
    and the stale comment about PATH, Node and the Rust toolchain is gone with
    `read_roots`.
23. **Fixed: the external editor, the status poll and a sibling path.** A
    `.cmd` or `.bat` shim the `PATH` resolves is started through `cmd /C`
    (`crates/pearl-ui/src/external.rs`), because `CreateProcessW` appends only
    `.exe`; the status poll passes `--no-optional-locks` on Windows alone, so a
    poll cannot take `index.lock` away from a row's own commit
    (`crates/pearl-git/src/worktree.rs`); and `strip_root` now needs the
    matched root to end at a separator, so `C:\work\repo2` is no longer
    answered as a child of `C:\work\repo` (`crates/pearl-tools/src/paths.rs`).
    See ADR 245.
24. **Fixed: AltGr characters reach the draft.** Windows reports AltGr as
    `CONTROL|ALT`, so `@` on a German layout arrives as `Ctrl+Alt+@`, and every
    editor style's printable fallback refuses a character carrying a modifier.
    The host now reads an unbound character with both modifiers as the
    layout's own and inserts it, after the keymap has had its say so an Emacs
    `C-M-@` binding still wins (`crates/pearl-ui/src/app/keys.rs`). See ADR 245.
25. **Windows has no `Event::Paste`.** crossterm reads keys through
    `ReadConsoleInputW` and never synthesises a bracketed paste, so pasting
    several lines into a focused draft arrives as a run of `Char` keys and
    `Enter` keys, and an `Enter` bound to `Submit` submits the draft in the
    middle of it. The fix belongs in `pearl-terminal` (a paste window keyed on
    the console's `ENABLE_WRAP_AT_EOL`-style burst detection or a bracketed
    paste sentinel), not in this workspace.
26. **Nothing above has been run on a real Windows machine by this line.** The
    Windows branches compile for `x86_64-pc-windows-msvc`
    (`pearl-tools`, `pearl-sandbox`, `pearl-git`, `pearl-clipboard`), but the
    AppContainer acceptance of a batch file, the Job Object kill of a `cmd`
    tree and the console's key events are reasoned from the code, not observed.
