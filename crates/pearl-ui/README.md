# pearl-ui

The PEARL product surface: the flat queue list, the report beside it, key
handling, pickers, settings screens and telemetry, plus the live host adapter
that runs PEARL's app on `pearl_tui::run`.

The generic toolkit (geometry, fitting, marks, style, host loop) lives in the
[`pearl-tui`](https://github.com/OverbearingPearl/pearl-tui) repository and the
draft/completion layer in its `pearl-input` crate; this crate re-exports them
under the module paths product code has always used.

Part of the [PEARL](https://github.com/OverbearingPearl/pearl-agent) family.

## In the family

- **Built on:** `pearl-balance`, `pearl-clipboard`, `pearl-core`,
  `pearl-cost`, `pearl-emacs`, `pearl-gauge`, `pearl-git`, `pearl-image`,
  `pearl-input`, `pearl-price`, `pearl-sandbox`, `pearl-settings`,
  `pearl-terminal`, `pearl-text`, `pearl-tools`, `pearl-tui`, `pearl-vim`, and
  `pearl-gwt` for its stories.
- **Used by:** `pearl-agent`.
