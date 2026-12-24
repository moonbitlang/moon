# Moonrun runtime architecture

**Where should the code for one guest operation live?** The Wasm Adapter
speaks the guest ABI, the Host Domain decides what the operation means, and
a Raw Operation performs the effect. These are the three layers in
[ADR 0012](../../adr/0012-preserve-embeddability-and-runtime-owned-host-semantics.md).

## Ideal architecture

The goal is to reuse the **same Rust implementation of the middle layer** in a
native executable and in a standalone Wasm component. Compiling it for Wasm
makes dependencies on the engine and operating system visible at build time.

```mermaid
flowchart TD
    G[MoonBit guest Wasm] -->|Existing guest imports| A
    A["Wasm adapters<br/>V8 · Wasmtime · Browser JS"]
    A -->|Typed operations| C
    C["Moonrun core<br/>Runtime State and Policy<br/>Handles, Resources and Jobs<br/>Filesystem, Network, Process, SQLite and TLS"]
    C -->|Link as Rust| N[Native build]
    C -->|Expose via WIT| W[Wasm component]
    N --> U[Unix or Windows primitives]
    W -->|Import host capabilities| B[Browser host]
    W -->|Import host capabilities| H[Other Wasm host]
```

The two branches show **build choices**. Native builds link the core directly.
In a browser or another Wasm host, bindings instantiate the component and
supply its imported primitives. WIT describes both the exported operations
and the required host capabilities. The adapter keeps the existing guest ABI
stable across builds.

For example, a portable file read needs a resource identity, an offset or
stream position and a length. The core checks the Handle and coordinates the
Job. The host can keep a native file descriptor or a browser object behind the
resource identity. Only the adapter needs the guest's destination address.

**Status.** Both V8 and Wasmtime use native Rust today. The component, its WIT
interfaces and the browser bindings are a [design direction](https://github.com/moonbitlang/moon/issues/2827).
The interfaces for memory transfer and scheduling, placement of library calls
and behavior for missing host capabilities remain open. This packaging choice
is independent of [how many Runs an Engine supervises](execution-architecture.md).

## Three layers for host operations

In the current implementation each Run gets a fresh [Runtime](../../../src/runtime/mod.rs).
It consumes the configuration once and supplies state and policies to the
domains. Imports call their domains directly.

```mermaid
flowchart TD
    G[Guest import] --> A[Wasm Adapter and shared ABI]
    A --> D[Host Domain]
    T[Runtime] -. state and rules .-> D
    D --> R[Raw Operation]
```

| Layer | Decision | Example for opening a file |
| --- | --- | --- |
| Wasm Adapter and shared ABI definitions | How does the guest express the request and receive the result? | Decode a path from a checked memory borrow and map errors to the ABI. |
| Host Domain | What will this request do, and may it do so? | Interpret the base directory and open flags, authorize creation, truncation and requested metadata, and retain the granted rights. |
| Raw Operation | How does this platform perform the effect? | Open the file relative to the supplied directory and return the owned file or OS error. |

The [shared import registry](../../../src/wasm_imports.rs) connects V8 and
Wasmtime to the [Async](../../../src/async_api/), [Core](../../../src/core_api/registry.rs),
[Unstable](../../../src/unstable_api.rs) and [WASI](../../../src/wasi/imports.rs)
definitions. A pure value conversion can finish in the adapter. Core queries
use Runtime Executable for program origin, `HostFs` for cwd and Env for
environment variables.

Keep platform mechanisms close to the domain that uses them. A domain can
call `std::fs` directly or use a private OS module where platforms differ.
For a portable build, expose the platform-specific effects the domain needs.
Keep path interpretation, permissions and Job ownership shared.

### Opening a relative path

Async, Unstable and WASIp1 requests share [Host Filesystem](../../../src/filesystem/host/mod.rs).
For `open("data")`, the [open Job](../../../src/filesystem/job/runner.rs)
uses the Runtime cwd. For a directory-relative open, the Job retains the
directory and relative name even if the directory moves. WASI also checks its
descriptor rights and preopen containment. Never resolve a descriptor-relative
path against Runtime cwd a second time.

Reject an invalid metadata mask or capacity before a truncating open. Check
the full intent and resource identity at the last safe point before each
effect, including any lookup or preparation that touches host state. Execute
with the same inputs that were authorized. See [Runtime semantics](runtime-semantics.md)
for how a Run gets its cwd and permissions.

### Reading after close

A guest can create a read Job, close the file Handle and grow memory before it
collects the bytes. The file and the destination buffer have different lifetimes.

```mermaid
sequenceDiagram
    participant G as Guest
    participant A as Wasm Adapter
    participant H as Async Host
    participant W as Worker
    G->>A: Create read Job
    A->>H: Acquire file and store Job
    G->>A: Close file Handle
    A->>H: Retire Handle
    G->>A: Submit Job
    A->>H: Start work
    H->>W: Move Job with acquired file
    W-->>H: Return Job with host-owned bytes
    Note over G,H: The guest event loop fetches the completion ID
    G->>G: Grow Guest Memory
    G->>A: Collect result
    A->>H: Look up completed Job
    H-->>A: Result bytes
    A-->>G: Copy into current Guest Memory
```

- **Resource.** Closing the [Handle](../host-handles.md) prevents new lookups.
  The Job keeps the acquired object and its grant. Reading it requires no
  reopening of the old path. The [Job table](../../../src/async_host/jobs.rs)
  reserves the slot during execution. Freeing the Job detaches the slot and
  the host discards the eventual result.
- **Memory.** A [Guest Memory](../../../src/guest_memory.rs) borrow lasts for
  one host call. Release it before guest re-entry or asynchronous work. Workers
  retain owned inputs and results. Delivery takes a fresh, checked borrow.

Jobs can also run inline. Host Domains interpret the operation in either case.
Async Host coordinates scheduling, [Worker cancellation](../worker-cancellation.md)
and Completions with [poll](../../../src/poll/mod.rs), which owns registrations
and event batches.
Its OS implementation uses epoll, kqueue or IOCP. On Windows, `IOResult`
retains ownership of pending requests.

## Reviewing a boundary

- Changing the guest ABI or engine should affect [adapters and shared import
  definitions](../wasm-adapters.md). Engine handles and Guest Memory borrows
  stay there.
- Changing the meaning of an operation should affect one Host Domain. Exercise
  it through every ABI that reaches the same effect.
- Changing the platform should affect the primitives used by that domain.
  A missing primitive needs an explicit unsupported path. Keep its policy
  decision in the domain.

Split a crate only for concrete isolation, reuse or testing benefits. Keep
changes to guest authority separate from structural cleanup. See the
[test matrix](README.md#applying-the-design-to-changes) for examples.
