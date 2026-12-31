# 252. Ask before splitting on a joining word

Date: 2027-01-01

## Status

Accepted. Amends
[241](0241-read-a-draft-s-split-before-it-is-committed-and-cut-joins-whole.md):
a bare semicolon the author typed is still acted on directly, but a split
whose boundary is a joining word such as `然后` or `then` now goes to the
split card first.

## Context

ADR 241 drew the line between a boundary the author typed and a boundary the
splitter guessed. A bare `；` or `;` sits on the author's side of that line:
they typed it between two clauses on purpose. A joining word is different.
`修 oneshot bug，然后深挖 Windows 问题` is one sentence with a connective,
and reading it as two independent tasks is a guess about intent, not a
punctuation mark the author chose as a separator. The splitter nevertheless
acted on the whole join table directly, so a draft the human meant as one
continuing instruction could be cut into rows before they saw it.

The same drift showed up in the split hint: it said `2 rows -- ⏎ splits` for
a connective join, promising a direct action that was not the author's own
separator.

## Options considered

- **Keep every join direct.** Rejected: the join table is a reading of prose
  structure, and the line between it and a shape-read split is too thin to
  justify acting without showing the rows.
- **Ask for every split, semicolons included.** Rejected again; ADR 241's
  log showed most splits are the author's own separator and a card on each
  would be noise.
- **Treat a join cut as a guess while keeping bare semicolons direct.**
  Chosen: the surface already has a card and a hint for guessed reads, so the
  distinction costs no new mechanism.

## Decision

`first_separator` now reports whether the boundary came from a joining word
or from a bare `;` / `；`. `split_on_separators` carries that bit into
`Split.guessed`, so a draft split only at a joining word opens the existing
split card (`2 rows -- ⏎ asks first`) and lands whole on Escape. A draft split
at a bare semicolon stays direct (`2 rows -- ⏎ splits`). Join matching and
the protection for quoted, backticked and in-token marks are unchanged.

## Consequences

A connective split is visible and refusable before it reaches the queue. The
surface no longer claims a guessed join was a separator the author wrote.

Cost: a draft like `fix the parser, then audit the installer` takes one extra
Enter. That is the same cost ADR 236 accepted for shape-read splits, paid on
the smaller set of connective joins.
