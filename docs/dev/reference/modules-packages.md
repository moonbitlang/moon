# Module and packages

## High-level constructs

A **module** in MoonBit is the unit of dependency version resolution.
The root of a module is signified by `moon.mod` or the legacy `moon.mod.json`.
A module recursively contain all directories and files under its root,
until another module is met.

Project builds use `moon.mod` and `moon.pkg`. `moon fmt` accepts legacy
`moon.mod.json` and `moon.pkg.json` files. For each manifest selected for
formatting, it migrates JSON when the corresponding DSL file is absent.
Normal formatting writes the DSL manifest and removes the JSON file; `--check`
and `--warn` compare the migration result while preserving the source manifests.
`--dry-run` prints the planned commands.
When both formats exist, the DSL file takes precedence and a single format
warning asks the user to remove the old file. Manifest warnings are shown for
the current project's modules, not its dependencies. `--quiet` suppresses them.

Manifest DSL lexer and parser diagnostics use one-based lines and columns. Columns
count Unicode scalar values. The lexer records both endpoints of each token in
UTF-8 bytes and in line/column coordinates. Both ranges include the quotes and
escape spelling of a string literal. EOF follows trailing whitespace and comments.
The syntax tree retains these spans for declarations, field keys, nested values,
import items, and `#cfg` expressions. Manifest decoding projects the tree into
ordered entries. This projection retains the spans of top-level declaration
keys, assignment values, and the keys and values of direct `options` members.
When `is-main` (also spelled `is_main`) disagrees with `pkgtype`, Moon reports
the compiler's invalid package configuration code (`E4192`). The same error
applies to `pkgtype(kind: "library")` with `link: true` and
`pkgtype(kind: "foreign_library")` with `link: false`.
The terminal report labels both declaration keys in `moon.pkg`, even
with `--quiet`. `moon check --output-json` emits one error with the first key's
location and a child pointing to the second. `moon check --json` includes the
same diagnostic and counts it once. For a project with only `moon.pkg.json`,
`moon check` requests migration with `moon fmt` before checking fields.
Callers that enable legacy JSON decoding get the error code and manifest path
without source locations.

Source positions use format-independent types in `moonutil::source`. Readers
attach a file and optional range to each written import; package resolution
retains this source on the selected dependency edge and passes it with errors
and warnings. Normalizing the import path or generating an alias preserves its
written source. Resolution does not infer a source file from the input format.

Manifest and `.mbtx` readers retain shared references to the original text in
located declarations, warnings and errors. Rendering and fix collection consume
that text directly, including after discovery fails or the file changes. Each
discovery attempt owns its read cache, so a new watch iteration reads fresh
inputs without invalidating earlier diagnostics. JSON diagnostics take their
line and column ranges directly from the spans. Unknown ranges remain absent
internally and become `0:0-0:0` only when adapting to the existing JSON protocol.

Each deprecated `is-main` or boolean `link` in a project's `moon.pkg` gets
warning 27 (`deprecated_syntax`) at its key. A structured `link` without a
declared package kind also gets this warning. Package discovery reports each
field once across target backends. Both check JSON formats carry it even with
`--quiet`. The module, package, and command-line warning lists apply in that
order. For example, `--warn-list=-27` suppresses the warning and its fix.
A structured `link` with no explicit package kind requires the author to
choose the kind. Boolean migrations can supply edits to [`moon fix`](fix.md).

Commands deliver collected manifest diagnostics after discovery and package
resolution, including notices from a phase that failed.
Promoting a warning to an error stops the command after the current phase,
before build planning, file formatting, or dependency-tree output; it does not
interrupt delivery of other diagnostics or replace that phase's own error.
This applies to terminal and JSON output. `moon tree --package --json` retains
these errors in its `error` field. Fix collection explicitly continues after
promoted warnings so it can obtain the edits needed to repair them. Output
failures still propagate immediately during delivery.

The optional module field `private = true` (or `"private": true` in JSON)
requests private visibility for the published module: only authorized users may
access it. This is a module visibility policy, not a registry selection or a
permanent prohibition on publishing. The same registry, including Mooncakes, may
host both public and private modules. Omission and explicit `false` request public
visibility and are preserved distinctly when manifests are serialized. If present,
the value must be a boolean; `null`, other types, and duplicate declarations are
rejected. The compatibility spelling `options(private: true)` is also accepted.

