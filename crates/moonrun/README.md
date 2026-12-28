![check](https://github.com/moonbitlang/moonrun/actions/workflows/ci.yml/badge.svg)

# moonrun

Moonrun is the WebAssembly runtime for MoonBit. Local Cargo builds, CI, and
releases default to upstream V8.

## Platform Support

Moonrun currently supports 64-bit host targets only. 32-bit host targets are
not supported.

# Building and Running

## Building

Moonrun has three build options. Run the command for the desired implementation
from the workspace root.

| Implementation | Command |
| --- | --- |
| Upstream V8 | `cargo build --locked -p moonrun` |
| Trimmed V8 | Set the two environment variables below, then run `cargo build --locked --target-dir target/v8-trimmed -p moonrun`. |
| Wasmtime | `cargo build --locked -p moonrun --no-default-features --features wasmtime` |

To use trimmed V8, download your target's compressed library,
`src_binding_release_<target>.rs`, and `SHA256SUMS` from the
[Moonrun V8 release](https://github.com/moonbitlang/v8-custom-builds/releases/tag/v137.3.0-moonbit.1).
Verify the library and bindings against the checksums. Set `RUSTY_V8_ARCHIVE`
to the absolute path of the compressed library and `RUSTY_V8_SRC_BINDING_PATH`
to the absolute path of the bindings. Archives are available for Linux GNU
x86_64 and arm64, macOS arm64, and Windows x86_64 MSVC.

Both builds use the same crates.io `v8` crate. Keep a separate target directory
for each distribution because rusty_v8 stages the libraries under the same
name. Use the same environment and target directory for `cargo test`.
The older `--config .cargo/v8-trimmed.toml` command on its own selects the
trimmed archive tagged with the plain crate version (`v137.3.0`).

Enabling both engine features selects V8. Both engines use the same Moonrun
Host Domains for async operations, filesystem and environment access, SQLite,
memory-sanitizer state, policy, and termination. Wasmtime supports both `wasm`
and `wasm-gc`, including JS-string builtins with `_` imported string constants,
the MoonBit test driver, and the same Moonrun-owned WASIp1 capability surface
as V8. WASIp1 descriptor rights and preopen containment remain required in
addition to Moonrun filesystem policy; all engine adapters invoke the same
shared WASIp1 host operations.

On Unix, guests can read the installed timezone data under a restricted policy.
See [built-in system access](docs/dev/system-access.md) for the allowed files and operations.

## Response files

`moonrun @args.rsp` reads arguments from a UTF-8 text file. Write the arguments
as on the host command line, omitting the executable name. For example:

```text
--test-args=main_test.mbt:0-2 "test program.wasm" -- "@guest argument"
```

Only the first command-line argument can expand a file. Additional command-line
arguments follow the file's contents. A program argument such as `@guest` stays
literal. To run a module whose filename starts with `@`, use a path such as
`./@program.wasm`.

## Experimental IPC sessions

`moonrun --daemon program.wasm` or `moonx --daemon script.mbtx` (or a registry package) shares one execution host
with native descendants that invoke moonrun. The session ends with the owning
Run; this does not start a persistent daemon. Existing and inherited permission
rules still apply. Place `--daemon` before the input. To select a policy, add
`--policy policy.toml` for moonrun or `--experimental-policy policy.toml` for moonx.

The same behavior is available through `process.ipc = true` in a moonrun policy
or `RunOptions::with_ipc(true)` when embedding. It currently requires V8 and
`process.virtualize = false`. See [IPC sessions](docs/dev/design/ipc-execution.md)
for discovery, signals, teardown and platform limitations.

## Experimental virtual process tree

`moonrun --virtual-process program.wasm` enables virtual identities and internal
moonx execution. It selects the same behavior as `process.virtualize = true` or
`RunOptions::with_virtualize(true)`; it does not add moonrun interception or native
child support. The `--daemon` and `--virtual-process` flags enable their respective
settings explicitly, overriding a false value in the selected policy. Omitted
flags leave policy choices intact. Neither flag changes permissions. IPC and
virtualization cannot currently be combined, including through configuration or
inherited IPC discovery. Use `--` before program arguments that resemble runner
options, for example `moonrun --daemon app.wasm -- --daemon`.

Alternatively, select execution behavior in a Moonrun policy file. For a moonx-only virtual
tree, use:

```toml
[process]
virtualize = true
allow = [{ program = "moonx" }]

[env]
from_host = ["*"]
```

Pass this file through `moonx --experimental-policy policy.toml script.mbtx`
(or a registry package), `moon run --target wasm --wasm-policy policy.toml <input>`,
or `moonrun --policy policy.toml program.wasm`. A `.mbtx` permission block can
supply the same `process` fields. Files retain their existing deny-by-default
semantics for omitted filesystem, network, environment and process rules.

Virtualization gives the root and internal moonx descendants separate virtual
PIDs, Env and cwd in one Engine. Guest spawn currently supports only moonx;
other commands remain unsupported even when authorized. Existing async APIs provide spawning, waiting,
and signals. The CLI waits for descendants and returns the root's status.
Virtualization currently requires V8; it defaults to `false`.

Authorization uses the existing `process.spawn` / `process.allow` rules in both
execution modes, including internal moonx. Use `spawn = true` to allow all
commands, or `allow` entries with program names and optional `args_prefix` to
permit selected invocations. The two forms cannot be combined. An omitted or
empty rule set in a policy denies spawning. With no policy, the existing
unrestricted behavior is preserved. There is no separate native allowance.

Lists authorize logical requests rather than resolved executable identities.
Inherited and selected child policies both restrict operations; children cannot
replace the inherited ceiling with broader rules. Internal descendants stay in
the parent's virtual namespace. `moon run --wasm-policy` applies only to Wasm
execution; native and Node roots retain their existing behavior outside Moonrun.

Moon helpers build or download artifacts with host access, then hand Wasm
back to Engine. Guest process rules do not gate these host-owned helpers.
Moonx help/version and argument errors finish through the embedded frontend
without a preparation helper.

Ordinary native children, internal moonrun execution, helper-tree cancellation,
and blocking host-I/O cancellation remain follow-up work.
Preparation cancellation still waits for the helper to exit.

## Running

To run a WebAssembly file:
```
./target/debug/moonrun path/to/your/file.wasm
```

## Rust library

Moonrun also exposes an experimental Rust library interface. It runs each Wasm
file with fresh per-run state and returns guest termination as data instead of
terminating the embedding process:

```rust
use moonrun::{Engine, EngineConfig, RunOptions, RunOutcome, WorkingDirectory};

// Call on the main thread before creating threads that will use Moonrun.
moonrun::initialize(EngineConfig::default()).unwrap();

let outcome = Engine::default()
    .run_file(
        "path/to/file.wasm",
        RunOptions::default()
            .with_args(["arg"])
            .with_working_directory(WorkingDirectory::Ambient),
    )
    .unwrap();

match outcome {
    RunOutcome::Completed => {}
    RunOutcome::Exited(code) => eprintln!("guest exited with {code}"),
    RunOutcome::KilledBySignal(signal) => eprintln!("guest requested signal {signal}"),
}
```

Engine is the shared entry point for execution and supervision. It can compile
immutable Wasm Modules and execute them multiple times. `run` executes on the
calling thread; `spawn` creates a managed thread and returns an identity whose
result is consumed by `wait`. A new Engine has an independent process namespace;
clones share its backend and process table.

With V8, call `moonrun::initialize(config)` on the common ancestor of all
execution threads before creating them. This includes threads that only compile
modules. Linux memory protection keys are inherited at thread creation; an
initialization call from a pre-existing thread pool does not repair its workers'
permissions. Moonrun does not enforce thread ancestry. Repeated initialization
with the same V8 configuration succeeds; conflicting configurations return an
error. Use the same configuration when constructing Engines. Existing entry
points retain lazy initialization, but multi-threaded embedding requires this
explicit ordering. The CLI initializes before starting execution threads.

```rust
let engine = Engine::default();
let module = engine.load_file("path/to/server.wasm").unwrap();
let outcome = engine.run(&module, RunOptions::default()).unwrap();
```

Embedders that already own the Wasm bytes can compile them directly and supply
the stable program name used for guest arguments and diagnostics:

```rust
let module = engine.compile("server.wasm", wasm_bytes).unwrap();
```

Guest process virtualization is independent of thread placement and process
permission. `with_virtualize(false)` preserves native child operations and
Ambient defaults. `with_virtualize(true)` uses virtual identities and owned
root Env/cwd. This explicit embedding choice overrides the selected policy's
`process.virtualize`. `with_policy_file` reads and parses a file once and returns
`Result`; its process rules authorize commands in either mode.

```rust
use moonrun::{Engine, RunOptions};

let engine = Engine::default();
let module = engine.load_file("agent.wasm")?;
let pid = engine.spawn(
    None,
    &module,
    RunOptions::default()
        .with_virtualize(true)
        .with_environment([("APP_MODE", "worker")]),
)?;
let outcome = engine.clone().wait(pid)?;
```

The optional parent passed to `spawn` records a relationship; it does not
inherit that parent's state or policy. Guest-initiated children instead derive
their inputs through their own Runtime's Host Process. Virtualized host entries
capture missing Env and cwd values once; explicit values, including an empty
environment, remain authoritative. With virtualization off, Runs retain Ambient defaults on
managed threads too, so embedding callers must coordinate any process-global
environment access or supply owned environments.

`terminate` requests termination of one managed or active virtual execution;
`snapshot` reports identities still tracked by that Engine. A caller-thread
Virtual run returns its own result and removes its identity; it does not wait
for surviving children. Exiting parents leave children with the Engine.
Dropping Engine does not terminate or join work: callers own shutdown and must
wait for remaining executions when required. The CLI performs this descendant
waiting when `process.virtualize = true`.

To prepare Wasm with Moon or moonx, `run_moon(executable, args, options)`
prepares and executes on the calling thread; `spawn_moon(parent, executable,
args, options)` provides the same flow on a managed thread. Pass program
arguments in the Moon invocation's `args`, not `RunOptions::with_args`.
These host-selected preparation entries also accept `moon run`; the moonx-only
restriction applies to guest spawn, not to trusted embedding callers.
Moonx help/version and argument errors use Moonrun's embedded frontend and
plain-text output on the supplied streams, without requiring the selected
helper executable or handoff storage. Guest spawn still performs executable
lookup and authorization before admission. Valid execution requests start an
external preparation helper with host access. The helper delivers Wasm; Engine
executes it and owns cleanup. Native/JS targets are rejected before building in
this handoff mode. Ordinary native/Node commands use the OS process path,
including `moon run --target native` and `moon run --target js`.

The shipping configuration remains V8-backed; the Wasmtime feature provides
the same library surface at compile time. Engine construction and ordinary
caller-thread Runs work on every supported backend. virtualized execution, managed
spawning, and external forced termination currently require V8; unsupported
operations return an error rather than changing modes. Defaults preserve
process stdio, environment, and working-directory behavior in Native mode.
The library does not install the CLI's process-signal capture adapter. Callers
may create a `signal_channel`, pass its receiver to
`Engine::run_with_signal_receiver`, and send signals to that Run after its guest
async handler is ready. This is
cooperative delivery only: signals are not retained before registration and
cannot yet forcibly interrupt guest execution. The `moonrun` CLI owns a
process-lifetime adapter and forwards accepted signals directly through such a
channel. On Unix it blocks its managed signals before creating the Engine and
receives them on a `sigwait` thread; spawned guest processes retain the signal
mask from before that block. The guest starts and stops delivery directly to its
Run's completion queue, so signal handling does not consume an async worker.
Older Wasm guests retain a virtual signal-wait Job and its cancellation hook.
Ordinary Unix Jobs retain the thread pool's `pthread_kill(SIGUSR2)` path.
If the Run does not accept a signal, the adapter applies the process's existing
signal behavior.

On Unix a terminal resize reaches the guest as `SIGWINCH`. A Run accepts it
only when its guest lists it in `signal/set_global_cancellation_signals`, as
core async does; older guests, which treat every signal as cancellation, never
list it. Embedders forward it through the same `SignalSender`. The CLI also
waits for `SIGWINCH`, installing a no-op handler when its action is the default
or ignored, because macOS discards a blocked signal that is ignored. In a
virtual or IPC session it reaches every Run that accepts it. An unaccepted
`SIGWINCH` is dropped and never terminates anything.

For external V8 termination, pass a `termination_channel` receiver through
`RunOptions::with_termination_receiver`. Its `RunTerminator` can request an exit
code or signal outcome from another thread; the first request wins. Acceptance
does not mean completion: wait for the synchronous method to return. `run_file`
includes file loading, and `run_moon` includes preparation and artifact cleanup,
in that same termination scope. Managed executions use Engine-owned control
through `terminate` and `wait`, and reject an extra termination receiver.
Termination wakes async event-loop waits without guest signal registration.
Grace periods belong to the caller; other synchronous host I/O must still
return before termination can finish. Wasmtime currently rejects this
option.

A Run can make its working-directory selection explicit with
`WorkingDirectory::Ambient`, which is also the default and preserves the
existing process-global behavior. `WorkingDirectory::Fixed(path)` resolves
relative paths against a supplied directory without changing process cwd.
Compiled modules reuse their prepared representation while each Run currently
creates a fresh Runtime that owns its environment, policy, working-directory
selection, and domain state alongside fresh guest
execution state. Engine tracks managed execution; the embedding caller selects
placement and owns shutdown policy.

### Owned environment

`RunOptions::with_environment` supplies native-string entries for one Runtime's
owned environment without requiring a policy file:

```rust
let options = RunOptions::default().with_environment([("APP_MODE", "agent")]);
let outcome = engine.run(&module, options)?;
```

Guest mutations affect this environment only. An empty iterator means an empty
environment, with no fallback to host values. When a policy is present, its
environment provisioning selects from these supplied values and applies its
overrides. This selects Runtime state; it does not restrict filesystem,
network, or native-process access, and does not virtualize every native
library's internal use of process-global state.

### Fixed working directory

```rust
use moonrun::{Engine, RunOptions, WorkingDirectory};

let engine = Engine::default();
let module = engine.load_file("agent.wasm")?;
let options = RunOptions::default()
    .with_working_directory(WorkingDirectory::Fixed("workspace".into()));
let outcome = engine.run(&module, options)?;
```

The directory must exist and is canonicalized when execution begins. Relative
filesystem paths, SQLite filenames, and child directories use this root.
Absolute paths and explicit empty filenames retain their existing meaning.
This selects path interpretation; it does not grant access, create a sandbox,
or change policy-denial errors. Standard streams default to ambient process I/O.

### Owned standard streams

`RunOptions::with_stdio` binds a run's standard streams to caller-supplied files:

```rust
use moonrun::{Engine, RunOptions};
use std::fs::File;

let engine = Engine::default();
let module = engine.load_file("agent.wasm")?;
let options = RunOptions::default().with_stdio(
    File::open("stdin")?,
    File::create("stdout")?,
    File::create("stderr")?,
);
let outcome = engine.run(&module, options)?;
```

Guest standard I/O and missing child standard streams use these bindings.
Explicit guest-supplied child streams take precedence. The default remains
ambient process I/O. Options and their supplied files are moved into one run;
create separate options for independent runs. Working-directory behavior is configured independently.

## Memory Leak Reporting

When a program uses `moonbit:ffi/memory-sanitizer`, `moonrun` reports objects
that were registered but not freed before the program returned. A detected leak
is written to stderr with its allocation stack and makes `moonrun` exit
unsuccessfully.

## Experimental Policy

By default, running `moonrun` without `--policy` preserves existing behavior.

Supplying a JSON file with `--policy <path>` enables an experimental policy
system and switches supported moonrun-owned host surfaces into sandbox mode.
The policy is deny-by-default: omitted or empty `fs`, `net`, and `env` objects
deny that surface, and process spawning and the controlling terminal are
disabled unless explicitly allowed.
Add entries only for the access the program should have. The policy covers
`moonbitlang/async`, moonrun's `__moonbit_*_unstable` filesystem imports, and
supported WASIp1 filesystem operations. WASI retains descriptor rights and
preopen containment, and its path operations additionally require the Runtime's
filesystem grants. Open checks cover native access and creation/truncation;
readlink and removal check the link entry, with directory traversal required
by suffixes such as `link/` checked against the traversed target. I/O on an
already-acquired file uses its grant and descriptor rights without reopening or
reauthorizing the original pathname. WASI environment calls expose the same
Runtime Env realized from `env` provisioning. Bound stdio remains an explicit
resource grant; filesystem policy does not disable it. Other WASI facilities,
such as randomness, are not controlled by `fs` or `net` rules.

An empty JSON object denies all policy-covered filesystem, network,
environment, process, and terminal access:

```json
{}
```

To allow everything while still passing a policy file, use explicit wildcards:

```json
{
  "env": { "from_host": ["*"] },
  "fs": {
    "read": ["*"],
    "write": ["*"]
  },
  "net": {
    "dns": ["*"],
    "connect": ["*:*"],
    "bind": ["*:*"]
  },
  "process": { "spawn": true },
  "tty": true
}
```

The simplest way to preserve legacy allow-all behavior is still to run without
`--policy`. The allow-all policy is useful when another tool requires a policy
file during migration or debugging.

The filesystem policy restricts native host paths. It does not create a virtual
guest filesystem, mount table, or portable `/` namespace. Relative filesystem
roots are resolved relative to the policy file. Guest relative paths are
resolved using the Runtime Working Directory. Paths use the host platform's
path syntax; Windows policies may use normal Windows paths such as `C:\work` or
`C:/work`; JSON strings must escape backslashes as `C:\\work`. The filesystem
wildcard `"*"` allows every host path on every platform. List a root in both
`read` and `write` to allow read-write filesystem access.

An explicit glob object matches selected paths without granting an entire
directory subtree. Ordinary strings remain literal file or directory roots;
their names may contain glob metacharacters.

```toml
[fs]
read = ["assets", { glob = "logs/**/*.txt" }]
write = [{ glob = "logs/*.txt" }]
```

JSON uses the same object form: `{ "glob": "logs/**/*.txt" }`. Relative globs
are anchored at the policy source directory. Absolute globs use the host's root
or volume; leading `../` selects a parent of the source directory. Parent
traversal inside the pattern, such as `logs/**/../*`, is rejected.

Matching is case-sensitive over the whole resolved target path: `*` and `?` do
not cross directory separators; `**` matches recursively. Character classes
(`[ab]`) and alternatives (`{a,b}`) use `globset` syntax. Backslash is a separator
on Windows and a literal character on Unix; use `[*]` to match a literal star.
`dir/**` grants descendants, not `dir` itself. A glob does not enumerate files
and can match files created after policy loading. Literal components inside
the pattern are not separately canonicalized: a symlink under `logs` does not
grant its target unless that resolved target also matches. Link inspection,
unlink, and rename match the link entry. Directory operations
require their own matching rule.

Prefix a glob with `!` to exclude matching paths from that access list. For
example, allow reads throughout `src` and writes except to `.mbt` files:

```toml
[fs]
read = ["src"]
write = ["src", { glob = "!src/**/*.mbt" }]
```

Each list requires a matching positive rule and no matching exclusion, regardless
of rule order. Exclusions alone grant nothing. Read and write lists are independent.
The `!` is removed before resolving the glob's anchor, so `!../src/**/*.mbt` and
absolute exclusions are supported. To match a literal leading `!`, use a glob
such as `./!notes.txt`; ordinary string paths remain literal. Character classes
such as `[!ab]` retain their usual glob meaning.

Globs match whole paths: `!a/b` excludes that entry, while `!a/b/**` excludes its
descendants. Use both to exclude the entry and its subtree. These checks apply
to the paths authorized by an operation; recursive directory removal and
directory rename currently check directory endpoints, not every descendant.
Excluding descendants therefore does not protect them from an allowed operation
on an ancestor directory.

Inherited policy groups remain independent: every group must allow the operation,
including both read and write when needed. A child cannot override an inherited
exclusion with a positive rule.

The `env` section provisions the guest environment. Use `from_host` to copy
selected host variables if present, `required_from_host` to require selected
host variables, and `env.set` for literal values. `env.set` overrides values
copied from the host. The realized environment is shared by MoonBit runtime
environment APIs and WASI environment calls. Do not put secrets directly in the
policy file; pass them by name through `from_host` or `required_from_host`.

Process spawning is disabled unless the request matches a `process.allow` rule
or `process.spawn` is `true`. Rules match the requested program exactly and
an optional `args_prefix` one complete argument at a time. Omitting
`args_prefix` allows any arguments for that program; an empty array is
equivalent. A non-empty prefix allows subsequent arguments. Multiple rules are
alternatives.

```json
{
  "process": {
    "allow": [
      { "program": "rustc" },
      { "program": "git", "args_prefix": ["status"] },
      { "program": "git", "args_prefix": ["diff", "--no-ext-diff"] }
    ]
  }
}
```

`process.spawn` and `process.allow` cannot be used together. Set
`process.spawn = true` only as a coarse allow-all escape hatch.

`tty = true` lets the program open the controlling terminal (`/dev/tty` on
Linux, the device behind it on macOS, the console on Windows), switch it to raw
mode, read from it, and write to it. Filesystem
rules do not grant terminal access.

These rules authorize the logical request, not the executable file eventually
selected by the operating system. In particular, `PATH`, the working directory,
and the child environment can affect executable lookup and behavior. On Windows,
MoonBit appends `.exe` unless the requested program already ends in `.exe` or
`.com`; policy matching applies the same normalization and command-line escaping.
Allowing a shell, interpreter, package runner, or extensible tool can permit much
more than the visible argument prefix suggests.

Standalone `.mbtx` scripts can carry the same policy in a `permission(...)`
declaration inside front matter fenced by three or more hyphens, such as `----`.
The header uses the `moon.pkg` grammar and can also contain imports:

```moonbit
----
import { "moonbitlang/core/env" }
permission(
  env: { "from_host": ["PATH"] },
  fs: { "read": ["."] },
)
----

fn main {
  println(@env.get_env_var("PATH"))
}
```

The policy reader accepts an optional first-line shebang before front matter.
`moon run` and `moonx` detect `permission(...)` in front matter and use the
script itself as the policy source. The former `// policy:` YAML format is no
longer interpreted; those lines are ordinary comments and do not select a policy.
Explicit command-line policy paths override the embedded policy; inherited
policies still apply in addition to the selected child policy.
Front matter must have valid syntax, but the permission schema is validated
only when it is the effective policy for Wasm execution. Overridden, non-Wasm,
and build-only paths do not validate permission fields, so an explicit policy
can override permission fields with an invalid schema.
Shebang acceptance is limited to header parsing and policy loading. Moon passes
scripts unchanged to compiler tools, so this does not guarantee compiler support.
For `moon run -` and `moon run -e`, relative filesystem roots resolve from the
directory where Moon was invoked rather than the temporary source directory.

A native child receives the host user's ambient filesystem, network, and process
access. The `fs` and `net` objects do not sandbox child processes. PID-based
process operations are restricted to children spawned by the current moonrun
instance while policy mode is active.

```json
{
  "env": {
    "from_host": ["PATH", "SSL_CERT_FILE", "SSL_CERT_DIR"],
    "required_from_host": ["DEEPSEEK_API_KEY"],
    "set": {
      "APP_ENV": "prod",
      "API_BASE": "https://api.deepseek.com"
    }
  },
  "fs": {
    "read": ["allowed"],
    "write": ["scratch"]
  },
  "net": {
    "connect": [
      "api.deepseek.com:443",
      "hacker-news.firebaseio.com:443",
      "127.0.0.1:443",
      "[::1]:*"
    ],
    "bind": ["127.0.0.1:*"]
  }
}
```

To allow outbound access only to DeepSeek and Hacker News:

```json
{
  "net": {
    "connect": [
      "api.deepseek.com:443",
      "hacker-news.firebaseio.com:443"
    ]
  }
}
```

Hostname entries in `connect` allow DNS lookup for that host and allow
connections to the IP addresses returned by that lookup on the configured port.
Use `dns` only when a program needs standalone DNS lookup permission without
also granting outbound connects.

## Security Model and Known Limitations

Moonrun Policy authorizes operations performed by supported moonrun-owned host
interfaces. It is not an operating-system syscall sandbox or a complete
resource-isolation mechanism. In particular:

- SQLite supports private in-memory databases and file-backed databases through
  the default native VFS. Guest-selected database paths are authorized by
  Moonrun Policy when the connection is opened. Connections require read
  access to the database path and its parent directory; writable connections
  also require write access to that directory, where SQLite may use journal,
  WAL, and shared-memory files.
- File-backed SQLite authorization is currently a pathname check performed
  before the native VFS opens the database. If another guest filesystem
  operation or external actor replaces that path or one of its parent symlinks
  between those steps, SQLite can resolve a file outside the checked roots.
  Moonrun does not yet bind this authorization to a stable filesystem identity.
- SQLite may use its native VFS to create internal temporary files in the
  operating system's default temporary directory, even when the main database
  is in memory. These internal paths are not selected by the guest and do not
  currently pass through the filesystem policy.
- Native SQLite CPU time, heap usage, database size, and temporary-disk usage
  do not currently have per-run quotas.

Deployments that require strict isolation for untrusted workloads should also
use operating-system process isolation and resource limits. Security defects
that violate the documented policy should be reported privately rather than
added to this list with a public reproducer.

# Contribution

To contribute, please read the contribution guidelines at [docs/dev](./docs/dev/README.md).
