# 159. Point a repeated read at the entry that already answered it

Date: 2026-12-24

## Status

Accepted.

Amends [156](0156-price-each-tool-result-once-against-the-fold-point.md) and
extends [79](0079-why-a-folded-line-can-be-asked-for-again.md).

## Context

A task in the log (`a6ed8e76`, 70 bills, 5.0M input tokens, 97.7% cached)
made 75 `read` calls over only 20 paths and 64 `search` calls. The same
files and ranges were requested again and again: one test file was read 16
times, a picker 13 times, an app module 9 times. The older `seen_reads`
map warned once per path and was cleared at every fold, so overlapping
ranges were still sent in full and a folded file could be re-read at full
price. Each repeated result is paid again on every later round as cached
prefix, and it crowds the working tail toward the fold point.

`search` had a related bound problem. It returned up to 200 matches and
32 KiB, but the wire truncates a tool result at 8 KiB and keeps only its
head and tail. A large search therefore lost the middle of its match list
and often the `... N more matches` line that told the model how to narrow
the query. The model then searched again, adding another round.

Trimming and model compression are not the same operation. A deterministic
trim or pointer is a projection of bytes already present: replaying the
same history produces the same prefix, so the provider's prefix cache
still matches. A model-written summary produces new bytes in the middle of
the conversation, invalidating every cached token after it, and costs a
model call. Pearl keeps deterministic folds and pointers
([156](0156-price-each-tool-result-once-against-the-fold-point.md)).

## Options considered

**Refuse a repeated read with an error.** Rejected. A refusal costs a
round and teaches nothing; the model needs a path back to the bytes.

**Re-send the previous result from memory.** Rejected. It is the same
bytes and the same prompt cost; the log already stores them at a seq.

**Drop old outputs silently.** Rejected. The model would not know what it
lost; seq pointers preserve recoverability
([79](0079-why-a-folded-line-can-be-asked-for-again.md)).

**Keep a cache by exact argv only.** Rejected. The log shows overlapping
ranges with different offsets and limits; containment catches more.

## Decision

1. The runner keeps, per path, the line spans it has answered and the log
   seq that holds each one. A new read whose requested range is fully
   covered by one earlier span is answered on the wire with a short
   pointer to that seq instead of the same file bytes. The original output
   is still logged for audit.
2. `search` is remembered by `(text, path, glob, ignore_case)`. An exact
   repeat is answered with a pointer to the seq of its first answer.
3. Any `edit` or `write` drops that path's read spans and all search
   entries; `bash` clears both maps because a shell command may touch
   anything. A read after a write is therefore never treated as current.
4. Folding no longer clears the memory: the seq stays readable through
   `read {"seq": N}` even after its stub replaces it on the wire.
5. `search` caps fall to 100 matches, 6 KiB and 300 characters per line.
   The output, including the "more matches" notice, now fits inside the
   8 KiB wire limit, so the runner's middle truncation does not cut it.

## Consequences

- A repeat read or search costs a few dozen bytes instead of up to 8 KiB,
  and the model is given the exact seq to recover the content.
- Mutation safety is explicit: a write invalidates what it changed.
- Search answers stop losing their tail notice and their line numbers.
- The working tail spends more rounds below the fold point, keeping the
  prefix cache warm.

The theory is the same as in the serving stacks: prefix caching matches
identical token prefixes (vLLM APC; SGLang RadixAttention, Zheng et al.
2023; PagedAttention, Kwon et al. 2023), and every byte kept out of the
re-sent tail is cheaper on every later round. Long contexts also lose
middle material (Lost in the Middle, Liu et al. 2023), so a pointer to a
seq plus a narrow search is often more useful than a longer transcript.
The loop remains a ReAct-style exchange (Yao et al. 2022) whose round count
and payload dominate cost (MemGPT, Packer et al. 2023).

Cost: one small span list and search-key map per active task, and one
short pointer message on the wire when a repeat is detected.
