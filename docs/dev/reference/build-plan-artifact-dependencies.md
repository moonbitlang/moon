# Build plan artifact dependencies

Rupes Recta uses one logical artifact dependency model in Build Plan. The
current lowering representation realizes those artifacts as concrete paths:

```text
BuildPlan     = requested artifacts + provider actions + artifact requirements
build_lower   = command construction + physical artifact realization
ExecutionPlan = ActionId actions + concrete input/output paths + requested artifact results
n2::Build     = executor representation produced by the n2 adapter
```

The key invariant is that an action depends on artifacts, not on another
action's position or an output selector attached to an action edge. Provider
selection is a planning concern. Lowering receives the selected provider only
as the context needed to realize the artifact's physical path.

## Backend configuration

The CLI selects a `BuildConfiguration` for each requested backend **before
Package Resolution**. It fixes the backend, profile and, for native artifacts,
target OS. Package Resolution needs only the selected backends. Dependency
synchronization uses `ProjectPreparationConfig`. See
[ADR 0008](../../adr/0008-select-build-configuration-before-package-resolution.md).

The [CLI adapter](../../../crates/moon/src/cli/build_flags.rs) keeps that
selection when preparing compiler options.
[`CompileConfig`](../../../crates/moonbuild-rupes-recta/src/compile/mod.rs)
checks that the prepared [`BackendConfig`](../../../crates/moonbuild-rupes-recta/src/model.rs)
and artifact layout agree with the selection. Command intent expands into
requested artifacts using those settings.

The command adapter captures the Native direct-object candidate from the host
and environment. Native payload form is derived inside build planning from that
explicit candidate, the profile, and requested packages, then stored in private
Backend Plan metadata. The selected mode is not a `BackendConfig` input; both
Native planning and lowering consume the one value stored in the plan.
`MOON_COLLECT_REF_CYCLE=1` is captured by the command adapter into the Wasm or
Native configuration. It does not change Native payload selection: both
generated C and direct object output support cycle collection.
Backend-specific metadata queries and action hydration belong to `BackendPlan`.
The outer `BuildPlan` exposes artifact relationships and subplan composition;
RR lowering borrows its backend subplan to read the selected mode and hydrate
backend actions, without copying that state into another configuration.

The CLI also supplies a `DebugInfoRequest`, separating requested symbol detail
from native runtime backtrace support. After selecting the payload form, Backend
Plan resolves and stores whether MoonBit compilation emits debug information.
[`PackageNativeConfig`](../../../crates/moonbuild-rupes-recta/src/build_plan/mod.rs)
holds the settings shared by `CompileGeneratedC` and `MakeExecutableInfo`.
`BuildCStubsInfo` owns separate debug and optimization settings for C stubs.
A backtrace-only request may require debug information for generated C
without changing C stubs. `BuildRuntimeInfo` records runtime backtrace
support. dSYM requirements become `GenerateDsym` actions. Lowering consumes
these resolved decisions from the plan.

`BackendConfig` is the compile-wide source of truth held in `CompileConfig`.
Planning and lowering borrow that same configuration. Lowering also borrows
its artifact path resolver through `LoweringContext`; artifact-path selection
rules stay in lowering. `CompileConfig` carries target and installed stdlib
paths only through that resolver. Module prebuild uses its target root, while
linking, documentation, and metadata use its selected stdlib root and artifacts.
`BuildSession` checks the resolver's target root against the directory it locks.
The command adapter supplies OS and compiler paths
only for Native and LLVM, where the backend variants require them. These
configuration values perform no lazy host or environment lookups inside RR.

An `ArtifactKey` does not repeat the backend, optimization profile, or run mode
because one `BuildPlan` is scoped to one such configuration. If one plan later
contains multiple configurations, that scope must become an explicit part of
artifact identity before providers can be shared safely.

## Build Artifact identity

