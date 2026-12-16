// moon: The build system and package manager for MoonBit.
// Copyright (C) 2026 International Digital Economy Academy
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND,
// either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//
// For inquiries, you can contact us via e-mail at jichuruanjian@idea.edu.cn.

use moonutil::constants::BUILD_DIR;

use super::*;

#[test]
fn shared_memory_requires_a_maximum_on_the_linked_backend() {
    let dir = Fixture::copied("wasm_module_name/versioned");
    std::fs::write(
        dir.join("app/moon.pkg"),
        r#"pkgtype(kind: "executable")
options(link: {"wasm": {"shared-memory": true}, "wasm-gc": {"shared-memory": true}})
"#,
    )
    .unwrap();

    // Both Wasm linkers silently emit unshared memory without a maximum.
    for (backend, separate) in [("wasm", "1"), ("wasm", "0"), ("wasm-gc", "0")] {
        moon_cmd(&dir)
            .args(["build", "--target", backend, "--dry-run"])
            .env("MOON_SEPARATE_COMPILATION", separate)
            .assert()
            .failure()
            .stderr_eq(format!(
                "...\n    1: Invalid link.{backend} memory in package example/wasm-module-name/app@0.0.0: shared-memory requires a maximum page count in memory-limits.max\n"
            ));
    }
    // An unused link configuration should not prevent other builds.
    moon_cmd(&dir)
        .args(["build", "--target", "js", "--dry-run"])
        .assert()
        .success();
}

#[test]
fn test_wasm_new_allocator() {
    let dir = TestDir::new("backend_config");

    for (args, backend, value) in [
        (vec!["build"], "wasm", None),
        (vec!["build"], "wasm", Some("0")),
        (vec!["build"], "wasm", Some("true")),
        (vec!["build"], "wasm", Some("1")),
        (vec!["build", "--output-wat"], "wasm", Some("1")),
        (vec!["run", "main"], "wasm", Some("1")),
        (vec!["test"], "wasm", Some("1")),
        (vec!["bench"], "wasm", Some("1")),
        (vec!["build"], "wasm-gc", Some("1")),
        (vec!["build"], "js", Some("1")),
    ] {
        let graph_path = dir.join("allocator-graph.jsonl");
        let mut command = moon_cmd(&dir)
            .args(&args)
            .args(["--target", backend, "--dry-run"])
            .env("MOON_TEST_DUMP_BUILD_GRAPH", &graph_path);
        command = match value {
            Some(value) => command.env("MOON_WASM_NEW_ALLOCATOR", value),
            None => command.env_remove("MOON_WASM_NEW_ALLOCATOR"),
        };
        command.assert().success();

        // Inspect every action: the allocator belongs only on link-core, and
        // must reach library and test links as well as executable links.
        let graph = std::fs::read_to_string(&graph_path).unwrap();
        let mut link_count = 0;
        for line in graph.lines() {
            let node: serde_json::Value = serde_json::from_str(line).unwrap();
            let Some(command) = node["command"].as_str() else {
                continue;
            };
            let argv = shlex::split(command).expect("valid command arguments");
            let is_link = argv.get(1).is_some_and(|arg| arg == "link-core");
            link_count += usize::from(is_link);
            let allocator = argv.iter().position(|arg| arg == "-allocator");
            let enabled = is_link && backend == "wasm" && value == Some("1");
            assert_eq!(
                allocator.is_some(),
                enabled,
                "{args:?}, target={backend}, env={value:?}: {command}"
            );
            if let Some(index) = allocator {
                assert_eq!(argv.get(index + 1).map(String::as_str), Some("tlsf-mbt"));
            }
        }
        assert!(link_count > 0, "{args:?} should include linking");
    }
}

#[test]
fn test_wasm_new_allocator_run() {
    let dir = TestDir::new("backend_config");
    moon_cmd(&dir)
        .args(["run", "main", "--target", "wasm"])
        .env("MOON_WASM_NEW_ALLOCATOR", "1")
        .assert()
        .success()
        .stdout_eq("Hello, world!\n");
}

