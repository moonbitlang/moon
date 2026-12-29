# Compiler Commands Reference

See doc comments in: [`moonbuild_rupes_recta::build_lower::compiler`](../../../crates/moonbuild-rupes-recta/src/build_lower/compiler/mod.rs).

## Package compiler options

For each package with `regex_backend` set, Moon passes `-regex-backend <value>`
to `moonc check`, `moonc build-package`, and `moonc-prove -emit-only`. Omitting
the declaration leaves backend selection to the compiler. The check commands
recorded in `packages.json` carry the same arguments.

Moon passes the linked package's settings to `moonc link-core` or, for
[separate compilation](#wasm-separate-compilation), to the relevant object
and final link commands.
On Wasm GC, an explicit `link.wasm-gc.imported-string-constants` supplies
`-imported-string-constants <module>`. Only `use-js-builtin-string: true`
adds `-use-js-builtin-string`.

## Wasm memory

The final link receives the selected package's `link.wasm` or `link.wasm-gc`
memory settings. Both `moonc link-core` and `moonc wasm-ld` accept
`-export-memory-name`, `-import-memory-module`, `-import-memory-name`,
`-memory-limits-min`, `-memory-limits-max` and `-shared-memory`.
The linear-memory Wasm backend also accepts `-heap-start-address`.
With WASI, a custom export and `memory` refer to the same linear memory.

Planning checks the structured options only for packages and backends being
linked. Limits are in 64 KiB pages and must satisfy
`min <= max <= 65536`. Shared memory requires a maximum, which can also
come from a raw `-memory-limits-max` package or module flag. On `wasm`,
the heap start is a byte address and must leave space below the maximum
for program data. The exact size of that data depends on the linked program.

## Wasm allocator

The command adapter captures `MOON_WASM_NEW_ALLOCATOR=1` in `BackendConfig::Wasm`.
See [Wasm build configuration](../../manual/src/wasm.md) for usage. Lowering
passes `-allocator tlsf-mbt` to every `moonc link-core` action for that backend,
including library, executable, test, and benchmark links, for both Wasm binary
and WAT output, and to `moonc wasm-ld` under
[separate compilation](#wasm-separate-compilation). Other compiler phases and target backends are unaffected.
When the variable is unset or has a value other than `1`, Moon omits the flag.

## Reference cycle collection

`MOON_COLLECT_REF_CYCLE=1` adds `-enable-trial-deletion` to `moonc link-core`
for the linear-memory Wasm backend (`--target wasm`), including WAT output,
and to `moonc wasm-ld` under [separate compilation](#wasm-separate-compilation).
The setting applies to project and standalone executable builds, runs, tests,
and benchmarks. It does not add flags to package compilation or checking.
WasmGC and JavaScript keep their existing garbage collection behavior.
Native C compilation uses the corresponding runtime macro described in
[Native C toolchain resolution](native-c-toolchain-resolution.md).

The variable is disabled when unset or set to any value other than `1`.
The selected flags are part of execution commands, so toggling the setting
invalidates affected incremental builds and cached actions.

## Wasm separate compilation

Unless `MOON_SEPARATE_COMPILATION=0` is set, Moon splits the work for
[eligible executables](build.md#wasm-separate-compilation) across three
kinds of commands.

- `moonc link-core` writes the main package's `.o` with the program's function
  exports or test entry points. It omits `-wasm-module-name` and memory settings.
- `moonc link-core -pkg-type library` writes each library package's `.o`
  without exports, memory settings or module link flags.
- `moonc wasm-ld <objects> -o <executable>` links them, with `-g` when
  `link-core` gets it, and the `-wasi`, `-allocator tlsf-mbt` and
  `-enable-trial-deletion` settings of the objects. It also receives the
  executable's [memory options](#wasm-memory). In release builds it receives
  `-wasm-module-name` with the source package name and optional `@version`,
  including when function names are stripped.

## Compressed generated C

`BackendConfig::Native` enables zstd-compressed generated C by default; setting
`MOON_COMPRESSED_C=0` disables it. When enabled, `moonc link-core` for the
generated-C native backend targets `<artifact>.c.zst` instead of `<artifact>.c`,
and `CompileGeneratedC` decodes it through `moon tool compile-zst-c` (see
[Native C toolchain resolution](native-c-toolchain-resolution.md#what-moon-builds)).
