# How a MoonBit package is built

For an overview of the pipeline and vocabulary, see [Architecture](arch.md).

## Anatomy of a package

This page covers ordinary packages. [Virtual packages](virtual-pkg.md)
have separate rules for compiling interfaces and choosing implementations.

### Source files

- **Source** files are regular `.mbt` files without a test suffix.
- **Whitebox tests** use `_wbtest.mbt`.
- **Blackbox tests** include `_test.mbt` and Markdown `.mbt.md` files.
- **Proof inputs** use `.mbtp` and participate in checks and proof generation.
- **C stubs** are C files declared in `moon.pkg`.

Standalone inputs are represented as synthetic single-file packages. Their
source format is recorded while resolving the input. In particular, an
original `.mbtx` input is kept as a regular, unconditional source file. Both
`moonc build-package` and `moonc check` receive `-ignore-import-declaration`
when lowering that synthetic package. This does not make `.mbtx` a source
extension discovered in ordinary packages.

`moon build <file.mbtx>` and `moon check <file.mbtx>` always select this
standalone representation, even when the file is located under an ordinary
package root. Each command accepts one standalone `.mbtx` path and supports
single- and multi-backend target selection; watch mode remains project-only.
All standalone-file commands use `<source-dir>/_build/<filename>` as their
default target directory, including the complete extension in `<filename>`, so
differently named inputs in one source directory do not share synthetic package
artifacts or incremental build state. With `--target-dir <dir>`, the target
directory is `<dir>/<filename>`; the option relocates the target root without
adding source-path identity, so callers are responsible for using distinct
target roots for equal filenames from different source directories.
Private `.mooncakes` dependencies also live under that per-script target root,
so standalone commands do not install dependencies beside the source file.

### Windows artifact paths