`moon publish` delegates both public and private modules to the publishing
backend, including with `--dry-run`. In a workspace, it publishes the selected
member. A compatible backend preserves the requested visibility in the archive;
the registry checks publication permissions and visibility. The field alone does
not implement registry storage or access control. Building, testing, local
dependencies, and `moon package` remain available for private modules.

A module may contain one or more **package**s,
which is the unit of compilation in MoonBit.
A package contains all files (not directories) within its containing directory,
and signified by a file named `moon.pkg`.
All the code within a single package is compiled at once using the `moonc` compiler,
while different packages are compiled in different calls to the compiler.

A module may depend on other modules,
which in turn makes all packages contained by the depended module available for import.
A package may import other packages within its containing module,
or within the modules its containing module depends on.
Cyclic dependencies are currently prohibited both in module and package level.

`moon.mod` decodes its ordered DSL declarations directly into `MoonMod`.
`moon.mod.json` has a separate `MoonModJSON` decoder and converter. Both paths
share module validation: names and versions must agree, source paths must satisfy
the module constraints, supported targets must be valid, and rule names must be
unique. DSL-specific dependency restrictions and declaration precedence are
handled by the DSL decoder.

Each module dependency may be declared only once in `moon.mod`. Repeated names
inside an `import` block, or between that block and `options(deps: ...)`, are
errors even when the versions agree. Distinct dependencies from the two forms
are combined.

Supported user inputs are the DSL and legacy JSON. Legacy module JSON uses
`deps`, `warn-list`, `preferred-target`, and `supported-targets`; `rule` accepts
an object or an array, with unique rule names. Commands that update a JSON
manifest retain this format.

`MoonModJSON` serializes an internal normalized representation using `import`,
`warnings`, `preferred_target`, `supported_targets`, and a `rule` array. Its
schema documents that representation for maintenance; neither is a stable user
input or interoperability contract. The decoder's aliases incidentally accept
normalized names, but that does not promise support for normalized JSON inputs
or mixtures of legacy and normalized fields.

In `moon.mod`, `warnings` / `warn-list`, `preferred_target` / `preferred-target`,
and `supported_targets` / `supported-targets` are alternate spellings of their
respective settings. Declaring both spellings is an error, whether directly or
inside `options(...)`, even if their values agree or are empty.

Output boundaries translate normalized fields back to legacy names. The
formatter adapter additionally supplies repeated rule keys required by moonfmt;
`moon fmt`, including `--check` and `--warn`, uses it for module JSON migration.

Moon checks `moon.pkg` declaration names on the syntax tree before decoding
values. An unknown top-level name gets E4192 at its key. Declaring a singleton
setting twice produces E4192 at the second key, with a related location at the
first. This includes aliases inside `options(...)`, such as `"warn-list"` for
`warnings`, even when the values agree or are empty. Import blocks, `dev_build`,
and `rule` may repeat.

Moon lowers the checked declarations to ordered DSL entries and converts them
to `MoonPkg`, using JSON-shaped values to decode individual fields. The package
warning list expects a string. The `experimental`, `proof_enabled`, and `is_main`
settings expect booleans. The test concurrency limit (`max_concurrent_tests`)
expects an unsigned 32-bit integer. Invalid values produce E4192 at the written
value in terminal and JSON diagnostics. Labels preserve the spelling in
`options(...)`, including `warn-list`, `proof-enabled`, `is-main`, and
`max-concurrent-tests`.
E4192 also covers invalid configuration objects for `pkgtype`, `formatter`,
and `virtual` (also spelled `virtual_pkg` in `options`). For example,
`pkgtype()` reports a missing `kind`, an unknown kind lists the accepted
package kinds, and `formatter(ignore: [true])` reports that the array element
must be a string. Calls label the declaration key. Assignments and direct
`options` members label the written value.
Legacy `moon.pkg.json` files use their own `MoonPkgJSON` converter. Both converters
share package-kind resolution, import warnings, formatter defaults, and rule
validation. Both readers collect unknown option keys, including nested keys.
Package decoding appends domain warnings to a caller-owned collection, including
warnings found before a later validation error. It does not select an output
channel or distinguish project packages from dependencies. RR discovery carries
module roles and warning options alongside these notices. `moonbuild::prepare`
selects project-owned notices and converts them into diagnostics or User Logs
before propagating the discovery result. DSL package-kind warnings retain
their source spans and suggested edits.
Module diagnostics are retained with the parsed manifest until its role in
resolution is known.

