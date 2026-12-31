# 166. Why search stays text and ripgrep stays in the shell

Date: 2026-12-25

## Status

Superseded by
[253](0253-search-regex-context-and-file-names-without-closing-bash.md):
search now supports an explicit regex mode, context lines and file lookup; bash
remains available.

## Context

ADR 34 left one question open: the 65 regular expressions in that log do not
all fit `search`, and "a regex engine would close that gap and is the obvious
next step; it is a dependency, so it is a question for the human". The human
was asked, and the question came with what the engine would actually buy and
cost. It was put to the human twice — once as "should ripgrep, semgrep and
other advanced commands be recognised and supported", and once as "what does
the `search` tool gain and lose if the missing patterns are added".

The answer is no. Recording why, so the same question is not opened again
from the start.

What the gap actually is: of the 65 expressions, most are anchors at column
zero (`^fn`, `^## `) and `search` already honours those. The ones that still
leave are a small tail — `^\s*//`, `25\.` — and the rest of what a shell grep
is used for is not a regex at all but context lines (`-A`, `-B`, `-C`), type
filters and gitignore-driven walks, none of which a pattern switch would
bring in. So the shell door does not close either way: the regex work would
add a second path next to the one that has to stay, not replace it.

`regex 1.13.2` is already in `Cargo.lock` (through `rstest_macros` and
`fancy-regex`) and needs no network, but it reaches the binary only from the
test chain; adding it to `pearl-tools` pulls `regex`, `regex-automata`,
`regex-syntax`, `aho-corasick` and `memchr` into the release artifact, which
is a dependency decision and not a run's to take alone.

## Options considered

- **Put a regex engine in `search`** — either the `regex` crate in-process or
  `rg` as a subprocess. In-process pays no baseline, which is the point of the
  tool, but changes the default meaning of every pattern: `.` becomes a
  wildcard and `queue.get` — the common search — becomes a fuzzy one, so the
  switch would have to be explicit and leave the default alone. It also adds a
  third matching semantics to explain (search, GNU grep, ripgrep), a dependency
  to carry, and an error path the model can read and act on. The gain is the
  small tail above.
- **Recognise more commands in the shell as read-only and dispatch them to
  `search`.** The runner already knows `rg`, `grep`, `egrep`, `fgrep`, `sed`,
  `find` and `git grep` as looking commands, and already refuses `rg --pre`;
  the recognition is not what is missing. Rerouting them re-opens the whole
  problem ADR 34 closed: a tool call becomes a shell op's parsing problem
  again, and `semgrep` and friends need their own rule packs and their own
  output format, for a value well under their cost.
- **Leave `search` as it is and leave the tail in the shell.** Chosen.

## Decision

`search` stays text with a leading `^`, and the refused constructs stay refused
with "use bash grep for a pattern". No regex engine enters `pearl-tools`, and
no shell command is rerouted to `search`.

## Consequences

The tail of patterns the tool cannot express — `^\s*//`, `25\.`, context
lines, type filters — keeps going through the shell and keeps paying for a
baseline. That price is now a settled choice rather than an open question:
ADR 34's "obvious next step" is closed, not deferred.

Cost: a known gap that is not being closed, and one more sentence in the tool
description's story; the alternatives priced in ADR 34 and in the questions
above stay available if the tail ever grows.

Amends [34](0034-why-search-matches-text-and-not-a-pattern.md): the engine
question left open there is answered here.
