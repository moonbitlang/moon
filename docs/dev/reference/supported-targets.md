# `supported_targets` MVP Semantics

This page defines the current MVP semantics of `supported_targets` .

The MVP scope is target-aware package selection plus dependency-graph
compatibility checks for selected roots.

## Field definition

`supported_targets` is an optional field in both `moon.pkg` and
`moon.mod`.

Preferred syntax (expression string):

```moonbit
supported_targets = "js"
```

The deprecated array syntax is still accepted through `options`:

```moonbit
options(
  "supported-targets": ["js", "native"],
)
```

Terms:

* `js`
* `wasm`
* `wasm-gc`
* `native`
* `llvm`
* `all`

Value semantics:

* omitted field: supports all backends, 
* expression string: start from empty set, then apply operations left-to-right
  ( `+` add, `-` remove); the first term may omit `+` , 
* legacy array: supports exactly the listed backends (deprecated).

Expression examples:

* `js`: support only `js`, 
* `all-js`: support all except `js`.

## Support rule

For selected backend `B` , package `P` is supported when:

1. `P.supported-targets` is omitted, or
2. `P.supported-targets` includes `B` after expression/list evaluation, 
3. and `M.supported-targets` (from containing module `M`) also includes `B`.

Effective package support is:

* `effective(P) = pkg_supported(P) ∩ mod_supported(M)`

Note: file-level conditional compilation `targets` (map keyed by filename) is a
separate feature and unchanged.

## Command behavior matrix

`B` means the backend selected for this invocation.

| Command | Broad mode (no explicit package/path filter) | Explicit package/path mode |
| --- | --- | --- |
| `moon check` , `moon build` | keep packages that support `B` before root selection | selected package must support `B` |
| `moon test` , `moon bench` | keep packages that support `B` | selected package(s) must support `B` |
| `moon run` | N/A (explicit selector required) | selected package must support `B` |
| `moon doc` | keep selected-module packages that support `B` | N/A (no package/path selector) |
| `moon info` | write canonical `preferred-backend` output; inspect requested backend `B` | unsupported selected package(s) are skipped with warning |
| `moon bundle` | planner skips package targets that do not support `B` | no package-level explicit filter |

Notes:

* `--target all` expands to `wasm`,  `wasm-gc`,  `js`,  `native` (not `llvm`).
* A non-watch, explicit multi-backend project invocation synchronizes module
  dependencies and discovers package declarations once. Package solving resolves
  active imports for each requested backend, returning resolution errors directly.
  Non-dry-run execution then holds one target-directory lock while it plans and
  executes each backend separately. Those backend graphs remain separate, but
  use the target directory's shared n2 database, so actions with identical
  physical outputs can reuse recorded execution state.
* `llvm` is still a valid value in `supported_targets`.
* Before executing an LLVM build or check that uses installed std, Moon checks
  for `prelude/prelude.mi` in the selected LLVM std bundle. A missing file
  reports an incomplete toolchain. Dry runs, core builds, and other backends
  skip this check. This does not probe compiler capabilities.
* `moon doc` selects `B` from the selected module's `preferred_target`, then falls back to `wasm`.
* `moon info` writes `pkg.generated.mbti` only from the canonical backend of each selected package: module `preferred-backend`, then workspace preferred backend, then `wasm`.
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

After root selection for backend `B` , Moon checks reachable required
dependencies from those roots. If any required dependency package does not
support `B` , the command fails with a normal user-facing error (not a panic).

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

## Out of MVP

The `supported_targets` field does **not** include:

* transitive constraint propagation or inference (deduce `supported_targets` based on dependencies), 
* package-based backend guessing when `--target` is not provided.

Backend-scoped imports are supported separately through
[`#cfg` import blocks](cond-comp.md#conditional-package-imports). Only imports
active on the selected backend affect dependency compatibility and realizable
test-target support.

## Mixed-backend usage pattern

Recommended package layout:

* backend-specific entry packages (`web`,  `server`) contain backend-specific deps, 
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
