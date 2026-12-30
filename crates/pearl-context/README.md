# pearl-context

The context policy shared by the rest of PEARL: the model's context window and
its fixed 90% / 20,000-token compression line, the calibrated token meter, and
the per-row cache-fall watch.

Part of the [PEARL](https://github.com/OverbearingPearl/pearl-agent) family.

## In the family

- **Built on:** nothing.
- **Used by:** `pearl-settings` (window and budget), `pearl-log` (meter
  re-export) and `pearl-runner` (budget, meter and cache watch).
