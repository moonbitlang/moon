# `moon run` process lifecycle

[`moon run`](../../../crates/moon/src/cli/run.rs) either launches a program
and waits for it or publishes Wasm for an existing Moonrun host. The choice
determines how long Moon holds the build lock. See [ADR 0009](../../adr/0009-keep-moon-as-the-parent-during-run.md)
for the trade-offs behind synchronous waiting.

## Ordinary launch

1. Acquire the target-directory lock, plan the build and produce the artifact.
   During dry-run planning only module-level prebuild scripts require the lock
   because they can update persistent inputs.
2. Prepare a `std::process::Command` with inherited standard streams and
   release the build lock before starting the program.
3. Install parent-side signal handling. Spawn directly without temporarily
   blocking `SIGCHLD`. On Windows assign the child to a kill-on-close Job Object.
4. Block on `wait`. Return through the caller scopes to remove temporary
   projects, finalize the Chrome trace and pass the exit code to `main`.

| Platform | Terminal interruption and exit |
| --- | --- |
| Unix | Ctrl-C reaches the child while Moon stays alive for cleanup. A child killed by a signal yields `128 + signal` as Moon's normal exit status. |
| Windows | The console delivers Ctrl-C separately to parent and child. Moon's handler keeps it alive. The Job Object cleans up descendants when the parent exits. |

Uncatchable termination such as `SIGKILL` can bypass cleanup.
[`moon test`](../../../crates/moon/src/run/child.rs) shares command
construction and converts to Tokio in its own runner. On macOS the test
runner restores the original signal mask in the child before `exec`.

## Supervised artifact delivery

[Moonrun](../../../crates/moonrun/docs/dev/design/execution-architecture.md#artifact-preparation-and-command-selection)
can ask `moon run` or [`moonx`](../reference/moonx.md#supervised-execution)
to prepare Wasm with the private prefix `--moonrun-artifact-handoff <directory>`.
Moon exits after publication.

```mermaid
sequenceDiagram
    participant E as Moonrun
    participant M as Moon helper
    participant D as Delivery directory
    E->>M: Request Wasm in a private directory
    M->>M: Build or acquire the artifact
    M->>D: Copy Wasm, optional source map and policy
    M->>D: Publish result.json last
    M-->>E: Exit successfully
    E->>D: Load the manifest and artifact
```

[`RunHandoff::publish`](../../../crates/moonutil/src/run_handoff.rs) records
the original executable path, arguments, effective cwd and policy source
directory. Finish publication before releasing build locks or removing
temporary source. Standalone builds retain their `BuildSession` in
`StandaloneWasm` through publication. Ordinary `moonx` and prebuild script
execution drop that result before launch. Normal build caches stay with Moon.

`moon run` rejects native, JS and LLVM handoff targets before consuming input
or building. Dry-run, build-only and profiling are also incompatible with
handoff. Public `moon build` remains build-only.

For Wasm, `moon run --wasm-policy <path>` forwards the policy source to
Moonrun. Omit the copy when the supervisor already selected a policy.
[Moonrun resolves execution settings and permissions](../../../crates/moonrun/docs/dev/design/runtime-semantics.md#execution-configuration).
Native and Node launches use the ordinary process path.

## Regression coverage

- [Run command tests](../../../crates/moon/tests/test_cases/moon_commands/run.rs)
  exercise temporary-project removal, trace JSON validity, arguments,
  backtraces and backend behavior.
- [Native abort](../../../crates/moon/tests/test_cases/native_abort_trace/mod.rs)
  checks the signal exit code and preserves the child's panic output.
- [Nested waits on macOS](../../../crates/moon/src/run/child.rs) exercise a
  child that waits asynchronously for its own child. Use observable behavior
  to catch inherited signal-mask failures.
