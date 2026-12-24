# Wasm adapters and shared imports

The [three layers](design/runtime-architecture.md#three-layers-for-host-operations)
define what belongs in an adapter. This page covers import registration,
memory and value conversion, and diagnostics in the current backends.

## Shared Wasm import registration

[`ImportRegistry`](../../src/wasm_imports.rs) defines synchronous imports once
for V8 and Wasmtime. Upstream and trimmed V8 share an adapter. WASIp1, async,
SQLite, core and legacy imports supply typed registrations. Backend setup
provides per-Run state, memory access, native values and callback retention.

Registration follows Wasmtime's [`func_wrap`/`IntoFunc` pattern](https://github.com/bytecodealliance/wasmtime/blob/v48.0.1/crates/wasmtime/src/runtime/func.rs).
The Rust callback defines parameter types and order. It may capture owned
state. An internal tuple connects argument decoding to invocation. Moonrun's
`HostFunction` accepts zero through eleven arguments, including process-spawn
and TLS signatures, and returns one number, one nullable externref or nothing.

| Value | Conversion |
| --- | --- |
| Integer | Preserve signless bits. V8 uses BigInt for i64 so Handles and SQLite integers retain full precision. |
| Float | Preserve the bit representation. |
| Reference | Borrow the current call's V8 Local or Wasmtime trampoline root scope. Keep the result rooted through encoding. |

Reference signatures rebind the call lifetime through internal traits. Named
functions spell it explicitly. Capturing closures use higher-ranked helpers
for inference. Extend the shared signature list for a new legacy shape.

## Async import context

1. Decode parameters before borrowing Guest Memory. The caller provides
   scoped Host Domain state, reference conversion and a termination request.
2. `with_memory` consumes the caller and exposes a `MemoryCaller` without
   engine access. V8 reacquires the backing buffer. Wasmtime borrows memory
   and store together. The view cannot survive guest re-entry.
3. Async implementations receive an `ImportContext` borrowing Async Host,
   Host Filesystem, Guest Memory and termination control. SQLite uses its own
   domain methods or the shared checked memory context. Core executable-path
   imports access Runtime directly through shared registration.
4. Release the borrow before converting results or interrupting execution.
   A termination import records the requested outcome for that later step.

Memory-free operations work during instantiation, including without an
exported memory. Memory access fails at the point of use. With unbound V8
memory, WASI returns `EFAULT`, async records `Fault` and SQLite memory
operations trap with `Fault`. Wasmtime supplies an empty slice for a missing
export.

Async keeps [upstream provenance](async-upstream-porting.md) on its declaration
list. Failures retain the import name and domain error. Calling a definition
inactive on this platform produces a host error.

Generic stat distinguishes `Console` from other character devices. Unix uses
`isatty` for handles. Windows uses `GetConsoleMode` on the existing handle
for both path and handle queries. A metadata-only path query can still report
`CharDevice` when its rights prevent that probe. The scalar `stdio/kind_of_fd`
uses the same handle classification and works before memory is available.

[WASI](../../tests/wasi_imports.rs) and [numeric imports](../../tests/numeric_host_imports.rs)
run identical modules on both engines. They cover import order, values and
Handles, memory growth and faults, termination during instantiation and Worker
completion. Compiled async and SQLite CLI fixtures cover policy, cleanup and
i64/f64 database values.

## V8 value imports

[Legacy imports](../../src/unstable_api.rs) and [core imports](../../src/core_api/registry.rs)
register separately. Both use synchronous Rust callbacks. The V8 adapter maps
Rust errors to exceptions and preserves pending exceptions and termination.
Import setup uses V8 builtins for WebAssembly tags, exceptions and memory
because the pinned Rust bindings lack dedicated constructors. Setup compiles
no JavaScript source.

| Implementation | Lifetime and representation |
| --- | --- |
| [V8 values](../../src/v8/values.rs) | Preserve UTF-16 code units, including unpaired surrogates. Builders own geometrically grown ArrayBuffers and finish into independent values. Readers retain a live source. Branded objects store buffer, source and position in GC-traced fields. Rust borrows temporary typed views. |
| [Wasmtime payloads](../../src/wasm_imports/payload.rs) | Typed Rust payloads represent strings, buffers, arrays and helpers. A guest GC object without a payload is a valid externref and fails host string conversion. |
| [V8 bytes](../../src/v8/ffi_bytes.rs) | Preserve relative and clamped slicing and overlapping copies. Reacquire `ffi-bytes.memory` after growth. Convert arguments before borrowing bytes and avoid further V8 calls during access. |
| [V8 exceptions](../../src/v8/exception.rs) | Retain the constructor and tag through strong handles for the Run. Throwing directly leaves one more guest frame in the default trace limit. |

Opaque clocks use branded V8 objects with weak finalizers. The registrations
own cleanup closures without keeping guest objects alive. Run teardown
releases remaining payloads. [V8 boundary tests](../../tests/v8_native_imports.rs)
cover catchable failures, tag identity and garbage collection with builders
and readers held only in Wasm locals or globals.

## Wasm diagnostics

V8 and Wasmtime send frames through [`wasm_diagnostic::render`](../../src/wasm_diagnostic.rs).
Both use numeric module offsets to look up source files and lines. Each frame
shows the mapped location first and the runtime location in parentheses.
Missing or malformed maps preserve runtime information. `--no-stack-trace`
suppresses all frames.

Function names come from runtime frames. Wasmtime displays a numeric offset.
V8 keeps its original location, including a possible host location. When a
module-qualified MoonBit function demangles successfully, show the demangled
name and leave module identity in the location. Keep unfamiliar names intact.

[Moon E2E stack scenarios](../../../moon-e2e/features/testing/wasm_stack_trace.feature)
exercise V8 names and missing or malformed source maps. [Runtime integration
tests](../../tests/test/stack_traces.rs) also cover Wasmtime. Keep focused
unit tests for the demangler grammar and shared rendering.
