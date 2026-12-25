# 170. Point a repeated shell read at the entry that already answered it

Date: 2026-12-25

## Status

Accepted. Amends [159](0159-point-a-repeated-read-at-the-entry-that-already-answered-it.md)
items 1 and 3 on which reads are recorded and how a repeat is answered, and
[162](0162-keep-the-repeat-memory-across-read-only-shells-and-match-search-globs-by-path.md)
item 1 by recording the range a read-only shell pipeline actually printed.

## Context

After `v0.16.0` the log has 15 tasks, 590 tool calls and 480 `bash` calls. Of
those shell calls, 110 were `sed -n 'A,Bp'` ranges (40 of them piped) and 20
were `cat`/`nl` whole-file reads. Task `ea9890d9` alone read `runner.rs`
through the shell 23 times; task `82b92de6` read `README.md` 14 times.

ADR 162 keeps the read-span and search maps across a read-only shell, but
only the `read` tool ever writes to `seen_reads`. A shell read therefore kept
whatever the task had earned without adding anything of its own. Under that
rule the post-`v0.16.0` window has 21 covered repeats; if shell-printed ranges
were recorded too, it has 57, including 43 that would hit a `sed -n` range.

Two smaller holes compounded it. `sed_range_nudge` gave up whenever the
command contained `|`, so the 40 piped `sed` ranges never received the
read-tool hint. And the map key was the raw path string, so `a.rs`, `./a.rs`,
`$PWD/a.rs` and a `cd dir && ...` walk-in never met even when they named the
same workspace file.

## Options considered

- **Dedupe an exact shell command string.** Rejected: the window has only two
  exact repeats, because a model shifts the range or adds a pipeline stage.
- **Parse the whole shell into an execution plan.** More machinery than this
  problem needs, and every new shell feature becomes a correctness liability.
- **Record every pipeline that starts with a reader.** Rejected: a filter,
  `tail`, `wc`, redirect or write can make the printed bytes differ from the
  file range; a pointer would then claim the log holds bytes it does not.
- **Recognize one plain file reader followed only by line-preserving stages,
  and key it by workspace-relative path.** Chosen. It covers `sed -n`, `head`,
  `cat` and `nl` with pipes such as `| cat -n` or `| head -n N`, and rejects
  anything whose output is not a known contiguous file range.

## Decision

1. The shell tokenizer produces pipelines (`shell_pipelines`); `shell_segments`
   flattens them so the existing read-only allowlist keeps its exact behavior.
2. A successful, untruncated read-only shell command that is one plain file
   read is recorded in `seen_reads` under the observed output span. The reader
   is `sed -n 'A,Bp' file`, `head`, `cat` or `nl` with one file argument;
   later pipeline stages may only be `cat`, `nl` or `head` without a file
   argument. Paths that the shell could expand (globs, variables, `~`, `#`)
   are not recorded. The start line is the reader's range start; the end is
   derived from the number of lines actually printed, so a short file or an
   early `head` records only what was shown.
3. `read` and shell reads share one workspace-relative key: relative paths,
   `./` and `..`, absolute paths inside the row root, and leading
   `cd DIR && ...` walk-ins resolve to the same entry.
4. A later `read` or shell read whose range is fully covered by one recorded
   span is answered on the wire with the same seq pointer; the original output
   is still logged. The `sed` nudge is suppressed when a pointer fires and now
   also works when the `sed` is piped.
5. Invalidation is unchanged: `edit`/`write` drops the affected path's spans
   and all search keys; a shell that is not provably read-only clears both
   maps; a read-only shell preserves them.

## Consequences

- A repeated shell range and a repeated `read` tool call meet on the same
  map, so the second way of asking costs a few dozen bytes instead of the file
  range, and the model gets the exact seq to recover it.
- Piped `sed -n` answers now carry the read-tool hint when they are not
  covered, and never carry both a pointer and the hint.
- Filtered, reordered, tailed, truncated, multi-command or writing shell
  commands are never recorded, so a pointer cannot point at different bytes
  than the command printed.
- Writes and mutating shells still invalidate the memory; a read after them
  is never treated as current.
- The stored output is unchanged; the pointer is wire-only, as in ADR 159.

Cost: one lightweight pipeline splitter and a small read-spec parser in the
runner, plus the same span-list entries the `read` tool already used.
