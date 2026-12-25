# 60. Why a request stops at the row in hand

Date: 2026-11-30

## Status

Accepted. Amended by [165](0165-why-a-forked-line-carries-the-history-it-was-forked-from.md)
on a line forked from another line.

## Context

ADR 30 let every task read the rows of the whole list and let the shared line
read into every topic. The list is edited while the model works: after a resume
the human reordered the rows and started an earlier one. The digest carried the
title of a queued row below it -- a long human request about two display
defects -- and the task answered those defects instead of the question it had
been given. The row was not another line of work and its conversation was not
to blame: its title alone was enough to redirect the answer.

The same run carried a settled row from the shared line into a topic as full
talk. That was the intended boundary in ADR 30, but it makes a line of work
answerable from a conversation the human never put in front of it.

## Options considered

- **Keep the whole list and shorten each row.** A title can be a whole
  request; truncating it hides the request without removing the invitation to
  answer it.
- **Mark below-cursor rows as pending in the digest.** One more sentence for
  the model to weigh against a sentence that reads like an instruction. A row
  that must not be read is better absent.
- **Scope by position and by line.** The rows at or above the one in hand, on
  its own line: the topic it sits under, or the shared line. What is above is
  history the human has already asked about; what is below is a plan.

## Decision

A request carries conversation and digest from the rows at or above the one in
hand, on its own line. `Queue::context_tasks` names those rows; the log view
drops the rest before coverage is considered, and `Queue::digest` stops at the
row in hand, depth first. A row below the cursor is not named in the digest,
and a row on another line is not replayed into the conversation. A topic no
longer reads the shared line's talk.

## Consequences

A human who writes a task below the one running can edit and reorder it while
the model works without it becoming an unasked question. The digest still
names the finished rows above, so a task does not redo what is done.

Cost: a live queue decides what is context, so reordering rows changes the
next request; a task that was meant to read a row written below it will no
longer see it.
