# Behavior of `moonx`

> This page specifies the behavior of the `moonx` package and script runner.

## Scope

`moonx` executes either one standalone `.mbtx` file or exactly one main package
from the Mooncakes registry without installing it into the user's binary
directory. Other local paths, Git URLs, and wildcard package selectors are out
of scope.

The `moon` executable selects the `moonx` parser when invoked as `moonx` or
`moonx.exe`.

## Command line

```text
moonx [OPTIONS] <MBTX|PACKAGE> [PROGRAM_ARGS]...
```

```text
--experimental-policy <PATH>
--daemon
-v, --verbose
-h, --help
-V, --version
```

Everything after the `.mbtx` path or package coordinate, including
hyphen-prefixed values, is forwarded to the executed program. An explicit `--`
separator is accepted but is not required. `moonx` options therefore precede
the input.

For ordinary execution the child inherits the caller's working directory,
environment, standard streams and signal behavior. `moonx` returns the
child's exit code.

For both scripts and registry packages, `moonx --daemon <input>` forwards
`--daemon` to `moonrun` to start or join an [IPC session](../../../crates/moonrun/docs/dev/design/ipc-execution.md).
The session ends with its owning Run. In `moonx script.mbtx --daemon` the flag
is a program argument. The [execution settings](../../../crates/moonrun/docs/dev/design/runtime-semantics.md#execution-configuration)
describe how flags interact with a policy.

By default, `moonx` emits no informational output of its own. With `--verbose`,
registry or script dependency acquisition, build progress, and execution
details are written to stderr. Stdout remains reserved for the executed
program, whose standard streams are inherited unchanged.

## Policy selection and relay

`--experimental-policy <path>` selects the policy for the resolved Wasm.
It takes precedence over a script's embedded policy. A missing or invalid
selected policy fails execution. [Inherited restrictions](../../../crates/moonrun/docs/dev/design/authority-closure.md#policy-composition)
continue to apply. See [virtual process execution](../../../crates/moonrun/README.md#experimental-virtual-process-tree)
for recursive `moonx` launches.

When a policy-bearing Moonrun directly launches `moonx` as a native program,
[`moonx`](../../../crates/moon/src/cli/moonx.rs) takes the inherited policy
handle and removes its reserved environment entry before doing registry or
build work. It [relays the handle](../../../crates/moon/src/cli/process.rs)
only to the final `moonrun` process. This keeps acquisition and build
subprocesses outside the [policy transfer](../../../crates/moonrun/docs/dev/design/authority-closure.md#native-moonx-transfer).

## Supervised execution

Moon and [Moonrun's embedded frontend](../../../crates/moonrun/docs/dev/design/execution-architecture.md#artifact-preparation-and-command-selection)
share the `moonutil::cli_support` grammar. The supervisor adds the private
[artifact handoff prefix](../design/moon-run-process-lifecycle.md#supervised-artifact-delivery)
only for execution requests. The public grammar rejects that prefix before the
input and preserves it as a program argument after the input.

In this mode `moonx` acquires or builds the artifact using its usual caches,
publishes it and exits. The supervisor handles execution options such as
`--daemon` and runs the delivered Wasm.

## Standalone `.mbtx`

An input whose extension is `.mbtx` is treated as a persistent standalone
script path. Moonx reuses the same synthesized-package dependency resolution,
build planning, and incremental target directory as a standalone linear-memory
Wasm build through `moon run`. Moon resolves and builds imports declared in
`.mbtx` front matter before the synthesized script package.
Prelude is available implicitly, as in an ordinary package. Other packages
require explicit imports; an absent or empty import block imports no additional
packages.
The resulting Wasm artifact then uses the same moonx execution path as a
registry Wasm artifact.

Standalone `.mbtx` execution uses the linear-memory Wasm backend.
Program arguments are forwarded to the final
`moonrun`, and `--experimental-policy` has the same meaning as for a registry
Wasm artifact.

A script may declare imports, compiler warnings, and an embedded Moonrun Policy
in front matter between two lines containing at least three hyphens, such as
`----`. The declarations use the `moon.pkg` grammar.

```moonbit
----
import {
  "moonbitlang/core/env",
}
warnings = "-unused_value"
permission(
  env: { "from_host": ["PATH"] },
  fs: { "read": ["."] },
)
----

fn main {
  // ...
}
```

Moon's header parser accepts an optional shebang, such as `#!/usr/bin/env moonx`,
on the first line before front matter. It also
accepts a leading UTF-8 BOM and blank lines after the shebang. Without a
shebang, front matter starts at the beginning of the file, optionally after a
BOM and whitespace. The closing delimiter is required; its hyphen count need
not match the opening delimiter. Imports support versioned paths, named aliases, and `@_` for initialization.
Multiple import blocks are combined in source order. Conditional and test-only imports remain unsupported.
As in `moon.pkg`, `warnings` takes a string. An empty string uses the defaults.
Unknown declarations and repeated `warnings` or `permission` declarations are errors.
Embedded policies use `permission(...)` in front matter. The former
`// policy:` YAML format is no longer interpreted; those lines are ordinary
comments and do not select a policy.

Shebang handling here applies only to Moon's header parsing and Moonrun's
policy loading. Moon passes the original script unchanged to compiler tools;
accepting a header does not guarantee that the compiler accepts the script.
The compiler rejects imports outside front matter.

The `.mbtx` path itself is passed to Moonrun as the policy source, so relative
filesystem roots are resolved from the script's directory. For `moon run -`
and `moon run -e`, Moon writes the source to a temporary `.mbtx` but retains the
invocation directory as the logical policy source directory.

Dependency resolution validates front matter syntax. Moonrun decodes the
permission schema only when the embedded declaration supplies the effective
policy for Wasm execution. An [explicit override](#policy-selection-and-relay)
can therefore bypass an invalid embedded schema. Non-Wasm and build-only
paths skip permission decoding. Inherited restrictions still require a valid
selected child policy.

## Executable package coordinates

An Executable Package Coordinate selects exactly one main package. A module-only
coordinate selects its root package; a package suffix selects that exact package.
The selected package must be declared as a main package. `moonx` does not infer a
sole main package elsewhere in a module.

Pinned coordinates accept both existing forms:

```text
user/module/package@1.2.3
user/module@1.2.3/package
```

An explicit latest request accepts the corresponding forms:

```text
user/module/package@latest
user/module@latest/package
```

Documentation should prefer the first form. `@latest` refreshes the registry
index before resolving the newest version and fails if the refresh fails.
Unpinned coordinates resolve the latest version already known to the local
registry index. The index is updated only when the module cannot be resolved
locally.

Pinned coordinates use the supplied version without querying the index for
version selection. For unpinned coordinates, Moon retries local resolution
after one registry refresh when no cached latest answer is available. Registry
read errors remain errors; a missing module and a module with no version
metadata produce distinct diagnostics. Package-path existence does not trigger
a search for a different module version.

## Registry package execution

Registry packages run as linear-memory Wasm artifacts:

1. Resolve the exact module version.
2. Compute the published linear-Wasm asset URL and cache path.
3. On a cache miss, download and verify the asset under a per-artifact lock.
4. Publish it atomically and execute it with `moonrun`.

If a Wasm or checksum download returns HTTP 404, the error identifies the
resolved module version and the missing filename. Version 1 does not fall
back to downloading source and building Wasm locally.

The registry client owns asset URLs, checksum verification, and publication
under `$MOON_HOME/registry/cache/assets`. Once a version is resolved, an artifact
cache hit does not read registry metadata, including when
`MOON_REGISTRY_CACHE=off` or after `moon clean --registry-cache`.

Private prebuilt downloads are not implemented. In HTTP mode, a cache miss
checks the selected release's visibility and rejects private releases. Existing
cached artifacts come from public downloads, and the artifact cache is not
partitioned by visibility. The Git backend does not update its index on an
asset cache miss.

## Distribution

Cargo continues to build only the `moon` binary. Distributors create a second
filesystem entry named `moonx` containing the same executable bytes, using a
hard link where practical and a copy otherwise. Updating the external MoonBit
installer is required follow-up work outside this repository.