Configuration objects retain unknown fields through Serde's `flatten`; ordinary
traversal then collects their paths for diagnostics. Compatibility forms such as
boolean/object `link` and map/list imports use derived deserialization. Accepted
fields and aliases are defined by the types, without a second parse or a separate
field list.
Prebuild entries require exactly one of `command` or `rule`. Both fields are
type-checked, and supplying both is an error in either manifest format.

Unknown-key warnings are emitted for input modules and their packages, and are
suppressed for dependencies and the standard library. `--quiet` suppresses these
warnings. Known fields with invalid types remain errors in every module, even
when warnings are suppressed. This does not change the DSL's accepted declaration
syntax or explicit errors for unsupported dependency sources.

The same author-facing warning policy covers deprecated package `is-main`,
boolean `link`, and `link.{wasm,wasm-gc,js,native}.exports`, including declarations
without `pkgtype` and empty export lists. Package-kind flags still select their
existing kinds; use `pkgtype(kind: "executable")` or
`pkgtype(kind: "foreign_library")` instead, and remove false flags. An executable
declared with `pkgtype` takes precedence over either boolean `link` value and
keeps structured `link` settings as backend configuration. A structured `link`
without `pkgtype` warns at the declaring manifest and retains the legacy
artifact selection. Source-level `#export_name` attributes replace manifest
exports. These compatibility fields are scheduled for removal.

Declaring a module prebuild script also warns that its legacy stdin JSON input
will be removed in favor of the `MOON_*` environment variables. This is a protocol
migration notice, emitted when reading an input module's manifest even if the
current command or backend skips the script. It does not detect stdin reads.
Dependency declarations do not emit these notices. See [prebuild](prebuild.md).

Package `name` is an unknown field, including `name: "main"`; it neither names a
package nor selects an executable. Declare `pkgtype(kind: "executable")` for an
executable package. Module `scripts` only recognizes `postadd`, which is invoked
explicitly through `moon run-postadd`. Other script names, including `prebuild`
and `postbuild`, produce unknown-key warnings and do not register lifecycle hooks.

Moon ignores the removed package field `alert-list` and gives project-owned
packages a migration warning. For example, `options("alert-list": "-foo")`
becomes `warnings = "-alert_foo"`. The deprecated
`test-import-all` spelling still read by the compiler receives a deprecation
warning; it does not restore Moon's removed implicit test imports.

Package settings also have these direct declarations: `proof_enabled`,
`max_concurrent_tests`, and `regex_backend` use assignments;
`virtual(has_default: ...)` declares a virtual package, and
`virtual(implement: ...)` normalizes to the legacy `implement` field. The two
`virtual` forms cannot be combined. They use the same value types, defaults, and
validation as their legacy options. Like `formatter` and `pkgtype`, each field
may be configured either directly or through `options(...)`, but not both.

The compiler also reads package configuration, so accepting a declaration in
Moon alone does not make it usable with older compilers. Direct declarations
require companion compiler support and formatter support to preserve their
spelling through `moon fmt`; see the [package configuration manual](../../manual/src/package.md).

In `moon.pkg`, multiple import blocks are combined in source order,
separately for regular, test, and whitebox-test imports. A legacy import field in
`options(...)` cannot be combined with blocks of the same import kind, even when
the block or option is empty. Different import kinds can use different forms. Both
`test-import`/`test_import` and `wbtest-import`/`wbtest_import`
spellings are accepted; specifying both spellings of the same option is an error.
Importing the same package more than once is allowed. It
emits one warning per package and import kind when the repeated declarations are
active for a common backend; unconditional declarations always overlap, and
declarations with disjoint [import conditions](cond-comp.md) do not warn.
Duplicate items, aliases, and import-all flags are retained in source order,
preserving existing dependency ordering and alias precedence. Different import
kinds do not produce duplicate warnings.
These warnings are suppressed for dependency manifests.

