# 96. Why the product is named pearl-agent

Date: 2026-12-12

## Status

Accepted

## Context

ADR 38 renamed the loop crate from `pearl-agent` to `pearl-runner` because
`agent` names the model, not the runner. That decision was about one crate
inside the product. It left the product itself without a name of its own:
the repository, the local directory and the package were all `pearl`.

`pearl` is already a published crate on crates.io, at version 0.21.0. The
product cannot take that name without colliding with another library. A
binary has no such namespace to share, so the command can stay short.

The family uses `pearl-` as a prefix for its published libraries:
`pearl-text`, `pearl-vim`, `pearl-emacs` and `pearl-gwt`. A product named
`pearl-agent` reads as the thing that uses those libraries. In the prose,
`agent` still names the model that a runner drives, as ADR 38 settled.

## Options considered

**Keep the package `pearl` and publish it under another name.** Two names
for one product, and the name a reader finds in the registry is not the
one the binary prints. Rejected.

**`pearl-harness`.** ADR 38 rejected `harness` for the loop, and the same
word is no better for the product: it describes how a model is driven,
not what the human sees. Rejected.

**Name the package `pearl-agent` but keep `lib = pearl`.** Two library
names for one crate, and `pearl` is the name already taken in the
registry. Rejected.

**Call the binary `pa`.** Two letters are easy to collide with another
tool and say nothing about what starts. The product name is worth the
extra keystrokes. Rejected.

## Decision

The repository, the local checkout, the remote and the package are
`pearl-agent`. The library crate is `pearl_agent`, the default for that
package name. The binary stays `pearl`, because it is the product a
person runs, not a compatibility alias.

The internal loop stays `pearl-runner` (ADR 38). The `pearl-` prefix of
the family's libraries stays as it is. No compatibility package or alias
is published under the old name.

## Consequences

The old GitHub URL redirects to the new repository, and the README, CI
config and family links name the new one. `cargo install pearl-agent`
installs a command called `pearl`. A reader who sees `pearl_agent` in a
`use` line and `pearl` on the command line is seeing one product at two
surfaces, not two crates.

The ADR numbering lock was one behind the records: ADR 95 existed without
having issued a number. It is repaired here, so the next record cannot
take 95 again.

Cost: a rename with no behaviour change to show for it, and one more name
(`pearl-agent` the product, `pearl-runner` the loop, `agent` the model)
for a newcomer to learn.
