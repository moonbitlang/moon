# Moonrun design

Use the [developer guide](../README.md) for setup and implementation references.
Choose a design by the decision you need to make.

| Question | Design | Detailed contracts |
| --- | --- | --- |
| Where does code for one Wasm program belong? | [Runtime architecture](runtime-architecture.md) divides responsibility among adapters, Host Domains and Raw Operations. | [Wasm adapters](../wasm-adapters.md), [Worker cancellation](../worker-cancellation.md) |
| What can one program see and do? | [Runtime semantics](runtime-semantics.md) covers virtual state, authority and child inputs. | [Authority closure](authority-closure.md), [system access](../system-access.md) |
| Who manages several executions? | [Execution architecture](execution-architecture.md) covers the Engine's flat process table, parentage and shutdown. | [IPC sessions](ipc-execution.md) |

Count executions separately from Wasm modules. A Runtime can contain several
related Instances. Two Runs of one Loaded Module can have different environments
and independent lifetimes. See the [glossary](../../../CONTEXT.md).

## When a virtual guest spawns moonx

| Decision | Owner |
| --- | --- |
| Decode the import and deliver its result | The [Wasm Adapter](runtime-architecture.md#three-layers-for-host-operations) borrows Guest Memory for one call. |
| Check the command, resolve the executable and derive the child's Env, cwd, streams and restrictions | The parent's [Host Process](runtime-semantics.md#preparing-a-spawn) uses its own Runtime. |
| Admit the child, record its parent and publish completion | The [Engine](execution-architecture.md#one-table-many-relationships) supervises the child alongside unrelated executions. |
| Build and deliver a requested artifact | [Moon](../../../../../docs/dev/design/moon-run-process-lifecycle.md#supervised-artifact-delivery) publishes the build result. [Moonrun](execution-architecture.md#artifact-preparation-and-command-selection) loads it and owns execution through cleanup. |

## Applying the design to changes

Before registering an import, identify the owner of each effect, the Runtime
inputs it uses and the authority it requires. Include indirect library effects.
For asynchronous work, identify who retains each Resource, what cancellation
targets and when cleanup finishes. For a new backend, exercise the same
contracts through the library without depending on the CLI.

| Change | Scenarios to check |
| --- | --- |
| Engine or backend | Distinguish [guest outcomes](../../../tests/engine_outcomes.rs) from host errors and check [backend limits](../../../tests/engine_backends.rs). |
| Runtime isolation | Run one module with different [directories](../../../tests/working_directory.rs), [environments](../../../tests/core_environment.rs) and [streams](../../../tests/stdio.rs). |
| Imports and grants | Compare [legacy](../../../tests/legacy_host_imports.rs), [async](../../../tests/numeric_host_imports.rs) and [WASI](../../../tests/wasi_imports.rs) behavior. Check [denials](../../../tests/filesystem_authority.rs) and [directory moves](../../../tests/async_relative_fs.rs). |
| Child derivation | Check [policy composition](../../../tests/policy_composition.rs), [stream grants](../../../tests/stdio_authority.rs) and [child control](../../../tests/guest_process_control.rs). |
| Lookup | Vary caller PATH and child Env independently. Check [cwd overrides](../../../src/process/tests.rs), [Linux retries](../../../src/process/os/fork_exec.rs) and [Windows caller cwd](../../../src/process/tests/windows.rs). |
| Handoff and shutdown | Exercise [frontend responses](../../../tests/moonx_frontend.rs), [artifact delivery](../../../tests/moon_handoff.rs), [recursive execution](../../../tests/recursive_moon.rs), [termination races](../../../tests/run_termination.rs) and [reaping](../../../tests/process_tree.rs). |

Record gaps in the [tracker](../architecture-tracking.md). When touching an
implementation with a known gap, leave a focused `FIXME` or `TODO` that states
when it can be removed.

## Decision index

[ADR 0012](../../adr/0012-preserve-embeddability-and-runtime-owned-host-semantics.md)
defines embedding, Runtime ownership and supervision. For guest ABI and
upstream provenance, see the repository's [Async Wasm Host Boundary](../../../../../docs/adr/0001-async-wasm-host-boundary.md).
Evaluate native compatibility using the MoonBit wrapper together with its C stub.

| Contract | Moonrun ADRs |
| --- | --- |
| Host-owned results, completion queue and fresh memory on delivery | [0001](../../adr/0001-copy-worker-results-through-host-completions.md), [0004](../../adr/0004-use-host-completion-queue-for-wasm-workers.md), [0007](../../adr/0007-split-read-job-guest-destination-from-host-buffer.md) |
| Native-shaped Worker and Job behavior, threads, coroutine suspension and ownership | [0002](../../adr/0002-preserve-native-shaped-worker-boundary.md), [0003](../../adr/0003-use-native-shaped-worker-threads-first.md), [0005](../../adr/0005-suspend-coroutines-for-wasm-worker-jobs.md), [0006](../../adr/0006-let-workers-own-running-jobs.md) |
| Acquired Resources and one Handle namespace per Runtime | [0008](../../adr/0008-own-resources-behind-boundary-handles.md), [0009](../../adr/0009-use-one-handle-namespace.md) |
| Preserve descriptor blocking mode and share the host-owned stat result | [0010](../../adr/0010-preserve-stdio-blocking-mode-for-compat-imports.md), [0011](../../adr/0011-use-a-stable-host-owned-generic-stat-result.md) |

**Proposed.** [ADR 0013](../../adr/0013-define-the-moonrun-core-at-the-ffi-boundary.md)
explores the core's FFI boundary, memory access and Worker execution.

MoonBuild separately defines the [outer command lifecycle](../../../../../docs/dev/design/moon-run-process-lifecycle.md)
and [command output](../../../../../docs/adr/0004-separate-command-results-from-user-logs.md).
