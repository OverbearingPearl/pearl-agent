# 253. Search regex, context and file names without closing bash

Date: 2027-01-01

## Status

Accepted. Amends
[34](0034-why-search-matches-text-and-not-a-pattern.md) and supersedes
[166](0166-why-search-stays-text-and-ripgrep-stays-in-the-shell.md): search
now accepts an explicit regex mode, context lines and file-name lookup, and
bash remains an allowed door for commands that genuinely need a shell.

## Context

ADR 34 gave `search` a literal matcher and refused regex syntax so a model
would not read a silent literal miss as "the code is not there". ADR 166 then
weighed the regex engine and decided against it. The result was honest, but it
left routine inspection split between two doors: `search` handled plain text
and a leading `^`, while context lines (`-A`, `-B`, `-C`), regular expressions
and file-name lookup still went through bash or through several read/search
rounds.

The user asked to improve `read`/`search` with regex, context and file lookup,
without refusing bash. The point is not to close the shell. It is that a
look-only job should have a cheap, bounded door that does the whole job: find
a pattern with its neighbours, or find files by name, in one call and one
tool result.

## Options considered

- **Refuse bash file inspection and route it to search.** Rejected: the user
  explicitly said not to close bash, and a shell remains the right door for
  commands that are not a single walk -- pipes, compilers, test runners and
  generators. Closing it would trade one set of failures for another.
- **Add separate `find`, `grep` and `read_context` tools.** Rejected: every
  new tool spends prompt bytes and adds a name for the model to remember.
  `search` already owns the scoped walk and the budgets; these are options on
  that walk, not new acts.
- **Make regex the default matcher.** Rejected: `.` would silently become a
  wildcard and `queue.get` would turn into a fuzzy search. The default stays
  literal; `regex: true` asks for an expression, and an invalid expression is
  refused with the compiler's own reason.
- **Extend `search` with an explicit regex switch, context lines and a
  no-text file lookup, and keep bash available.** Chosen.

## Decision

- Literal mode keeps its `^` anchor and no longer rejects metacharacters as
  if they were a failed regex request. A literal miss whose pattern looks
  regex-like adds one sentence: pass `regex: true`.
- `regex: true` compiles the pattern with the workspace `regex` crate,
  honouring `ignore_case`. An invalid regex is a rejected tool call whose
  message names the pattern and the reason. Matching is per line, as grep is.
- `before` and `after` (or a shared `context`) add up to 20 surrounding lines
  to each hit. Match rows keep `path:line:text`; context rows use
  `path-line-text`, the familiar grep spelling. Context rows count against the
  100-row and 6 KiB budgets but not against the match total, and overlapping
  windows do not repeat a line.
- With no `text`/`pattern`, `name` lists files whose workspace-relative path
  answers to a glob (`*.rs`, `crates/**/*.rs`) or, when no wildcard is given,
  contains the plain name. It walks the same scope as search and caps the
  returned list at 200 paths and 6 KiB while counting the rest.
- `glob` remains the file filter for a text search and is accepted as the
  lookup glob when no text is given. `path` scopes either walk, and the
  discovery rules are unchanged: a named hidden directory is reported as
  outside discovery, a directly named hidden file is still read.
- `read` keeps its paging behavior and its tool description now names
  `offset`, `limit` and `paths` so a model can page a long file without
  reaching for `sed`.
- The normal prompt guidance now names the new abilities and says to use
  bash when a command genuinely needs it. `SEARCH_ABOUT` carries the same
  facts on the tool door.

## Consequences

A regex search, a search with context and a file-name lookup each take one
bounded call instead of a shell command or a chain of reads. The existing
literal and glob behavior, the scope rules and the output caps are unchanged.

Cost: `pearl-tools` now depends directly on `regex` (already in `Cargo.lock`
through the test chain), and the release binary carries the regex engine.
Context rows spend the same 6 KiB budget as hits, so a caller asking for
context sees fewer matches per answer; the closing count says how many remain.
Bash was not restricted, so a model that still prefers a shell command can
still pay for the baseline it costs.
