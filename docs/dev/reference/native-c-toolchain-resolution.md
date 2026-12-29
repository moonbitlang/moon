# Native C Toolchain Resolution

This document explains how Moon currently resolves and uses the native C toolchain.

The resolved toolchain has three roles:

- compiler driver (`cc_path`)
- linker driver (also `cc_path`)
- archiver (`ar_path`)

After source selection, package overrides, and platform-specific selection are complete,
Moon resolves the effective toolchain's compiler and archiver through the shared
`moonutil::toolchain` executable resolver. The result contains concrete absolute executable paths.
Every effective native toolchain exposed to build lowering satisfies this invariant, so command
construction consumes the resolved paths without performing PATH lookup.

Native compiler, linker, and archiver command construction belongs to RR's
`build_lower/compiler/native`, with separate `gnu`, `tcc`, `msvc`, and
`archiver` implementation modules. Its command configuration types are private to lowering;
C optimization policy and ordered link arguments are crate-private RR model
types shared with planning. `moonutil::compiler_flags` owns toolchain discovery, ABI/CRT and allocator policy,
and queries for toolchain resources. C compilation uses the selected `Toolchain`
for both runtime and package sources, including compiler-wrapper and MSVC
environment handling.

Command constructors return the existing `BuildCommand`, recording any selected
`libmoonbitrun.o` or `libbacktrace.a` in `extra_inputs` as they add its argument.
Wrapping an archiver preserves those inputs. Common lowering does not inspect
rendered arguments to infer selected libraries; opaque user flags remain opaque.
Optional backtrace-library checks and TCC's macOS SDK query still run on demand
through the toolchain module. They are not eager probes for every Native request.

If either executable cannot be resolved, toolchain resolution fails immediately with an error that
identifies the missing compiler or archiver role. TCC uses the same resolved executable path for
both roles because archiving is performed with `tcc -ar`.

Moon does not resolve a standalone linker executable such as `ld` or `lld-link` in this path.
Linking is performed through the selected compiler driver.

`dsymutil` is a post-link debug-symbol tool, not a fourth C-toolchain role.
When planning an LLVM macOS debug build, an AArch64 Apple direct-object debug
build, or a generated-C macOS build with debug information and an Apple-targeting
compiler, Moon resolves `dsymutil` through the same shared executable resolver and
stores its concrete absolute path as planning metadata for the `GenerateDsym`
action. Other builds do not resolve it.

## Standard C Pipeline

The ordinary C pipeline is:

1. preprocess source files
2. compile or assemble them into object files
3. link object files and libraries into the final executable or shared library

When a user runs `clang foo.c -o foo`, these steps are usually fused by one compiler-driver
invocation. When a user runs `clang -c foo.c -o foo.o`, the pipeline stops after object generation.

Moon models these steps separately:

- it compiles each C source directly to an object file
- it invokes the compiler driver again for final linking
- it sometimes invokes a separate archiver to group multiple object files into a static archive

## What Moon Builds

For native-oriented backends, the final artifact may involve multiple inputs:

- the output of `moonc link-core`
- the runtime implementation built from the C translation units under `lib/runtime/`
- the selected native allocator support object, when required
- package-level C stubs declared in `moon.pkg`

