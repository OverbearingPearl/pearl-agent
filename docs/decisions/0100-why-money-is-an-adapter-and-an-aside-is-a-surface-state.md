# 100. Why money is an adapter and an aside is a surface state

Date: 2026-12-13

## Status

Accepted

## Context

`pearl-core` was described as the task queue, but it had grown four modules
that the queue itself never read: `aside`, `balance`, `price` and `dialect`.
They had landed there because two product crates needed the same type and the
layer rule in `config/ci.toml` forbids a product crate from depending on
another: anything shared had to be pushed down to `core`. The result was a
bottom layer that claimed to be a queue and also held a vendor table, a rate
card, a side question and a vocabulary of thinking levels.

The same rule gives the answer. Two product crates sharing a type is a reason
to put the type in the lowest layer that both may depend on, not automatically
in the lowest layer of all. `adapters` is visible to every product crate and
can hold facts about the world that the queue does not own.

One of the four is not like the others. `dialect` is read inside
`pearl-core::settings` to validate a thinking level and to answer the
`dialect` knob; moving it to `pearl-provider` would make `core` depend on
`adapters`, against the arrows. `aside` is read only by the surface: it is a
question living on the screen, with no node, no scheduler entry and no line in
the log.

## Options considered

**Leave all four in `core`.** No churn, and the layer check stays quiet. Price:
the crate's own description stays false, and a reader looking for the queue's
vocabulary has to pass through a vendor endpoint table to find it.

**Extract all four into one adapter crate.** Cleaner by ownership, except that
`dialect` cannot move without an upward dependency, and `aside` has no adapter
to speak to. Price: the layer check would fail on the first `use`.

**Split by who owns the fact.** `pearl-money` takes `balance` and `price` and
the two network acts that feed them; `aside` moves into `pearl-tui`; `dialect`
stays where settings reads it. Cost: three import paths change, and the new
crate needs its own row in the layer table and its own version in the family's
lockstep.

## Decision

The third option. `pearl-money` is an internal crate in the `adapters` layer.
It holds the balance table, the parser, the off-loop fetcher with its
generation guard, the rate card and the catalog refresh. It depends on
`pearl-core` for `Cost` and on nothing else in the family. `pearl-tui` holds
`aside`. `pearl-core` keeps `dialect`.

The crate is internal: nothing in the family consumes these types yet, and the
public words (`house`, `Cost`) name PEARL's own model. A day when another host
wants them is a day to design an outside vocabulary, not to rename fields in
place. If that day comes and more than one consumer appears, one crate stays
one crate: a balance and a card share the `house` key and the rule that no two
houses are summed.

## Consequences

`config/ci.toml` names the new crate in `adapters`; `make lint` enforces that
`money → core` is legal and `core → money` is not. The `README.md` dependency
diagram is the map: internal crates are drawn with their modules, family
crates outside this workspace are black boxes.

The stories move with the code: the aside's state stories now run in
`pearl-tui`, the balance and price stories run in `pearl-money`, and the
product-level stories still read what a person sees on the status line. A
story at the product level cannot be satisfied by a struct field, so the
surface assertions stay where they were.

Cost: three crates import paths that used to say `pearl_core` now say
`pearl_money` or `pearl_tui`, and the family's version bump now covers one more
manifest. The queue itself is smaller and says only what it is.
