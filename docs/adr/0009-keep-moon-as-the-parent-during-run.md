---
status: accepted
---

# Keep Moon as the parent during `moon run`

Moon launches the user program with `std::process::Command` and waits for it
synchronously on every platform. Returning through the caller scopes lets
their owners remove temporary projects and flush tracing output. See the
[process lifecycle](../dev/design/moon-run-process-lifecycle.md) for the
launch sequence, signal handling and regression coverage.

## Why the parent stays alive

Replacing Moon with `exec` on Unix would save a process and preserve raw
signal status. A successful `exec` bypasses Rust destructors. Inline and stdin
programs would leak their temporary projects, and a Chrome trace could end
before its final events and closing JSON were written. The program itself
can reside in the temporary directory, so deleting it before launch is unsafe.

Conditionally using `exec` would require the launcher to know every resource
owned by its callers. Flushing individual guards there has the same problem.
A cleanup helper would need its own protocol for trace finalization, signal
forwarding, process groups, abnormal termination and Windows Job Objects.
Blocking `wait` lets the OS report exit without polling or a helper.

## Why the test runner stays separate

The shared Tokio runner temporarily blocked `SIGCHLD` around macOS process
creation to avoid a [reported child-wait race](https://github.com/tokio-rs/tokio/issues/6770).
The block could propagate into a user program and hang its own child waits.
The [upstream proposal](https://github.com/tokio-rs/tokio/pull/6953) was
never merged and the cause of that race remained uncertain.

`moon run` needs one child with inherited streams. It can avoid the mask
change entirely. Unconditionally unblocking `SIGCHLD` in the child would
override the mask the caller deliberately selected. The test runner needs
asynchronous capture and parallelism, so it restores the original mask in the
child after its own temporary block.

## Consequences and reconsideration

Unix parents observe a normal exit with the shell-visible signal code.
Windows relies on [console control handling](https://learn.microsoft.com/en-us/windows/console/setconsolectrlhandler)
and [Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects).

Revisit the decision if a concrete requirement cannot be met by synchronous
waiting. Any alternative must preserve caller-owned cleanup, handle terminal
signals and descendants on both platforms, and avoid polling or unsafe
signal-mask changes during concurrent spawning. Exercise nested child waits,
trace validity, temporary cleanup and exit status end to end. A change to
Tokio's macOS wait behavior alone concerns the test runner.
