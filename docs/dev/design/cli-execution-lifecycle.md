# Moon CLI execution lifecycle

## Status

Accepted and implemented.

This design owns top-level invocation selection, Moon command execution,
tracing finalization, and final process actions. The
[`moon run` process lifecycle](moon-run-process-lifecycle.md) remains the
authority for the child process launched by `moon run`.

## Problem

The CLI accepts more than one argument grammar:

- Clap parses ordinary Moon commands.
- The executable name selects `moonx`.
- generated build commands use the hidden `moon tool exec` parser.
- `moon testcli` delegates every argument after the subcommand to the current
  toolchain's `mooncram.wasm`, including help and version flags.
- compatibility forms such as external `cram` commands and `help ide` delegate
  an opaque argument tail.

Previously these cases were discovered at different points in `main`, and some
helpers received a Clap error only to decide whether they should run. Command
execution, output construction, tracing, workspace bootstrap, delegation, and
process exit were interleaved. A successful Unix delegation could therefore
replace Moon before tracing guards were dropped.

## Invocation selection

`cli/invocation.rs` owns all argument interpretation. Its public operation is
conceptually:

```rust
fn select(raw_args: Vec<OsString>)
    -> Result<SelectedInvocation, clap::Error>;
```

Selection produces one of these outcomes:

```rust
enum SelectedInvocation {
    Help,
    Moon(Box<MoonInvocation>),
    Moonx(MoonxInvocation),
    Delegate(DelegatedInvocation),
    ArtifactHandoff(Box<ArtifactHandoffInvocation>),
}
```

It does not print, change directory, initialize output or tracing, inspect
workspace state, or start a child process.

The moonx grammar lives in `moonutil::cli_support`, shared with Moonrun's
invocation dispatch. Engine completes help/version and parse errors using the
embedded frontend and bound streams, before any artifact preparation. Only valid
execution requests launch the preparation helper. Ordinary Moon command
definitions remain in Moon; guest virtual spawn does not interpret or admit
those commands. Moon's `UniversalFlags` is private to its CLI. Package-management
flags and subcommand payloads live in `mooncake::cli`; `MooncakeFlags` contains
directory selection, workspace context, verbosity and dry-run options, without
Moon's tracing or build feature flags. `AutoSyncFlags` also lives in
`mooncake::cli`. Commands pass its frozen setting to build preparation instead
of forwarding the CLI type into the synchronization implementation.

Moon still sends the existing stdin tuple, including its `trace` and
`unstable_feature` fields and the legacy `build_graph` field, for compatibility
with supported binaries. `MooncakeFlags` accepts that payload while ignoring the
extra fields. Narrowing the sender's representation is deferred until supported
receivers accept it. Ctrl-C cleanup belongs to each command frontend: Moon's
watch and upgrade handlers restore the terminal cursor before exiting, and
upgrade also performs its Windows executable recovery.

The selector owns the interaction between Clap and compatibility grammar. It
first selects executable-name and hidden-tool parsers, then parses ordinary
Moon commands. For `new` and `testcli`, selection splits off the opaque `Vec<OsString>`
tail and uses Clap to validate the Moon-owned prefix and identify the command
boundary. A private artifact-handoff prefix is restricted to `moon run` and
`moonx`; selection retains its path, and runtime opens it before applying `-C`.
Opaque delegate tails have their own prefix parser where Clap cannot parse the
complete invocation. Cram and external modules receive an already selected
invocation; they do not inspect raw arguments or Clap errors.

### Argument ownership at delegation points

A global option before a transparent delegation point belongs to Moon. An
option after that point belongs to the delegated executable. For example:

- `moon --trace cram --version` asks Moon to trace a transparent delegate and
  is rejected during selection.
- `moon cram --trace` forwards `--trace` to `moon-cram`.
- `moon cram test --trace` selects the Moon-owned `cram test` wrapper, so the
  option belongs to Moon.

`cram --help` remains Clap-rendered help for the Moon wrapper. Other cram
parent flags and non-`test` subcommands belong to `moon-cram`.

`new` passes every argument after the subcommand to the SDK's
`bin/moon_new.wasm` through moonrun, including `--help` and literal `--`.
`moon help new` also requests help from this generator.
Moon options such as `-C` go before `new`. An SDK missing the generator
produces an error asking the user to update it.

When generating a shell completion script, Moon queries this same generator
with `--completion-spec` and uses its reported options and value hints for
`new`. SDKs without a usable description retain basic completion. The
generated script runs without consulting the generator at completion time.

`testcli` always delegates, even with no arguments. It executes
`moonrun <toolchain>/bin/mooncram.wasm -- <args>`, preserving argument order,
empty arguments, non-UTF-8 OS strings, and literal `--` arguments. The wasm path
comes from `moonutil::toolchain::bin()` and honors `MOON_TOOLCHAIN_ROOT`;
`MOONRUN_OVERRIDE` follows the existing tool resolution rules. A preceding
`-C` sets both the child's working directory and the base for relative runner
lookup. A preceding `--trace` is rejected. Options after `testcli` belong to
mooncram, so shell completion does not suggest Moon's global options there.
No MoonBit project is required. Wasm loading and guest argument validation
belong to moonrun and mooncram.

Clap help and parse failures retain Clap's native rendering and exit behavior.
They occur before a Moon command runtime exists.

## Moon command and output selection

A selected Moon invocation contains universal flags and either its parsed
human command or command-owned machine-readable hooks:

