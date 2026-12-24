# IPC execution sessions

A native descendant can delegate a Wasm invocation to the existing
[Engine](execution-architecture.md#one-table-many-relationships). The client
keeps a real OS PID and waits for the result. The execution host runs the
Wasm on another thread. Discovery lasts for the owning Run.

## Session discovery

```mermaid
sequenceDiagram
    participant R as Host running parent.wasm
    participant S as Native shell
    participant C as moonrun client
    participant E as Same host Engine
    R->>S: Spawn with MOONRUN_IPC_ENDPOINT
    S->>C: Invoke moonrun child.wasm
    C->>E: Send invocation and streams
    E->>E: Run child.wasm with a new endpoint
    E-->>C: Reply after teardown
    C-->>S: Return outcome
```

Enable IPC with `moonrun --daemon parent.wasm`, `process.ipc = true` or
`RunOptions::with_ipc(true)`. [`moonx --daemon`](../../../../../docs/dev/reference/moonx.md#command-line)
also selects IPC for scripts and registry packages. The embedded frontend sets
the option before preparation. An inherited endpoint takes precedence over
starting another host. See [execution configuration](runtime-semantics.md#execution-configuration)
for conflicts with virtual identities. IPC requires V8 and supports Linux,
macOS and Windows.

For example, `moonrun --policy session.toml parent.wasm` can use the following
configuration. It permits all native launches. Use `process.allow` for a
narrower set.

```toml
[env]
from_host = ["*"]
[fs]
read = ["*"]
[process]
ipc = true
spawn = true
```

The client connects before Engine construction or V8 initialization. Help
and version responses stay local. Without discovery or explicit IPC selection,
Moonrun executes locally. A stale endpoint is an error. Never retry a
delegation locally because it may already have executed.

## Ownership and authority

Each IPC Runtime owns an [IpcServer](../../../src/ipc/server.rs). Host Process
adds its endpoint to native child environments, even explicitly supplied ones.
It leaves the process-global environment unchanged. The client strips this
reserved metadata from guest Env. Each delegated Runtime gives its own
descendants a fresh endpoint.

| Boundary | What crosses it |
| --- | --- |
| Discovery | Unix uses a private socket directory and Windows a local-only named pipe with a host-user DACL. The endpoint is a capability. Other same-user native code can copy it. |
| Authority | The listener binds the owner's immutable ceiling. [Intersect](authority-closure.md#policy-composition) it with inherited and client-selected restrictions. Omitting a transfer cannot remove the ceiling. Each nested endpoint binds the narrowed result. |
| Invocation | The client resolves policy paths and provisions Env once. It sends the program, arguments, test selection, diagnostics, cwd and Env explicitly. An explicit V8 stack size must match the host. |
| Streams | Transfer files and pipes as owned descriptors with their status flags. Shared Windows console streams bind to the corresponding host stream. |
| Process identity | Guest `getpid` reports the execution host. A native child launched by delegated Wasm is an OS child of that host. The shell above sees the waiting client's PID. |

Roots and delegates use Owned Env and Fixed cwd. Later spawns follow the same
[Runtime lookup rules](runtime-semantics.md#choosing-executable-lookup).
OS parentage and logical delegation can differ. The endpoint establishes
neither OS ancestry nor confinement of native children. Discovery has no
user-wide registry, persistent daemon or automatic background host.

## Signals, completion and teardown

| Event | Scope and result |
| --- | --- |
| Client receives SIGINT, SIGTERM, SIGHUP or Windows CTRL_C / CTRL_BREAK | Forward to the associated Run. Try cooperative handling first and request forced termination if unhandled. Apply a signalled outcome after the final reply. |
| Client disconnects or is killed | Closing the socket requests `Exit(1)` for that Run. |
| Host CLI receives one of the signals above | Close Engine admission and request termination of every member, including a cooperative root. Repeated signals preserve the first reason and still drain the session. |
| Owning Runtime tears down | Close listener admission, shut down both halves of connections and join delegated executions before releasing the endpoint. This closes nested sessions recursively. |
| Reply is lost or host crashes | The outcome is unknown. Never retry execution. |

[`ClientRunControl`](../../../src/ipc/mod.rs) reports sending a request.
Only the final reply confirms completion after teardown. Process-group
signals can reach host and client concurrently. IPC adds no extra broadcast
and cannot guarantee completion of guest cleanup handlers.

`CliSession` selects the host signal policy. Embedders choose their own,
using [per-member termination or Engine shutdown](execution-architecture.md#termination-and-shutdown).
IPC teardown covers delegated Wasm. Native-child tree supervision remains
[separate work](https://github.com/moonbitlang/moon/issues/2425).
Synchronous host I/O can delay cancellation. SIGKILL, `TerminateProcess` and
Windows console close, logoff or shutdown can prevent graceful cleanup.

### Transport limits

| Resource | Limit and behavior |
| --- | --- |
| Connections | 128 active per listener. A private Unix wake socket or Windows cancellation event wakes admission even with a full backlog. Finished threads are reaped during the owner's lifetime. |
| Handshake | 30 seconds of read inactivity. A peer sending continuously can take longer. |
| [Wire frames](../../../src/ipc/wire.rs) | 1 MiB before allocation. Invalid framing, versions or descriptor counts fail before execution. Invalid controls cancel the associated Run. |
| Final reply | Two seconds total, including partial writes. Owner shutdown can interrupt a blocked reply. |

## Terminals and platform details

### Unix terminals

Both peers must be in the terminal's foreground process group. Check this
before binding terminal descriptors. Reject background jobs and transfers
across process groups. Files and pipes have no foreground restriction. CLI
tests use a real pseudo-terminal.

### Unix descriptor inheritance

Linux receives descriptors atomically with `CLOEXEC`. Darwin requires a later
`fcntl`. A concurrent native spawn can retain another Run's pipe ends in that
window. Closing it requires coordination with all native process creation.

Receive up to 512 descriptors before validating the required count of three.
This covers Linux and XNU kernel limits and avoids a Darwin leak when ancillary
data is truncated. The rustix 1.1.6 fix bounds truncated control headers.
The kernel behavior still requires the larger receive buffer.

### Windows handles and consoles

Overlapped named-pipe I/O uses private cancellation events. Shutdown wakes
pending operations and waits for cancellation before releasing buffers or
handles. Disconnect during admission rejects only that connection.

The server gets the peer PID from the pipe, pins the process handle and
duplicates file and pipe streams into owned, non-inheritable handles.
The client retains its originals until acknowledgement. Never adopt a
foreign numeric handle as a local owner.

Console handles cannot be duplicated across processes. Verify shared console
membership and that the corresponding host stream still names a console.
Reject mismatches before execution. Each redirected stream keeps its
transferred file or pipe. Shared streams use existing host stdio, including
Rust's synchronous Unicode handling and async console Jobs. This leaves
code pages, console attachment and process-global handles unchanged.
Embedders must keep these streams stable. Custom screen buffers and console
rebinding are outside the contract.

## Implementation and validation

[`serve`](../../../src/ipc/mod.rs) binds each decoded invocation to the
existing Engine and signal channels. [Unix](../../../src/ipc/unix.rs) and
[Windows](../../../src/ipc/windows.rs) transports own connection admission,
resource transfer and cancellable I/O.

- [CLI tests](../../../tests/ipc_cli.rs) cover nested execution, PID separation,
  arguments and state, permissions, shutdown, stale discovery and terminals.
- [Unix integration](../../../tests/ipc.rs) and [transport tests](../../../src/ipc/tests.rs)
  cover concurrent cancellation, pipe stdio, malformed input and resource cleanup.
- [Windows integration](../../../tests/ipc_windows.rs) and [transport tests](../../../src/ipc/windows_tests.rs)
  cover forced death, disconnects, cancellation, reply deadlines, owned
  handles, non-UTF-8 paths and mixed console/file bindings.

Virtual sessions and general terminal job control remain open.
