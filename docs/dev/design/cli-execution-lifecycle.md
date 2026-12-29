# Moon CLI execution lifecycle

[Invocation selection](#invocation-selection) chooses the argument grammar.
The [CLI runtime](#runtime) prepares the selected command and finalizes its
trace before carrying out the [process action](#process-actions).
[`moon run`](moon-run-process-lifecycle.md) owns the child it launches
during command execution.

## Invocation selection

[`invocation::select`](../../../crates/moon/src/cli/invocation.rs) maps raw
arguments to a `SelectedInvocation` or a Clap error.

| Selection | What the CLI does |
| --- | --- |
| `Help` | Render top-level help. |
| `Moon` | Parse a Moon command and bind any machine-readable output hooks. |
| `Moonx` | Use the executable name to select the script or package grammar. |
| `Delegate` | Prepare an external command with its own argument boundary. |
| `ArtifactHandoff` | Open the private handoff and route the request to `moon run` or `moonx` for preparation. |

Selection only interprets arguments. The runtime owns printing, directory
changes, tracing, workspace access and child processes.

Moon and [Moonrun's embedded frontend](../../../crates/moonrun/docs/dev/design/execution-architecture.md#artifact-preparation-and-command-selection)
share the `moonx` grammar in `moonutil::cli_support`. Moon recognizes the
[private handoff prefix](moon-run-process-lifecycle.md#supervised-artifact-delivery)
before parsing public options. Ordinary Moon command definitions and
`UniversalFlags` stay private to its CLI. Package-management
flags and subcommand payloads live in `mooncake::cli`; `MooncakeFlags` contains
directory selection, workspace context, verbosity and dry-run options, without
Moon's tracing or build feature flags. `AutoSyncFlags` also lives in
`mooncake::cli`. Commands pass its frozen setting to build preparation instead
of forwarding the CLI type into the synchronization implementation.

For compatibility, the stdin tuple still carries `trace`, `unstable_feature`
and `build_graph`. `MooncakeFlags` ignores those fields. Watch and upgrade
handlers restore the terminal cursor on Ctrl-C. Upgrade also performs Windows
executable recovery.

The selector checks executable names and the hidden `moon tool exec` grammar
before ordinary Moon commands. For `new` and `testcli`, selection splits off the opaque `Vec<OsString>`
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

A command receives one [`CommandOutput`](../../../crates/moonutil/src/command_output.rs).
`write_result` locks stdout for a logical result and propagates write failures.
Combined dry-run previews share a lock. Command Results, including `moon info`
backend comparisons, stay visible under `--quiet`. [`UserLog`](../../../crates/moonutil/src/user_log.rs)
filters operational messages independently of `--deny-warn`.

`check`, `search`, `view` and `tree` select JSON through command-local flags.
Selection binds the run and bootstrap-error hooks once. The command owns
its schema and returns an outcome with an exit code and renderer. The
runtime captures filtered logs and suppresses terminal progress and tracing
output so the command can produce a single stdout result with empty stderr.
See [ADR 0004](../../adr/0004-separate-command-results-from-user-logs.md)
for channel ownership.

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

[`ProcessAction`](../../../crates/moon/src/cli/process.rs) describes how to
finish an invocation. The runtime executes it after dropping the tracing guard.

| Action | Owner of the final step |
| --- | --- |
| `Exit` | Moon returns the command's exit code. |
| `Delegate` | Moon launches the prepared command, for example after `cram test` preparation. |
| `DelegateWithPolicyRelay` | Moon attaches the [inherited policy handle](../reference/moonx.md#policy-selection-and-relay) only for the final `moonrun` launch. |

On Unix delegation can replace Moon. On Windows Moon waits for the child
and preserves Ctrl-C handling. Transparent delegates use the same executor
without constructing a Moon command runtime.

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

Transparent delegation skips Moon tracing. A Moon command traces its own
work. When it prepares a delegate, Moon finalizes the trace before launching
the delegate. [`moon run`](moon-run-process-lifecycle.md#ordinary-launch)
waits for the user program inside the traced command.

## Moon-managed setup children

The command selects `ChildOutputMode` independently of log filtering.
`Inherit` forwards stdout and stderr. `Capture` closes stdin and collects
both output channels. Nonempty output from a successful child becomes an
informational User Log entry. A failed child produces an error.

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
- [`moon run` trace and temporary-project cleanup](moon-run-process-lifecycle.md#regression-coverage).