```rust
struct MoonInvocation {
    flags: UniversalFlags,
    command: MoonCommand,
}

enum MoonCommand {
    Human(Box<MoonBuildSubcommands>),
    Json(Box<dyn JsonCommand>),
}
```

`check`, `search`, `view`, and `tree` currently select JSON through command-local
`--json` flags. The distinction is an output contract, not a JSON-specific
command variant. Invocation selection attaches that command's run and
bootstrap-error hooks once. Each hook returns an opaque outcome that owns its
exit code and final renderer. Runtime therefore applies capture, tracing, and
finalization without switching on command names or knowing any JSON schema.
Each command still owns its result schema while reusing the same lifecycle
requirement: one complete Command Result on stdout and no terminal-only output
on stderr. No universal JSON payload schema is required.

## Runtime

`cli/runtime.rs` is the only consumer of `SelectedInvocation`.

Transparent delegates skip Command Output, workspace bootstrap, and Moon
tracing. Moon and moonx invocations construct only the state their selected
execution path owns.

For an ordinary Moon command, the runtime performs these steps:

1. construct the selected Command Output and User Log;
2. apply the selected working directory;
3. initialize tracing;
4. load workspace environment and emit command warnings;
5. invoke the selected machine-readable hook or dispatch the human command;
6. drop the tracing guard;
7. render the machine-readable outcome or execute the process action; and
8. return one integer exit code to `main`.

Unhandled human-command errors have one User Log renderer. JSON errors after
selection are converted into the command's JSON result and serialized once.

## Process actions

Command handlers do not terminate or replace Moon. They may request one final
action:

```rust
enum ProcessAction {
    Exit(i32),
    Delegate(Command),
}
```

Most commands return `Exit`. A command such as `cram test` may perform
Moon-owned preparation and return a fully configured child command as `Delegate`.

The runtime executes the action only after tracing is finalized. On Unix,
delegation may then replace the Moon process. On Windows, Moon waits for the
child while preserving the existing Ctrl-C behavior. Transparent delegates
use the same final executor without creating a Moon command runtime first.

`main.rs` owns only panic-hook setup, raw argument collection, one
`cli::execute` call, and the final `process::exit`. The retained exception is
Clap's native parse-error exit before managed command execution begins.

`cli::execute` reexports the runtime operation directly. It is the CLI module's
only entry point from the rest of the binary. Command definitions, invocation
selection, dispatch, shared build flags, and package/backend selection are private
to `cli`; its planner tests live inside the same module. Dispatch calls command
modules directly rather than relying on wildcard exports from `cli.rs`.

Shared runtime execution, watching, and dry-run rendering remain outside `cli`.
Both command handlers and the test runner use command rendering; these shared
modules do not depend on CLI parsing types or command policy.

## Tracing ownership

Tracing follows work ownership rather than command names:

- transparent delegation does not initialize Moon tracing;
- a Moon-owned command traces its Moon-owned work;
- a command that prepares and then delegates finalizes its trace before the
  delegated program starts; and
- `moon run` retains its separately documented spawn/wait lifecycle.

Moon does not claim to trace work inside a delegated executable. Cross-process
tracing would require an explicit propagation and collection protocol.

## Process categories kept separate

This lifecycle does not merge the communication categories defined by
[ADR 0004](../../adr/0004-separate-command-results-from-user-logs.md).
Command Results, User Logs, Process Passthrough, Progress Displays, tracing,
and Moon-managed setup-child output remain separate mechanisms.

## Moon-managed setup children

Moon-managed child output mode is selected explicitly at the command seam:

```rust
enum ChildOutputMode {
    Inherit,
    Capture,
}
```

Inherited mode forwards the child's stdout and stderr. The runner also supports
capturing both channels and closing the child's stdin: non-empty output from a
successful child becomes an informational User Log entry; output from a failed
child becomes an error. User Log filtering and child-output mode remain
independent decisions: capture is never inferred from the User Log destination.

Source installation skips legacy `postadd` scripts and reports a User Log
warning. This applies to project-local sources, immutable cached sources,
`fetch`, and registry binary installation. The temporary `moon run-postadd
[MODULE]` command explicitly runs one installed dependency's script, or the
current module's script when no name is given, with inherited child output.
Every invocation runs the script again; failure preserves the source directory.
Package prebuild tasks remain build-graph work owned by the build executor.
User programs remain Process Passthrough.

## Regression coverage

Selection tests use raw argument vectors and cover ordinary commands, JSON
selection, executable-name dispatch, tool exec, IDE help, cram ownership,
testcli's opaque arguments, and trace placement.

Managed-child runner tests cover inherited and captured output on both output
channels, stdin EOF, and success/failure classification.

Public CLI tests cover these cases.

- external and cram delegation with effective `-C` resolution
- testcli's wasm path, runner separator, argument boundaries, relative runner
  overrides, inherited stdin/stdout/stderr and environment, and exit codes,
  without a MoonBit project
- transparent delegate signal handling
- trace ownership around the cram delegation point
- complete traces before `cram test` delegation
- complete JSON stdout and trace files for successful and failed JSON checks
- complete JSON stdout with empty stderr for successful and failed registry
  searches
- JSON tree capture for successful and failed module and package trees
- skipped postadd warnings in JSON check and tree results
- [JSON check diagnostics](../../../crates/moon/tests/test_cases/diagnostics_format/check.rs)
  when a root module declares the removed `bin-deps` option
- existing `moon run` trace and temporary-project cleanup invariants.