[`ArtifactKey`](../../../crates/moonbuild-rupes-recta/src/build_plan/artifact.rs)
names a logical result independently of its provider action and physical
output root. Package targets can have multiple results. For example, a
test target can request `GeneratedTestMetadata` alone for an outline, or
request it together with `Executable` to run tests.

`CoreIr` names the compiler IR artifact written with the `.core` extension. It
is unrelated to the `moonbitlang/core` package.

Artifact identity never contains an execution `ActionId` or `_build` root.
`CheckMi`, `BuildMi`, and `VirtualContractMi` are distinct because they are not
interchangeable compiler inputs even though they all currently use `.mi`.
`EmitProof` provides `ProofMi` and `ProofWhyml` through `moonc-prove -emit-only`.
After all requested preparation succeeds, `moon prove` executes the prepared
WhyML outside the build graph with `moonc-prove -prove-whyml`.
When the transitive Why3 load paths make this command long, it uses the same
response-file format and threshold as proof preparation. The file is written
beside the package's proof report at execution time.
Proof reports describe that invocation and are not Build Artifacts. Any
compilation or lowering failure stops all proof execution and produces no proof
summary. After preparation succeeds, the command removes selected reports before
starting proof processes, so a startup failure cannot expose an old result. It
holds the target lock through execution to protect the preparation artifacts and
proof outputs.

Incremental build reuse ends at the `.mi` and `.mlw` artifacts. Proof execution
runs on every invocation and produces fresh reports, including detailed failures
when goals cannot be proved. Why3's internal session caching is owned by the
compiler. Missing or malformed reports and prover startup failures count as
failed selected packages.

C-stub, runtime, and native foreign-library artifacts are realized as static
archives. A `ForeignLibrary` consumes C-stub and runtime objects directly
rather than their archives, because static archives do not nest.
`RuntimeObject` identifies each separately compiled runtime translation unit
consumed by the runtime archive.

For generated-C native builds, `MakeExecutable` and `ArchiveForeignLibrary`
consume `GeneratedCObject`, provided by `CompileGeneratedC`. Only that compile
action consumes the C form of `LinkedCore` and observes toolchain headers.
Object-producing backends let final linking consume `LinkedCore` directly.

