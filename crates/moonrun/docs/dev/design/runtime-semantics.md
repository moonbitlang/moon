# Runtime semantics and permissions

**What can one guest see and do?** Run the same module twice, with working
directories `/a` and `/b`. Opening `data` refers to different files. Denying
the second read must leave its target at `/b/data` and return an error.
A file already bound to stdin has its own identity and grant.

| Question | Answered by |
| --- | --- |
| What does `data` refer to? | Runtime State, including cwd and any directory binding |
| May the guest open it for writing? | Host Filesystem, using the full intent and applicable restrictions |
| May the guest use an existing file? | Its Resource grant and any ABI-specific rights |

## Execution configuration

The host can supply [RunOptions](../../../src/engine.rs) directly. A selected
policy file can supply three independent inputs. Resolve each once. Only
resolved restrictions travel through policy inheritance.

```mermaid
flowchart TD
    P[Selected policy file] --> M[Execution settings]
    P --> V[Env provisioning]
    P --> R[Resolved rules]
    M --> E[Engine admission]
    V --> ENV[Runtime Env]
    S[Source environment] --> ENV
    R --> D[Domain policies]
    I[Inherited restrictions] --> D
```

| Configuration | Guest process identity | Root Env and cwd | Guest spawn |
| --- | --- | --- | --- |
| Native, the default | OS | Ambient by default, independently configurable | OS process |
| [Virtual](../../../README.md#experimental-virtual-process-tree) | Engine | Owned Env and Fixed cwd | Internal moonx only |
| Native with [IPC](ipc-execution.md) | OS | Owned Env and Fixed cwd | OS process, with an endpoint for delegated Runs |

Both `process.virtualize` and `process.ipc` default to false. The shared
[CLI grammar](../../../src/cli_support.rs) parses arguments. The binary loads
policy and discovers inherited IPC before installing its signal target.
`--virtual-process` and `--daemon` enable the corresponding settings. Omitted
flags preserve file settings. Explicit Rust builders override them. Reject
Virtual plus IPC even if one setting comes from inherited discovery.

A [delivered policy](execution-architecture.md#artifact-preparation-and-command-selection)
can select these settings during preparation. The Engine fixes them before
Runtime construction, independently of [thread placement](execution-architecture.md#library-contract-and-execution-ownership).
All guest launches, including internal `moonx`, require process authorization.

## Overall authority and FFI mapping

[Host Domains](runtime-architecture.md#three-layers-for-host-operations) apply
the same rules across backends, aliases and execution placements. Check every
route to an effect, including combinations of imports. Keep the mapping with
the operation and its tests.

| Effect | Owner and checks |
| --- | --- |
| Filesystem access | Host Filesystem checks path intent or the acquired object's grant. WASIp1 additionally enforces descriptor rights and preopen containment. |
| Network access | Host Network distinguishes DNS, endpoints and operations on acquired sockets. |
| Spawn, wait and signals | Host Process checks the invocation and child provenance. Engine supervises admitted executions. |
| SQLite | SQLite Host uses filesystem authorization for the database and its parent directory. |
| Env, cwd and executable origin | Runtime supplies the selected values. Exposing Env grants access to its contents. |
| Resource transfer | The granting owner and receiving domain preserve identity, lifetime, kind and allowed use. Cross-Runtime transfer requires explicit rebinding. |

With no policy, domain operations keep their unrestricted defaults. Every
inherited and selected rule group must permit the operation. A child can
narrow the authority delegated by its parent. Only the trusted host can grant
additional access. See [policy composition](authority-closure.md#policy-composition)
and [resource delegation](authority-closure.md#resource-delegation) for the
enforcement rules and open cases.

**Enforcement limits.** Process rules match the requested program and
arguments or Windows command-line prefix. They guarantee neither stable
executable identity nor confinement of lookup, helpers or native descendants.
See [other host effects](authority-closure.md#other-host-effects) for limits
on SQLite, TLS and library calls. Resource budgets and cancellation deadlines
require separate enforcement.

## Virtualization and inheritance

### Creating a root or deriving a child

A trusted host supplies independent `RunOptions` even when it names a parent.
For a guest spawn, the parent's [Host Process](../../../src/process/mod.rs)
derives the child inputs **before** admission. The [process table](execution-architecture.md#one-table-many-relationships)
records parentage independently of these inputs.

| Input | Host-created root | Guest-derived virtual child |
| --- | --- | --- |
| Env | `with_environment` supplies the source, including an explicitly empty set. Apply selected provisioning once. | Use the parent Runtime and guest request. Keep mutations local to the child. |
| Working directory | Honor the caller's selection. | Resolve the requested child cwd against the parent's Runtime cwd. |
| Stdio and Handles | Bind each stream and allocate a fresh Handle namespace. | Retain and transfer selected Resources with their grants. Explicit child streams override defaults. |
| Program origin | Capture the [guest-visible path](../current-exe-semantics.md) at load time. | Preserve that origin independently of temporary artifact storage. |
| Mode and restrictions | Select execution settings and host grants. | Supply the mode explicitly and inherit resolved restrictions. |

For Virtual or IPC execution, only the embedding entry points may
[fill missing root values](../../../src/runtime/mod.rs) from the host.
Owned Env never writes through to the host. A Fixed cwd never changes process
cwd. See [process-wide dependencies](execution-architecture.md#process-wide-dependencies) for exceptions
to Runtime isolation.

Reject incomplete virtual child inputs. In-process children receive typed
restrictions. External transfer preserves resolved rule bases without repeating
filesystem observations or Env provisioning. See
[Runtime construction](authority-closure.md#runtime-construction-and-inheritance).

### Preparing a spawn

Inline and Worker Jobs use the same `HostProcess::prepare_job` path.

1. [Interpret the request](../../../src/process/spawn.rs) and check the lexical
   process policy before lookup, handle duplication or policy-transfer I/O.
2. Bind streams and determine how to find the executable from the caller's
   Runtime state. Keep the child environment separate from the caller's PATH.
3. Consume the prepared request once. A pending spawn cannot run and a prepared
   spawn rejects further guest setters. [Native execution](../../../src/process/native.rs)
   retains stream owners through spawn. Virtual execution passes the selected
   tool and complete child inputs to Engine without repeating the search.

After completion the async wrapper checks Job errno. On failure it raises the
OS error and frees the Job. Only success permits reading the result Handle.
[Process control](../../../src/process/control.rs) owns child access and
exit-result consumption. [OS operations](../../../src/process/os/control.rs)
distinguish PID, pidfd and Windows HANDLE waits and return native status or errors.

### Choosing executable lookup

Use the native primitive when it can observe the selected Env and cwd.
Policy provisioning can change the Env. The presence of a policy alone never
selects a lookup strategy.

| Execution | Ambient Env and cwd | Ambient Env, Fixed cwd | Owned Env |
| --- | --- | --- | --- |
| Native Linux | libc | libc after child chdir | Explicit plan |
| Native Darwin | libc | Explicit plan | Explicit plan |
| Native Windows | `CreateProcessW` | Explicit plan | Explicit plan |
| Virtual moonx | — | — | Explicit plan |

Native Ambient lookup preserves platform observation timing. For an explicit
plan, [candidate generation](../../../src/process/lookup.rs) uses only supplied
values. [OS probes](../../../src/process/os/lookup.rs) supply any required host
observations. Capture cwd only for relative candidates or a required complete
child configuration. An unlinked Ambient cwd can still be inherited even when
`getcwd` fails. Later Env changes must leave the prepared plan intact.

#### Unix

Relative paths use the final child cwd. A slash bypasses PATH search. Missing
PATH selects the platform default. An empty entry selects the child cwd, so
an empty PATH searches only there.

- **Linux.** Interpreted search tries the frozen candidates in [one child](../../../src/process/os/fork_exec.rs).
  An access probe cannot predict every `execve` failure. Preserve raw argv/envp
  and native errors, including in the older-glibc cwd fallback. Neither
  [glibc](https://github.com/bminor/glibc/blob/master/sysdeps/unix/sysv/linux/spawni.c)
  nor [musl](https://git.musl-libc.org/cgit/musl/tree/src/process/posix_spawn.c)
  starts a shell on `ENOEXEC`.
- **Darwin.** [`posix_spawnp`](https://github.com/apple-oss-distributions/Libc/blob/main/sys/posix_spawn.c)
  can check a relative candidate in the parent after creating the child.
  Absolute candidates avoid a spurious failure with Fixed cwd. Preserve
  Darwin's shell fallback for text found through PATH.

#### Windows

[`CreateProcessW`](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessw)
uses the caller's directory for lookup. `lpCurrentDirectory` sets the child's
directory. For interpreted bare names, search the application directory,
caller Runtime cwd when enabled, system directories and caller Runtime PATH.
Read `NoDefaultCurrentDirectoryInExePath` from Runtime Env. Append `.exe` only
to extensionless bare names. Pass the chosen image as `lpApplicationName` and
preserve the original command line.

Interpreted lookup rejects drive-relative, rooted-without-drive and device
paths. It does not emulate successive-prefix guessing for unquoted names with
spaces. Ambient lookup passes the original command line to `CreateProcessW`
with a null application name. Preserve Win32 empty and NUL-terminated string
behavior for the raw command line and child cwd. See [compatibility limits](../architecture-tracking.md#executable-lookup).
