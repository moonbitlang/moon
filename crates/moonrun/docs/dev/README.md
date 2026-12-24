# Moonrun developer guide

Moonrun loads Wasm, runs guest code and provides host services. Start with the
[glossary](../../CONTEXT.md) and the [design map](design/README.md).
For command dispatch, builds and artifact publication, see the
[MoonBuild developer guide](../../../../docs/dev/README.md).

## Find the relevant design

| When changing | Start here |
| --- | --- |
| Host imports, backend boundaries or portability | [Runtime architecture](design/runtime-architecture.md) and [ideal architecture](design/runtime-architecture.md#ideal-architecture) |
| Guest-visible state, permissions or spawn inputs | [Runtime semantics](design/runtime-semantics.md) and [authority closure](design/authority-closure.md) |
| Process supervision, embedding or shutdown | [Execution architecture](design/execution-architecture.md) and [IPC sessions](design/ipc-execution.md) |
| Open work or a decision's history | [Architecture tracker](architecture-tracking.md) and [decision index](design/README.md#decision-index) |

## Implementation references

| Topic | Read |
| --- | --- |
| V8 and Wasmtime | [Import registration and Guest Memory](wasm-adapters.md), [V8 values](wasm-adapters.md#v8-value-imports), [Wasm diagnostics](wasm-adapters.md#wasm-diagnostics) |
| Async operations | [Host Handles](host-handles.md), [Worker cancellation](worker-cancellation.md), [SQLite Jobs](sqlite-jobs.md) |
| Runtime inputs | [Core environment snapshot ABI](core-environment-abi.md), [current executable](current-exe-semantics.md), [executable lookup](design/runtime-semantics.md#choosing-executable-lookup) |
| Platform research | [Native executable paths](research/native-executable-paths.md) |
| Platform services | [Built-in system access](system-access.md), [Windows timezone ABI](windows-timezone-abi.md) |
| Upstream changes | [Porting `moonbitlang/async` changes](async-upstream-porting.md) |

## How to Build and Test

```sh
cargo build -p moonrun
cargo test -p moonrun
cargo test -p moonrun --no-default-features --features wasmtime
```

V8 tests must initialize the default platform before libtest creates its test
threads so they inherit Linux protection-key permissions. Serializing tests
with `--test-threads=1` still creates separate threads.

- Library unit tests have a startup hook in [lib.rs](../../src/lib.rs).
- Integration tests using the default V8 configuration in-process must include
  [test_init.rs](../../tests/common/test_init.rs) in a `#[cfg(feature = "v8")]`
  module. Pre-main hooks may only initialize the engine. Avoid arguments,
  environment access and stdio.
- Tests selecting another `EngineConfig`, such as [initialization](../../tests/initialization.rs)
  and [process_tree](../../tests/process_tree.rs), use separate processes.
  Omit the default hook and initialize before creating execution threads.
  CLI-only tests rely on the binary's initialization.

## Before PR

Follow the [repository checks](../../../../docs/dev/contributing.md#validate-a-change)
and check the optional backend when changing shared behavior.

```sh
cargo clippy -p moonrun --all-targets --no-default-features --features wasmtime -- -D warnings
```
