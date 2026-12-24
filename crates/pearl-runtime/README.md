# pearl-runtime

The execution and coordination layer: shared handles, line claims, worker
lifecycles and background watchers. It owns how work is run in
parallel and waited on, not what the work means.

Part of the [PEARL](https://github.com/OverbearingPearl/pearl-agent) family.

## In the family

- **Built on:** nothing from PEARL.
- **Used by:** `pearl-core` (shared handles), `pearl-runner` (lanes and
  workers), `pearl-gauge` and `pearl-settings` (readings and knobs), and
  `pearl-agent` (launch lifecycle).
