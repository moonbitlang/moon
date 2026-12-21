# `moon bundle`

`moon bundle` builds the per-package artifacts used to distribute a module. Its
primary use is preparing `moonbitlang/core`, the standard library, for toolchain
packaging.

Bundles always use the release profile with debug symbols stripped. The
command accepts target selection, dependency sync, diagnostics and parallelism
options. It also accepts `--sort-input` for compatibility. Profile selection,
symbol stripping, coverage, WAT output and value tracing flags are unavailable.

The behavior of `moon bundle` is as follows:

1. Select every package with an implementation that supports the requested
   backend, including packages that no other package imports.
2. Build each selected package's `.core` and `.mi` files in
   `_build/<backend>/release/bundle`, preserving the package directory layout.

Virtual packages with default implementations produce their contract `.mi` and
default implementation `.core`. Contracts of pure virtual packages are built
when required by a selected package.

Linking against the installed standard library uses the reachable per-package
`.core` files in dependency order.

## Prebuilt Wasm library objects

A release bundle of `moonbitlang/core` automatically includes library objects
for linear-memory Wasm. Both `moon bundle --target wasm` and `moon bundle --all`
produce them even when the installer sets `MOON_SEPARATE_COMPILATION=0`.
That setting controls how executables are linked. Rebundling must refresh the
objects alongside the Core IR for later builds that use separate compilation.

For each ordinary library package, `moonc build-package` produces the usual
release `.mi` and `.core`. A single `moonc link-core -pkg-type library`
then produces `<package>.o` alongside those files. For example, the builtin
object is `_build/wasm/release/bundle/builtin/builtin.o`. Main, foreign and
virtual packages do not produce bundled objects.

Debug and release consumers share these release objects. Project code still
uses its requested optimization and debug flags. Generation and reuse require
WASI, the default allocator and the default cycle collection setting.
Bundles of other modules are unchanged.

After checking the installed interfaces and Core IR, Moon probes only
`builtin/builtin.o` to select the complete object set. If it is absent, Moon
builds all reachable library objects locally as it does for older toolchains.
Distribute all the library objects together with their matching interfaces,
Core IR and compiler. When builtin is present, a missing object for another
reachable package is a broken installation.
