# Global build state and cache design

**What can two invocations safely share?** Dependency sources have a registry
identity. Compiler outputs depend on a particular action and its inputs.
Mutable build directories and final user outputs belong to the invocation
or project. See [cache controls](../reference/moon-home-layout.md#global-cache-controls)
for supported commands and configuration.

| State | Reuse rule | Implementation |
| --- | --- | --- |
| Registry dependency sources | Publish once and validate the version, manifest and archive checksum. | [Shared source cache](#source-publication) |
| Compiler outputs | Match the full compilation action and validate the complete output set. | [Identity calculation](#artifact-identity) exists independently of execution. [Artifact reuse](#proposed-artifact-reuse) is a design target. |
| Compiler temporaries and generated working files | Keep mutable work out of global caches. | Build directories remain local. |
| User-requested outputs | The calling command selects the destination. | No implicit global output path. |

## Source publication

[Project-local](../../../crates/mooncake/src/dependency_source/project.rs)
and [shared](../../../crates/mooncake/src/dependency_source/global.rs)
sources use the same dependency-source interface. Registry acquisition
captures the archive checksum once. Verification and extraction use the
same open archive handle, so replacing the ZIP pathname cannot change the
source being published.

1. A verified download-cache hit needs no download lock. On a miss, acquire
   the persistent version-ZIP lock, recheck, download, verify and publish.
   Contention yields to other downloads. Release the download lock before
   extracting the verified handle.
2. Extract archives in parallel to staging directories. Validate each module
   manifest before serial publication. Failed extraction leaves no completed
   installation.
3. For the shared cache, record the checksum and rename the staged directory
   on the same filesystem under the dependency-cache lock. Preserve existing
   entries during resolution. [Reuse checks](../reference/moon-home-layout.md#standalone-dependency-sources)
   enforce the published version's checksum.

Installation [warns and skips `postadd`](../../../crates/mooncake/src/pkg/legacy_postadd.rs)
for both stores. [Explicit hook execution](cli-execution-lifecycle.md#moon-managed-setup-children)
is a separate command. Compiler outputs continue through the standalone n2
graph.

## Artifact identity

A module version identifies source. Its compiled interface depends on
resolution for the entire invocation. If `B` requests `A@v1` but another
dependency selects `A@v2`, compiling `B` against that version can change its
`.mi` or `.core` even when `B` itself stays unchanged.

[`compute_action_identities`](../../../crates/moonbuild/src/execution/action_identity.rs)
is a pure consumer of the Rupes Recta `ExecutionPlan`. Build execution does
not consult it for cache hits. The digest must cover all compiler-observable
inputs. Prefer a conservative miss whenever the input set is uncertain.

The digest uses BLAKE3. It covers structured argv, the executor's transport
command, working directory, response-file path and contents, effective
environment, external inputs, outputs and recursive producer identities.
Sort dependency and external-input sets canonically. Preserve argument and
response-file order.

Each producer edge contributes its digest, logical artifact kind and concrete
paths. For package compilation, `ArtifactKey` distinguishes Check MI, Build
MI, Core IR and virtual-contract MI even where physical paths coincide.
Numeric action IDs stay local to one lowering.

Paths, command text and environment values enter the digest exactly as
lowered. Moving a source, toolchain, working directory or output causes a
conservative miss. Relocation requires accounting for tool behavior that
depends on paths before changing the key.

Installed standard-library interfaces are ordinary file inputs. Each compiler
action observes the `.mi` files reachable from its direct standard-library
dependencies, so an unrelated standard-library change does not alter its
identity. The reachable producer closure determines dependency identities.
The raw contents of derived `all_pkgs.json` transport metadata stay outside
the digest. Actions that observe unmodeled directory state, such as proof execution and
documentation generation, are ineligible, as are arbitrary prebuild shell
payloads. Their ineligibility propagates to consumers.

Native C compilation actions include their source, package-local headers, the
selected Moon toolchain include tree, resolved compiler binary, argv, effective
working directory, and environment. Moon-owned runtime objects and archives
that command construction selects are also explicit file inputs. Their
physical source and toolchain paths remain part of the identity. Headers
discovered implicitly through system or SDK include paths remain a documented
best-effort boundary because Moon does not scan them recursively.

User-provided compiler and linker flags remain unstructured strings and may
name additional files with tool-specific syntax. An action that executes with
such flags is cache-ineligible until those inputs have a structured lowering
model. Moon does not guess paths by parsing arbitrary command arguments.

The identity deliberately excludes n2-only graph details, diagnostics metadata,
descriptions, and dirty-output scheduling policy. Those attributes do not
change the produced bytes.

## Proposed artifact reuse

An action record would map the digest of a compilation action to the digest
and metadata of its complete output set. Stage and publish objects first and
the action record last, using atomic rename where available. A reader must
see a validated set or a miss, including during concurrent publication or
after corruption. `build`, `run` and `test` can share a dependency result
only if they produce the same action.

For standalone execution the target is to resolve the graph, obtain immutable
sources, create a private work directory, reuse matching artifacts and compile
misses there. Publish complete reusable results and link or run from private
state. Stable dependencies can be reused even when the script changes.

### Targets and build constraints

[Build Configuration](../../adr/0008-select-build-configuration-before-package-resolution.md)
selects the backend, profile and applicable target OS before Package Resolution.
Any future architecture, ABI, runtime capability or source-selection rule must
affect the identity when it changes the effective program. Wasm and JavaScript
need only their applicable target facts. Changing storage paths alone cannot
encode those choices.

### Open questions

How should a relocatable action represent path-sensitive tool behavior?
What reader coordination is needed for pruning and format changes? How should
diagnostics explain cache misses? These questions remain open for the proposed
artifact cache.

## References

- [Go module cache](https://go.dev/ref/mod#module-cache): separation of
  downloaded module state and compiled outputs.
- [Go build IDs](https://go.dev/src/cmd/go/internal/work/buildid.go#L26):
  action and output identities.
- [Go action hashing](https://go.dev/src/cmd/go/internal/work/exec.go#L260):
  inputs used to identify a compilation action.
- [Go build constraints](https://pkg.go.dev/cmd/go#hdr-Build_constraints):
  per-invocation source selection.
- [Cargo features](https://doc.rust-lang.org/cargo/reference/features.html):
  dependency-requested feature selection and unification.
- [Cargo fingerprints](https://doc.rust-lang.org/nightly/nightly-rustc/cargo/core/compiler/fingerprint/index.html):
  dependency and compiler-input invalidation.