Named import aliases must be unique within each build target's active dependencies.
For conflicting `moon.pkg` imports, E4192 points to the later binding and relates
it to the first. Explicit aliases are labeled at the alias token and default
aliases at the package path. Inheriting the same declarations on multiple test
targets produces one diagnostic for that pair.
Blackbox tests implicitly import their own package under its short alias. On
a collision, Moon gives the other import its full package name as an alias.
Warning 29 (`unused_package`) points to the written alias or, for a default alias,
the quoted path. Moon checks this binding during package resolution, even when
the package has no blackbox tests. A declaration active on several selected
backends produces one warning. Module and package warning lists and CLI
overrides apply as usual.
Only importers in project root modules, including workspace members, receive
the warning.

An explicit `@_` imports a package for its initialization. It creates a
dependency edge without binding a package name, so multiple imports can use
`@_`. The dependency stays in the link closure, and its `fn init` runs
before the importing package initializes. The import adds no compiler `-i`
argument of its own. The implicit builtin and prelude imports still supply
the interfaces needed by the language and generated test drivers. Compilers
that track an explicit `@_` for the implicit prelude can still issue
`unused_package` when the source uses no prelude symbols.

A trailing `*` imports all symbols unqualified, with or without a named alias.
This form is deprecated. Moon warns for declarations in the current project
and standalone scripts, including legacy JSON imports with `"import-all": true`
or the alias `"*"`. During deprecation, Moon continues passing import-all
declarations to the compiler. The compiler supports unqualified import-all
in `.mbtx` scripts and reports `E4228` in ordinary packages.

An import without an explicit alias uses the package's last path component.
For a module's root package, a major-version suffix is omitted: `a/b/v2`
defaults to `@b`, while `a/b/v2/c` defaults to `@c`. Importing both `a/b` and
`a/b/v2` therefore requires an explicit alias for at least one, such as
`import { "a/b" @b1, "a/b/v2" }`. Moon passes the resolved alias to `moonc`
using `-i <interface.mi>:<alias>`; the full package identity retains `/v2`.
For legacy JSON imports without `import-all` enabled, an empty alias is treated
as an omitted alias.

