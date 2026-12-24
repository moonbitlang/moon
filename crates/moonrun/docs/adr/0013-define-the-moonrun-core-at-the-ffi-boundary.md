---
status: proposed
---

# Define the Moonrun core at the FFI boundary

**Proposal.** Could we link the same Moonrun core natively or compile it
to Wasm while preserving the guest ABI? Building the core independently
would reveal which operations depend on an engine, memory layout or
execution mechanism.

## Where the core begins and ends

The adapter would translate engine values and invoke the core through the
existing MoonBit FFI operations. The core would own their meaning, Runtime
State, authorization and resource lifetimes. It would call the APIs of the
selected platform, following the [three layers in ADR 0012](0012-preserve-embeddability-and-runtime-owned-host-semantics.md).

For example, a host could implement Linux `openat` directly or emulate it.
The same core code would observe the same lookup and error rules. A Windows
implementation could use its own API. WIT could describe either API.
Bindings could pass handles, offsets and lengths as `i32` or `i64` without
adopting the Canonical ABI or encoding ownership in the interface types.

## Who moves bytes between memories?

**The core may depend on what a resource does. Its physical representation
belongs to the host.** If the adapter and core ran in separate Wasm
instances, the embedding host would connect their FFI calls, translate
arguments and mediate memory access.

Consider [collecting a read](../dev/design/runtime-architecture.md#reading-after-close).
The Worker produces [host-owned bytes](0007-split-read-job-guest-destination-from-host-buffer.md).
The guest may grow memory before requesting the result. At collection time,
the adapter binds the calling Instance's current memory for one call. The
core looks up the completed Job and requests a checked write. The binding
must check offset arithmetic, destination capacity and result length before
writing.

The [`GuestMemory` trait](../../src/guest_memory.rs) requires direct access
to slices through `bytes()` and `bytes_mut()`. A narrower binding could
expose `write_with_capacity` alone for this operation. A native adapter
could write through a fresh slice. Across instances the host could resolve
each offset against the corresponding memory and copy the bytes. Both keep
[result delivery](../../src/filesystem/job/mod.rs) in the core and avoid
duplicating its rules in each adapter.

## How would an asynchronous read progress?

From the caller's perspective, each FFI call advances a state machine.
`moonbitlang/async` schedules guest coroutines. Submitting a Job returns
control to the guest so another coroutine can run before the read finishes.

```mermaid
sequenceDiagram
    participant G as Guest via adapter
    participant C as Moonrun core
    participant P as Platform
    G->>C: Create a read Job
    C-->>G: Return Job Handle
    G->>C: Submit to a new or idle Worker
    C-->>G: Submission returns
    Note over G: Run other ready coroutines
    G->>C: Wait for events
    C->>P: Wait for readiness or completion
    P-->>C: Signal read completion
    C-->>G: Return events
    G->>C: Fetch completions
    C-->>G: Return completion ID
    G->>C: Collect the completed read
    C-->>G: Deliver bytes through fresh memory access
```

The host could suspend and resume the wait while preserving a synchronous
call interface. To avoid re-entry, a completion must be able to wake that
wait without calling back into the suspended core instance. Serializing
FFI calls alone would not guarantee progress.

## How should Workers run?

The [native Thread Pool](0003-use-native-shaped-worker-threads-first.md)
uses one thread per active Worker. A host without equivalent threads could
use a different execution mechanism behind the same
[Worker and Job contract](0002-preserve-native-shaped-worker-boundary.md).
Requiring the embedder to call `run_job` for each submission would couple
it to the core's internal execution protocol.

Consider two active Workers sharing a pipe. While one waits for data, the
other must be able to write. Both results must reach the existing
[Completion Queue](0004-use-host-completion-queue-for-wasm-workers.md).
Where to abstract execution to meet that requirement remains open.