#[test]
fn test_export_memory_name() {
    let dir = TestDir::new("export_memory.in");

    // Check the commands
    // build wasm-gc/wasm should have this flag
    check(
        get_stdout(
            &dir,
            ["build", "--target", "wasm-gc", "--dry-run", "--sort-input"],
        ),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/debug/build/lib/lib.core -pkg username/hello/lib -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/lib:./lib -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg username/hello/main -pkg-type executable -i ./_build/wasm-gc/debug/build/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/main:./main -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/build/lib/lib.core ./_build/wasm-gc/debug/build/main/main.core -main username/hello/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources username/hello/lib:./lib -pkg-sources username/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm-gc -g -O0 -source-map -export-memory-name awesome_memory
        "#]],
    );

    check(
        get_stdout(
            &dir,
            ["build", "--dry-run", "--sort-input", "--target", "wasm"],
        ),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm/debug/build/lib/lib.core -pkg username/hello/lib -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/lib:./lib -target wasm -g -O0 -workspace-path . -all-pkgs ./_build/wasm/debug/build/all_pkgs.json
            moonc build-package ./main/main.mbt -o ./_build/wasm/debug/build/main/main.core -pkg username/hello/main -pkg-type executable -i ./_build/wasm/debug/build/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/main:./main -target wasm -g -O0 -workspace-path . -all-pkgs ./_build/wasm/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/cancellable_queue/cancellable_queue.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/aqueue/aqueue.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/cond_var/cond_var.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/external_loop_integration/external_loop_integration.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/c_buffer/c_buffer.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/env_util/env_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/errno_util/errno_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/os_error/os_error.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/fd_util/fd_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/encoding/utf16/utf16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/internal/os_string/os_string.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/event_loop/event_loop.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/semaphore/semaphore.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/async.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/runtime_internal/runtime_internal.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.core' ./_build/wasm/debug/build/lib/lib.core ./_build/wasm/debug/build/main/main.core -main username/hello/main -o ./_build/wasm/debug/build/main/main.wasm -pkg-sources username/hello/lib:./lib -pkg-sources username/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm -g -O0 -wasi -export-memory-name awesome_memory
        "#]],
    );

    // js is not wasm so should not have export-memory-name flag
    check(
        get_stdout(
            &dir,
            ["build", "--dry-run", "--sort-input", "--target", "js"],
        ),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/js/debug/build/lib/lib.core -pkg username/hello/lib -pkg-type library -i '$MOON_HOME/lib/core/_build/js/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/js/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/lib:./lib -target js -g -O0 -source-map -workspace-path . -all-pkgs ./_build/js/debug/build/all_pkgs.json
            moonc build-package ./main/main.mbt -o ./_build/js/debug/build/main/main.core -pkg username/hello/main -pkg-type executable -i ./_build/js/debug/build/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/js/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/js/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/main:./main -target js -g -O0 -source-map -workspace-path . -all-pkgs ./_build/js/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/js/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/internal/cancellable_queue/cancellable_queue.core' '$MOON_HOME/lib/core/_build/js/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/js/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/js/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/js/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/js/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/js/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/js/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/js/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/js/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/js/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/js/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/js/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/js/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/aqueue/aqueue.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/cond_var/cond_var.core' '$MOON_HOME/lib/core/_build/js/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/internal/event_loop/event_loop.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/semaphore/semaphore.core' '$MOON_HOME/lib/core/_build/js/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/js/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/async.core' '$MOON_HOME/lib/core/_build/js/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/js/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/js/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/js/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/js/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/js/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/js/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/js/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/js/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/js/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/js/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/js/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/js/release/bundle/prelude/prelude.core' ./_build/js/debug/build/lib/lib.core ./_build/js/debug/build/main/main.core -main username/hello/main -o ./_build/js/debug/build/main/main.js -pkg-sources username/hello/lib:./lib -pkg-sources username/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target js -g -O0 -source-map
        "#]],
    );

    // Check the results
    let _ = get_stdout(
        &dir,
        ["build", "--target", "wasm-gc", "--release", "--output-wat"],
    );
    let content = std::fs::read_to_string(
        dir.join(BUILD_DIR)
            .join("wasm-gc")
            .join("release")
            .join("build")
            .join("main")
            .join("main.wat"),
    )
    .unwrap();
    assert!(content.contains("awesome_memory"));

    let _ = get_stdout(
        &dir,
        ["build", "--target", "wasm", "--release", "--output-wat"],
    );
    let content = std::fs::read_to_string(
        dir.join(BUILD_DIR)
            .join("wasm")
            .join("release")
            .join("build")
            .join("main")
            .join("main.wat"),
    )
    .unwrap();
    // The stripped binary identifies the shared exported memory by index.
    assert!(content.contains(r#"(export "memory" (memory 0))"#));
    assert!(content.contains(r#"(export "awesome_memory" (memory 0))"#));
}

#[test]
fn test_wasi_link() {
    let dir = TestDir::new("need_link.in");

    check(
        get_stdout(
            &dir,
            ["build", "--target", "wasm", "--dry-run", "--sort-input"],
        ),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm/debug/build/lib/lib.core -pkg username/hello/lib -pkg-type foreign_library -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/lib:./lib -target wasm -g -O0 -workspace-path . -all-pkgs ./_build/wasm/debug/build/all_pkgs.json
            moonc build-package ./main/main.mbt -o ./_build/wasm/debug/build/main/main.core -pkg username/hello/main -pkg-type executable -i ./_build/wasm/debug/build/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/main:./main -target wasm -g -O0 -workspace-path . -all-pkgs ./_build/wasm/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/cancellable_queue/cancellable_queue.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/aqueue/aqueue.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/cond_var/cond_var.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/external_loop_integration/external_loop_integration.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/c_buffer/c_buffer.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/env_util/env_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/errno_util/errno_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/os_error/os_error.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/fd_util/fd_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/encoding/utf16/utf16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/internal/os_string/os_string.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/event_loop/event_loop.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/semaphore/semaphore.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/async.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/runtime_internal/runtime_internal.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.core' ./_build/wasm/debug/build/lib/lib.core ./_build/wasm/debug/build/main/main.core -main username/hello/main -o ./_build/wasm/debug/build/main/main.wasm -pkg-sources username/hello/lib:./lib -pkg-sources username/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm -g -O0 -wasi
            moonc link-core '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/cancellable_queue/cancellable_queue.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/aqueue/aqueue.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/cond_var/cond_var.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/external_loop_integration/external_loop_integration.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/c_buffer/c_buffer.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/env_util/env_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/errno_util/errno_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/os_error/os_error.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/fd_util/fd_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/encoding/utf16/utf16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/internal/os_string/os_string.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/event_loop/event_loop.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/semaphore/semaphore.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/async.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/runtime_internal/runtime_internal.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.core' ./_build/wasm/debug/build/lib/lib.core -main username/hello/lib -o ./_build/wasm/debug/build/lib/lib.wasm -pkg-sources username/hello/lib:./lib -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm -g -O0
        "#]],
    );

    let dir = TestDir::new("moon_run_with_cli_args.in");
    let output = get_stdout(&dir, ["run", "main", "--target", "wasm", "--dry-run"]);
    assert!(output.contains("-wasi"));

    let output = get_stdout_with_envs(
        &dir,
        ["run", "main", "--target", "wasm", "--dry-run"],
        [("MOON_WASI_LINK", "0")],
    );
    assert!(!output.contains("-wasi"));

    let dir = TestDir::new("no_export_when_test.in");
    let output = get_stdout(&dir, ["test", "--target", "wasm", "--dry-run"]);
    assert_eq!(output.matches("-wasi").count(), 2);
    assert!(output.contains(
        "-exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish'"
    ));

    let dir = TestDir::new("export_memory.in");
    let output = get_stdout(
        &dir,
        ["build", "--target", "wasm", "--dry-run", "--sort-input"],
    );
    assert!(output.contains("-export-memory-name awesome_memory"));
    assert!(output.contains("-wasi"));

    let dir = TestDir::new("need_link.in");
    std::fs::write(
        dir.join("main/moon.pkg"),
        r#"import {
  "username/hello/lib",
}

pkgtype(kind: "executable")

options(
  link: {"wasm": {"flags": ["-export-memory-name=raw_memory", "-import-memory-module", "raw_mod", "-import-memory-name", "raw_mem"]}},
)"#,
    )
    .unwrap();
    let output = get_stdout(
        &dir,
        ["build", "--target", "wasm", "--dry-run", "--sort-input"],
    );
    assert!(output.contains("-export-memory-name=raw_memory"));
    assert!(output.contains("-import-memory-module raw_mod -import-memory-name raw_mem"));
    assert!(output.contains("-wasi"));

    let dir = TestDir::new("need_link.in");
    let output = get_stdout(
        &dir,
        ["build", "--target", "wasm-gc", "--dry-run", "--sort-input"],
    );
    assert!(!output.contains("-wasi"));
}

#[test]
fn test_import_memory_and_heap_start() {
    let dir = TestDir::new("import_memory.in");
    check(
        get_stdout(
            &dir,
            ["build", "--target", "wasm", "--dry-run", "--sort-input"],
        ),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm/debug/build/lib/lib.core -pkg username/hello/lib -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/lib:./lib -target wasm -g -O0 -workspace-path . -all-pkgs ./_build/wasm/debug/build/all_pkgs.json
            moonc build-package ./main/main.mbt -o ./_build/wasm/debug/build/main/main.core -pkg username/hello/main -pkg-type executable -i ./_build/wasm/debug/build/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/main:./main -target wasm -g -O0 -workspace-path . -all-pkgs ./_build/wasm/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/cancellable_queue/cancellable_queue.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/aqueue/aqueue.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/cond_var/cond_var.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/external_loop_integration/external_loop_integration.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/c_buffer/c_buffer.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/env_util/env_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/errno_util/errno_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/os_error/os_error.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/fd_util/fd_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/encoding/utf16/utf16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/internal/os_string/os_string.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/event_loop/event_loop.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/semaphore/semaphore.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/async.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/runtime_internal/runtime_internal.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.core' ./_build/wasm/debug/build/lib/lib.core ./_build/wasm/debug/build/main/main.core -main username/hello/main -o ./_build/wasm/debug/build/main/main.wasm -pkg-sources username/hello/lib:./lib -pkg-sources username/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm -g -O0 -wasi -import-memory-module xxx -import-memory-name yyy -heap-start-address 65536
        "#]],
    );

    let dir = TestDir::new("import_memory.in");
    check(
        get_stdout(
            &dir,
            ["build", "--target", "wasm-gc", "--dry-run", "--sort-input"],
        ),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/debug/build/lib/lib.core -pkg username/hello/lib -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/lib:./lib -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg username/hello/main -pkg-type executable -i ./_build/wasm-gc/debug/build/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/main:./main -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/build/lib/lib.core ./_build/wasm-gc/debug/build/main/main.core -main username/hello/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources username/hello/lib:./lib -pkg-sources username/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm-gc -g -O0 -source-map -import-memory-module xxx -import-memory-name yyy
        "#]],
    );
}

#[test]
fn test_import_shared_memory() {
    let dir = TestDir::new("import_shared_memory.in");
    check(
        get_stdout(
            &dir,
            ["build", "--target", "wasm", "--dry-run", "--sort-input"],
        ),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm/debug/build/lib/lib.core -pkg username/hello/lib -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/lib:./lib -target wasm -g -O0 -workspace-path . -all-pkgs ./_build/wasm/debug/build/all_pkgs.json
            moonc build-package ./main/main.mbt -o ./_build/wasm/debug/build/main/main.core -pkg username/hello/main -pkg-type executable -i ./_build/wasm/debug/build/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/main:./main -target wasm -g -O0 -workspace-path . -all-pkgs ./_build/wasm/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/cancellable_queue/cancellable_queue.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/aqueue/aqueue.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/cond_var/cond_var.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/external_loop_integration/external_loop_integration.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/c_buffer/c_buffer.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/env_util/env_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/errno_util/errno_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/os_error/os_error.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/fd_util/fd_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/encoding/utf16/utf16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/internal/os_string/os_string.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/event_loop/event_loop.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/semaphore/semaphore.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/async.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/runtime_internal/runtime_internal.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.core' ./_build/wasm/debug/build/lib/lib.core ./_build/wasm/debug/build/main/main.core -main username/hello/main -o ./_build/wasm/debug/build/main/main.wasm -pkg-sources username/hello/lib:./lib -pkg-sources username/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm -g -O0 -wasi -import-memory-module xxx -import-memory-name yyy -memory-limits-min 1 -memory-limits-max 65536 -shared-memory -heap-start-address 65536
        "#]],
    );

    let dir = TestDir::new("import_shared_memory.in");
    check(
        get_stdout(
            &dir,
            ["build", "--target", "wasm-gc", "--dry-run", "--sort-input"],
        ),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/debug/build/lib/lib.core -pkg username/hello/lib -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/lib:./lib -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg username/hello/main -pkg-type executable -i ./_build/wasm-gc/debug/build/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/main:./main -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/build/lib/lib.core ./_build/wasm-gc/debug/build/main/main.core -main username/hello/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources username/hello/lib:./lib -pkg-sources username/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm-gc -g -O0 -source-map -import-memory-module xxx -import-memory-name yyy -memory-limits-min 1 -memory-limits-max 65535 -shared-memory
        "#]],
    );
}

#[test]
fn wasm_gc_string_options_apply_to_the_linked_package() {
    let dir = TestDir::new("backend_config");
    // Both packages produce a link. Only the executable opts into builtins.
    std::fs::write(dir.join("lib/moon.pkg"), r#"pkgtype(kind: "foreign_library")
options(link: {"wasm-gc": {"use-js-builtin-string": false, "imported-string-constants": "lib strings"}})
"#).unwrap();
    let path = dir.join("main/moon.pkg");
    let manifest = std::fs::read_to_string(&path).unwrap();
    for configured in [false, true] {
        if configured {
            std::fs::write(&path, format!(r#"{manifest}
options(link: {{"wasm-gc": {{"use-js-builtin-string": true, "imported-string-constants": "app strings"}}}})
"#)).unwrap();
        }
        for backend in ["wasm-gc", "wasm", "js"] {
            let out = get_stdout(&dir, ["build", "--target", backend, "--dry-run"]);
            let mut links = 0;
            for line in out.lines() {
                let argv = shlex::split(line).expect("valid command arguments");
                let main = argv
                    .windows(2)
                    .find(|pair| pair[0] == "-main")
                    .map(|pair| pair[1].as_str());
                links += usize::from(main.is_some());
                let (builtin, module) = match (backend, main) {
                    ("wasm-gc", Some("username/hello/main")) if configured => {
                        (true, Some("app strings"))
                    }
                    ("wasm-gc", Some("username/hello/lib")) => (false, Some("lib strings")),
                    _ => (false, None),
                };
                assert_eq!(
                    argv.iter().any(|arg| arg == "-use-js-builtin-string"),
                    builtin,
                    "{line}"
                );
                assert_eq!(
                    argv.windows(2)
                        .find(|pair| pair[0] == "-imported-string-constants")
                        .map(|pair| pair[1].as_str()),
                    module,
                    "{line}"
                );
            }
            assert_eq!(links, 2, "{out}");
        }
    }
}
