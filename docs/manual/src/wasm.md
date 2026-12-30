# Wasm build configuration

## Separate compilation

By default, Moon compiles each package to a reusable object and links
eligible `wasm` executables with `moonc wasm-ld`. Set
`MOON_SEPARATE_COMPILATION=0` to use whole-program `moonc link-core` for
all `wasm` executables. This setting has no effect on `wasm-gc`.

## Allocator

Set `MOON_WASM_NEW_ALLOCATOR=1` to enable the MoonBit TLSF allocator:

```sh
MOON_WASM_NEW_ALLOCATOR=1 moon build --target wasm
```

This applies to the `wasm` backend in `moon build`, `moon run`, `moon test`, and
`moon bench`, including `--output-wat`. It passes `-allocator tlsf-mbt` to
`moonc link-core` and, for separate compilation, to `moonc wasm-ld`.

When unset or set to any value other than `1`, the compiler's default allocator
is used. Other target backends are unaffected.

## Release optimization and WAT

`moon build --target wasm --release` optimizes the linked module with
`moon-wasm-opt -O2 --skip-pass=inlining-optimizing --skip-pass=coalesce-locals`.
Skipping Binaryen's inliner lets the runtime decide which hot calls to inline.
Skipping local coalescing speeds up builds for functions with many locals
but can increase module size. The same settings apply when running, testing,
or benchmarking with the release profile.
The optimizer preserves the module name and the names of surviving functions
when the linker emitted them.
Set `MOON_WASM_OPT=0` to disable this optimization step and use the linker
output directly; unset or any other value keeps it enabled for release builds.
Builds that explicitly request `-wide-arithmetic` also use the linker output
because the bundled optimizer cannot read those instructions.

The `--output-wat` flag is deprecated for both `wasm` and `wasm-gc`. Build
without it, then use `wasm-tools print` to disassemble the resulting binary.

```sh
wasm-tools print main.wasm -o main.wat
```

With `--target wasm-gc`, `--output-wat` still requests text directly from the
compiler. Disassembly cannot recover compiler-only comments such as `source_pos`.

With `--target wasm`, `--output-wat` still disassembles the final `.wasm`
into a sibling `.wat` file. Both files come from the same link in debug and
release builds, including under separate compilation.
`moon build` reports the requested `.wat` path. With the same flag,
`moon run`, `moon test`, and `moon bench` execute the binary and also emit WAT.
The WAT uses the names retained in the binary's `name` section. Earlier
versions printed WAT directly from `moonc`, including internal names even
with `--strip`. Anonymous references now use numeric indices. The old
`--no-strip` output also included `source_pos` comments with MoonBit file,
line, and column information. These comments exist only in the compiler's
text output. Release optimization can also remove local variable names.

## Async tests

`moon test --target wasm-gc` counts every selected `async test` as
`unsupported`. Use `--target wasm` to run ordinary async tests. Async tests
marked with `#panic` or whose names start with `panic` are unsupported on every backend.
