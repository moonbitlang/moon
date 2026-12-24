# Worker cancellation

A [Job](design/runtime-architecture.md#reading-after-close) can finish while its
Worker is handling a cancellation request. A retry notification alone never
permits the guest to consume the result. For stopping a whole execution, see
[Run termination](design/execution-architecture.md#termination-and-shutdown).

## Cancellation and syscall regions

The protocol follows upstream async #595.
A [Worker](../../src/thread_pool/worker.rs) checks for cancellation before a
cancellable syscall. On Unix a signal can arrive between that check and the
syscall. The handler records the Job ID for a retry. The MoonBit event loop
calls `cancel_worker_with_retry` to start cancellation and check each Job
notification.

Async's `src/internal/event_loop/io.mbt` marks positioned reads and writes
cancellable only on Windows. On Unix the guest can prevent assignment to a
Worker. After assignment it waits for completion. Unix `pread` and `pwrite`
have no cancellable region, matching native `thread_pool.c`.

The Worker handle and thread share one allocation. Each running Job borrows
its state through a stack context with an immutable `WorkerCompletionId`.
A scope guard installs the thread-local binding and clears it before the
context leaves the stack. Assertions reject nested Jobs and syscall regions
without disturbing the active context. `with_cancellable_region` borrows it
only for a synchronous closure. Both syscall and cancellation errors use
`AsyncHostResult`.

The signal handler reads the atomic region mark. The requesting thread uses
atomic cancellation status and retry mode. Entering and leaving the region
requires no reference count changes.

## Completion delivery

The caller supplies the Worker with a Job runner and a result sender. After the
runner returns, the Worker sends the host-owned Job result, sets `Waiting`, and
notifies the guest. This follows native's result-before-`Waiting` ordering. The
result channel transfers Rust ownership within the same process without copying
result buffers. Before accepting completion, the host restores the result to its
Job table. The guest wrapper copies output into Wasm memory when it subsequently
requests that output.

Unix notification transport deliberately differs from native's pipe of IDs.
Ordinary completion IDs stay in a host FIFO queue. Each Worker that enables
retries gets a preallocated atomic slot, so repeated retries for its current
Job coalesce without locking or allocating in the signal handler. A nonblocking
pipe carries only wake bytes, shared by pending notifications. A full wake
pipe already signals readiness without blocking publishers or losing IDs.
The notifier retains both pipe ends while publishers are alive, even if the
guest closes its duplicate reader. Windows retains its existing IOCP delivery.

`fetch_completion` returns the same Job IDs through the existing guest import.
It clears the old wake before inspecting pending IDs, so a concurrent publisher
either joins that fetch or creates a new wake. Partial fetches restore readiness
on the level-triggered completion source. Only pending cancellation retries
scan registered retry slots. Normal completion delivery skips the scan.
Run signals retain their separate coalesced source from the signal backport.

## Guest imports and retry status

Both imports take one `i64` Worker Handle and return an `i32` status.
The legacy `thread_pool/cancel_worker` returns `RetryLater` for pending default
Unix cancellation. Older guests retry on a timer and would mistake retry
notifications for completed Jobs.

`thread_pool/cancel_worker_with_retry` opts into retry notifications and
combines cancellation with a completion check. Encode [`CancellationOutcome`](../../src/thread_pool/types.rs)
only at the import boundary.

| Status | Meaning |
| --- | --- |
| `0` (`RetryLater`) | Retry cancellation. |
| `1` (`NeedWait`) | Keep waiting, including after `CANCELLATION_ACKNOWLEDGED` while the result is unpublished. |
| `2` (`JobFinished`) | The Worker is `Waiting` and its result is back in the Job table. The guest can accept completion. |

The initial cancellation path still waits for a completion notification to
retire the Worker, matching native behavior.

Switching a Job from `cancel_worker_with_retry` to legacy `cancel_worker`
disables further retry publication, but cannot retract a pending retry or one
already being published by a signal handler. A guest that has enabled retries
must still check completion before accepting those notifications.

On Unix, a retry check requires the registered completion source to match the
source retained by the Worker at spawn. Closing or replacing that source makes
the check return `Badf`, even for a finished Job. Results remain readable, and
legacy cancellation and freeing remain available.

The import checks the Worker's current Job without taking a Job ID.
Async's `EventLoop::handle_completed_job` accepts the previous completion
before calling `worker.wake` for the next Job. Pending Jobs stay in the guest's
queue until then. This sequencing keeps the checked Worker state associated
with the notified Job. The host also preserves an early wake from direct
callers, as tested by `wake_during_running_job_is_not_lost`, but after the Worker
advances, its cancellation status describes the new Job.

## Stopping Workers

Stopping returns any queued Job and permanently closes admission. The active
Job can finish. A later submission returns the unaccepted Job to its caller.
Joining consumes the Rust
Worker handle, so there is no usable handle without an owned thread. Pool
completion publication is independent of guest consumption. During teardown,
`shutdown_workers` closes admission, preserves queued Jobs, and drives
cancellation retries for all Workers before joining any. Retries use a 10 ms
timer without guest polling. Joining waits for actual thread exit, including
any non-cancellable host operation. The native-shaped `free_worker` remains
a plain termination wakeup and join.
