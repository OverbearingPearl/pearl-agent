# 230. Send a oneshot row's model to the endpoint its candidate names

Date: 2026-12-30

## Status

Accepted

## Context

A model choice is an endpoint and an id together (catalog, ADR 148): the
chosen candidate decides both what a normal row asks for and where it asks.
A oneshot row's model was a bare string, while the request's endpoint always
came from the status bar's chosen candidate. Picking a oneshot model from
another candidate therefore sent that candidate's id to the bar's server: a
`deepseek-v4.1-flash-1214` at `https://api.deepseek.com` is not a model that
server knows, and a 400 ended the row at round zero. The same gap ran through
the row's context window, its billed house and its price card, all read from
the bar's house.

## Options considered

- **Refuse a oneshot model not on the bar's endpoint.** Simple, but the whole
  point of the page is to pick another model for one row; refusing it deletes
  the feature.
- **Resolve the endpoint from the model id at request time by searching the
  candidate list.** Works until two candidates carry one id on different
  endpoints, and silently changes where a placed row goes when the list is
  edited.
- **Carry the candidate's endpoint with the row's model.** The row holds what
  the human chose; editing the candidate list later does not move a row
  already placed.

## Decision

`Oneshot` (in `pearl-core::node` and `pearl-settings`) gains `endpoint:
Option<String>`, emptied when the row follows the bar. The picker and
`oneshot model <id|house/model>` write the candidate's endpoint beside its
model; a bare id no candidate knows stays on the bar's endpoint. `oneshot
endpoint <url|follow>` overrides it by hand and round-trips through the config
file.

The runner scopes the row's endpoint on the request's task through
`pearl_runtime::with_endpoint`; the client reads `current_endpoint()` before
falling back to the chosen candidate, so the override lasts exactly one
request and no other line or row sees it. The row's billed house and its
context window read the row's own endpoint, so an estimate or a bill is never
priced against the wrong house.

## Consequences

- A oneshot model chosen from another candidate reaches that candidate's
  server; the 400-at-round-zero failure is gone.
- No behaviour changes for rows that follow the bar, or for normal rows: no
  endpoint is scoped and the provider is asked exactly as before.
- The config file keeps a second line (`oneshot endpoint …`) beside `oneshot
  model …`; a config written before this change loads with the endpoint
  resolved from the candidate list.
- A oneshot model from no candidate can still be typed and goes to the bar's
  endpoint, as before.

Cost: a new `Option<String>` on two `Oneshot` types, one `task_local` in
`pearl-runtime`, and one route lookup per model request.
