# 98. Why money on the status line names an interval

Date: 2026-12-13

## Status

Accepted. Amended 2026-12-13: windows are spoken as money alone and stay
silent when unpriced; a successful balance refresh restamps the reading.
Amended again: the meter joins the header, amounts use two significant
figures with the `≈` tight to the number, the balance counts down to refresh
instead of showing its age, and each bill is priced at its own stamp, house
and model. Amended again: the header's `↑ ↓ ms` total counts only the rounds
this launch billed; bills read back off the log still feed the three windows
and the dashboard, but never the total sitting beside the launch's own token
and cache readings.

## Context

A running total is not a reading. `↑84.6k ↓334` says what the directory has
been billed since the beginning of time, and a person who glances at it once
an hour cannot tell whether the number came from the last task or from a night
of work. A balance has the same fault: `110.00 CNY` says how much is left and
nothing about when it was measured.

A balance is also not a spend. Recharges, expiring credits, refunds and other
tools using the same key all move it. Of the twenty houses in the catalog only
five publish an endpoint that answers with a balance using the inference key.

## Options considered

**Write the lifetime total and let the reader remember.** Rejected. The
reader cannot remember what the program did not record.

**Poll every house on launch and put a balance on every row.** Rejected.
It multiplies credential use by the catalog, makes the default list depend
on billing endpoints, and gives a single answer to a key that pays for
several rows.

**Use balance deltas as the spend reading.** Rejected. It needs two samples
five minutes apart, which brings back polling; it cannot separate a spend
from a recharge; and it cannot say which model spent what.

**Stamp each bill when the endpoint answered, and fold the stamped bills into
named intervals. Show a balance only for the selected row's house, only when
the house publishes one.** Chosen.

## Decision

Every `Bill` carries `at`, epoch milliseconds from the answer, optional so
older logs stay readable. The runner stamps the bill and the gauge with the
same instant. `Gauge::seed_bills` brings stamped bills from the log into a new
launch; unstamped bills remain in the log and in no window.

The surface reads three half-open windows, `5m`, `1h` and `1d`, over the
stamped bills. Each window names itself and carries money: either `usage.cost`
the endpoint reported, or an estimate from a rate card. Windows holding the
same reading share one label, `5m/1h/1d≈¥0.0042`. The meter sits on the header
beside the balance and the lifetime total: two amounts on a row of their own
cost a whole line of the work, so a narrow window drops them first. The token
split stays with the total; repeating it in the meter made one session say the
same thing twice. A window with neither reported money nor a card is omitted.
Amounts take two significant figures and the `≈` is tight to the number.
Each bill is priced at its own stamp, house and model, so a peak-hour charge
keeps the peak rate after the peak has passed, one house's bill is never read
in another's currency, and a model change inside a house cannot reprice work
the earlier model already answered.

A balance is attached to a house, not to a model or a model id. It is fetched
off the loop into a mailbox the surface reads while drawing; a round trip
never holds a key or a frame. Only houses with a published endpoint appear.
`bal …` means in flight, `bal ?` means it never answered, `bal ¥4.6 297s`
counts down to the next refresh, and `bal ~¥4.6 due` means the last successful
reading is unconfirmed and overdue. The time is a countdown to refresh, not
an age: an age makes a reader work out what it means, while a countdown says
when a new number is due. A fresh answer is stamped with its own instant so
the countdown restarts at 300s; a failed refresh keeps the last success's
stamp so the countdown runs out in view. Stamping a success with the previous
instant made a refreshed balance read 6m where it should read `now`. No key,
no polling, no currency conversion, no cross-house sum.

## Consequences

Bills written before this decision have no window. That is honest: a number
with no time cannot be placed in one. Adding `at` is a schema addition, not a
rewrite of the log.

The balance stays a separate reading from spend. It answers "can this key
keep going"; the windows answer "what did the last minutes cost". A
`429` or `402` from the inference endpoint remains the hard signal that the
money ran out.

Stories: `crates/pearl-core/tests` for the stamped bill and the windows,
`crates/pearl/tests/balance-tests.rs` and `window-tests.rs` for what a person
reads on the status line.

Cost: one optional field on a bill, one background fetch for the selected
house, and three windows drawn from bills the log already kept.