The [native executable pipeline](build.md#build-pipeline) uses these actions.

1. `BuildCore`
2. `LinkCore`
3. `CompileGeneratedC`, when `LinkCore` emits C
4. `MakeExecutable`

For native backends, `LinkCore` emits:

- a zstd-compressed generated C file (`.c.zst`) for the generated-C native
  backend, or a plain `.c` file when `MOON_COMPRESSED_C=0` is set
- an object file for the LLVM backend
- an object file for a direct object native target

Generated C always passes through `CompileGeneratedC`, which provides a
`GeneratedCObject` consumed by executable linking or foreign-library archiving.
The compile command takes one C source and emits one `.o` or `.obj`, allowing
compiler caches to reuse the result independently of final link inputs.

When generated C is compressed (`.c.zst`), `CompileGeneratedC` runs through
`moon tool compile-zst-c`, which decodes the `.c.zst` stream and forwards it to
the selected C compiler:

- For stdin-capable drivers (`cc`, `gcc`, `clang`, `tcc`) without
  `MOON_CC_WRAPPER`, `moon tool compile-zst-c --input <artifact>.c.zst -- <cc> ... -x c -`
  streams decompressed C over stdin without writing an uncompressed `.c` file
  to disk, placing `-x c -` after compiler flags so package `cc-flags` (such as
  `-Werror`) do not trigger unused `-x` warnings.
- For MSVC-style drivers (`cl`, `clang-cl`), whenever `MOON_CC_WRAPPER` is
  configured (since `ccache`/`sccache` cannot cache stdin), or when package
  `cc-flags` contains a literal `--`, lowering passes
  `--temp-file <pkg_dir>/__moonbit_link_core__/<artifact>.c` so
  `moon tool compile-zst-c` decompresses to a deterministic temporary `.c` file
  and removes it after compilation finishes.
- Lowering records the inner compiler (and compiler wrapper, when set) as
  explicit action inputs alongside `moon`, and preserves any MSVC command
  environment.
- Setting `MOON_COMPRESSED_C=0` emits plain `.c` from `moonc link-core` and
  invokes the C compiler directly.

Planning resolves and caches `PackageNativeConfig` once per package within a
build configuration: the selected toolchain, validated allocator, parsed
`cc-flags`, and driver debug and optimization settings. Generated-C compilation
uses this configuration directly; executable-link metadata embeds it alongside
the current target's ordered link arguments and C-stub dependencies.
Foreign-library archiving takes only the toolchain and allocator. Lowering
projects these settings into its existing compiler, linker, and archiver command
configurations. Generated-C and LLVM executable links retain `cc-flags`
forwarding for effects such as sanitizers and LTO. Direct-object links do not
consume those driver settings.

Package C stubs are handled separately:

1. each `stub.c` is compiled to an object file
2. all stub object files in the package are archived together
3. the final executable links against that per-package archive

`link.native.stub-cc-flags` controls stub compilation. The removed
`stub-cc-link-flags` and former internal `stub-lib-deps` fields follow the normal
unknown-key warning policy. Dependency warnings are suppressed by default.
Final executable link flags belong in `link.native.cc-link-flags` on the
executable package; prebuild link inputs also reach the final executable link.

The runtime uses the same explicit multi-step shape for ordinary native builds:

1. each shipped `lib/runtime/*.c` translation unit is compiled independently
2. for release builds, supported prebuilt SIMDUTF objects are enabled and
   archived with the runtime objects into one static library
3. the final executable links against that runtime library

`MOONBIT_ALLOCATOR` may override the native runtime allocator:

- unset on Linux and macOS with a non-MSVC, non-TCC compiler that targets the
  host and was not selected through `MOON_CC`: compile the runtime with
  `-DMOONBIT_ALLOCATOR=MOONBIT_ALLOCATOR_MIMALLOC` and link `libmoonbitrun.o`
- unset on other native toolchains: compile the runtime with
  `-DMOONBIT_ALLOCATOR=MOONBIT_ALLOCATOR_SYSTEM` and do not link `libmoonbitrun.o`
- `mimalloc`: compile the runtime with
  `-DMOONBIT_ALLOCATOR=MOONBIT_ALLOCATOR_MIMALLOC` and link `libmoonbitrun.o`;
  fail during planning when that support object is unavailable for the selected
  platform or toolchain, including Windows, TCC, and compilers for another target
- `system`: compile the runtime with
  `-DMOONBIT_ALLOCATOR=MOONBIT_ALLOCATOR_SYSTEM` and do not link `libmoonbitrun.o`

### Host-only prebuilt objects

The MoonBit lib directory ships `libmoonbitrun.o`, the SIMDUTF objects
(`moonbit_simdutf.o` and `simdutf.o`), and, on some hosts, `libbacktrace.a`.
These objects are built for the machine that runs Moon. `CC::targets_host()`
compares the architecture, operating system, and ABI of the probed target
triple with the host. On Linux the ABI after the OS must be absent or `gnu`, so
targets such as `gnux32`, `musl`, and `android` do not match. Other Unix hosts
require no ABI component. Windows does not compare the ABI, because the shipped
objects are not used there. Windows direct object selection checks the MSVC ABI separately.
When they differ, Moon does not link `libmoonbitrun.o` or `libbacktrace.a`,
and it does not define `MOONBIT_USE_SIMDUTF` or archive the SIMDUTF objects. The runtime then uses its scalar UTF code path. Runtime
backtraces depend on `libbacktrace.a`, so Moon also does not define
`MOONBIT_ALLOW_STACKTRACE` for such a compiler. A compiler whose target triple
cannot be probed is treated as targeting the host.

The supported cross-compilation route is the global `MOON_CC` override, which
selects the compiler for the shared runtime, every package's C stubs, and the
final link. A package-level `cc` does not retarget the shared runtime or the C
stubs of its dependencies, so a compiler selected that way must stay
compatible with those inputs. The per-toolchain checks above do not make
package-level cross-compilation supported. A target selected only through
`cc-flags` is not visible to the probe.

Moon passes the `MOONBIT_ALLOCATOR` macro when compiling the shipped runtime
sources and the C file emitted by `moonc link-core`, so that a program inlines
the same allocator as the runtime it links against. It is not passed when
compiling package C stubs.

`MOON_COLLECT_REF_CYCLE=1` enables trial-deletion reference cycle collection.
It is disabled when unset or set to any other value. For the Native backend,
Moon defines `MOONBIT_TRIAL_DELETION=1` when compiling the shipped runtime,
generated C, and package C stubs, using `-D` or `/D` for the selected toolchain.
This setting works with both native allocators and both generated C and direct
object output. It does not change Native payload selection. Direct object
output uses the compiler's cycle-capable allocation bookkeeping and the shared
native runtime; it does not need an additional `moonc` flag. LLVM runtime builds
do not enable it.

This is why Moon needs both a compiler driver and an archiver.

## Debug information and optimization

Generated C relies on wrapping signed integer addition, subtraction, and
multiplication. Moon passes `-fwrapv` to GCC, Clang, and the system `cc`, and
`/clang:-fwrapv` to clang-cl, including when package C flags are present.
clang-cl is resolved as a distinct compiler kind while sharing the MSVC CLI,
ABI, and CRT policy. User C flags remain opaque and follow these defaults;
an explicit conflicting flag can override them.

MSVC `cl` still has a known release-mode limitation: it can simplify
`(x * 2) / 2` into `x` even when multiplication overflows. Its undocumented
`/d2UndefIntOverflow-` switch is not a general wrapping contract, so Moon does
not pass it. The ignored MSVC release regression records this limitation;
fixing it requires the C emitted by `moonc` to express wrapping arithmetic
explicitly instead of relying on signed overflow.
See [Microsoft's optimizer description](https://devblogs.microsoft.com/cppblog/new-code-optimizer/)
and [the limitations discussed with its author](https://bugzilla.mozilla.org/show_bug.cgi?id=1377550#c7).

Moon's CLI profile and debug-information policy are described in
[Default CLI profiles](build.md#default-cli-profiles). Compiler options with the
same spelling are not interchangeable across the build stages:

- `moonc build-package` and `moonc link-core` receive `-g` for MoonBit debug
  information and `-O0` for the debug optimization profile. For generated C,
  `link-core -g` preserves accurate MoonBit locations in C `#line` directives.
  Direct-object source-backtrace requests add `-stacktrace` separately from
  `-O0`; full-debug requests continue to use `-g`.
- Compiling that C requires native debug information as well, so the C compiler
  can retain those locations in the executable. GCC-like compilers use `-g`;
  MSVC uses `/Z7`.
- Direct-object executable linking does not compile the MoonBit program as C
  and does not receive C debug or optimization settings. Required macOS dSYM
  generation is a separate planned action.

The native compiler actions have distinct settings:

| Action | Debug information | Default optimization for GCC-like compilers |
| --- | --- | --- |
| Generated-C program | Enabled for source-backtrace or full-debug requests | Debug profile: `-Og`; release profile: `-O2` |
| C stub | Enabled only for full-debug requests, independently of Native payload form | Full debug: `-Og`; otherwise debug profile: `-O0`, release profile: `-O2` |
| Runtime C | Always enabled | `-O2` |

The C-stub rule preserves the existing behavior, including `-Og` for stubs under
`--release --no-strip`. MSVC uses `/Od` for the two debug optimization settings
and `/O2` for speed optimization. User-provided C compiler flags suppress Moon's
default C optimization flags, but do not suppress its requested debug flags.

`MOONBIT_ALLOW_STACKTRACE` controls the runtime reporter separately from debug
information in compiled code. `--strip` suppresses requested program debug
information; this path does not run a stripping tool or erase the runtime's
own debug information.

## Floating-point semantics

GCC-compatible drivers receive `-ffp-contract=off` to preserve separate
floating-point rounding by default. This applies to generated C, runtime C,
and C stubs, independently of optimization level and unrelated user flags.
MSVC-compatible drivers and TCC retain their compiler defaults.

This C compiler flag does not configure MoonBit direct-object or LLVM code
generation.

## Resolution Layers

Tool resolution starts from `crates/moonutil/src/compiler_flags.rs`.

For the regular native pipeline, compiler selection uses this precedence:

1. `MOON_CC` / `MOON_AR`
2. package-level override (`link.native.cc` or `link.native.stub_cc`)
3. Windows only: MSVC discovery through `find-msvc-tools`
4. PATH probing: `cc`, then `gcc`, then `clang`

`effective_native_toolchain()` receives the environment and package requests explicitly.
It selects the winning override before parsing the package compiler; a package
compiler overridden by `MOON_CC` is not probed. When neither request applies,
it performs automatic discovery. Invalid or unavailable selected compilers produce
errors. `detected_default_native_toolchain()` tries Windows MSVC discovery before
the cached PATH fallback, `try_cc_on_path()`, whose candidates are defined in
`detect_cc_on_path()`.

For Native and LLVM requests, build planning first resolves toolchains into
bindings for the shared runtime, each requested program package's `cc`, and each
package's `stub-cc` whose C stubs will be linked. Repeated compiler requests share
resolution within this step, but the returned bindings retain each consumer's
role. Payload selection reads these bindings, and action construction looks them
up by role without reading compiler requests or resolving executables again.
Unused packages and commands without native toolchain actions do not trigger
compiler resolution.

The program binding supplies both generated-C compilation and final linking (or
foreign-library archiving). Runtime and C-stub compilation and archiving consume
their own bindings, which can select different toolchains.

Automatic Native payload selection then checks those selected toolchains. A
compiler targeting another platform requires generated C. The Windows direct
object target requires every selected toolchain to use the MSVC ABI, including
plain Clang when its reported target is x64 Windows MSVC. Debug/profile and package C-flag
constraints still apply. An explicit compiler request is honored or produces an
error; payload selection never substitutes another compiler to keep direct objects.

## Global Environment Override

- If `MOON_CC` is set, Moon uses it as the compiler for the regular native pipeline.
- If `MOON_AR` is set together with `MOON_CC`, Moon passes it into compiler resolution for the
  regular native pipeline.
- For `cc`, `gcc`, and `clang`, that means the resolved archiver path comes from `MOON_AR`.
- For `cl`, Moon still resolves `lib.exe` next to the compiler, so `MOON_AR` is ignored.
- For `tcc`, Moon still uses `tcc -ar`, so `MOON_AR` is ignored.
- `MOON_CC` takes precedence over package-level compiler overrides.

This override is global to the current Moon invocation.

## C compiler wrapper

`MOON_CC_WRAPPER` optionally names one compiler-wrapper executable, such as
`ccache` or `sccache`. An empty value disables it. The complete value is treated
as an executable name or path, without shell parsing or embedded arguments.
The wrapper is resolved once, lazily when a native toolchain is needed, and
stored separately from `cc_path` in each effective `Toolchain`.

C compilation lowering emits `<wrapper> <compiler> <arguments>` for generated
C, C stubs, and runtime translation units. Both executable files are explicit
Execution Action inputs, and the toolchain's command environment is preserved.
Compiler probes, executable linking, and archiving use their underlying tools
directly. `MOON_CC_WRAPPER` does not count as a compiler override and therefore
does not change ABI, allocator, or backend-selection policy. Commands without
native toolchain actions do not resolve or invoke it.

## Package-Level Override

`moon.pkg` may specify native compiler overrides:

- `link.native.cc`
- `link.native.stub_cc`

Build-plan construction passes these requests to the toolchain resolver after
expanding package variables. Only the selected request is parsed and probed.

They are useful as escape hatches, but they are toolchain-specific, not portable configuration.
For example, `cc = "cl"` is MSVC-specific, while `cc = "gcc"` or GNU-style flags are specific to
other toolchain families.

## Default Auto-Detection

When `MOON_CC` is unset and no package-specific override is being applied to that step, Moon probes
for a default native toolchain.

On Windows, Moon first tries to discover an MSVC toolchain environment for the current 64-bit host
architecture using `find-msvc-tools`. The discovery target follows the Moon binary:
`x86_64-pc-windows-msvc` for x64 Moon (including under ARM64 emulation),
or `aarch64-pc-windows-msvc` for ARM64 Moon.
Moon does not model cross compilation in this path. This discovery is needed so generated-C builds
can use `cl.exe` outside a Developer Command Prompt. If MSVC discovery fails, or on non-Windows
hosts, Moon falls back to PATH probing in this order:

1. `cc`
2. `gcc`
3. `clang`

Moon does not fall back to a bundled compiler. If no system toolchain is
available, planning fails with the tool-resolution error.

## Compiler Kind Detection

Compiler kind matching is based on the executable filename and is case-insensitive.

Current recognized suffix families are:

- `...cl`
- `...gcc`
- `...clang`
- `...tcc`
- `...cc`

This is suffix-based, so prefixed tool names such as `x86_64-w64-mingw32-clang.exe` are still
recognized as Clang.

Filename text is preserved when Moon later needs a case-preserving fallback path.

## Archiver Resolution

Selected `lib` and `llvm-lib` executables use MSVC-style librarian options
even when the compiler's target probe is unavailable. In particular, a plain
Clang override with an explicit `MOON_AR` keeps the librarian's command syntax
without requiring a successfully probed MSVC target triple.

### MSVC (`cl` and `clang-cl`)

- Archiver is `lib.exe`. A path-like `clang-cl` installation falls back to its sibling
  `llvm-lib.exe` when `lib.exe` is absent.
- A bare `cl` or `cl.exe` request discovers that compiler and its SDK environment
  and librarian. Other bare MSVC-style requests, including `clang-cl`, first
  resolve the requested executable through `PATH`, then discover SDK support.
  A missing requested compiler is an error. Both executable paths are resolved
  before command generation.
- A path-like MSVC override uses its sibling librarian (`lib.exe`, or `llvm-lib.exe` for
  `clang-cl` when `lib.exe` is absent) and does not inherit the environment from a separately
  discovered toolchain. The configured environment must already support that toolchain.

### TCC

- Uses `tcc -ar` mode.
- There is no separate archiver binary in this path.

### GCC and System CC

- Uses suffix-based fallback (`...gcc...` or `...cc...` -> `...ar...`).
- The fallback preserves the original filename casing.

### Clang

Clang archiver resolution has an extra discovery step:

1. `clang -print-prog-name=ar`
2. if that does not resolve to an existing tool, `clang -print-prog-name=llvm-ar`
3. if that also fails, fallback to suffix conversion (`...clang...` -> `...ar...`)

The fallback still preserves the original filename casing.

Moon validates compiler-reported tools before using them:

- absolute or path-like outputs must resolve to an existing file
- bare names must be resolvable through `PATH`
- on Windows, a reported path without `.exe` is also accepted if the corresponding `.exe` exists

This avoids trusting nonexistent `ar` reports on installations where only `llvm-ar` is available.

For a plain Clang driver that targets the MSVC ABI, Moon prefers the compiler-reported
`llvm-lib` when it is available. This keeps Clang's GCC-style compiler-driver syntax separate from
the MSVC-style librarian syntax.

### Apple targets

On macOS, a compiler that reports an Apple Darwin target uses the active Apple `libtool` reported
by `xcrun --find libtool`. Both Xcode and the Command Line Tools provide this tool. An explicit
`MOON_AR` remains an override for `cc`, `gcc`, and plain `clang`.

## Toolchain Families and Compatibility

The main compatibility boundary is not simply "same operating system" or "same machine".
The relevant boundary is the target toolchain family and ABI.

In practice, the important dimensions are:

- target architecture
- object format
- ABI and runtime ecosystem
- command-line style of the selected tool driver
- required command environment
- CRT policy on MSVC

Examples:

- `cl` and `clang-cl` belong to the MSVC-style world
- `x86_64-w64-mingw32-gcc` belongs to the MinGW or GNU-style world
- `clang` can belong to either world depending on its target

This matters because two tools may both run on Windows while still expect different flags,
different runtime libraries, or different default link behavior.

Moon keeps MSVC discovery environment values such as `PATH`, `INCLUDE`, `LIB`, and `LIBPATH` as
command environment. These values are not equivalent to simply appending more `/I` or `/LIBPATH`
flags: the driver and SDK tools use the full environment contract.

Moon currently uses focused predicates for the compatibility checks it needs, rather than a general
"native build contract" that validates every C compiler involved in a build. This keeps fake
toolchains, dry runs, and package-level escape hatches working unless a concrete build step requires
a stricter tool.

The generated-C native backend does not require MSVC. If a user explicitly sets `MOON_CC` or
`link.native.cc`, Moon keeps using that compiler for the generated-C path. Package-level
`link.native.stub_cc` is resolved independently for that package's C stubs. Moon does not preflight
whether an independently configured stub compiler is link-compatible with the executable compiler;
incompatible objects or archives fail naturally when the final linker consumes them.

Native payload selection is internal to RR build planning. `BackendConfig::Native`
contains the allocator choice, cycle-collection setting, and a direct-object
candidate captured by the CLI from the host and `MOONBIT_NEW_NATIVE`.
Direct object output is enabled by default on macOS (AArch64), Linux (AArch64
or x86_64), and Windows (x86_64) unless `MOONBIT_NEW_NATIVE=0` is set.
Other values, including `1`, preserve that default. Unsupported hosts and
release builds use generated C.

After the user intent is expanded to requested artifacts, build planning resolves
the required runtime, program, and C-stub toolchain bindings. Payload selection
then uses those bindings together with the requested artifacts, build profile,
and direct-object candidate. This selection does not read the process environment
or probe compilers; it consumes the earlier resolution result. The planner stores
the final mode once in its Backend Plan, and action construction and lowering
consume that mode.

For Native check and build actions (including the build for `moon run`), Moon
uses the OS reported by an explicit `MOON_CC` as the build's target OS. With
no override or an unrecognized OS, the target defaults to the host. Generated
objects and static archives use the target's extensions (`.obj` and `.lib` for
Windows, `.o` and `.a` for Linux and macOS).
Source-only actions need the driver target, and native tool actions reuse that
probe and resolve the archiver. A recognized target across the Windows boundary
selects `-cfg platform=windows` when targeting Windows or `-cfg platform=`
when targeting Linux or macOS from Windows. Both the application and core use
this override, so Moon builds core from source even if the host bundle is
complete. Project artifacts for this override are placed under `native-windows`
when targeting Windows and `native-unix` when targeting non-Windows. An unknown
target or one with the same Windows predicate keeps moonc's default and the
`native` directory. Switching architecture or ABI within the same directory
with the same compiler wrapper can still require `moon clean`.
Test and bench use the default for compilation and discovery.
When a native test needs a toolchain, Moon rejects a known `MOON_CC` target OS
that differs from the host OS before resolving the archiver. This includes
`moon test --build-only`, which also generates a test driver. `moon test --outline`
lists tests for the host and needs no C compiler.

Package-level `link.native.cc-flags` apply when compiling the C file emitted by `moonc link-core`.
They also remain on the compiler-driver link invocation for compatibility with
flags that affect both stages, such as sanitizers and LTO. `cc-link-flags` apply
only to linking. The package's native settings are resolved once during planning
and shared by its compilation and linking actions.
If any selected executable package sets these flags, Moon uses the generated-C native backend
instead of direct object output so the configured flags are not skipped.
This native payload form is currently selected once per Build Plan, so one such package makes every
selected executable in that plan use generated C. Runtime and C-stub products can be shared
within that payload mode; their compiler bindings remain independent.
Selecting the payload form per executable requires those shared products to be keyed by their
effective native toolchain and realization; changing only `LinkCore` and `MakeExecutable` would
allow incompatible shared artifacts in mixed-mode builds.

The MSVC CRT policy is a separate axis from the ABI family. Moon selects the static CRT
with `/MT` for cl-compatible drivers and `-fms-runtime-lib=static` for plain Clang
targeting MSVC. Both select `libcmt.lib`. `/MD` is not currently modeled as a selectable policy. `/LD` is not a CRT policy; it
is emitted when the requested output type is a shared library.

## Flags Depend on Both Tool and Target

Tool discovery and flag semantics are related but different concerns.

Examples:

- `cl` uses MSVC-style flags such as `/Fo`, `/Fe`, `/LD`, and `/link`
- GCC-like drivers use flags such as `-o`, `-c`, `-shared`, `-L`, and `-Wl,...`
- `clang` is usually invoked with GCC-like syntax, but a Clang target ending in `msvc` should not
  automatically receive GNU assumptions such as `-lm`
- TCC on macOS may need an explicit active SDK library path because its built-in SDK search paths
  can point at the standalone Command Line Tools SDK instead of the selected Xcode SDK.

This is why Moon records both:

- the resolved compiler family
- the probed target triple

`uses_msvc_cli()` identifies the cl-compatible command-line interface used by
`cl` and `clang-cl`. `uses_msvc_abi()` also covers plain Clang targeting MSVC,
which still accepts GCC-style command-line arguments.

The `-lm` behavior belongs to this semantic layer, not just to executable lookup.

Build planning keeps native link inputs as an ordered list of `NativeLinkArg`
values: library names, search paths, and opaque user arguments. Manifest and
prebuild flags are tokenized once; arguments are not regrouped or deduplicated
across package boundaries. The native command builders render this list using
the already selected compiler driver, without reselecting the toolchain.

Module-level prebuild `link_libs` and `link_search_paths` are rendered in that
driver's syntax. `cl` and `clang-cl` receive `<name>.lib` and `/LIBPATH:<path>`;
GCC-like drivers receive `-l<name>` and `-L<path>`. Plain `clang` keeps GCC-style
arguments even when its target triple contains `msvc`: the driver translates
library names and search paths for the Windows linker. Opaque `link_flags` remain
the script's responsibility and must match the selected driver.

## Compile, Link, and Archive Usage

### Compile

`make_cc_command*` uses `cc_path` for compile steps (`-c` or `/c`) and backend-specific flags.
MSVC-style compile commands pass `/std:c11` and `/bigobj`. The latter raises the
object-file section limit for large generated C files. Both flags apply to
generated C, C stubs, and runtime C, including when user compiler flags are set.
For TCC on macOS, Moon also passes the active SDK `usr/lib` path reported by
`xcrun --sdk macosx --show-sdk-path` when it resolves to an existing directory.
If `xcrun` is missing or returns an unusable path, Moon omits the extra `-L` flag instead of
failing command construction.

### Link

`make_linker_command*` also uses `cc_path` to drive linking:

- MSVC style: `cl ... /link ...`
- GCC or Clang style: `<cc> ... -o ...`

MSVC executable and shared-library commands place linker options, including
prebuild library search paths, after `/link`. Object inputs and any retained
compiler-driver flags stay before that separator. The `/MT` CRT policy applies
when compiling the objects. Generated-C and direct-object linking both follow
this ordering; prebuild scripts do not need to insert `/link`.

`-lm` is added only when the selected compiler is full-featured gcc-like and the probed target
triple does not contain `msvc`.

### Archive

`make_archiver_command*` uses resolved `ar_path`:

- `lib.exe` or `llvm-lib` for MSVC-style librarians
- `libtool -static` for Apple Darwin targets on macOS
- `ar` or `llvm-ar` for remaining gcc-like toolchains
- `tcc -ar` for TCC

Apple `libtool` receives `-no_warning_for_no_symbols` so object files without
symbols, such as conditionally empty C stubs, do not produce warnings.

`libtool`, `lib.exe`, and `llvm-lib` create an archive from the complete member list passed by
Moon. GNU- and LLVM-style `ar rcs`, and TCC's equivalent archive mode, update an existing archive
and can retain members that are no longer present in the input list. Moon classifies this behavior
from the resolved `ARKind`, not from the host OS.

Archive output paths are stable for every archiver. Build lowering invokes Apple libtool and
MSVC-style librarians directly because they recreate the archive from the complete input list.
For update-style archivers, lowering runs the resolved archiver through
`moon tool archive --output <archive> -- <archiver argv>`, which deletes the previous archive
before the archiver runs. The archive is then always created from exactly the current members.
Because Moon is that action's executable, lowering records the archiver as an explicit input.

### Long archive and final link commands

When the rendered command reaches 16 KiB, Moon passes native archiver or
compiler-driver arguments in an output-specific `@file`. This also shortens
the outer `moon tool archive` invocation. The logical command shown by
`--dry-run` retains the original argument order and all inputs.

Moon writes all arguments after the archiver or compiler driver in their
original order, separated by spaces. Plain `clang` uses GNU quoting even when
targeting the MSVC ABI. The `cl` and `clang-cl` drivers use Windows quoting
and a UTF-8 BOM. A user-supplied `@file` is written like any other argument.
Once Moon switches to a response file, using that reference requires the tool
to support nested response files.

### Generate macOS debug symbols

For LLVM macOS debug builds, AArch64 Apple direct-object debug builds, and
generated-C macOS builds with debug information and an Apple-targeting compiler, Moon
models debug-symbol generation as a separate `GenerateDsym` action:

1. `MakeExecutable` invokes the resolved compiler driver and produces the executable.
2. `GenerateDsym` depends on that executable, invokes the resolved `dsymutil`,
   and produces `<executable>.dSYM`.

The commands are not joined with `&&`. This keeps the linker invocation as
structured argv, makes the executable-to-dSYM dependency explicit, and records
the `dsymutil` executable as an n2 file input.

Generated-C builds need this explicit action after separating compilation from
linking: Clang no longer runs `dsymutil` implicitly when it links only objects.

## Maintenance Notes

When changing this area, it helps to keep two classes of bugs separate:

- "we picked the wrong tool"
- "we picked the right tool but emitted the wrong flags"

Those are different layers and should ideally be reviewed independently.
