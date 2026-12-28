# Current executable path semantics

A guest sees the absolute path captured when Moonrun loaded the Wasm module.
The path can become stale or point to a different object. Never use it to
establish file identity. [Native executable APIs](research/native-executable-paths.md)
describe the embedding process.

## Module origin

[Engine](../../src/engine.rs) keeps a diagnostic name and an executable origin
on the Loaded Module. Each Run copies that origin into its Runtime.

| Input | Guest-visible path |
| --- | --- |
| `Engine::load_file(path)` | [`Executable::from_file`](../../src/runtime/executable.rs) calls [`std::path::absolute`](https://doc.rust-lang.org/std/path/fn.absolute.html) once. Relative paths use the load-time cwd. Symlinks keep their spelling. |
| [Moon handoff](design/execution-architecture.md#artifact-preparation-and-command-selection) | Use the original executable path in the manifest even though the Engine reads bytes from a private copy. |
| `Engine::compile(name, bytes)` | The name is a diagnostic label. A path query fails with `Inval`. |

A cwd change, rename, unlink or replacement after loading leaves the result
unchanged across Runs. Failure to make a path absolute stays attached to the
module. `current_exe_dir` derives the parent without another lookup. An
unavailable origin or missing parent produces an error, with no cwd fallback.
Applications with a separate resource directory must locate it independently.

## Linear Wasm ABI

V8 and Wasmtime share [registration](../../src/core_api/registry.rs) of
`env/current_exe` and `env/current_exe_dir` in `moonbitlang/core`.
[Both imports](../../src/core_api.rs) use the async C-buffer table.

1. Check the result Handle before decoding. Failure returns `0` and records
   async errno. Successful buffers contain Unix path bytes or little-endian
   Windows UTF-16 units followed by one native NUL.
2. Call `os_string/decode_len` and `os_string/decode` with offset `0` and
   length `-1`. The length counts decoded UTF-16 units. Invalid UTF-8 and
   unpaired surrogates become replacement characters, so the decoded string
   may lose information. Invalid Handles, bounds or buffer contracts trap
   or raise a host-import exception.
3. Release every successful Handle through `c_buffer/free`.

See [origin tests](../../src/runtime/executable.rs), [native encoding](../../src/native_string.rs),
[guest errors](../../tests/numeric_host_imports.rs) and the [MoonBit fixture](../../tests/test_cases/test_current_exe.in/main/main_test.mbt).
