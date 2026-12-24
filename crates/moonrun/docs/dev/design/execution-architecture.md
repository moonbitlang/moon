# Moonrun execution architecture

**Who manages several Wasm executions?** Each [Engine](../../../src/engine.rs)
has one process namespace. As [Supervisor](../../../CONTEXT.md), it manages
admission, control, adoption and completion. Clones share the same
backend and namespace. Construct a new Engine for an independent namespace.

## One table, many relationships

Suppose one embedder starts A and D independently. A spawns B and C. Here
are two views of the **same four admitted executions**.

```mermaid
flowchart TB
    subgraph control["One Engine controls all four"]
        S[Process table] --> A1[A]
        S --> B1[B]
        S --> C1[C]
        S --> D1[D]
    end
    subgraph family["Two independent roots"]
        A2[A] --> B2[B]
        A2 --> C2[C]
        D2[D]
    end
```

| Event | Effect |
| --- | --- |
| The host calls `terminate(A, outcome)` | Only A receives the request. B, C and D keep running. |
| A exits while B and C are live | The Engine adopts B and C as roots. D is unaffected. |
| The host calls `request_shutdown(outcome)` | Admission closes and all members receive termination requests, including adopted roots. Callers still collect results. |

The [process table](../../../src/process_tree.rs) holds identities, parent
links, control and completion. Keeping Engine and Runtime references out of
the entries lets a Runtime refer to its Engine without a cycle. Parentage
supports guest child control. [Child state and authority](runtime-semantics.md#virtualization-and-inheritance)
are supplied separately. Sharing a Loaded Module creates no parent link.

## Library contract and execution ownership

[Embedding callers](../../../README.md#rust-library) choose placement and
[guest process behavior](runtime-semantics.md#execution-configuration)
independently. The table below describes Engine membership, even when the
guest sees an OS PID.

| Entry point | Where it runs | When it joins the table | Who takes the result |
| --- | --- | --- | --- |
| `run`, `run_file`, `run_moon` | Calling thread | Only for Virtual or IPC execution | The synchronous caller. Its entry is removed on return. |
| `spawn(parent, module, options)` and managed variants | Managed thread | Always, including Native | The holder of the control identity uses `wait`. |

The same Loaded Module can back multiple Runs. Each gets its own Runtime.
`snapshot` includes exited members awaiting collection. The CLI owns OS
signal capture and applies the outcome to the host process. Library callers
choose their own signal and shutdown behavior.

**Backend limits.** All supported backends can run on the caller thread.
Managed execution, virtual identities, IPC and forced interruption currently
require V8. Reject unsupported operations explicitly. The library and virtual
process interfaces are experimental. Preserve the guest ABIs and ordinary
native behavior when changing them.

## Artifact preparation and command selection

`Engine::run_moon` and `spawn_moon` accept host-selected `moon run` and
`moonx` invocations. A virtual guest can spawn only `moonx` for a local
`.mbtx` script or registry package. Other commands, including `moon run -`,
fail as unsupported. Native mode continues to use OS spawning.

```mermaid
flowchart TD
    X[moonx] --> F{Embedded frontend}
    F -->|Help, version or parse error| S[Write to bound streams and return status]
    F -->|Execute| H[External preparation helper]
    M[Host-selected moon run] --> H
    H -->|Wasm handoff| E[Engine loads and runs Wasm]
    E --> C[Release delivery directory after teardown]
```

- **Frontend.** Guest spawn still requires [authorization and lookup](runtime-semantics.md#preparing-a-spawn).
  Engine uses the shared `moonutil::cli_support` moonx grammar. Frontend
  responses preserve Clap's stream and exit code even on write failure.
  They require no helper or delivery directory. Preserve [program arguments](../../../../../docs/dev/reference/moonx.md#supervised-execution)
  after the input verbatim.
- **Handoff.** [Preparation](../../../src/process/prepare_artifact.rs) invokes
  the [Moon helper](../../../../../docs/dev/design/moon-run-process-lifecycle.md#supervised-artifact-delivery).
  Engine requires both successful exit and a Wasm artifact. It keeps the
  delivery directory, source map, arguments, cwd and executable origin through
  teardown. Moon owns normal build caches.
- **Cancellation.** A request accepted during preparation prevents Wasm
  startup. Preparation still waits for the helper to exit. See
  [helper cancellation](../architecture-tracking.md#execution-work).

A policy delivered with the artifact can select supervision before Wasm starts
when the host has not already selected a policy. A managed execution keeps its
PID. An inline preparation awaiting that decision is covered by caller
termination. If it needs admission later, the Engine checks shutdown under
the same lock used for spawning. Shutdown therefore blocks late admission.

## Guest child control

A Virtual guest can signal itself or its children and wait for direct children
through [Host Process](../../../src/process/control.rs). Unix supports SIGINT,
SIGTERM, SIGHUP, SIGKILL and the signal-zero probe. Windows uses Ctrl-Break for
graceful cancellation and exit code 1 for hard cancellation. An unhandled soft
signal terminates only its target. For a handled signal the caller chooses how
long to wait. Windows guest handles retain exit status after reaping.

Each managed execution has its own reaper. A slow thread cleanup cannot block
another member's completion. The parent Runtime owns wait Jobs and poll
registrations. On macOS a weak `Waker` connects completion to kqueue without
giving the table ownership of the parent's poller. A guest consumes the result
when it reads the Job. Cancelling or dropping an unread wait preserves the
child and the result.

## Termination and shutdown

```mermaid
flowchart LR
    P[Load or prepare] --> R[Run guest]
    R --> T[Runtime teardown]
    T --> C[Artifact cleanup]
    C --> F[Finalize outcome]
    F -->|Inline| I[Return to caller]
    F -->|Managed| J[Join thread]
    J --> W[Publish for wait]
```

The [termination receiver](../../../src/run_termination.rs) belongs to the
enclosing execution. The Run borrows it. Guest exit, external requests,
interrupt binding and finalization share a lock. The first accepted termination
wins over normal results and execution errors through cleanup. A panic unwinds
the caller thread or becomes a managed process failure.

V8 defers interruption during host conversions and Guest Memory borrows. A
host-only poll wakeup stays pending across wait entry and detaches before
return. It stays invisible to guest signal handlers. Blocking host I/O can
still delay teardown indefinitely.

Engine shutdown is irreversible across clones. Dropping an Engine leaves its
members running. Ordinary Native caller-thread Runs without IPC stay outside
the table and outside shutdown.

The [virtual CLI](../../../src/main.rs) forwards cooperative signals to the
root. On normal root exit it drains adopted roots and presents the root
outcome. The first unhandled signal, even during startup or cleanup, triggers
namespace shutdown. Repeated signals cannot replace it or bypass draining.
Session finalization restores the fallback signal route. [IPC hosts and clients](ipc-execution.md#signals-completion-and-teardown)
have different signal scopes.

## Process-wide dependencies

- Initialize V8 with [`moonrun::initialize`](../../../src/engine.rs) on the
  common ancestor of compilation and execution threads before creating them.
  Lazy initialization cannot repair an existing thread's protection keys.
- Ambient Env mutations can affect the embedder. Unix Worker signal handlers,
  Windows Job assignment of the embedding process and policy diagnostics on
  host stderr remain [embedding limits](../architecture-tracking.md#embedding-work).
  Route diagnostics separately from Runtime Stdio.
- Winsock stays initialized for the process lifetime. Guest cleanup disables
  new socket and DNS work only for that Host Network until reinitialization.
  Existing operations and other Runtimes continue.
