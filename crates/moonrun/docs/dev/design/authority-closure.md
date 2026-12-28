# Authority closure

A denied effect must stay denied across all guest interfaces, including
combinations of calls. Start with [what each domain checks](runtime-semantics.md#overall-authority-and-ffi-mapping).
This page covers enforcement and acceptance criteria under
[ADR 0012](../../adr/0012-preserve-embeddability-and-runtime-owned-host-semantics.md).
The [tracker](../architecture-tracking.md#authority-work) lists remaining gaps.

## Filesystem authority

```mermaid
flowchart TD
    U[Unstable] --> F
    A[Async] --> F
    W[WASIp1] --> D[Descriptor rights and preopen containment]
    D --> F["Host Filesystem checks the full operation"]
    F --> P{Target}
    P -->|New lookup| L[Path rules against cwd or live directory]
    P -->|Acquired file| G[Retained grant for this object]
    L --> E[Apply any additional authorizer]
    G --> E
    E -->|All checks pass| O[Perform authorized operation]
```

### Paths and acquired files

[Host Filesystem](../../../src/filesystem/host/mod.rs) receives an `FsOperation`.
Authorization and execution use the same inputs. Policy denial remains
distinguishable from an OS error. WASI checks descriptor rights and preopen
containment, supplies its directory base and maps errno. Never apply Runtime
cwd again to a path resolved from that base.

| Target | Required checks |
| --- | --- |
| Path | Resolve against Runtime cwd or a live directory. Check metadata, enumeration, links, creation, truncation and deletion as requested. Check both rename endpoints. |
| Acquired file | `FileGrant` distinguishes stdio, acquired access and untracked resources. Check the retained grant, native mode and ABI rights. I/O and locking preserve object identity without reopening the path. |
| Child of a directory | Authorize the new lookup using the live directory and relative name. A directory grant alone cannot authorize its children. |
| Bound stdio | The binding grants use of the object, including metadata and locking, subject to operation and handle limits. See [delegation](#resource-delegation). |

Metadata and kind queries accept either paths or grants. Entry changes require
paths. Locks require acquired files. Async Jobs and WASI descriptors retain
directory handles. When policy requires the current directory path, failed
recovery must never fall back to the opening path. Missing directories deny
admission. Other lookup errors keep their native mapping. On macOS, compare
device and inode with the handle because `F_GETPATH` can still name a removed
directory even with a nonzero link count.

### Open and composite operations

Each `HostFs` binds one `FsAuthorizer`. `HostFs::authorize` first checks the
effective filesystem policy and grants through `PolicyAuthorizer`. If an
additional authorizer is configured, pass it the original operation once and
intersect the rights. Check the full request before any effects. Async opens
retain the resulting grant.

`FsOperation::Open` carries the effects of an open across async and WASI.
File read, write, directory listing, file creation and truncation are distinct
effects an authorizer can inspect. WASI requests a traversal handle and checks
enumeration separately. Async can request a listing handle directly.

Both adapters translate their flags before authorization. Append affects write
positioning on async, while WASI append also requests write access. An exclusive
create takes precedence over truncate on WASI. The built-in rules still map
these effects to read and write. Async's extra metadata read is checked after
open admission using the same resolved target. If the returned grant cannot
cover the request, the open fails before creating, truncating or publishing a
handle. Otherwise the native open uses the requested flags. Invalid async scalar
values and invalid WASI file open combinations retain their error ordering.

Composite writes and recursive creation check every affected target. Authorize
a lazy write before decoding it and finish decoding before creation or
truncation. Guest conversion stays in the adapter. Synchronous calls and Jobs
share the domain rules and can use the same primitive without sharing a
scheduler.

Filesystem glob exclusions override matching grants within the same read or write
list, independent of rule order. A matching positive rule is still required.
The legacy recursive removal imports first attempt to remove each directory as
an empty entry. A nonempty directory requires enumeration access, and each
child removal requires its own grant. A denial stops traversal and may leave a
partially removed tree. Directory rename still checks the two endpoints without
visiting descendants.

### Comparing filesystem operations with Landlock

| moonrun request | Effects an authorizer can distinguish |
| --- | --- |
| `Open`, `ListDirectory` | Read or write file data, list a directory, create a regular file, or truncate one. Landlock calls these `READ_FILE`, `WRITE_FILE`, `READ_DIR`, `MAKE_REG`, and `TRUNCATE`. A traversal handle has its own open access mode in moonrun. |
| `CreateDirectory`, `CreateSymlink`, `UnlinkFile`, `RemoveDirectory` | The entry changes correspond to `MAKE_DIR`, `MAKE_SYM`, `REMOVE_FILE`, and `REMOVE_DIR`. For `RemoveEntry`, the caller leaves the choice of removal kind to the OS. |
| `Rename` | One request carries both entries and the replacement and cross-device options. Landlock also considers reparenting (`REFER`). The current moonrun policy checks write access at both endpoints. |
| `ReadResource`, `WriteResource`, `Flush` | I/O uses a retained handle grant. The native handle's open mode constrains its use. |
| `Read`, `Write`, `WriteFile`, `CreateDirectories` | These include composite operations. For example, SQLite asks for access to both a database and its parent, and recursive creation can affect multiple directory entries. |
| `Kind`, `Metadata`, `InspectEntry`, `Chmod`, `AccessCheck`, `Lock`, `Watch` | moonrun exposes these operations to its authorizer directly. Their built-in checks are specified by moonrun. |

The [Landlock flags](https://docs.kernel.org/userspace-api/landlock.html#filesystem-flags)
describe effects for comparison. Moonrun policy exposes read and write rules.

### Platform semantics

| Operation | WASI | Async |
| --- | --- | --- |
| Rename | `CrossDevice::Reject` maps cross-device errors to `XDEV`. | `AllowCopy` permits a Windows fallback. Unix copying remains optional. |
| Remove | `path_unlink_file` and `path_remove_directory` select file-only and directory-only `unlinkat` operations. | Removal can fall back to removing an empty directory. |
| Open directory | `openat` needs traversal and metadata access. Missing preopens fail setup on every backend even if the guest imports no WASI functions. | Listing opens also request enumeration and asynchronous Windows I/O. |

Ordinary replacement uses the standard library on Unix and on Windows when
copying is rejected, preserving long-path handling and syscall availability.
A directory can span filesystems. Windows opens enforce the requested entry
kind before deletion and WASI preserves std's read-only attribute handling.
Synchronous opens stay outside Worker cancellation.

Removing or renaming a symlink checks the entry. Suffixes such as `link/` and
`link/.` force traversal, which both authorization and preopen containment
must check. Use an existing ancestor only for a missing entry. Reject dangling
links and loops. Authorized creation of ordinary missing entries remains valid.

Directory-relative open and removal use the acquired directory even after
rename or replacement. Preopen containment, policy and other WASI operations
such as enumeration still depend on paths. Concurrent path replacement and
symlink races remain possible.

### Filesystem acceptance criteria

[WASI authority tests](../../../src/wasi/authority_tests.rs) and
[cross-ABI tests](../../../tests/filesystem_authority.rs) cover the following behavior.

- A denied read or write fails through unstable, async, and WASI, with each
  ABI retaining its error representation.
- A read-only grant permits reads and prevents creation, truncation, and writes.
  Rejection leaves the filesystem unchanged.
- Directory-derived operations and both rename endpoints obey the policy.
- WASI rights and preopen containment remain required when policy allows access.
- Acquired-file grants and explicit stdio bindings retain their permitted use.
- No-policy controls preserve platform behavior. Tests distinguish policy denial
  from OS errors and cover directory suffixes and links.

## Runtime construction and inheritance

[Runtime construction](runtime-semantics.md#virtualization-and-inheritance)
receives Env, cwd and stdio separately from restrictions. Virtual children
receive typed restrictions. External transfer uses a versioned internal format.

| Owner | Responsibility |
| --- | --- |
| [Policy source](../../../src/policy/source.rs) | Read `PolicyConfig`, resolve roots and glob bases, separate restrictions from Env provisioning. |
| [Policy](../../../src/policy/mod.rs) | Share compiled rule groups and supply `FsPolicy`, `NetPolicy` and `ProcessPolicy`. Host Process retains the shared policy for child inheritance. |
| [Transfer](../../../src/policy/transfer.rs) | Encode resolved rules, validate received values and rebuild deterministic matchers without filesystem access. |

A `Rule` describes one condition. `FsRules`, `NetRules` and `ProcessRules`
together represent one source. The transfer preserves group boundaries,
native paths and explicit wildcard, IP and DNS-name variants. It carries no
source-file reference or Env provisioning. A receiving builder accepts only
this format. Rebuild Windows command-line prefixes from the command and
arguments. Compile filesystem globs against the transferred absolute base.
An exclusion has its own `exclude_glob` variant so the decoder never interprets
a leading `!` again.

Version 4 requires a nonempty `rule_groups` sequence, and each group records
whether it allows the controlling terminal. Reject unknown versions,
fields, invalid rules and relative roots. Keep wildcard roots explicit.
Changing a policy file or replacing a root with a symlink cannot redirect
a grant during decoding. Pathname rules still have the [race limitations](#platform-semantics)
described above.

### Native moonx transfer

The [native spawn Job](../../../src/process/native.rs) publishes resolved
restrictions through an [inherited OS handle](../../../../moonutil/src/policy_transport.rs).
It replaces the reserved environment entry with the process-local handle
identifier. Publication or setup failure returns the OS error before child
creation. Unix removes the temporary name before spawn. Windows holds an
exclusive delete-on-close file. The transfer survives parent exit.

[Moon's relay](../../../../../docs/dev/reference/moonx.md#policy-selection-and-relay)
passes the handle to the final `moonrun`. Moonrun consumes the marker, reads
the transfer and closes the handle before constructing guest Env. The guest
receives neither the marker nor the handle.

## Policy composition

`Policy::intersect` retains complete rule groups. Each group must allow the
request. Within a group, positive alternatives remain alternatives and
filesystem exclusions take precedence. Flattening groups into one allowlist
would let a child widen its parent's grants.

| Input | Composition |
| --- | --- |
| Filesystem read/write rules | Every group must allow the same interpreted path and complete operation intent |
| DNS, connect, and bind rules | Every group must allow the corresponding network operation. DNS-derived grants only satisfy their originating group |
| Program and argument-prefix rules | Every group must allow the spawn request. Admission does not confine the spawned native program |
| Env provisioning and cwd | Consumed when constructing Runtime State |
| Files, sockets, stdio, and directory handles | Resource grants with separate delegation contracts |

DNS-derived grants remain local to one Runtime and are not inherited with the
policy. Composition does not combine live resources or replay Env provisioning.

| Child selection | Effect on inherited rules |
| --- | --- |
| No child policy | Add no rules. With no policy at all the domain keeps its unrestricted default. |
| Empty document `{}` | Deny every controlled domain. Omitted domains and empty allowlists deny access even if a parent permits it. |
| Explicit file and embedded policy | Use the file as the child policy. A missing or invalid selected policy fails execution. |
| Repeated derivation | Retain every group through typed inheritance and external transfer. |

Test policy selection, overlapping paths, command prefixes, DNS provenance,
root replacement and attempts to widen access through [policy composition](../../../src/policy/composition_tests.rs),
[transfer](../../../src/policy/transfer.rs), [guest inheritance](../../../tests/policy_composition.rs)
and [Moon handoff](../../../tests/moon_handoff.rs).

## Resource delegation

Cross-Runtime transfer requires explicit rebinding. Preserve the object's
identity, owner, kind, lifetime and permitted use. Reject stale or foreign
[Handles](../host-handles.md) and test that granted rights cannot increase.

A spawn Job retains acquired Resources after the parent closes its Handles.
Native spawn duplicates descriptors. Virtual spawn supplies owned files.
Releasing a failed or discarded Job releases its references.

Stdio redirection grants access to the open object. The child's path rules
apply to new opens. Async I/O retains the native access mode even if the
stream is named stdin or stdout. WASI also applies descriptor rights.
Guest Handle APIs cannot close Runtime-owned standard streams. Further
rights attenuation remains [open](../architecture-tracking.md#authority-work).

## Other host effects

Classify each effect as mediated by a rule, trusted host work or unrestricted
exposure. Test indirect effects alongside the immediate import.

| Effect | Current scope |
| --- | --- |
| [SQLite](../sqlite-jobs.md) | Synchronous and Job opens check the database and parent directory. Reads require read access to both and writable opens require write access to both. A directory grant cannot cover an external symlink target. Auxiliary files remain outside full VFS mediation. |
| Timezone | The [system access inventory](../system-access.md) lists Unix grants. Under an empty policy a [Windows timezone handle](../windows-timezone-abi.md) still permits queries against a host-selected registry key. |
| TLS, clocks, randomness and library initialization | Filesystem rules alone leave indirect effects unmediated. See [provider activity](../system-access.md) and [open work](../architecture-tracking.md#authority-work). |

Helper and native execution need explicit grants coordinated with execution
ownership. Permission to invoke a program does not confine the program's
filesystem, network, or process access. Guest Wasm rules do not sandbox build
helpers or arbitrary native syscalls. Any stronger claim requires separate
enforcement and acceptance tests.
