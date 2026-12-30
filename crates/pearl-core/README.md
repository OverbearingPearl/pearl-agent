# pearl-core

A persistent, editable tree of work the runner drains, built around the
`Line` model: each line binds a repository and branch, worklines carry their
own checkout, and rows run serially on a line and concurrently across lines.

Part of the [PEARL](https://github.com/OverbearingPearl/pearl-agent) family.

## In the family

- **Built on:** `pearl-cost`, `pearl-image`, `pearl-runtime`, and `pearl-gwt`
  for its stories.
- **Used by:** `pearl-agent`, `pearl-gauge`, `pearl-host`, `pearl-runner`,
  `pearl-ui`.
