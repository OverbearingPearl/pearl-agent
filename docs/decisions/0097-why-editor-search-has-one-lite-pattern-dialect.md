# 97. Why editor search has one lite pattern dialect

Date: 2026-12-13

## Status

Accepted

## Context

Vim and Emacs disagree about regular expressions. Vim has magic levels,
`\v`, `\( \)` and `\|`; Emacs has its own syntax classes and escapes. A
host that promised either dialect would have to carry a second matching
engine, and a person moving between the two styles would have to learn
both just to search a buffer.

Both styles already meet at one seam: their `/`, `?`, `:s`, `C-s` and
`M-%` paths go through `pearl-text`'s `find` and `find_all`, which return
character positions. The shared engine can live there, with the frontends
keeping only keys and prompts.

ADR 34 says the agent's `search` tool matches text and not a pattern.
That rule is about the tool the model calls, not about what a human types
into an editor. Its lesson still applies: a second matching semantics
must be explicit and must leave the default alone.

## Options considered

**Two full dialects, one per style.** Highest fidelity, highest price:
two engines, two sets of bugs, and no shared semantics to test. Rejected.

**One full regex engine behind both styles.** Adds a dependency to the
family's zero-dependency base, and a whitelist around it would still have
to reject the constructs that make the engines disagree. Rejected.

**Keep literal search only.** Honest, but it leaves both editors without
a way to say "match a shape", which is a normal thing to ask of either.
Rejected.

**One small dialect in `pearl-text`, with visible entry points in the
two frontends.** One engine, one test suite, and literal search unchanged
for muscle memory. Chosen.

## Decision

`pearl-text` owns one dependency-free lite dialect: `Pattern::compile`,
then `find` and `find_all` over the existing character-index contract.
The syntax is `. ^ $ * + ? {m,n} [] () |` plus punctuation escapes;
`\(`, `\)`, `\|` and `\{` are accepted as aliases for hands trained
elsewhere. Magic levels, backreferences, lookaround, POSIX classes and
case switches are refused. An invalid pattern is an explicit
`PatternError`, never a silent fall back to a literal needle.

The engine is bounded: patterns, nodes, repeat counts, matching steps and
results all have limits, and nested quantifiers are refused at compile
time. `find_all` advances on a zero-width match so it cannot loop. The
literal functions keep their current behaviour; a style that wants a
pattern asks for it by entering a visible regex mode.

## Consequences

The two frontends keep their own keys and prompts. A host that later
needs full Vim or Emacs syntax has a seam to replace: it can inject a
matcher rather than fork the buffer. Until then neither style can promise
a pattern from the other's dialect, and the prompt says so.

Literal search remains the default, so existing stories and habits do not
change.

Cost: a dialect a reader has to learn once, smaller than either editor's
and shared by both, and no promise of full fidelity to either style.

