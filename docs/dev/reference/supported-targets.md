# `supported_targets`

## Field definition

`moon.pkg` and `moon.mod` can each declare `supported_targets`. Omitting
the field allows all backends.

```moonbit
supported_targets = "all-js"
```

Expressions start with an empty set. Apply `+` (add) and `-` (remove)
from left to right. The first term may omit `+`. Terms are `js`, `wasm`,
`wasm-gc`, `native`, `llvm`, and `all`. For example, `js` selects only
JavaScript and `all-js` selects every backend except JavaScript.

The deprecated array form lists exactly the supported backends.

```moonbit
options(
  "supported-targets": ["js", "native"],
)
```

## Support rule

A package supports a backend when both the package and its containing
module allow it. The effective set is their intersection. File-level
`targets` controls conditional compilation within a package separately.

## Command behavior matrix

`B` is the backend of the plan being considered.

| Command | Broad mode (no explicit package/path filter) | Explicit package/path mode |
| --- | --- | --- |
| `moon check`, `moon build` | keep packages that support `B` before root selection | selected package must support `B` |
| `moon test`, `moon bench` | keep packages that support `B` | selected package(s) must support `B` |
| `moon run` | N/A (explicit selector required) | selected package must support `B` |
| `moon doc` | keep selected-module packages that support `B` | N/A (no package/path selector) |
| `moon info` | inspect `B` and publish only the canonical interface | skip unsupported packages and warn if none qualify for `B` |
| `moon bundle` | request artifacts for supported packages with implementations | no package-level explicit filter |

For multi-backend project builds, checks, tests, and interface generation
outside watch mode, Moon synchronizes dependencies and discovers packages
once. It resolves active imports, plans, and lowers each backend separately.
Moon then [composes the Execution Plans](build-plan-artifact-dependencies.md#execution-plan)
and executes one n2 graph under a single target-directory lock. Identical
[prebuild actions](../../../crates/moon/tests/package_prebuild_plan.rs) can
share a provider. Conflicting outputs fail composition.

* `--target all` expands to `wasm`, `wasm-gc`, `js`, and `native`.
  Select `llvm` explicitly to build it.
* Before executing an LLVM build or check that uses installed std, Moon checks
  for `prelude/prelude.mi` in the selected LLVM std bundle. A missing file
  reports an incomplete toolchain. Dry runs, core builds, and other backends
  skip this check. This does not probe compiler capabilities.
* `moon doc` uses the selected module's `preferred_target` or `wasm`.
* `moon info` determines each package's [canonical backend](../../../crates/moon/src/cli/selection.rs)
  from its module's `preferred_target`, defaulting to `wasm`. Requesting
  other backends with `--target` lets Moon compare interfaces. Only the
  canonical backend can supply `pkg.generated.mbti`. If the package does
  not support it, Moon leaves that file untouched.
* `moon check` also publishes `pkg.generated.mbti` for checked local
  non-virtual packages, but only from a plan whose `B` is the package's
  canonical backend. Unlike `moon info`, it writes `pkg.generated.mbti` only
  when its content differs from the generated interface, so an up-to-date file
  keeps its timestamp; `mooninfo` itself reruns only when the package's `.mi`
  changes. A failed check, `--dry-run`,
  `--patch-file`, and `--no-mbti` publish nothing. `moon check --watch`
  ignores the published files.

## Dependency tree target selection

`moon tree --package --target B` accepts one concrete backend. Without
`--target`, it selects the current module's `preferred_target`, then `wasm`.
Package-tree JSON version 3 records this backend in its top-level `target`
field. Failure reports record the explicit target, or `null` if none was given.
The module-level tree is backend-independent and does not accept `--target`.

The package tree resolves only backend `B` and shows that backend's import
relationships: imports inactive for `B` are omitted, and another backend's
resolution failure does not affect the tree. Nodes still include all
discovered non-standard-library packages.

## Dependency compatibility (fail-fast)

After root selection for backend `B`, Moon checks reachable required
dependencies from those roots. If any required dependency package does not
support `B`, the command fails with a normal user-facing error (not a panic).

Compatibility is computed for `B` using its active imports, separately for
source and test targets. When the source target is compatible but a whitebox
or blackbox test target is not, that test target is skipped with an informational
message visible under `--verbose`. This does not infer support for other backends.

## Warnings

* Legacy array syntax in `supported_targets` is deprecated; local packages using it emit a warning.
* When a package in a project root module, including a workspace member, omits
  `supported_targets` and directly imports a package that declares it, Moon
  warns once for that importer during build planning. Imports inside dependency
  modules still undergo backend compatibility checks.

## Scope

Moon does not infer `supported_targets` from dependencies or use package
support to guess a backend when `--target` is omitted.

Backend-scoped imports are supported separately through
[`#cfg` import blocks](cond-comp.md#conditional-package-imports). Only imports
active on the selected backend affect dependency compatibility and realizable
test-target support.

## Mixed-backend usage pattern

Recommended package layout:

* backend-specific entry packages (`web`, `server`) contain backend-specific deps,
* shared package contains backend-neutral deps only.

Example:

```text
my_app/
  moon.mod
  src/
    shared/   # supported_targets = "+js+native"
    web/      # pkgtype(kind: "executable"), supported_targets = "js"
    server/   # pkgtype(kind: "executable"), supported_targets = "native"
```