Moon creates the selected build root and resolves it with
`std::fs::canonicalize` before assigning artifact locations. Source discovery
also preserves the canonical prefix on its existing scan root, and standalone
inputs preserve it on their parent directory. Existing toolchain roots are
canonicalized before appending toolchain paths. On Windows this establishes
extended-length syntax (`\\?\`) even when the root is short.

Keep that prefix throughout internal path construction: a short root can grow
into a long descendant, including an output that does not exist yet. Internal
artifact paths retain the same identity in clean and incremental builds.

At tool boundaries, apply `dunce::simplified` to the complete path argument.
This removes an unnecessary prefix when safe and preserves long or otherwise
verbatim-only paths. Use the same rule for compiler sources, dependencies,
outputs, runtime entrypoints, native inputs/outputs, and documentation files.
Compiler arguments are rendered before selecting inline or response-file
transport; the response-file argument follows the same rule. No filesystem
canonicalization or absolute-path resolution takes place in argument builders.
Opaque user flags are passed through without trying to interpret embedded paths.

Keep intermediate native output directories prefixed when the driver will
append object filenames. Other consumer directory options retain their explicit
boundary handling; support for long descendants ultimately requires support in
the receiving tool. The execution graph registers and looks up original paths,
while user package selectors compare compatible spellings.

Watcher containment checks treat ordinary and verbatim drive/UNC prefixes as
equivalent. This comparison does not alter artifact paths or require event paths
to exist, so a removed output subtree remains ignored.

Consumer support still limits some commands. MSVC needs short source-file
arguments simplified and does not accept long generated-C inputs. Node 22
rejects long verbatim entrypoint paths. `moondoc` joins package paths with `/`,
which is invalid beneath a verbatim Windows prefix, so its output directory is
a compatibility exception: Moon simplifies it where possible to preserve ordinary
documentation builds. Long documentation paths still fail during output directory
creation, after the compiler has produced the package interface. Windows tests
distinguish these downstream failures from MoonBit compiler output creation.

### Build targets

A package can have up to four build targets.[^subpkg] Each has its own
set of MoonBit sources after [conditional compilation](cond-comp.md).
Native [C stubs](#c-stubs) are compiled once per package.

| Target | MoonBit sources | Test driver |
| --- | --- | --- |
| Source | Regular sources | No |
| Inline test | Regular sources | Yes |
| Whitebox test | Regular sources and whitebox tests | Yes |
| Blackbox test | Blackbox tests and doctests | Yes |

See [Building tests](#building-tests) for import and visibility rules.

[^subpkg]: The internal `SubPackage` target kind is reserved for future work on
    dependency cycles. Package manifests no longer expose `sub-package`
    declarations or import flags; these are ignored like other unknown fields.
    Source-subset selection and linking are not implemented.

### Imports

Declare regular imports in `import { ... }` blocks in `moon.pkg`.
Whitebox and blackbox tests can declare additional imports with
`import { ... } for "wbtest"` and `import { ... } for "test"`.

[Package verification](../../../crates/moonbuild-rupes-recta/src/pkg_solve/verify.rs)
warns when another package imports an executable package, including through
test imports. Moon plans to reject these imports in a future release.
Keep reusable APIs in library packages.

## Build pipeline

Two compiler commands operate on a single build target.

- `BuildCore` runs `moonc build-package` to compile source files into CoreIR
  and, when needed, a [package interface](#build-package-outputs).
- `Check` runs `moonc check` to typecheck source files and produce an
  interface without compiling CoreIR.

### Default CLI profiles

Unless the user explicitly passes `--debug` or `--release`, Moon resolves the
default optimization profile by subcommand:

- `moon build`, `moon run`, `moon test`, and `moon check` use the
  debug profile.
- `moon bench` uses the release profile.

[`moon bundle`](bundle.md) always uses the release profile and accepts no
profile overrides.

This policy is centralized in `BuildFlags::effective_profile()` in
`crates/moon/src/cli/build_flags.rs`. Commands select a `BuildConfiguration`
containing backend and profile before package resolution. The CLI adapter's
`BuildFlags::compile_config()` retains that selection and interprets the remaining
flags into `DebugInfoRequest`, selecting requested symbol detail and native
runtime backtrace support separately. A default `moon run` for the Native target
backend requests source backtraces. After selecting the Native Payload Form,
backend planning retains MoonBit debug information for generated C and omits it
for direct object output, which uses `-O0 -stacktrace` for unoptimized code
and lightweight stack-trace metadata.
The generated-C compiler step separately retains the source locations emitted
by MoonBit. This includes C output selected by
`MOONBIT_NEW_NATIVE=0`, an unsupported direct-object host, a `MOON_CC` compiler
for another target, or package C compiler flags. Explicit `--debug` or `--no-strip` retains full debug information, while
`--strip` and ordinary release builds omit it.

A debug-profile `moon run --strip` still requests native runtime backtrace
support, without requesting program debug information. The CLI captures that distinction
in `DebugInfoRequest`; planning and lowering do not infer it again from the run
mode or profile. Backend Plan owns the MoonBit compiler's debug-information
decision. Generated-C compilation and executable linking share package
settings. C stubs have independent debug and optimization settings. Runtime build metadata owns whether to enable the reporter,
and `GenerateDsym` action membership records any required macOS symbol generation.
Lowering consumes these planned decisions without a separate debug option.
See [native compiler debug information and optimization](native-c-toolchain-resolution.md#debug-information-and-optimization)
for the distinct compiler and linker flags.

When actually building a package, the pipeline depends on the backend:

1. **Build** each individual package, via `moonc build-package` / `BuildCore` node, into CoreIR.
2. **Link** the CoreIR inputs with `moonc link-core` (`LinkCore`).
   This step reads in all CoreIR files produced by the package and all its transitive dependencies,
   and produces a backend-specific output.
   For JS and WasmGC this produces the final output. Linear-memory Wasm
   applies the [Wasm post-link steps](#wasm-post-link-steps).
   When the prebuilt standard library is injected, the stdlib packages reached
   through imports (including the implicit `prelude` and `builtin` imports) are
   linked from their installed
   `<core>/_build/<backend>/release/bundle/<pkg>/<name>.core` files, in the
   same dependency order as local packages. The bundled `core.core` is not
   used for linking.
3. **Compile generated C**, via `CompileGeneratedC`, when `LinkCore` emits C.
   This produces a `GeneratedCObject`, using one compile-only invocation.
   Direct-object and LLVM payloads already are object files and skip this step.
4. **Make native executable**, via the native toolchain / `MakeExecutable` node.
   Native and LLVM backends link the payload object together with C stubs and
   runtime archives to produce the final executable. Non-native backends skip it.
   A foreign-library package builds a static library instead; see
   [foreign libraries on native backends](#foreign-libraries-on-native-backends).

macOS debug builds that emit native object code add one post-link step:

5. **Generate debug symbols**, via `dsymutil` / `GenerateDsym`.
   This action depends on the completed executable and produces its `.dSYM`
   bundle. The linker and `dsymutil` remain separate structured commands, so
   n2 can schedule and track each tool invocation independently.

After a successful build, `moon build` lists each requested `Executable` and
`ForeignLibrary` artifact on stdout, in the order of the selected target
backends. Each row shows the package, the target backend and the absolute
path, last so it is easy to copy:

```text
Artifacts:
  username/demo/cmd/main  wasm-gc  /p/_build/wasm-gc/debug/build/cmd/main/main.wasm
  username/foreign/lib    native   /p/_build/native/release/build/lib/lib.a
```

The list is a Command Result, so `--quiet` does not hide it. It reads the same
whether or not stdout is a terminal; programs use `--output-json`, which
writes each artifact as a JSON line next to the compiler's `diagnostic`
messages:

```json
{"$message_type":"artifact","package":"username/foreign/lib","target_backend":"native","path":"/p/_build/native/release/build/lib/lib.a"}
```

Other requested artifacts, such as a library package's CoreIR, are build
intermediates and are not listed. A dry run lists commands instead, and a
failed build lists nothing.

### Build-package outputs

`BuildCore` provides the target's compiled code (`.core`) and, for an
ordinary source target, its public interface (`.mi`). Test targets and
bodies checked against a virtual contract do not provide a separate `BuildMi`.

For each ordinary direct dependency built in the plan,
[`require_build_outputs_of_dep`](../../../crates/moonbuild-rupes-recta/src/build_plan/builders.rs)
requires **both** files. The compiler imports the `.mi`. Tracking the
`.core` as well lets an implementation change rebuild a dependent even
when the interface is unchanged. `Check` needs only the check interface.
See [artifact dependencies](build-plan-artifact-dependencies.md#planning-ir)
for the provider rules.

### Link-core outputs

The `LinkCore` node produces a single backend-specific compilation output,
containing all compiled MoonBit code for the package to build:

- For JS, Wasm and WasmGC, the linker produces a JavaScript or WebAssembly module.
- The Native backend outputs either generated C or a direct object file,
  according to the selected Native Payload Form.
- The LLVM backend outputs an object file to be linked with the system library.

Release-profile binary WASM and WASM-GC outputs carry a human-readable module
name in the optional WebAssembly `name` custom section. The name identifies the
package being linked as `module/package@version` when its module manifest
declares a version, or as `module/package` otherwise. Release-profile test build
targets use the owning source package's identity rather than a synthetic
test-target suffix. This name is debugging information that tools may strip or
rewrite; it is not trusted provenance. Moon does not request this name for debug
builds or WasmGC WAT output.

### Wasm post-link steps

On the linear-memory Wasm backend, `OptimizeWasm` runs
`moon-wasm-opt -O2 --skip-pass=inlining-optimizing --skip-pass=coalesce-locals -g`
on the release linker's `.{artifact}.unoptimized.wasm` and produces
`{artifact}.wasm`. Skipping Binaryen's inliner lets V8 optimize a frequently
called helper independently while its caller is still running. The cost of
local coalescing grows nonlinearly with the number of locals in a function.
Skipping it shortens builds at the cost of potentially larger modules.
Binaryen's `-g` preserves the module name in stripped
whole-program links and the names of surviving functions when available.
Optimization can discard local variable names even with `--no-strip`.
Setting `MOON_WASM_OPT=0` (captured in `BackendConfig::Wasm`) disables
`OptimizeWasm` so the linker writes `{artifact}.wasm` directly.
An explicit `-wide-arithmetic` in the module or package link flags also
bypasses this action because the shipped Binaryen 125 cannot decode those
instructions.

When preparing compiler options, Moon warns once per process if `--output-wat`
is set. For compatibility, `PrintWat` still disassembles the final binary into
`{artifact}.wat` using `moon tool print-wat`. The binary path, linker choice,
symbol settings, and optimization are identical for binary and text builds.
This applies to both debug and release. The CLI reports the requested WAT path.
The compiler's text-only `source_pos` and `prologue_end` comments are absent
from the binary and therefore from this disassembly.

### Wasm separate compilation

By default the linear-memory Wasm backend links eligible executables from
one relocatable wasm1 object per package. An edit recompiles only the
objects that read the edited `.core` files. This requires `moonc` support for
`-pkg-type library` and `moonc wasm-ld` with the executable's
[memory options](compiler-cmd-ref.md#wasm-memory).
Set `MOON_SEPARATE_COMPILATION=0` to use whole-program `link-core` for all
executables. Moon captures this choice in `BackendConfig::Wasm`.

Every object reads the `.core` files of its package's transitive
dependencies, followed by those of `moonbitlang/core/json`,
`moonbitlang/core/debug` and their dependencies that it does not already read.
`moonc` gives each error constructor an object uses an entry in the error
table, whose methods call into those two packages, and not every standard
library package that uses errors depends on them (`builtin` does not). For a
program package they are already among its dependencies through `prelude`.

`BuildWasmObject(WasmObject)` compiles both kinds of object with
`moonc link-core`; the executable's target never runs `LinkCore`.

- `BuildWasmObject(WasmObject::Main(BuildTarget))` writes the object of the
  executable's main package target, the `WasmMainObject` artifact, to
  `{package_dir}/__moonbit_link_core__/{artifact}.o`. It carries the program's
  exports and the test driver's entry points.
- `BuildWasmObject(WasmObject::Library(PackageId))` writes the library object
  of each locally compiled dependency, the `WasmLibraryObject`
  artifact, to `{package_dir}/{package}.o`, with `link-core -pkg-type
  library`. The object compiles its package's source target alone, so every
  executable using the package shares it; it does not read the package's link
  configuration.
- `LinkWasmObjects(BuildTarget)` links the binary module with
  `moonc wasm-ld`. It links the objects of the packages the main object
  reads, in the same dependency order, then the main package's object. The
  linker initializes packages in this order and drops what the program does
  not use. An object refers only to packages whose `.core` files it reads,
  since `moonc` keeps a definition local to an object when its owning package
  is not loaded; the packages each linked object reads are among those the
  main object reads, so every reference is linked. The objects and the linker
  get the same `-wasi`, allocator and trial-deletion settings, and `-g` keeps
  names. Only the final link receives the executable's memory settings.
  Executables with different memory layouts can share library objects.

For build, run, test and bench, `prepare_config` selects compatible
[prebuilt standard library objects](bundle.md#prebuilt-wasm-library-objects)
from the release bundle for both debug and release builds. Each object
replaces a library compilation and becomes a tracked file input to
`LinkWasmObjects` at the same position in dependency order. The main object still reads its usual Core IR closure.

`BuildPlanConstructor::links_wasm_objects` considers main packages and tests
for separate compilation. It keeps the whole-program `LinkCore` for all other
targets and for the following cases.

- Blackbox tests of a main package would need a library object for that package.
- Nonempty `link.wasm.flags` or module `link-flags` may require whole-program
  code generation.
- A target reaching a virtual package resolves overrides per executable.
  A shared library object cannot represent different resolutions.
- A source, inline-test or whitebox-test target may depend on a library that
  itself depends on the main object's package. This happens with some error
  table packages and when a whitebox test imports a dependent of its own
  package. A library object initializes before the main object and cannot
  reference its definitions.

Both final linkers name release binaries after the linked package and its
declared version, if present. Separate release builds require a
`moonc wasm-ld` that accepts `-wasm-module-name`.

### Example

Suppose A imports B and C, both of which import D. E also imports C.
For a generated-C Native build of A and E, the following edges point from
each action to its dependencies. Runtime and toolchain inputs are omitted.

```mermaid
graph BT
    bp_a[BuildCore A] -->|mi and core| bp_b[BuildCore B]
    bp_a -->|mi and core| bp_c[BuildCore C]
    bp_b -->|mi and core| bp_d[BuildCore D]
    bp_c -->|mi and core| bp_d
    bp_e[BuildCore E] -->|mi and core| bp_c

    lc_a[LinkCore A] -->|core| bp_a & bp_b & bp_c & bp_d
    cc_a[CompileGeneratedC A] -->|C| lc_a
    me_a[MakeExecutable A] -->|object| cc_a

    lc_e[LinkCore E] -->|core| bp_e & bp_c & bp_d
    cc_e[CompileGeneratedC E] -->|C| lc_e
    me_e[MakeExecutable E] -->|object| cc_e
```

The executables share the `BuildCore` actions for C and D. Each executable
has its own link and generated-C compilation steps.

## Extra tasks

### C stubs

MoonBit allows native-backend programs to compile some C files alongside MoonBit code,
called **C stubs**.
These files are per-package, specified in `moon.pkg`.
MoonBit code might reference the functions defined in them in e.g. `extern "C" fn`s.

Compiling C stubs of a package involves 3 steps:

1. `BuildCStub` -- The C files are compiled independently using a C compiler.
   Each action conservatively tracks every package-local `.h`, `.hh`, `.hpp`,
   and `.hxx` file because MoonBuild does not interpret transitive `#include`
   directives. Dot-prefixed directories, ignored generated directories, and
   nested module or package roots are outside the Package File Set, so headers
   under those boundaries are not discovered automatically.
2. `ArchiveOrLinkCStubs` uses the selected archiver to collect the package's
   stub objects into a static library.
3. `MakeExecutable` links the stub archives needed by the executable.

### Native runtime

For ordinary native builds, each C translation unit shipped under the
toolchain's `lib/runtime/` directory is compiled by a `BuildRuntimeObject`
node. `BuildRuntimeLib` archives those objects into one static library, which
is shared by every `MakeExecutable` node in the build plan. Release builds also
enable and archive supported prebuilt SIMDUTF objects.
Static archives are always created from their complete member list. An
update-style archiver runs through `moon tool archive`, which
deletes the previous archive first, so adding, removing, or renaming a runtime
translation unit, or changing the selected SIMDUTF members, cannot leave a
removed member behind. See
[archive commands](native-c-toolchain-resolution.md#archive) for which archivers this
applies to.

### Foreign libraries on native backends

A package declared with `pkgtype(kind: "foreign_library")` (or the legacy
`link: true`) and no `main` is built for a foreign host. On Native and LLVM,
`moon build` requests a `ForeignLibrary` artifact, provided by
`ArchiveForeignLibrary`, and plans no executable link. Wasm and JS still
request the package's `Executable` through the usual backend link pipeline; moving
them to `ForeignLibrary` is a pending change marked in the intent code.

`ArchiveForeignLibrary` creates one static archive whose members are objects,
because static archives do not nest:

1. the MoonBit payload: the `LinkCore` object for direct-object Native and
   LLVM, or for generated-C Native the object a `CompileGeneratedC` action
   compiles from the generated C with the package's `cc-flags`;
2. the C stub objects of every package the payload links, in link order;
3. the native runtime objects and, in release builds, the selected SIMDUTF
   objects;
4. `libmoonbitrun.o` when the selected allocator links it.

The archive shares its stem with the package's executable, such as
`lib.a` or `lib.lib` for package `lib`, so it never collides with the
package's `lib{package}` C stub archive. Like the runtime archive, it is
created from exactly its current members, with update-style archivers run
through `moon tool archive`. Objects from different packages may share a file
name, such as two `stub.o`. Each supported archiver keeps every input of a
newly created archive, so both become members.

The archive cannot carry link flags. `link.native.cc-link-flags`, prebuild
link arguments, system libraries, and, for builds with runtime backtraces,
`libbacktrace.a` remain the foreign host's responsibility.

### Reading and writing MBTI interfaces

A `.mbti` file describes a package's public API in text form.

- `GenerateMbti` runs `mooninfo` on a binary interface (`.mi`). See
  [canonical interface publication](supported-targets.md#command-behavior-matrix)
  for when Moon writes `pkg.generated.mbti`.
- `BuildVirtual` runs `moonc build-interface` on a
  [virtual package's `pkg.mbti`](virtual-pkg.md#contract-selection) to
  produce its contract `.mi`.

### Prebuild tasks

MoonBit allows some files in the source directory to be generated at compile time.
These are called **prebuild tasks**,
and executed in a form similar to Makefiles.
Each task may have a list of input and outputs file, and a command line to execute.
Custom tasks are stored in a package prebuild
subplan rather than the backend dependency graph. They are lowered into the
same n2 graph, where matching physical input and output paths establish their
dependencies. See [Prebuild](prebuild.md) for the detailed lifecycle.

## Building tests

- **Inline tests** live alongside the source code and share its imports.
- **Whitebox tests** in `_wbtest.mbt` files compile with the source and
  can use private symbols. They can add `for "wbtest"` imports.
- **Blackbox tests** include `_test.mbt` files, `.mbt.md` files and doctests
  in source comments. They compile separately, can use the package's public
  symbols without qualification and can add `for "test"` imports.

Moon still plans blackbox targets for executable packages. The
[planner](../../../crates/moonbuild-rupes-recta/src/build_plan/builders.rs)
warns when it finds `_test.mbt` or `.mbt.md` inputs for such a target.
The warning anticipates removal of blackbox tests for executable packages.
Move public behavior and its tests into a library package. See the
[executable package tests](../../../crates/moon/tests/test_cases/main_package/mod.rs).

The different build targets have the following dependency relationship:

```mermaid
graph BT;

source["A (source)"]
inline["A (inline test)"]
wb["A (whitebox test)"]
bb["A (blackbox test)"]

source & inline & wb & bb --> imports
wb --> wbtest-imports
bb ---> test-imports
bb --> source
```

### Generating test driver

`moonc gen-test-info -json -o` extracts metadata from the selected sources
and optional patch. `moon test --outline` can read this JSON directly.
For execution, `moon generate-test-driver` reads it and writes the MoonBit
entrypoint and test dispatch code consumed by `BuildCore`. Selecting
[individual cases](tests.md#individual-test-indices) reuses those artifacts.

## Glossary of major Build Plan actions

[`BuildPlanNode`](../../../crates/moonbuild-rupes-recta/src/model.rs)
identifies backend actions. The table lists their main inputs and outputs.
[Package prebuild](prebuild.md) actions have a separate `PackagePrebuildKey`
with the package and declaration index.

| Build plan node | Command | Main inputs | Outputs |
| --- | --- | --- | --- |
| `Check(BuildTarget)` | `moonc check` | Sources and dependency interfaces | `.mi` |
| `BuildCore(BuildTarget)` | `moonc build-package` | Sources, dependency `.mi` and `.core` files | `.core`, optional `.mi` |
| `BuildVirtual(PackageId)` | `moonc build-interface` | `pkg.mbti` and imported interfaces | Contract `.mi` |
| `EmitProof(BuildTarget)` | `moonc-prove -emit-only` | Sources, proof inputs and interfaces | Proof `.mi` and `.mlw` |
| `LinkCore(BuildTarget)` | `moonc link-core` | Target and transitive `.core` files | Backend-specific payload |
| `BuildWasmObject(WasmObject)` | `moonc link-core` | CoreIR for separate compilation | Main or library wasm1 object |
| `LinkWasmObjects(BuildTarget)` | `moonc wasm-ld` | Main and library objects | Linked Wasm module |
| `OptimizeWasm(BuildTarget)` | `moon-wasm-opt` | Linked linear-memory Wasm module | Optimized binary |
| `PrintWat(BuildTarget)` | `moon tool print-wat` | Final Wasm binary | WAT |
| `CompileGeneratedC(BuildTarget)` | C compiler | Generated C and headers | Payload object |
| `BuildCStub(PackageId, u32)` | C compiler | C source and package headers | Stub object |
| `ArchiveOrLinkCStubs(PackageId)` | Archiver | Stub objects | Stub archive |
| `BuildRuntimeObject(u32)` | C compiler | Runtime source | Runtime object |
| `BuildRuntimeLib` | Archiver | Runtime and applicable SIMDUTF objects | Runtime library |
| `MakeExecutable(BuildTarget)` | Native linker driver | Payload object, stub archives and runtime | Executable |
| `ArchiveForeignLibrary(PackageId)` | Archiver | Payload, stub and runtime objects | Static library |
| `GenerateDsym(BuildTarget)` | `dsymutil` | macOS executable | `.dSYM` bundle |
| `GenerateMbti(BuildTarget)` | `mooninfo` | `.mi` | `.mbti` |
| `GenerateTestInfo(BuildTarget)` | `moonc gen-test-info` | Sources, doctests and optional patch | Test metadata |
| `GenerateTestDriver(BuildTarget)` | `moon generate-test-driver` | Test metadata | Driver source |
| `GenerateNodeTestPackageConfig(PackageId)` | `moon tool generate-node-test-package-config` | Package location | `package.json` |
| `BuildDocs(ModuleId)` | `moondoc` | Module sources, `packages.json` and interfaces | Documentation directory |

## Solving import loops

### ... in whitebox tests

Whitebox tests are the more special kind of test within them.
While source is just source code itself,
and blackbox test is just another package depending on the source files,
whitebox tests can see private definitions within the source files.

This requirement, in reality,
is implemented with whitebox tests compiling _with_ the regular source files,
so it takes no further effort to reveal private defs.
This whitebox-aided test _replaces_ the original package's position within the original graph.

There _might_ be import loops between whitebox tests and its test dependencies,
as we can already seen in `moonbitlang/core`.
(More practically, it's `A(whitebox) -> B -> A(source)`,
so it's technically not a loop.
However, only one version of each package can be linked into the final executable,
so you will encounter a loop when linking.)
Such "loop"s should be accepted.

Practically, you may continue using the regular build graph
with source and test targets separated.
When performing _Link-core_ of whitebox tests (no action is needed in other stages),
replace the source node in the topo-sorted import list with the whitebox one.
No other actions should be needed.

#### Example

The following is an example build graph generated for whitebox test of A,
written as A', with whitebox and regular build separated into different nodes:

```mermaid
graph BT;

A --> E
B --> A
C --> A
C --> D
A' -- regular--> E
A' -- test --> B
A' -- test --> C

A["A (Source)"]
A'["A' (A with whitebox test)"]
```

It should be topo-sorted when performing _Link-core_ as if it was:

```mermaid
graph BT;

A' --> E
B --> A'
C --> A'
C --> D
```

An example resulting sort is: E, A', B, D, C.
