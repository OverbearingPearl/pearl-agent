# pearl-sandbox

The OS's own confinement for shell commands: Seatbelt on macOS, Landlock on
Linux, AppContainer inside a Job Object on Windows. It owns the policy, the
spawned child, output sink, and the refusal vocabulary that tells the surface
what the OS stopped.

Part of the [PEARL](https://github.com/OverbearingPearl/pearl-agent) family.

## In the family

- **Built on:** nothing from PEARL.
- **Used by:** `pearl-agent`, `pearl-git`, `pearl-runner`, `pearl-ui`.
