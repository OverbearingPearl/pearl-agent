# 251. Keep progress updates interactive and language rules on visible prose

Date: 2026-12-31

## Status

Accepted. Amends
[231](0231-tell-the-human-what-a-normal-row-is-doing.md) and
[242](0242-quote-the-person-s-own-words-so-a-row-answers-in-their-language.md).

## Context

Two natural-language rules had grown beyond what the product needs.

First, ADR 231 put FreeHand's progress-update paragraph into every normal
prompt, and the runner sent silence reminders on every normal row. FreeHand
itself turns `progress_updates` on for interactive sessions and leaves it off
in its headless runtime, because there is no person watching and the extra
prose is only cost. PEARL was spending those tokens on `pearl run` and other
surface-less launches too.

Second, ADR 242's oneshot clause told the model to write its *reasoning text*
in the person's language. That is an instruction about how the model thinks,
not about what the person reads. It can degrade reasoning quality and adds
tokens without helping the human. The normal prompt's language note had a
smaller version of the same risk: `Queue::language_anchor` can return a
forty-character sample that is only a path, so the note could ask a row to
write in a "language" it could not read from the sample and could contradict
the row's own words.

## Options considered

- **Keep both rules everywhere.** Rejected: it taxes headless runs and
  constrains hidden reasoning, the exact kind of harness intervention ADR 213
  was written to remove.
- **Drop the language rule and the progress paragraph.** Rejected: the
  product still owes a person an answer in the language they wrote in, and
  FreeHand's interactive progress updates are useful to a person watching.
- **Gate progress on a live surface, keep language on user-visible prose only,
  and quote only prose-like anchors.** Chosen: the model reasons however it
  reasons; only what the person reads is governed.

## Decision

- `NORMAL_PROGRESS` is included in a normal row's prompt only when a live
  surface is attached (`Runner::surface_read().is_some()`). The silence
  reminder is created and observed only on the same condition. A headless
  launch gets neither the paragraph nor reminders, matching FreeHand's
  interactive/headless split.
- The static normal prompt tail states the language rule for user-visible
  prose only: progress updates and the final answer follow the person's
  language; code, paths and tool arguments stay literal. Hidden reasoning is
  not mentioned.
- The oneshot language clause asks only for the final answer in the person's
  language; it no longer mentions reasoning text or progress updates.
- `language_note` quotes the person's words only when the anchor is usable
  prose: at least two alphabetic characters, and either a non-ASCII letter or
  something that is not a single path/identifier. A path-only anchor adds no
  note.
- No checkpoint protocol, stall detector or forced reorientation is added.
  Progress updates remain FreeHand's lightweight sentence, not a state
  contract.

## Consequences

Headless runs keep the FreeHand prompt and pay no progress-update tokens.
Interactive runs still show short progress sentences and still get bounded
silence reminders when the model goes quiet. Answers remain in the person's
language for normal and oneshot rows, while hidden reasoning is left alone.
The prompt goldens split into headless and interactive normal variants.

Cost: a path-only anchor on a PEARL-opened row yields no language note, so
such a row answers in English; this is preferable to a contradictory note
derived from a filename. Interactive rows pay the short progress sentence;
headless rows do not.
