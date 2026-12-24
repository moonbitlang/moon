# Moonrun runtime architecture

**Where should the code for one guest operation live?** The Wasm Adapter
speaks the guest ABI, the Host Domain decides what the operation means, and
a Raw Operation performs the effect. These are the three layers in
[ADR 0012](../../adr/0012-preserve-embeddability-and-runtime-owned-host-semantics.md).

## Three layers for host operations

Keep the rules for an operation together in one Host Domain. V8 and
Wasmtime share those rules even when their adapters obtain arguments and
memory differently. Each [Runtime](../../../src/runtime/mod.rs) supplies
its domains with state and policies for one Run.

```mermaid
flowchart TD
    V[V8 adapter] --> I[Shared import definitions]
    W[Wasmtime adapter] --> I
    I --> D[Host Domain]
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
definitions. When several ABIs query the Runtime working directory, have
them read the same state from `HostFs`.

Keep platform mechanisms close to the domain that uses them. Use
`std::fs` directly for common behavior and a private OS module where
platforms differ.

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
    participant M as Guest Memory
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
    A->>H: Supply Job Handle, destination and fresh memory access
    H->>M: Write completed bytes through checked memory access
    H-->>A: Return status
    A-->>G: Finish collection
```

- **Resource.** Closing the [Handle](../host-handles.md) prevents new lookups.
  The Job keeps the acquired object and its grant. Reading it requires no
  reopening of the old path. The [Job table](../../../src/async_host/jobs.rs)
  reserves the slot during execution. Freeing the Job detaches the slot and
  the host discards the eventual result.
- **Memory.** The adapter binds [Guest Memory](../../../src/guest_memory.rs)
  for one call. The [read result handler](../../../src/filesystem/job/mod.rs)
  requests a checked write through that binding. Release the memory view
  before guest re-entry or asynchronous work.

Jobs can also run inline. Keep the operation's rules in the same Host
Domain for both paths. Async Host coordinates [Worker cancellation](../worker-cancellation.md)
and Completions with [poll](../../../src/poll/mod.rs), which owns registrations
and event batches.

## Reviewing a boundary

- Changing the guest ABI or engine should affect [adapters and shared import
  definitions](../wasm-adapters.md). Keep engine handles and acquisition of
  the current memory view in the adapter.
- Changing the meaning of an operation should affect one Host Domain. Exercise
  it through every ABI that reaches the same effect.
- Changing the platform should affect the primitives used by that domain.
  A missing primitive needs an explicit unsupported path. Keep its policy
  decision in the domain.

Split a crate only for concrete isolation, reuse or testing benefits. Keep
changes to guest authority separate from structural cleanup. See the
[test matrix](README.md#applying-the-design-to-changes) for examples.
