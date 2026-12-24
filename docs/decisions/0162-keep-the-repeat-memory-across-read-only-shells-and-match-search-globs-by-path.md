# 162. Keep the repeat memory across read-only shells and match search globs by path

Date: 2026-12-25

## Status

Accepted. Amends [159](0159-point-a-repeated-read-at-the-entry-that-already-answered-it.md)
item 3 on what a shell command clears.

## Context

A row (`b249dfc0`, 64 rounds, 1.06M prompt tokens billed, 187k of it fresh)
spent most of its turns looking through the shell: 96 `bash` calls, 23
`read` calls, 2 `search` calls, and not one `read {"seq": N}`. Three concrete
holes in the tooling kept it re-doing work the harness had already paid for.

`search`'s `glob` was matched against the file name only. A model that asked
for `crates/**/*.rs` or `**/*.rs` -- the spelling every shell and editor uses
-- got "0 files searched", five times in that row, and fell back to `grep` by
hand. One call also used `pattern` as the field name, which the tool refused
as "missing argument `text`".

ADR 159 made `bash` clear both the read-span and search-key maps because a
shell command may touch anything. Of the 96 commands in that row, 94 were
plain `grep`, `sed -n`, `ls`, `git log` or `cat` pipelines. Every one of them
therefore wiped the memory, so the 10 reads that an untouched map would have
answered with a seq pointer were sent in full again.

Finally, nothing except the `read` tool description told the model that a
folded output is recoverable. The stub carries `[seq N]`, but the model read
the stubs as lost history, reasoned that it "hadn't actually seen" the
content, and ran the searches again. The fold notice said the fold held the
context "at 48.0k", which named the fold threshold rather than the size of
the request actually sent.

## Options considered

- **Keep clearing both maps on every `bash` call.** Safe, but it throws away
  every pointer the task earned as soon as the model reaches for a pipeline.
- **Trust every shell command that does not contain a redirect.** Too loose:
  `sed -i`, `find -delete`, `sort -o` and `git commit` write with no redirect
  at all.
- **Parse the shell into an execution plan.** More machinery than the problem
  needs; a conservative allowlist is enough for the commands the log shows.
- **Match `glob` against the absolute path or the file name only.** Neither
  answers `crates/**/*.rs` without special cases; a relative path with `**`
  matches what the shell and editors mean.
- **Silently accept `pattern`.** Accepting the alias costs one `or_else` and
  avoids a round spent correcting a field name.

## Decision

1. A shell command is treated as read-only only when every simple command in
   it is on a small allowlist (`ls`, `cat`, `head`, `tail`, `grep`, `rg`,
   `sed -n`/safe substitutions, read-only `git` subcommands, `find` without
   `-exec`/`-delete`/`-fprint*`, `xargs` whose target is itself read-only, and
   similar), it has no output redirect other than `/dev/null` or an fd copy,
   no command substitution, no background job, and no environment override.
   The classifier is conservative: anything it cannot prove read-only clears
   both maps exactly as before. A read-only shell keeps them.
2. `search` matches a `glob` containing `/` against the workspace-relative
   path, with `**` standing for any number of directories; a `glob` without
   `/` still matches the file name as `--include` does. A no-match answer
   names the glob and says when it matched no files, and `pattern` is accepted
   as an alias for `text` in both the tool and the repeat-search key.
3. Folded results are advertised where the model reads them: the runtime
   statement says a folded result keeps `[seq N]` and `read {"seq": N}` brings
   the whole output back, and the status line repeats that once a task has
   folded. The fold notice names the fold point and the request's new size
   instead of claiming the context is held at the threshold.

## Consequences

- A pipeline of reads no longer costs the row its dedupe memory; a shell
  command that can write still invalidates it.
- `crates/**/*.rs`, `**/*.rs`, `**/dialect*.rs` and `crates/pearl-ui/**` search
  what they say, and a glob that filters everything says so.
- A model that reads a fold stub can recover the original output with one
  short call instead of re-running the command that produced it.
- The fold notice reports a number that matches the request on the wire.

Cost: one allowlist and tokenizer in the runner, a small `**` matcher in
search, and one sentence in the runtime statement and folded status line.