With Wasm separate compilation, `BuildWasmObject` provides both kinds of wasm1
object, and the executable's target never runs `LinkCore`. Its
`WasmObject::Main` form provides the `WasmMainObject` of the executable's main
package target, carrying its entry, exports and link settings. Its
`WasmObject::Library` form provides each other package's `WasmLibraryObject`,
which is keyed by package alone because every executable shares it.
`LinkWasmObjects` consumes both. Prebuilt standard library objects are
tracked file inputs without a local provider. Both linking modes feed the same
[Wasm post-link steps](build.md#wasm-post-link-steps). `LinkedWasm` is the
optimizer input. The final binary is always `Executable`. `PrintWat` consumes
it and provides `WasmText`. With `--output-wat`, build requests the text;
run, test, and bench request both artifacts so they can execute the binary.

`Executable { package, target_kind }` includes test executables: source,
inline-test, whitebox-test, and blackbox-test targets have different
`TargetKind` values. Backend and profile remain configuration scope rather than
being repeated in every package artifact.

C-stub artifact keys use normalized declaration paths rather than list indices;
their source paths are relative to the package root. Runtime-object keys use
their stable path within the toolchain library layout, such as `runtime/foo.c`,
rather than the installed toolchain root. Ordinary package sources and
prebuild outputs remain concrete paths in package file sets rather than Build
Artifacts.

An output needs an artifact key only when Build Plan selects or consumes it as
an independently meaningful result. Merely declaring a physical output to n2
or a cache does not give it Build Artifact identity. Incidental compiler side
files such as source maps or declaration files remain part of their producing
action's physical behavior until Moon can independently request or consume
them.

A dSYM bundle is a declared physical output of the `GenerateDsym` execution
action, not an `ArtifactKey`. Its concrete path lets n2, dry-run, and cache
consumers track it without exposing it as a caller-requested Build Artifact.

## Planning IR

[`BuildPlan`](../../../crates/moonbuild-rupes-recta/src/build_plan/mod.rs)
retains requested artifacts in order and uses `BuildPlanActionKey` to
identify actions across two subplans.

- `BackendPlan` owns backend actions and their lowering metadata.
  `BuildPlanNode` carries a `BuildTarget` only for target-specific work.
- `PackagePrebuildPlan` owns custom commands keyed by their declaration
  position. Their file dependencies are resolved after lowering.

The artifact registry tracks which backend actions provide and require
each artifact. One action can provide several artifacts. Planning validates
that every requested or required artifact has exactly one provider.

Builders name only what they consume:

```rust
self.require_artifact(
    consumer,
    ArtifactKey::BuildMi { package, target_kind },
);
self.require_artifact(
    consumer,
    ArtifactKey::CoreIr { package, target_kind },
);
```

The [planner](../../../crates/moonbuild-rupes-recta/src/build_plan/constructor.rs)
maps each key to its provider action and schedules that action. The same
rule handles invocation roots. [`UserIntent`](../../../crates/moonbuild-rupes-recta/src/intent.rs)
expands into artifact requests. For example, `Executable` selects `LinkCore`
for JS and `MakeExecutable` for Native and LLVM. Proof interfaces and WhyML
files select `EmitProof`.

JavaScript test intents also request one `NodeTestPackageConfig` for each
package. Its dedicated package-scoped `GenerateNodeTestPackageConfig` provider
lowers to `moon tool generate-node-test-package-config`, which writes the empty
`package.json` that prevents Node from inheriting module settings from the
user's project. Test-driver actions do not own this artifact; whitebox,
blackbox, and inline test targets share the same package boundary.

For ordinary dependencies, `BuildCore` requires both `BuildMi` and `CoreIr`,
so an implementation change can rebuild a dependent even if the interface
stays the same. `Check` and `BuildDocs` require `CheckMi`. Check and build
interfaces have distinct providers and cannot substitute for one another.
[Virtual contracts](virtual-pkg.md#interface-and-body-compilation) choose
the required interface according to the invocation.

`LinkCore` consumes `CoreIr` in dependency order. [`moon bundle`](bundle.md)
requests `CoreIr` directly for every supported package with an implementation,
including packages with no importers.

## Package prebuild actions

File Interpretation considers discovered files and outputs of
[prebuild actions](prebuild.md) in the current plan. An existing file and
a planned output at the same path have the same identity. Lowering records
the path in the consumer's inputs and the prebuild action's outputs. This
also connects pipelines between custom commands.

Prebuild actions retain their resolved paths and working directory. Their
outputs can be executor roots even when no later action consumes them.
They need no `ArtifactKey`.

## Execution Plan

Lowering consumes `BuildPlan` directly. It borrows each `BuildAction`
when constructing its command and inserts a complete `ExecutionAction`
into the [`ExecutionPlan`](../../../crates/moonbuild-rupes-recta/src/execution_plan/mod.rs).

An action stores sorted, unique input paths (`Vec<PathBuf>`) and its
declared output paths. The completed plan indexes each output by path,
with a producer `ActionId` and an optional `ArtifactKey`. An input matching
an output depends on that producer. Unmatched inputs come from outside
the plan. Command builders need no separate classification for them.

During insertion the builder also maps requested artifacts to their
physical paths. One artifact can have several outputs. The finished plan
retains those results and output annotations, so independently lowered
plans can compose without sharing an artifact registry.

`moon fmt` is a Lightweight Command with no logical Build Artifact selection,
so it constructs complete Execution Actions directly after its lightweight
project discovery. It does not synthesize a Build Plan, but shares the same
Execution Plan, n2 adapter, dry-run, and execution path.

Multi-backend invocations keep one independently scoped Build Plan and
Execution Plan per backend through lowering. The command layer then composes
the Execution Plans before n2 adaptation. Action IDs are remapped into the
combined plan. Build Artifact annotations on physical outputs retain their
original plan scope.

Concrete output paths are the composition boundary. If two plans declare the
same physical output, composition shares the provider only when the complete
Execution Action, its complete output set, all output artifact identities,
and project/dependency membership agree. Conflicting membership, partial
overlap, or different execution behavior is rejected before n2 sees the graph.
This allows identical package prebuild actions to share a provider while
backend outputs stay under their backend-specific paths.

Physical-only declared outputs carry `artifact: None`. They still participate
in executor roots and cache identity, but do not become user-requestable Build
Artifacts. `ActionId` is a process-local arena handle, not a persistent content
identity or cache digest. Concrete output paths likewise are not cache digests.

## Action lowering and n2 adaptation

[`ActionArtifacts`](../../../crates/moonbuild-rupes-recta/src/build_lower/context.rs)
uses `ArtifactPathResolver` to realize logical artifacts. For outputs the
provider is the current action. For each requirement the provider comes
from `BuildPlan::artifact_dependencies`. Both paths use the provider's
context, so a consumer observes exactly the file its dependency produces.

The `ExecutionPlanBuilder` registers each realized semantic output, assigns
`ActionId` handles, and rejects duplicate artifact providers or physical-output
paths. An `ExecutionAction` combines input paths, declared outputs, the
concrete process command, diagnostics, and executor/cache policy. Consumers
resolve a regular input path through the plan's declared-output index. The
private `moonbuild::execution::n2` module alone registers n2 files and builds;
Rupes Recta lowering and the Execution Plan expose no n2 projection interface.

Every lowered command retains structured argv. Response files change only its
execution transport. The resolved executable path is an input
unless a dependency artifact already supplies that path.
A realized artifact dependency is the sole input declaration for its physical
path; command metadata such as `-check-mi` and `-impl-virtual` describes how
the compiler uses that local path without declaring it again. An installed
standard-library virtual contract has no provider in the current Build Plan,
so lowering also retains its exact interface file as an ordinary n2 input.

Moon does not pass `-std-path` to `moonc`. Installed standard-library
interfaces reach the compiler only as explicit `-i` dependencies, and `moonc`
loads indirect dependencies through the paths in `all_pkgs.json`. A local
indirect interface is covered by its producer, but an installed one has none.
Compiler actions therefore observe every installed standard-library `.mi`
reachable from their direct standard-library dependencies as an ordinary file
input. After planning, `moonbuild::compile` enumerates the chosen toolchain
include tree when C compilation is required. Native lowering attaches the
supplied file paths as ordinary inputs without scanning the tree itself.

Actions with broader unmodeled observations remain cache-ineligible. This
includes proof execution, documentation generation, arbitrary prebuild shell
commands, and unstructured custom compiler or linker flags. Lowering does not
infer inputs by parsing those flags.

[Dry-run and planner graph snapshots](../../../crates/moon/src/dry_run.rs)
consume `ExecutionPlan` directly. The graph dump normalizes and sorts each
action's input paths, including installed standard-library interfaces.
`default_output_paths` selects unconsumed declared outputs, including auxiliary
and prebuild outputs. Dry-run also includes explicitly requested artifacts and
preserves filename-first, dependency-before-consumer ordering.

## Project and dependency artifacts

Manifest projects and synthesized single-file projects use the same planning,
compilation, and execution entry points. `BuildInput` contains the complete
`ExecutionPlan` and action-backend information for diagnostics. It has no
execution mode, phase selection, or executor database location. Execution
receives the target directory; its private `n2` module owns the `.moon_db` path
and opens the database. Partial execution accepts requested output paths and
resolves their prerequisites internally; callers never receive an n2 `Work`
value.

Lowering records `is_dependency_artifact` on each artifact's declared physical
outputs using the owning module's membership in the resolved project's root
modules. Packages in a root module remain part of the project, including
libraries imported by a requested main package. Local-path dependencies
outside the root modules have the same role as registry dependencies.
Module-wide artifacts use their module identity. Physical-only outputs and
runtime artifacts without module ownership remain unmarked.

The marker expresses project membership independently of execution order,
freshness, and cache eligibility. It preserves the distinction for future
experiments with dependency-artifact reuse without adding a phase partitioner
or a second artifact registry. Classification occurs before composition while
package and module IDs belong to their originating resolution. Shared outputs
must agree on this membership.

All planned actions enter the same n2 graph. Each artifact's existing producer
edges determine dependency ordering. Persistent scripts use the same
incremental database as before; changing only the script does not require
rebuilding unchanged dependencies. There is no invocation-wide barrier between
dependency and project work.

Project, workspace, and standalone builds execute one n2 graph per invocation.
A single-backend invocation projects one Execution Plan directly; a
multi-backend invocation first composes its independently lowered Execution
Plans as described above. Execution translates the composed plan's
action-backend map to a private map keyed by n2 Build ID. n2 reports completed
action status and output with that Build ID, including silent failures; the
execution module returns captured output with its backend already attached.
This lets JSON-formatted `moon check` execute
the same composed graph while the command layer still annotates each compiler
diagnostic with its backend.

Lowering records whether each action emits MoonBit compiler diagnostics or
opaque tool output. Execution retains this classification with each callback's
output; only compiler output is parsed as diagnostics or has diagnostic paths
rewritten. Prebuild output remains tool output even when it contains matching JSON.

In structured diagnostic modes, when a failed action has no compiler error,
the executor supplies a Moon-authored error naming the action and its command.
Human commands report it through `UserLog`; `moon check --json` includes it in `messages` and
`summary.moon_errors`, alongside any captured child output. Compiler errors
remain in `diagnostics` without an additional action error, even when hidden by
the diagnostic limit. Raw mode forwards tool output without classifying or
counting it; a silent failure still gets a Moon-authored action error. Verbose
mode reports commands for already-explained failures as informational User Logs,
not additional errors. Human failure summaries retain the "Failed with" wording
and report compiler diagnostic counts only when nonzero, so a tool failure is
not described as "0 errors".
Interrupted actions also carry action context. Failed check executions return
exit code 1 in both human and JSON modes.

The n2 failure budget applies to the composed invocation-wide graph rather
than restarting for each backend. JSON output reports every diagnostic that
completed before that executor boundary; diagnostic-limit summaries include
machine-readable hidden error and warning counts when output was truncated.

## Results above lowering

Caller intent is accepted as `ArtifactKey` values at the compile entry point.
Plan construction selects provider actions from those keys. `ExecutionPlan`,
`CompileOutput`, and `BuildMeta` preserve the keys alongside their realized
physical paths, so upper layers do not recover result meaning from provider
nodes or output positions.

For JS and WasmGC, `LinkCore` directly provides `Executable`. Each planned
action lowers exactly once. Native and LLVM plans retain the distinct `LinkedCore` intermediate and a
real `MakeExecutable` provider.

A foreign-library package requests `ForeignLibrary` instead of `Executable` on
Native and LLVM; `ArchiveForeignLibrary` provides it. Its payload member is the
`LinkedCore` object, except for generated-C Native, where the
`CompileGeneratedC` provider of `GeneratedCObject` first compiles the generated
C. Native payload-form selection treats a requested `ForeignLibrary` like an
`Executable`, so package `cc-flags` select generated C for both.

For native macOS debug targets, `Executable` remains the requested Build
Artifact. Planning also includes `GenerateDsym`; its unconsumed concrete output
is an n2 start node, so ordinary execution and current dry-run still run
`dsymutil` without exposing the dSYM directory as a caller result.
