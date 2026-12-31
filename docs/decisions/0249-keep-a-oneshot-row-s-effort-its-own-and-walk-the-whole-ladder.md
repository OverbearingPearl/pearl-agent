# 249. Keep a oneshot row's effort its own and walk the whole ladder

Date: 2027-01-01

## Status

Accepted. Amends
[186](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md):
the oneshot page's effort is the row's own reading, not a follower of the
status bar. Amends
[230](0230-send-a-oneshot-row-s-model-to-the-endpoint-its-candidate-names.md):
the model's endpoint decides the effort ladder the page offers, and files the
row's thinking refusals.

## Context

The oneshot page (`o`) offered an effort rung that could not be reached. Its
cursor stepped the ladder starting at `o.effort.or(settings.effort())`, so a
status bar sitting on `high` walked `high → xhigh → max → high` and the
ladder below it — `low`, `minimal`, `off` — was not on the menu at all.
`auto` was not either: it was rendered as whatever the bar said, so "the row
sends no word" and "the row sends the bar's word" were one row on screen.

The same coupling ran through three other places. The ladder came from
`settings.dialect()` — the bar's chosen candidate — so a oneshot model picked
from another candidate was offered the wrong house's rungs. The runner's
`row_effort` fell back to `settings.effort()` when the row had no rung of its
own, which meant a oneshot row silently asked with the bar's strength. And a
400 about the thinking field filed the whole ladder against the bar's address,
teaching the bar a fact about a server it does not use.

## Options considered

- **Only fix the start of the step.** Rejected: the ladder would be complete
  while the row still rode the bar's rung whenever the human had not chosen
  one, so the same question ("what does this row actually send?") would still
  have two answers.
- **Keep the row following the bar until the human sets one.** Rejected: it is
  the coupling, not the step, that hides rungs — and a reading that silently
  changes when someone else's knob moves is a reading that cannot be read.
- **Make the row's effort its own and the ladder the row's endpoint's.** Taken.

## Decision

`Oneshot::effort` is the row's own rung, and `None` there means `auto`: send
nothing and let the endpoint decide. It never follows the status bar, in either
direction — the page opens on `auto` however the bar is set, and stepping the
page never writes the bar.

The ladder is `Settings::oneshot_effort_ladder`: `auto` first, then every rung
the row's own endpoint can say, weakest first, with a rung that endpoint
refused stepped over. The house is read from the row's own endpoint when it
names one, else from the bar, through the same `Silent → OpenAi` correction the
bar gets. `oneshot effort <rung>` is judged against that same dialect, and a
model change that crosses to a house with no word for the rung in force drops
it back to `auto` and says so.

The runner reads `row_effort` from the row alone: `None` is `auto`, never
`settings.effort()`. A refusal about the thinking field on a oneshot row is
filed against the row's own address (`refuse_the_field_for_oneshot`), so the
bar's ladder is not taught a fact about a server it does not use. The report
names an absent rung as `auto · the endpoint decides` rather than as the bar's.

## Consequences

- The oneshot page offers the whole ladder: `auto`, `off`, `minimal`, `low`,
  `medium`, `high`, `xhigh`, `max` on a budget house; a word-only house drops
  `max`, as the bar's own ladder does.
- A oneshot row is independent of the status bar: neither its readings nor its
  requests move when the bar's effort, model or dialect changes.
- A oneshot row with no effort set sends no reasoning field at all. A human who
  relied on the row inheriting the bar's rung now sets it on the page.
- A line that names a rung the row's endpoint cannot say is still refused with
  that dialect's own sentence; a model change across houses falls back to
  `auto` instead of failing.

Cost: one more ladder to read from settings, and a human setting a oneshot
row's effort on the page where they set its model.