A package can be **internal** to restrict importing,
see the [Internal Packages](#internal-packages) section for details.

A package can be **virtual**,
which is similar to virtual modules in OCaml.
A virtual package by default has only the public members as an interface,
but no implementation.
The package can be **implemented** by another package or itself.
See [Virtual Packages](./virtual-pkg.md) for details.

## Module and package naming

All packages must reside in a module.

A module's (fully-qualified) name consists of 2 parts,
the _username_ and the _unqualified name_, separated by a forward slash `/`.
For example, if a module is named `rabbit/containers`,
its username part is `rabbit` (and thus submitted by this user),
and its unqualified name is `containers`.

For versions with a major component at least 2, the unqualified name must
include a major-version suffix `/vN`, where `N` is
an integer at least 2 without leading zeroes and matches the version's major
component. For example, `rabbit/containers/v2` uses versions `2.x.y`, including
prereleases such as `2.0.0-rc.1`. A mismatched explicit or registry-selected
version is rejected. For `rabbit/containers/v2`,
the username is `rabbit` and the unqualified name is `containers/v2`.
The suffix is part of the module identity: `rabbit/containers` and
`rabbit/containers/v2` can appear together in a dependency graph, each with
its own version requirements and imports.
Versions 0.x and 1.x use the unsuffixed module name; `/v0` and `/v1` module
suffixes are rejected, including in declarations with no version.
In package coordinates, `v0` and `v1` remain ordinary package components:
`a/b/v1/c` selects package `v1/c` in module `a/b`. An explicit module/version
boundary uses `a/b@1.0.0/v1/c`; `a/b/v1@1.0.0/c` is rejected.

Name/version agreement is checked when constructing a module source, before
manifest mutation or registry acquisition. Local modules may omit their version;
the internal default used for them is not a declared release.

`moonutil::module_name` owns the shared name representation and name/version
validation rules. Both manifest validation and `resolution::ModuleSource`
construction use those rules; declarations do not depend on the resolution
result model. Mooncake reexports `ModuleName` and `ModuleVersionError` for clients
of its registry and package-management interfaces.
`moon check` enforces these shared manifest rules. Packaging and publishing
use Mooncake's existing invocation of `moon check` for validation.

Project manifest loading rejects the removed `include` and `exclude` keys in
either format, including empty lists and JSON `null`. This applies to workspace
members and formatting as well as local builds; `--quiet` does not suppress
errors. Packaging filters belong in `.gitignore` or `.moonignore`. Dependency
manifest loading requires `moon.mod` and accepts obsolete `include` and `exclude`
fields so consumers can still use modules that contain them. This applies to
registry dependencies, local dependencies, and the standard library.
The removed module `checksum` and package `bin-name` / `bin-target` fields use
ordinary unknown-key warnings. Registry-provided archive checksums remain part
of dependency integrity verification.

Other name forms, such as `containers` or `rabbit/containers/new`, are legacy.
Local manifests accept names without a username; registry CLI coordinates
require at least a username and a module component. Module-only commands such
as `moon add`, `moon fetch`, and `moon view` also accept legacy module names
with additional components.

The following table shows the module name string and its parts.

| Module name           | Username | Unqualified name | Handling                        |
| --------------------- | -------- | ---------------- | ------------------------------- |
| rabbit/containers     | rabbit   | containers       | Standard                        |
| rabbit/containers/v2  | rabbit   | containers/v2    | Standard; version major is 2    |
| containers            | N/A      | containers       | Legacy; local manifests         |
| rabbit/containers/new | rabbit   | containers/new   | Legacy; module-only coordinates |

A package's (fully-qualified) name consists of its containing module,
and an unqualified _package path_ within the module.
The package path may be empty, or a path with components separated by a forward slash.
The two parts are separated by a forward slash if the package path is not empty.

A package path is a logical path within the module, not a filesystem path.
It is always relative to the module's package scanning root (the `source` field
in `moon.mod`, if present), and never includes that root prefix.

Currently, the package's full name is derived from its path and its containing module,
specified in the following [Package discovery](#package-discovery) section.

The following table shows the package's full name in relationship with its module name and path.

| Module name          | Package path | Package full name (derived)   |
| -------------------- | ------------ | ---------------------------- |
| rabbit/containers    | (empty)      | rabbit/containers            |
| rabbit/containers    | hashmap      | rabbit/containers/hashmap    |
| rabbit/containers    | hashmap/raw  | rabbit/containers/hashmap/raw |
| octocat/list         | linked       | octocat/list/linked           |
| rabbit/containers/v2 | hashmap      | rabbit/containers/v2/hashmap  |

Registry package coordinates use `user/module[/vN][/package]`.
For example, `rabbit/containers/v2/hashmap` selects package `hashmap` in
module `rabbit/containers/v2`. An explicit module version follows the suffix:
`rabbit/containers/v2@2.1.0/hashmap`. Commands that accept a version after the
package also accept `rabbit/containers/v2/hashmap@2.1.0`.
An explicit version fixes the module boundary, so
`rabbit/containers@1.0.0/v2/hashmap` selects package `v2/hashmap` in
module `rabbit/containers`.

Packages from different modules may share the same full name. For example,
package `v2` in module `a/b@0.1.0` and the root package in module
`a/b/v2@2.0.0` both have the import path `a/b/v2`. Each can be used separately,
but discovering both in one build produces a duplicate-package-name error.
Versioned registry coordinates select modules; versions are not part of
package import paths.

Package discovery warns authors about direct child packages named `v2`, `v3`,
and so on in an unsuffixed `user/module`, because their import paths can be
confused with major-version modules. The warning applies only to the selected
project's root modules, including workspace members; registry and local-path
dependencies do not warn their consumers. These packages remain usable and
keep their usual default aliases, such as `@v2`. The warning excludes the
installed standard library and noncanonical suffixes such as `v02` and `vx`,
and follows the user-log level (`--quiet` suppresses it).
As a temporary compatibility exception, the warning is suppressed for
`moonbitlang/core/v128` until that package follows the major-version naming
convention.

Although technically module and package name components are allowed to contain any character except `/`,
we recommend and plan to restrict the character set to ASCII identifiers,
to prevent causing issues on other parts of the toolchain and compiler.
Registry module and package components additionally may not contain `#`, `?`,
or `%`, because they have URL syntax meaning. These components also reject
whitespace, control characters, and Unicode directional formatting controls.

## Module dependency resolution

Module resolution selects concrete module sources and versions and records their
dependency edges in `ModuleDependencyGraph`. `ModuleResolutionConfig` supplies
registry and standard-library policy to the `ModuleResolver`; its working
registry access, manifest caches, and diagnostics belong to
`ModuleResolutionContext`. Registry injection is generic over `R: Registry`;
the configuration and context borrow the concrete implementation through `&R`.
Failures are reported as `ModuleResolutionError`.
Registry read failures preserve their causes and are distinguished from missing
modules or versions. Final graph construction reuses the metadata loaded during
traversal rather than querying the registry again.
Within one resolution, the context retains each successfully read exact registry
version's manifest and advisory status. Shared dependencies reuse the same manifest,
and deprecation warnings use that observation without another registry call.
Package imports are resolved separately after package discovery. When an active
import in `moon.pkg` names a package that cannot be found, Moon reports E4192
at the quoted path. If several `#cfg` declarations name the same path, the
diagnostic points to the declaration selected for the requested backend.

Modules are versioned using [SemVer][] (Semantic Versioning),
with the (common) extension of breaking change happens on the first non-zero version component.

Dependencies are currently resolved using the [MVS][] algorithm.
The nature of MVS only allows version ranges with `>=` semantics
(higher versions must be compatible with lower versions).

Registry dependencies name concrete versions. The resolver reads each declared
version's dependencies and recursively follows those declarations. A missing
module or declared version is an error, even if a higher compatible version is
available or required elsewhere in the graph; it is not silently substituted.
This keeps publishing an unrelated release from changing an existing dependency
graph, provided published versions and their metadata remain immutable.

Registry traversal spawns each distinct exact-version query as it is discovered,
without an application-level concurrency cap, and expands each completed result
without waiting for its siblings. MVS exposes an asynchronous computation, awaited
within a caller-owned Tokio runtime and `LocalSet`. The synchronous module-resolution
entry point creates and drives that runtime; MVS does not configure or drive an
executor. Its HTTP reader and connection pool live only during traversal. Version
selection and final graph construction then compute directly from the gathered
manifests. Source acquisition starts after module resolution returns.

The resolution runtime uses Tokio's default blocking-pool limit. Git queries read
module files from the complete local index on Tokio's blocking pool; parsed records
are reused by subsequent synchronous queries, including checksum lookup. HTTP
readers use asynchronous network I/O and run complete cache reads and publications
on the blocking pool, sharing that cache with synchronous registry operations.
These backend details remain outside MVS.

Manifests specify full version numbers, not version ranges. After traversal,
MVS selects the highest version actually required in each compatibility bucket:

- For versions below `2.0.0`, all versions below `2.0.0` are treated as compatible.
- For versions `>= 2.0.0`, compatibility is split by major version.

As a result, a declaration like `0.1.3` first requires `0.1.3` to exist, but can
resolve to `0.2.0` if another dependency in the graph requires that version.
Local-path dependencies and workspace overrides keep their existing rules;
they do not require a corresponding registry release.

Additionally, due to limitations of the MoonBit compiler,
only one module with a specific name may be present in the resolved dependency graph.
The build system will reject violating graph with an error.

Registry deprecation is advisory and does not affect MVS version selection.
After successful resolution, Moon warns once per selected deprecated registry
module/version, including transitive dependencies. A warning includes the
registry's reason when present and one shortest dependency path for transitive
dependencies. Local and workspace modules are not checked against registry
deprecation. Versions and dependencies visited but discarded by MVS do not
produce warnings. The check reuses the metadata already read during resolution;
it does not refresh advisory status or make additional network requests. Cached
deprecation status may therefore be stale for either registry backend.
These warnings are User Logs, so `--quiet` suppresses them and
structured commands capture them with their other logs.

In HTTP registry mode, `moon update` explicitly refreshes the selected versions'
advisory status and each module's current latest version. It suppresses cached
deprecation warnings during its initial resolution and reports the fresh status
as its Command Result, including with `--quiet`. The resolved versions and
declarations do not change. See [Moon home layout](moon-home-layout.md) for the
refresh and cache lifecycle.

[semver]: https://semver.org/
[mvs]: https://go.dev/ref/mod#minimal-version-selection

## Package discovery

Rupes Recta represents discovered modules and packages as `DiscoveredProject`,
which contains the `ModuleDependencyGraph`, module directories, and the package-level
`DiscoverResult`. Package-selection helpers use this data without needing a
solved package graph. `DiscoveredProject::resolve_packages` validates imports for
the requested backends using the coverage setting captured during discovery.
It returns a `PackageResolution` that owns the declarations, deduplicated domain
warnings, and the success or failure of the attempt. Warnings retain their
declaration context on failure. Its `into_result` produces a `ResolvedProject`
only when all requested backends succeeded, or returns `PackageResolutionError`.
Discovery separately returns `DiscoverError`. `ResolvedProject` pairs those validated
package relationships with the declarations and selected module dependencies
used to resolve them.

`PackageRelations` contains the import graph between package build targets,
virtual-package associations, and derived backend support. `PackageGraphBuilder`
is the temporary working state used to construct those relationships.
`pkg_solve::resolve_packages` reports `PackageResolutionError` for invalid package
relationships.

The outer workflow uses `ProjectPreparationConfig` and `ProjectPreparationError`
for dependency and script preparation. `moonbuild::prepare::sync_and_discover_project`
synchronizes module dependencies and delegates package discovery to RR;
`discover_single_file_project` synchronizes and discovers a script's synthesized
project. Both return `DiscoveredProject` without resolving package imports.
RR exposes `discover_synced_project` for callers that already have synchronized
modules. Package resolution performs no user-facing output;
`moonbuild::prepare::report_package_resolution` converts its warnings into
diagnostics or User Logs before returning the resolution result. CLI diagnostic
handling then applies the command's continuation policy to that attempt.
Commands using the discovery helpers run discover, select, resolve, and plan in
that order: they select packages and Target Backends from the
`DiscoveredProject`, call `resolve_packages` once with those backends, and plan
each selected backend from the shared `ResolvedProject`. Selection uses only
declared package data, so a selector error is reported before a package resolution
error. Every backend selected for the current invocation or watch pass must
resolve successfully before its build planning begins.
`BuildFlags::compile_config` receives the already selected backend and
does not choose one itself.

`moon fmt` scans the current project's modules without resolving dependencies
or preparing build inputs such as C stubs and virtual interfaces.

Build discovery scans directories and parses package manifests in parallel,
using `-j` workers where provided and the available CPU count otherwise.
`-j 1` uses serial scanning. Package preparation and ID assignment remain serial
and follow module order and lexical package order.
Scanner warnings follow module and manifest-path order, retaining their order
within each file. A failed scan still delivers warnings from every worker that
read a manifest before traversal stopped.

The `source` field in `moon.mod` specifies where package scanning starts,
relative to the folder containing `moon.mod`.
Package paths are the relative path (normalized to forward slash) relative to this root path.

If not specified, the package scanning root path is `.`,
meaning the packages are relative to the root of the module.
Newer modules created by `moon new` by default sets this to `src`.

To discover all package within the module,
one recursively search from the scanning root for files named `moon.pkg`,
unless the folder contains `moon.mod`.
Dot-prefixed directories and common non-code folders such as `node_modules`
and `_build` are skipped during this process. The configured scanning root
itself remains explicit and is still scanned when its name starts with `.`;
the filtering applies to its descendants.

The followings are examples of folder structure and search result,
for common folder layouts with root `.` and root `src`:

```
/
  moon.mod       (root of module)
    name = "rabbit/containers"
    source = "."

  moon.pkg       (package "rabbit/containers")
  linked_list/
    moon.pkg     (package "rabbit/containers/linked_list")
  hashmap/
    moon.pkg     (package "rabbit/containers/hashmap")
    raw/
      moon.pkg   (package "rabbit/containers/hashmap/raw")

  vendor/             (not a package)
    another/          (root of another module, not a package)
      moon.mod
      moon.pkg
```

```
/
  moon.mod       (root of module)
    name = "rabbit/containers"
    source = "src"

  src/                  (root of package scanning)
    moon.pkg       (package "rabbit/containers")
    linked_list/
      moon.pkg     (package "rabbit/containers/linked_list")
    hashmap/
      moon.pkg     (package "rabbit/containers/hashmap")
      raw/
        moon.pkg   (package "rabbit/containers/hashmap/raw")

  moon.pkg       (not a package, will not be scanned)
  not-a-pkg/
    moon.pkg     (not a package, will not be scanned)
  vendor/             (not a package)
    another/          (not a package)
      moon.mod
      moon.pkg
```

## Experimental packages

A package can declare `experimental = true` in `moon.pkg` (or
`"experimental": true` in `moon.pkg.json`). Omission or `false` leaves it stable.
Package resolution warns for each direct dependency on an experimental package
when the importing package belongs to a project root module (including workspace
members), using the active import graph for the requested backends. Imports
inside dependency modules do not warn, whether those modules come from a registry
or a local path. Ordinary and test imports are covered; implicit self-dependencies
from tests are excluded. Warnings are deduplicated by importing/dependency package
pair and across backends.
Experimental status does not propagate to a package's dependents.

The importing package can acknowledge dependencies through
`options("allow-experimental-packages": ...)`: `true` allows all, `false` or
omission allows none, and a string list allows exact fully qualified package names.
An invalid allowance in `moon.pkg` produces E4192 at the option value, using
the spelling the importer wrote (`allow-experimental-packages` or `allow_experimental_packages`).
Import aliases and package prefixes do not match. The allowance is local to the
importer and does not propagate through the graph. Legacy JSON uses the same key
at the top level. The package solver collects these warnings as domain data.
Project resolution deduplicates them across backends. `moonbuild` converts them to
`UserLog` messages, so `--quiet` suppresses their display and they do not fail
package resolution.

## Internal packages

MoonBit has the notion of **internal package**s,
which restrict importing in other packages.

A package is internal if its unqualified path contains a component with the special name `internal`.
For example, both `rabbit/containers/internal` and `rabbit/containers/hashmap/internal/raw`
are internal packages.

An internal package may only be imported by another package
that shares the same full name up to (but not containing) the internal component.
An internal package may import any non-internal package.

A forbidden import produces E4192 at the quoted import path in the importing
`moon.pkg` or `.mbtx` script. Script coordinates refer to the original file,
including its shebang and front matter fences; legacy import preludes retain
their own positions. Conditional imports use the declaration active on the
selected backend. Test targets that inherit the same import share one
diagnostic. Inputs without token locations, such as Markdown front matter,
report the error against the input file without a source range.

The following table shows examples of valid and invalid imports regarding internal packages.
Common prefixes are highlighted:

| Importer                  | Dependency                | Can import?                         |
| ------------------------- | ------------------------- | ----------------------------------- |
| **user/pkg**/a            | **user/pkg**/b            | Yes, no internal involved           |
| **user**/another/e        | **user**/pkg/a            | Yes, no internal involved           |
| **user/pkg/a**            | **user/pkg/a**/internal   | Yes, shares common prefix           |
| **user/pkg/a**            | **user/pkg/a**/internal/b | Yes, shares common prefix           |
| **user/pkg/a/internal**/b | **user/pkg/a/internal**/c | Yes, shares common prefix           |
| **user/pkg/a**/internal/b | **user/pkg/a**            | Yes, no internal involved           |
| **user/pkg**/a/internal/b | **user/pkg**/d            | Yes, no internal involved           |
| **user/pkg**/d            | **user/pkg**/a/internal/b | No, no common prefix up to internal |
| **user/pkg**/d/internal/f | **user/pkg**/a/internal/b | No, no common prefix up to internal |
| **user**/another/e        | **user**/pkg/a/internal/b | No, different module                |
