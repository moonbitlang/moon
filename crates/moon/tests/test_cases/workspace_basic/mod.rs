use super::*;
use moonutil::constants::{MBTI_GENERATED, MOON_NO_WORKSPACE, MOON_WORK_ENV};
use std::path::Path;

fn assert_requires_target_module(stderr: &str, command: &str) {
    assert!(
        stderr.contains(&format!(
            "`moon {command}` cannot infer a target module in workspace `$ROOT`"
        )),
        "expected missing target module error, got:\n{stderr}"
    );
    assert!(
        stderr.contains(&format!("use `moon -C <member> {command} ...`")),
        "expected -C guidance, got:\n{stderr}"
    );
}

fn assert_registry_resolution_failure(stderr: &str) {
    assert!(
        stderr
            .contains("Failed to resolve registry dependency `alice/liba` for module `alice/app`"),
        "expected registry dependency resolution failure, got:\n{stderr}"
    );
}

fn assert_workspace_disabled_without_module(stderr: &str) {
    assert!(
        stderr.contains("workspace mode is disabled by MOON_WORK=off"),
        "expected workspace-disabled error, got:\n{stderr}"
    );
}

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

#[test]
fn removed_packaging_config_reports_workspace_member_manifest() {
    let dir = TestDir::new("workspace_basic.in");
    write_file(
        &dir.join("app/moon.mod"),
        r#"name = "alice/app"

version = "0.1.0"

source = "src"

import {
  "alice/liba@0.1.0",
}

options(
  include: ["src/**"],
)"#,
    );

    let stderr = get_err_stderr(&dir, ["check", "--quiet"]);
    assert!(stderr.contains("$ROOT/app/moon.mod"), "{stderr}");
    assert!(
        stderr.contains("`include` is no longer supported"),
        "{stderr}"
    );
}

fn same_root_workspace_dir() -> TestDir {
    let dir = TestDir::new_empty();

    write_file(
        &dir.join("moon.work"),
        r#"members = [
  ".",
  "./dep",
]
"#,
    );
    write_file(
        &dir.join("moon.mod"),
        r#"name = "alice/app"

version = "0.1.0"

source = "src"

import {
  "alice/liba@0.1.0",
}"#,
    );
    write_file(
        &dir.join("src/main/moon.pkg"),
        r#"import {
  "alice/liba/lib",
}

pkgtype(kind: "executable")"#,
    );
    write_file(
        &dir.join("src/main/main.mbt"),
        r#"fn main {
  println(@lib.hello())
}
"#,
    );
    write_file(
        &dir.join("dep/moon.mod"),
        r#"name = "alice/liba"

version = "0.1.1"

source = "src""#,
    );
    write_file(&dir.join("dep/src/lib/moon.pkg"), "");
    write_file(
        &dir.join("dep/src/lib/lib.mbt"),
        r#"pub fn hello() -> String {
  "workspace"
}
"#,
    );

    dir
}

fn nested_workspace_under_unrelated_module_dir() -> TestDir {
    let dir = TestDir::new_empty();

    write_file(
        &dir.join("outer/moon.mod"),
        r#"name = "alice/outer"

version = "0.1.0"

source = "src""#,
    );
    write_file(&dir.join("outer/src/outer/moon.pkg"), "");
    write_file(
        &dir.join("outer/src/outer/outer.mbt"),
        r#"pub fn outer() -> Int {
  0
}
"#,
    );

    write_file(
        &dir.join("outer/ws/moon.work"),
        r#"members = [
  "./app",
]
"#,
    );
    write_file(
        &dir.join("outer/ws/app/moon.mod"),
        r#"name = "alice/app"

version = "0.1.0"

source = "src""#,
    );
    write_file(
        &dir.join("outer/ws/app/src/main/moon.pkg"),
        r#"
pkgtype(kind: "executable")
"#,
    );
    write_file(
        &dir.join("outer/ws/app/src/main/main.mbt"),
        r#"fn main {
  println("app")
}
"#,
    );

    dir
}

fn add_unlisted_nested_workspace_module(dir: &TestDir) {
    write_file(
        &dir.join("outer/ws/tools/moon.mod"),
        r#"name = "alice/tools"

version = "0.1.0"

source = "src""#,
    );
    write_file(&dir.join("outer/ws/tools/src/tool/moon.pkg"), "");
    write_file(
        &dir.join("outer/ws/tools/src/tool/tool.mbt"),
        r#"pub fn tool() -> Int {
  0
}
"#,
    );
}

fn empty_workspace_dir() -> TestDir {
    let dir = TestDir::new_empty();
    write_file(&dir.join("moon.work"), "members = []\n");
    dir
}

#[test]
fn test_workspace_commands() {
    let dir = TestDir::new("workspace_basic.in");

    check(
        get_stdout(
            &dir,
            ["build", "--target", "wasm-gc", "--dry-run", "--sort-input"],
        ),
        expect![[r#"
            moonc build-package ./liba/src/lib/lib.mbt -w -1-2-3-29 -o ./_build/wasm-gc/debug/build/alice/liba/lib/lib.core -pkg alice/liba/lib -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources alice/liba/lib:./liba/src/lib -target wasm-gc -g -O0 -source-map -workspace-path ./liba -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc build-package ./app/src/main/main.mbt -w -1-2-3-29 -o ./_build/wasm-gc/debug/build/alice/app/main/main.core -pkg alice/app/main -pkg-type executable -i ./_build/wasm-gc/debug/build/alice/liba/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources alice/app/main:./app/src/main -target wasm-gc -g -O0 -source-map -workspace-path ./app -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/build/alice/liba/lib/lib.core ./_build/wasm-gc/debug/build/alice/app/main/main.core -main alice/app/main -o ./_build/wasm-gc/debug/build/alice/app/main/main.wasm -pkg-sources alice/liba/lib:./liba/src/lib -pkg-sources alice/app/main:./app/src/main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm-gc -g -O0 -source-map
        "#]],
    );

    check(
        get_stdout(
            &dir,
            ["test", "--target", "wasm-gc", "--dry-run", "--sort-input"],
        ),
        expect![[r#"
            moonc build-package ./liba/src/lib/lib.mbt -w -1-2-3-29 -o ./_build/wasm-gc/debug/test/alice/liba/lib/lib.core -pkg alice/liba/lib -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources alice/liba/lib:./liba/src/lib -target wasm-gc -g -O0 -source-map -workspace-path ./liba -all-pkgs ./_build/wasm-gc/debug/test/all_pkgs.json
            moonc gen-test-info -json ./app/src/main/main.mbt -target wasm-gc -o ./_build/wasm-gc/debug/test/alice/app/main/__internal_test_info.json
            moon generate-test-driver --input-metadata ./_build/wasm-gc/debug/test/alice/app/main/__internal_test_info.json --output-driver ./_build/wasm-gc/debug/test/alice/app/main/__generated_driver_for_internal_test.mbt --pkg-name alice/app/main --async-runtime-package moonbitlang/core/async
            moonc build-package ./app/src/main/main.mbt ./_build/wasm-gc/debug/test/alice/app/main/__generated_driver_for_internal_test.mbt -w -1-2-3-29 -o ./_build/wasm-gc/debug/test/alice/app/main/main.internal_test.core -pkg alice/app/main -pkg-type executable -i ./_build/wasm-gc/debug/test/alice/liba/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources alice/app/main:./app/src/main -target wasm-gc -g -O0 -source-map -no-mi -test-mode -workspace-path ./app -all-pkgs ./_build/wasm-gc/debug/test/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/test/alice/liba/lib/lib.core ./_build/wasm-gc/debug/test/alice/app/main/main.internal_test.core -main alice/app/main -o ./_build/wasm-gc/debug/test/alice/app/main/main.internal_test.wasm -test-mode -pkg-sources alice/liba/lib:./liba/src/lib -pkg-sources alice/app/main:./app/src/main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm-gc -g -O0 -source-map
            moonc build-package ./app/src/main/main.mbt -w -1-2-3-29 -o ./_build/wasm-gc/debug/test/alice/app/main/main.core -pkg alice/app/main -pkg-type executable -i ./_build/wasm-gc/debug/test/alice/liba/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources alice/app/main:./app/src/main -target wasm-gc -g -O0 -source-map -workspace-path ./app -all-pkgs ./_build/wasm-gc/debug/test/all_pkgs.json
            moonc gen-test-info -json ./app/src/main/main_test.mbt -doctest-only ./app/src/main/main.mbt -include-doctests -target wasm-gc -o ./_build/wasm-gc/debug/test/alice/app/main/__blackbox_test_info.json
            moon generate-test-driver --input-metadata ./_build/wasm-gc/debug/test/alice/app/main/__blackbox_test_info.json --output-driver ./_build/wasm-gc/debug/test/alice/app/main/__generated_driver_for_blackbox_test.mbt --pkg-name alice/app/main --async-runtime-package moonbitlang/core/async
            moonc build-package ./app/src/main/main_test.mbt ./_build/wasm-gc/debug/test/alice/app/main/__generated_driver_for_blackbox_test.mbt -doctest-only ./app/src/main/main.mbt -w -1-2-3-29 -o ./_build/wasm-gc/debug/test/alice/app/main/main.blackbox_test.core -pkg alice/app/main_blackbox_test -pkg-type executable -i ./_build/wasm-gc/debug/test/alice/liba/lib/lib.mi:lib -i ./_build/wasm-gc/debug/test/alice/app/main/main.mi:main -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources alice/app/main_blackbox_test:./app/src/main -target wasm-gc -g -O0 -source-map -blackbox-test -include-doctests -no-mi -test-mode -workspace-path ./app -all-pkgs ./_build/wasm-gc/debug/test/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/test/alice/liba/lib/lib.core ./_build/wasm-gc/debug/test/alice/app/main/main.core ./_build/wasm-gc/debug/test/alice/app/main/main.blackbox_test.core -main alice/app/main_blackbox_test -o ./_build/wasm-gc/debug/test/alice/app/main/main.blackbox_test.wasm -test-mode -pkg-sources alice/liba/lib:./liba/src/lib -pkg-sources alice/app/main:./app/src/main -pkg-sources alice/app/main_blackbox_test:./app/src/main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm-gc -g -O0 -source-map
            moonc gen-test-info -json ./liba/src/lib/lib.mbt -target wasm-gc -o ./_build/wasm-gc/debug/test/alice/liba/lib/__internal_test_info.json
            moon generate-test-driver --input-metadata ./_build/wasm-gc/debug/test/alice/liba/lib/__internal_test_info.json --output-driver ./_build/wasm-gc/debug/test/alice/liba/lib/__generated_driver_for_internal_test.mbt --pkg-name alice/liba/lib --async-runtime-package moonbitlang/core/async
            moonc build-package ./liba/src/lib/lib.mbt ./_build/wasm-gc/debug/test/alice/liba/lib/__generated_driver_for_internal_test.mbt -w -1-2-3-29 -o ./_build/wasm-gc/debug/test/alice/liba/lib/lib.internal_test.core -pkg alice/liba/lib -pkg-type executable -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources alice/liba/lib:./liba/src/lib -target wasm-gc -g -O0 -source-map -no-mi -test-mode -workspace-path ./liba -all-pkgs ./_build/wasm-gc/debug/test/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/test/alice/liba/lib/lib.internal_test.core -main alice/liba/lib -o ./_build/wasm-gc/debug/test/alice/liba/lib/lib.internal_test.wasm -test-mode -pkg-sources alice/liba/lib:./liba/src/lib -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm-gc -g -O0 -source-map
            moonc gen-test-info -json ./liba/src/lib/lib_test.mbt -doctest-only ./liba/src/lib/lib.mbt -include-doctests -target wasm-gc -o ./_build/wasm-gc/debug/test/alice/liba/lib/__blackbox_test_info.json
            moon generate-test-driver --input-metadata ./_build/wasm-gc/debug/test/alice/liba/lib/__blackbox_test_info.json --output-driver ./_build/wasm-gc/debug/test/alice/liba/lib/__generated_driver_for_blackbox_test.mbt --pkg-name alice/liba/lib --async-runtime-package moonbitlang/core/async
            moonc build-package ./liba/src/lib/lib_test.mbt ./_build/wasm-gc/debug/test/alice/liba/lib/__generated_driver_for_blackbox_test.mbt -doctest-only ./liba/src/lib/lib.mbt -w -1-2-3-29 -o ./_build/wasm-gc/debug/test/alice/liba/lib/lib.blackbox_test.core -pkg alice/liba/lib_blackbox_test -pkg-type executable -i ./_build/wasm-gc/debug/test/alice/liba/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources alice/liba/lib_blackbox_test:./liba/src/lib -target wasm-gc -g -O0 -source-map -blackbox-test -include-doctests -no-mi -test-mode -workspace-path ./liba -all-pkgs ./_build/wasm-gc/debug/test/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/test/alice/liba/lib/lib.core ./_build/wasm-gc/debug/test/alice/liba/lib/lib.blackbox_test.core -main alice/liba/lib_blackbox_test -o ./_build/wasm-gc/debug/test/alice/liba/lib/lib.blackbox_test.wasm -test-mode -pkg-sources alice/liba/lib:./liba/src/lib -pkg-sources alice/liba/lib_blackbox_test:./liba/src/lib -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -exported_functions 'moonbit_test_driver_internal_execute,moonbit_test_driver_finish' -target wasm-gc -g -O0 -source-map
        "#]],
    );

    check(
        get_stdout(&dir, ["fmt", "--dry-run", "--sort-input"]),
        expect![[r#"
            moon tool format-workspace --old ./moon.work --write --new ./_build/wasm-gc/release/format/moon.work
            moonfmt ./liba/src/lib/moon.pkg -w -o ./_build/wasm-gc/release/format/alice/liba/lib/moon.pkg
            moonfmt ./app/src/main/moon.pkg -w -o ./_build/wasm-gc/release/format/alice/app/main/moon.pkg
            moonfmt ./liba/moon.mod -w -o ./_build/wasm-gc/release/format/alice/liba/moon.mod
            moonfmt ./app/moon.mod -w -o ./_build/wasm-gc/release/format/alice/app/moon.mod
            moonfmt ./app/src/main/main_test.mbt -w -o ./_build/wasm-gc/release/format/alice/app/main/main_test.mbt
            moonfmt ./app/src/main/main.mbt -w -o ./_build/wasm-gc/release/format/alice/app/main/main.mbt
            moonfmt ./liba/src/lib/lib_test.mbt -w -o ./_build/wasm-gc/release/format/alice/liba/lib/lib_test.mbt
            moonfmt ./liba/src/lib/lib.mbt -w -o ./_build/wasm-gc/release/format/alice/liba/lib/lib.mbt
        "#]],
    );

    let stderr = get_stderr(&dir, ["check", "--target", "wasm-gc", "--sort-input"]);
    assert!(stderr.contains("Finished. moon: ran "));

    check(
        get_stdout(&dir, ["info", "--target", "wasm-gc"]),
        expect![[r#""#]],
    );

    let lib_mi_out =
        std::fs::read_to_string(dir.join("liba/src/lib").join(MBTI_GENERATED)).unwrap();
    expect![[r#"
        // Generated file, DON'T EDIT IT
        package "alice/liba/lib"

        // Values
        pub fn hello() -> String

        // Errors

        // Types and methods

        // Type aliases

        // Traits
    "#]]
    .assert_eq(&lib_mi_out);

    let main_mi_out =
        std::fs::read_to_string(dir.join("app/src/main").join(MBTI_GENERATED)).unwrap();
    expect![[r#"
        // Generated file, DON'T EDIT IT
        package "alice/app/main"

        // Values

        // Errors

        // Types and methods

        // Type aliases

        // Traits
    "#]]
    .assert_eq(&main_mi_out);

    let metadata =
        std::fs::read_to_string(scoped_packages_json_path(&dir, "wasm-gc", "debug")).unwrap();
    let metadata = replace_dir(&metadata, &dir);
    let metadata: serde_json::Value = serde_json::from_str(&metadata).unwrap();

    assert_eq!(metadata["source_dir"], "$ROOT");
    assert_eq!(metadata["name"], "workspace");
    assert_eq!(metadata["deps"], serde_json::json!(["alice/liba"]));
    assert_eq!(metadata["backend"], "wasm-gc");
    assert_eq!(metadata["opt_level"], "debug");
    assert_eq!(metadata["source"], serde_json::Value::Null);
    assert_eq!(metadata.get("workspace"), None);

    let packages = metadata["packages"].as_array().unwrap();
    let artifact_for = |root: &str, rel: &str| {
        packages
            .iter()
            .find(|pkg| pkg["root"] == root && pkg["rel"] == rel)
            .unwrap()["artifact"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    assert_eq!(
        artifact_for("alice/app", "main"),
        "$ROOT/_build/wasm-gc/debug/check/alice/app/main/main.mi"
    );
    assert_eq!(
        artifact_for("alice/liba", "lib"),
        "$ROOT/_build/wasm-gc/debug/check/alice/liba/lib/lib.mi"
    );
}

#[test]
fn test_empty_workspace_commands_do_not_panic() {
    let dir = empty_workspace_dir();

    check(
        get_stderr(&dir, ["build"]),
        expect![[r#"
            Finished. moon: no work to do
        "#]],
    );
    check(
        get_stderr(&dir, ["check"]),
        expect![[r#"
            Finished. moon: no work to do
        "#]],
    );
    check(
        get_stderr(&dir, ["test"]),
        expect![[r#"
            Warning: no test entry found.
        "#]],
    );
    check(
        get_stdout(&dir, ["test"]),
        expect![[r#"
            Total tests: 0, passed: 0, failed: 0.
        "#]],
    );
}

#[test]
fn test_empty_workspace_fmt_formats_workspace_manifest() {
    let dir = empty_workspace_dir();

    check(
        get_stdout(&dir, ["fmt", "--dry-run", "--sort-input"]),
        expect![[r#"
            moon tool format-workspace --old ./moon.work --write --new ./_build/wasm-gc/release/format/moon.work
        "#]],
    );
}

fn assert_workspace_error(
    dir: &TestDir,
    source: &str,
    message: &str,
    loc: &str,
    related: Option<&str>,
) {
    let path = dir.join("moon.work");
    write_file(&path, source);
    let output = moon_cmd(dir)
        .args(["check", "--json", "--quiet"])
        .assert()
        .code(1)
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
    assert_eq!(report["messages"], serde_json::json!([]), "{source}");
    assert_eq!(report["summary"]["diagnostic_errors"], 1);
    let [error] = report["diagnostics"].as_array().unwrap().as_slice() else {
        panic!("expected one workspace diagnostic: {report}");
    };
    assert_eq!(error["level"], "error");
    assert_eq!(error["error_code"], 4212);
    assert_eq!(error["message"], message, "{source}");
    assert_eq!(error["loc"], loc, "{source}");
    assert_eq!(error["children"][0]["loc"].as_str(), related, "{source}");
    assert_eq!(
        dunce::simplified(Path::new(error["path"].as_str().unwrap())),
        dunce::canonicalize(path).unwrap()
    );
}

#[test]
fn workspace_manifest_errors_point_to_the_declaration() {
    let dir = TestDir::new_empty();
    for (source, message, loc) in [
        (
            "members = [\"猫/\\q\"]",
            "cannot decode string escape",
            "1:15-1:17",
        ),
        ("members = [\r\n", "unexpected token <EOF>", "2:1-2:1"),
        ("", "missing field `members` in moon.work", "1:1-1:1"),
        (
            "unknown = true\nmembers = []",
            "unknown field `unknown`, expected `members`",
            "1:1-1:8",
        ),
        (
            "members = \"x\"",
            "`members` must be an array of paths",
            "1:11-1:14",
        ),
        (
            "members = [\"猫\", 42]",
            "workspace member must be a string",
            "1:17-1:19",
        ),
    ] {
        assert_workspace_error(&dir, source, message, loc, None);
    }
    assert_workspace_error(
        &dir,
        "members = []\nmembers = []",
        "duplicate field `members` in moon.work",
        "2:1-2:8",
        Some("1:1-1:8"),
    );
}

#[test]
fn workspace_member_errors_point_to_the_written_path() {
    let dir = TestDir::new_empty();
    write_file(&dir.join("file"), "");
    assert_workspace_error(
        &dir,
        "members = [\"./missing\"]",
        "workspace member `./missing` does not exist",
        "1:12-1:23",
        None,
    );
    assert_workspace_error(
        &dir,
        "members = [\"file\"]",
        "workspace member `file` is not a directory",
        "1:12-1:18",
        None,
    );
}

#[test]
fn workspace_module_errors_retain_member_locations() {
    let dir = TestDir::new_empty();
    write_file(&dir.join("lib/moon.pkg"), "");
    assert_workspace_error(
        &dir,
        "members = [\"lib\"]",
        "workspace member is missing `moon.mod`",
        "1:12-1:17",
        None,
    );

    // Canonical directory order differs from declaration order.
    for name in ["app", "lib"] {
        write_file(&dir.join(name).join("moon.mod"), "name = \"demo/shared\"\n");
    }
    assert_workspace_error(
        &dir,
        "members = [\n  \"lib\",\n  \"./app\",\n]",
        "multiple workspace members declare module `demo/shared`",
        "3:3-3:10",
        Some("2:3-2:8"),
    );
}

#[test]
fn test_workspace_rejects_removed_preferred_target() {
    let dir = TestDir::new("workspace_basic.in");
    std::fs::write(
        dir.join("moon.work"),
        r#"members = ["./app", "./liba"]
preferred_target = "wasm-gc"
"#,
    )
    .unwrap();

    moon_cmd(&dir)
        .args(["build", "--dry-run"])
        .assert()
        .code(1)
        .stdout_eq("")
        .stderr_eq(snapbox::str![[r#"
[E4212] Error: unknown field `preferred_target`, expected `members`
   ╭─[ [..]/moon.work:2:1 ]
   │
 2 │ preferred_target = "wasm-gc"
   │ ────────┬───────[..]
   │         ╰───────── `preferred_target` declared here
───╯

"#]]);
}

#[test]
fn test_workspace_fmt_formats_existing_manifest() {
    let dir = TestDir::new("fmt_moon_work_existing.in");

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["fmt"])
        .assert()
        .success();

    check(
        std::fs::read_to_string(dir.join("moon.work")).unwrap(),
        expect![[r#"
            members = [
              "./app",
            ]
        "#]],
    );
}

#[test]
fn test_workspace_fmt_places_moon_mod_under_module_name() {
    let dir = TestDir::new("workspace_basic.in");
    std::fs::remove_file(dir.join("app/moon.mod")).unwrap();
    std::fs::remove_file(dir.join("liba/moon.mod")).unwrap();
    std::fs::write(
        dir.join("app/moon.mod"),
        r#"name = "alice/app"

version = "0.1.0"

import {
  "alice/liba@0.1.0",
}

options(
  source: "src",
)
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("liba/moon.mod"),
        r#"name = "alice/liba"

version = "0.1.1"

options(
  source: "src",
)
"#,
    )
    .unwrap();

    let output = get_stdout(&dir, ["fmt", "--dry-run", "--sort-input"]);
    assert!(
        output.contains("./_build/wasm-gc/release/format/alice/app/moon.mod"),
        "{output}"
    );
    assert!(
        output.contains("./_build/wasm-gc/release/format/alice/liba/moon.mod"),
        "{output}"
    );
}

#[test]
fn test_workspace_root_path_selector_is_skipped() {
    let dir = TestDir::new("workspace_basic.in");

    check(
        get_stdout(&dir, ["build", ".", "--dry-run"]),
        expect![[r#""#]],
    );
    check(
        get_stdout(&dir, ["check", ".", "--dry-run"]),
        expect![[r#""#]],
    );

    let build_stderr = get_stderr(&dir, ["build", ".", "--dry-run"]);
    assert!(
        !build_stderr.contains("skipping path"),
        "stderr: {build_stderr}"
    );

    let check_stderr = get_stderr(&dir, ["check", ".", "--dry-run"]);
    assert!(
        !check_stderr.contains("skipping path"),
        "stderr: {check_stderr}"
    );

    let build_stderr = get_stderr(&dir, ["build", ".", "--dry-run", "--verbose"]);
    assert!(
        build_stderr.contains("skipping path `.`"),
        "stderr: {build_stderr}"
    );

    let check_stderr = get_stderr(&dir, ["check", ".", "--dry-run", "--verbose"]);
    assert!(
        check_stderr.contains("skipping path `.`"),
        "stderr: {check_stderr}"
    );
}

#[test]
fn test_workspace_module_root_path_selector_is_skipped() {
    let dir = TestDir::new("workspace_basic.in");

    check(
        get_stdout(&dir, ["build", "app", "--dry-run"]),
        expect![[r#""#]],
    );
    check(
        get_stdout(&dir, ["check", "app", "--dry-run"]),
        expect![[r#""#]],
    );
    check(
        get_stdout(&dir, ["build", "liba", "--dry-run"]),
        expect![[r#""#]],
    );
    check(
        get_stdout(&dir, ["check", "liba", "--dry-run"]),
        expect![[r#""#]],
    );

    let build_app = get_stderr(&dir, ["build", "app", "--dry-run", "--verbose"]);
    assert!(
        build_app.contains("skipping path `app`"),
        "stderr: {build_app}"
    );

    let check_app = get_stderr(&dir, ["check", "app", "--dry-run", "--verbose"]);
    assert!(
        check_app.contains("skipping path `app`"),
        "stderr: {check_app}"
    );

    let build_liba = get_stderr(&dir, ["build", "liba", "--dry-run", "--verbose"]);
    assert!(
        build_liba.contains("skipping path `liba`"),
        "stderr: {build_liba}"
    );

    let check_liba = get_stderr(&dir, ["check", "liba", "--dry-run", "--verbose"]);
    assert!(
        check_liba.contains("skipping path `liba`"),
        "stderr: {check_liba}"
    );
}

#[test]
fn test_workspace_member_path_selector_uses_workspace_context() {
    let dir = TestDir::new("workspace_basic.in");

    let build_stderr = get_stderr(
        &dir,
        [
            "-C",
            "app",
            "build",
            "src/main",
            "../liba/src/lib",
            "--dry-run",
            "--verbose",
        ],
    );
    assert!(
        !build_stderr.contains("skipping path `../liba/src/lib`"),
        "stderr: {build_stderr}"
    );

    let check_stderr = get_stderr(
        &dir,
        [
            "-C",
            "app",
            "check",
            "src/main",
            "../liba/src/lib",
            "--dry-run",
            "--verbose",
        ],
    );
    assert!(
        !check_stderr.contains("skipping path `../liba/src/lib`"),
        "stderr: {check_stderr}"
    );

    let fmt_stderr = get_stderr(
        &dir,
        [
            "-C",
            "app",
            "fmt",
            "src/main",
            "../liba/src/lib",
            "--dry-run",
            "--verbose",
        ],
    );
    assert!(
        !fmt_stderr.contains("skipping path `../liba/src/lib`"),
        "stderr: {fmt_stderr}"
    );
}

#[test]
fn test_work_init_creates_empty_workspace() {
    let dir = TestDir::new("hello");

    check(
        get_stdout(&dir, ["work", "init"]),
        expect![[r#"
            Created moon.work
        "#]],
    );

    check(
        std::fs::read_to_string(dir.join("moon.work")).unwrap(),
        expect![[r#"
            members = []
        "#]],
    );
}

#[test]
fn test_work_use_appends_members_to_existing_workspace() {
    let dir = TestDir::new("workspace_basic.in");

    std::fs::write(
        dir.join("moon.work"),
        r#"members = [
  "./liba",
]
"#,
    )
    .unwrap();

    check(
        get_stdout(&dir, ["work", "use", "app"]),
        expect![[r#"
            Updated moon.work
        "#]],
    );

    let moon_work = std::fs::read_to_string(dir.join("moon.work")).unwrap();
    check(
        moon_work,
        expect![[r#"
            members = [
              "./liba",
              "./app",
            ]
        "#]],
    );
}

#[test]
fn test_work_sync_ignores_unrelated_ancestor_workspace() {
    let dir = TestDir::new("workspace_basic.in");

    std::fs::create_dir_all(dir.join("extra")).unwrap();
    std::fs::write(
        dir.join("extra/moon.mod"),
        r#"
name = "alice/extra"
"#,
    )
    .unwrap();

    let stderr = get_err_stderr(&dir, ["-C", "extra", "work", "sync"]);

    assert!(stderr.contains("`moon work sync` requires `moon.work`"));
}

#[test]
fn test_work_use_ignores_unrelated_ancestor_workspace() {
    let dir = TestDir::new("workspace_basic.in");

    std::fs::create_dir_all(dir.join("extra")).unwrap();
    std::fs::write(
        dir.join("extra/moon.mod"),
        r#"
name = "alice/extra"
"#,
    )
    .unwrap();

    check(
        get_stdout(&dir, ["-C", "extra", "work", "use", "."]),
        expect![[r#"
            Created moon.work
        "#]],
    );

    check(
        std::fs::read_to_string(dir.join("extra/moon.work")).unwrap(),
        expect![[r#"
            members = [
              ".",
            ]
        "#]],
    );

    check(
        std::fs::read_to_string(dir.join("moon.work")).unwrap(),
        expect![[r#"
            members = [
              "./app",
              "./liba",
            ]
        "#]],
    );
}

#[test]
fn test_workspace_commands_find_ancestor_workspace_from_nested_non_module_dir() {
    let dir = TestDir::new("workspace_basic.in");
    std::fs::create_dir_all(dir.join("tools")).unwrap();

    check(get_stdout(&dir, ["-C", "tools", "info"]), expect![[r#""#]]);
}

#[test]
fn test_work_use_reuses_ancestor_workspace_from_nested_non_module_dir() {
    let dir = TestDir::new("workspace_basic.in");
    std::fs::create_dir_all(dir.join("tools")).unwrap();

    check(
        get_stdout(&dir, ["-C", "tools", "work", "use", "../app"]),
        expect![[r#"
            moon.work is already up to date
        "#]],
    );
}

#[test]
fn test_workspace_sync_updates_member_manifests() {
    let dir = TestDir::new("workspace_basic.in");

    check(
        get_stdout(&dir, ["work", "sync"]),
        expect![[r#"
            Synced workspace manifests:
            app/moon.mod
        "#]],
    );

    check(
        std::fs::read_to_string(dir.join("app/moon.mod")).unwrap(),
        expect![[r#"
            name = "alice/app"

            version = "0.1.0"

            source = "src"

            import {
              "alice/liba@0.1.1",
            }"#]],
    );

    check(
        std::fs::read_to_string(dir.join("liba/moon.mod")).unwrap(),
        expect![[r#"
            name = "alice/liba"

            version = "0.1.1"

            source = "src""#]],
    );
}

#[test]
fn test_workspace_sync_patches_moon_mod_imports_without_dropping_comments() {
    let dir = TestDir::new("workspace_basic.in");
    std::fs::remove_file(dir.join("app/moon.mod")).unwrap();
    std::fs::write(
        dir.join("app/moon.mod"),
        r#"// app module
name = "alice/app"

version = "0.1.0"

import {
  // workspace deps
  "alice/liba@0.1.0", // keep trailing comment
}

options(
  source: "src",
)
"#,
    )
    .unwrap();

    check(
        get_stdout(&dir, ["work", "sync"]),
        expect![[r#"
            Synced workspace manifests:
            app/moon.mod
        "#]],
    );

    check(
        std::fs::read_to_string(dir.join("app/moon.mod")).unwrap(),
        expect![[r#"
            // app module
            name = "alice/app"

            version = "0.1.0"

            import {
              // workspace deps
              "alice/liba@0.1.1", // keep trailing comment
            }

            options(
              source: "src",
            )
        "#]],
    );
}

#[test]
fn test_work_sync_requires_workspace() {
    let dir = TestDir::new("hello");
    let stderr = get_err_stderr(&dir, ["work", "sync"]);

    assert!(stderr.contains("`moon work sync` requires `moon.work`"));
}

#[test]
fn test_single_module_commands_fail_at_workspace_root() {
    let dir = TestDir::new("workspace_basic.in");

    let stderr = get_err_stderr(&dir, ["tree"]);
    assert_requires_target_module(&stderr, "tree");

    let stderr = get_err_stderr(&dir, ["remove", "alice/liba"]);
    assert_requires_target_module(&stderr, "remove");

    let stderr = get_err_stderr(&dir, ["add", "alice/liba@0.1.0", "--no-update"]);
    assert_requires_target_module(&stderr, "add");

    let stderr = get_err_stderr(&dir, ["package", "--list"]);
    assert_requires_target_module(&stderr, "package");

    let stderr = get_err_stderr(&dir, ["publish", "--dry-run"]);
    assert_requires_target_module(&stderr, "publish");
}

#[test]
fn test_single_module_commands_from_member_dir_target_member_manifest() {
    let dir = TestDir::new("workspace_basic.in");

    check(
        get_stdout(&dir, ["-C", "app", "tree"]),
        expect![[r#"
            alice/app@0.1.0 (local $ROOT/app) [workspace member]:
            └─ alice/liba -> alice/liba@0.1.1 (local $ROOT/liba) [workspace member]
        "#]],
    );

    let stderr = get_stderr(
        &dir,
        ["-C", "app", "add", "moonbitlang/core", "--no-update"],
    );
    assert!(
        stderr.contains("no need to add `moonbitlang/core` as dependency"),
        "expected add command to target app module, got:\n{stderr}"
    );

    check(
        get_stdout(&dir, ["-C", "app", "remove", "alice/liba"]),
        expect![[r#""#]],
    );

    let app_manifest = std::fs::read_to_string(dir.join("app/moon.mod")).unwrap();
    check(
        app_manifest.trim_end_matches('\n'),
        expect![[r#"
            name = "alice/app"

            version = "0.1.0"

            source = "src"

            import {
              }"#]],
    );
}

#[test]
fn test_member_dir_tree_json_output() {
    let dir = TestDir::new("workspace_basic.in");

    moon_cmd(&dir)
        .args(["-C", "app", "tree", "--json"])
        .assert()
        .success()
        .stderr_eq("")
        .stdout_eq(snapbox::str![[r#"
{"version":1,"status":"success","error":null,"root":0,"modules":[{"name":"alice/app","version":"0.1.0","source":{"kind":"local","path":"[..]/app"},"workspace_member":true},{"name":"alice/liba","version":"0.1.1","source":{"kind":"local","path":"[..]/liba"},"workspace_member":true}],"edges":[{"from":0,"to":1,"name":"alice/liba","kind":"regular"}],"logs":[]}

"#]]);
}

#[test]
fn test_single_member_workspace_tree_json_marks_member() {
    let dir = TestDir::new("fmt_moon_work_existing.in");

    moon_cmd(&dir)
        .args(["-C", "app", "tree", "--json"])
        .assert()
        .success()
        .stderr_eq("")
        .stdout_eq(snapbox::str![[r#"
{"version":1,"status":"success","error":null,"root":0,"modules":[{"name":"fmt/workspace/app","version":"0.1.0","source":{"kind":"local","path":"[..]/app"},"workspace_member":true}],"edges":[],"logs":[]}

"#]]);
}

#[test]
fn test_single_member_workspace_tree_text_omits_member_marker() {
    let dir = TestDir::new("fmt_moon_work_existing.in");

    moon_cmd(&dir)
        .args(["-C", "app", "tree"])
        .assert()
        .success()
        .stderr_eq("")
        .stdout_eq(snapbox::str![[r#"
fmt/workspace/app@0.1.0 (local [..]/app):
  (no dependencies)

"#]]);
}

#[test]
fn test_member_dir_tree_package_json_output() {
    let dir = TestDir::new("workspace_basic.in");

    moon_cmd(&dir)
        .args(["-C", "app", "tree", "--package", "--json"])
        .assert()
        .success()
        .stderr_eq("")
        .stdout_eq(snapbox::str![[r#"
{"version":3,"status":"success","error":null,"target":"wasm","root":[0],"nodes":[{"module":"alice/app","version":"0.1.0","source":{"kind":"local","path":"[..]/app"},"rel":"main"},{"module":"alice/liba","version":"0.1.1","source":{"kind":"local","path":"[..]/liba"},"rel":"lib"}],"edges":[{"from":0,"to":1,"alias":"lib","kinds":["source"]}],"logs":[]}

"#]]);
}

#[test]
fn test_member_dir_can_disable_implicit_workspace_mode() {
    let dir = TestDir::new("workspace_basic.in");

    let stderr = get_err_stderr_with_envs(
        &dir,
        ["-C", "app", "build", "--dry-run"],
        [(MOON_WORK_ENV, "off")],
    );
    assert_registry_resolution_failure(&stderr);
}

#[test]
fn test_member_dir_tree_package_text_output() {
    let dir = TestDir::new("workspace_basic.in");

    check(
        get_stdout(&dir, ["-C", "app", "tree", "--package"]),
        expect![[r#"
            alice/app@0.1.0 (local $ROOT/app) [main]:
            └─ lib -> alice/liba@0.1.1 (local $ROOT/liba) [lib]
        "#]],
    );

    check(
        get_stdout(&dir, ["-C", "liba", "tree", "--package"]),
        expect![[r#"
            alice/liba@0.1.1 (local $ROOT/liba) [lib]:
              (no dependencies)
        "#]],
    );
}

#[test]
fn test_tree_package_json_bootstrap_error_keeps_package_schema() {
    let dir = TestDir::new("workspace_basic.in");
    let assert = moon_cmd(&dir)
        .args(["-C", "missing", "tree", "--package", "--json"])
        .assert()
        .failure()
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&assert.get_output().stdout).unwrap();

    assert_eq!(report["status"], "failure");
    assert!(
        report.get("nodes").is_some(),
        "package schema must contain nodes"
    );
    assert!(
        report.get("modules").is_none(),
        "package schema must not contain modules"
    );
}

#[test]
fn test_workspace_maintenance_uses_local_manifest_when_workspace_mode_is_off() {
    let dir = same_root_workspace_dir();

    check(
        get_stdout_with_envs(&dir, ["work", "use", "./dep"], [(MOON_WORK_ENV, "off")]),
        expect![[r#"
            moon.work is already up to date
        "#]],
    );
    assert!(
        std::fs::read_to_string(dir.join("moon.work"))
            .unwrap()
            .contains(r#"".""#),
        "work use must preserve existing members"
    );

    let stdout = get_stdout_with_envs(&dir, ["work", "sync"], [(MOON_WORK_ENV, "off")]);
    assert!(
        stdout.contains("Synced workspace manifests:"),
        "expected work sync to use the local workspace, got:\n{stdout}"
    );
}

#[test]
fn test_member_dir_targets_dsl_member_for_tree() {
    let dir = TestDir::new("workspace_basic.in");
    std::fs::remove_file(dir.join("app/moon.mod")).unwrap();
    std::fs::write(
        dir.join("app/moon.mod"),
        r#"name = "alice/app"

version = "0.1.0"

import {
  "alice/liba@0.1.0",
}

options(
  source: "src",
)
"#,
    )
    .unwrap();

    let tree = get_stdout(&dir, ["-C", "app", "tree"]);
    assert!(
        tree.contains("alice/app@0.1.0"),
        "expected app module in tree output, got:\n{tree}"
    );
    assert!(
        tree.contains("alice/liba@0.1.1"),
        "expected workspace member dependency in tree output, got:\n{tree}"
    );
    assert!(
        tree.contains("[workspace member]"),
        "expected workspace member marker in tree output, got:\n{tree}"
    );
}

#[test]
fn test_member_dir_targets_dsl_member_for_remove() {
    let dir = TestDir::new("workspace_basic.in");
    std::fs::remove_file(dir.join("app/moon.mod")).unwrap();
    std::fs::write(
        dir.join("app/moon.mod"),
        r#"// app module
name = "alice/app"

version = "0.1.0"

import {
  // workspace deps
  "alice/liba@0.1.0", // remove this dependency
}

options(
  source: "src",
)
"#,
    )
    .unwrap();

    check(
        get_stdout(&dir, ["-C", "app", "remove", "alice/liba"]),
        expect![[r#""#]],
    );

    assert!(dir.join("app/moon.mod").exists());
    assert!(!dir.join("app/moon.mod.json").exists());
    check(
        std::fs::read_to_string(dir.join("app/moon.mod")).unwrap(),
        expect![[r#"
            // app module
            name = "alice/app"

            version = "0.1.0"

            import {
              // workspace deps
              // remove this dependency
            }

            options(
              source: "src",
            )
        "#]],
    );
}

#[test]
fn test_workspace_root_cannot_use_workspace_with_env_override() {
    let dir = TestDir::new("workspace_basic.in");

    let stderr = get_err_stderr_with_envs(
        &dir,
        ["build", "--dry-run", "--sort-input"],
        [(MOON_WORK_ENV, "off")],
    );
    assert_workspace_disabled_without_module(&stderr);
}

#[test]
fn test_same_root_module_can_disable_implicit_workspace_mode() {
    let dir = same_root_workspace_dir();

    let stderr = get_err_stderr_with_envs(&dir, ["build", "--dry-run"], [(MOON_WORK_ENV, "off")]);
    assert_registry_resolution_failure(&stderr);
}

#[test]
fn test_same_root_workspace_warns_when_module_is_not_a_member() {
    let dir = same_root_workspace_dir();
    write_file(
        &dir.join("moon.work"),
        r#"members = [
  "./dep",
]
"#,
    );

    moon_cmd(&dir)
        .args(["build", "--dry-run", "--sort-input"])
        .assert()
        .success()
        .stderr_eq(snapbox::str![[r#"
Warning: `moon.work` takes precedence over the module manifest in the same directory, but that module is not listed as a workspace member. Add `.` to `members` to select it from the workspace root.

"#]]);

    moon_cmd(&dir)
        .args(["--quiet", "build", "--dry-run", "--sort-input"])
        .assert()
        .success()
        .stderr_eq("");
}

#[test]
fn test_pinned_workspace_path_builds_from_outside_workspace() {
    let dir = TestDir::new("workspace_basic.in");

    let stdout = get_stdout_with_envs(
        &dir.join(".."),
        ["build", "--dry-run", "--sort-input"],
        [(
            MOON_WORK_ENV,
            dir.join("moon.work").to_string_lossy().into_owned(),
        )],
    );

    assert!(
        stdout.contains("alice/app/main"),
        "expected pinned workspace build to select workspace members, got:\n{stdout}"
    );
    assert!(
        stdout.contains("-workspace-path ./app"),
        "expected pinned workspace build to keep workspace layout, got:\n{stdout}"
    );
}

#[test]
fn test_pinned_workspace_path_rejects_unlisted_outer_module() {
    let dir = nested_workspace_under_unrelated_module_dir();

    let stderr = get_err_stderr_with_envs(
        &dir,
        ["-C", "outer", "build", "--dry-run"],
        [(
            MOON_WORK_ENV,
            dir.join("outer/ws/moon.work")
                .to_string_lossy()
                .into_owned(),
        )],
    );

    assert!(
        stderr.contains(
            "pinned workspace `$ROOT/outer/ws/moon.work` from MOON_WORK does not apply to module `$ROOT/outer`"
        ),
        "expected pinned workspace membership error, got:\n{stderr}"
    );
}

#[test]
fn test_pinned_workspace_path_accepts_nested_workspace_root() {
    let dir = nested_workspace_under_unrelated_module_dir();

    let stdout = get_stdout_with_envs(
        &dir,
        ["-C", "outer/ws", "build", "--dry-run", "--sort-input"],
        [(
            MOON_WORK_ENV,
            dir.join("outer/ws/moon.work")
                .to_string_lossy()
                .into_owned(),
        )],
    );

    assert!(
        stdout.contains("alice/app/main"),
        "expected pinned workspace root to build the pinned workspace, got:\n{stdout}"
    );
    assert!(
        stdout.contains("-workspace-path ./app"),
        "expected pinned workspace root to keep workspace-aware package layout, got:\n{stdout}"
    );
    assert!(
        !stdout.contains("alice/outer/outer"),
        "expected pinned workspace root to ignore the unrelated outer module, got:\n{stdout}"
    );
}

#[test]
fn test_pinned_workspace_path_reuses_nested_workspace_root_for_work_use() {
    let dir = nested_workspace_under_unrelated_module_dir();

    check(
        get_stdout_with_envs(
            &dir,
            ["-C", "outer/ws", "work", "use", "./app"],
            [(
                MOON_WORK_ENV,
                dir.join("outer/ws/moon.work")
                    .to_string_lossy()
                    .into_owned(),
            )],
        ),
        expect![[r#"
            moon.work is already up to date
        "#]],
    );
}

#[test]
fn test_pinned_workspace_path_rejects_unlisted_module_under_workspace_root() {
    let dir = nested_workspace_under_unrelated_module_dir();
    add_unlisted_nested_workspace_module(&dir);

    let stderr = get_err_stderr_with_envs(
        &dir,
        ["-C", "outer/ws/tools", "build", "--dry-run"],
        [(
            MOON_WORK_ENV,
            dir.join("outer/ws/moon.work")
                .to_string_lossy()
                .into_owned(),
        )],
    );

    assert!(
        stderr.contains(
            "pinned workspace `$ROOT/outer/ws/moon.work` from MOON_WORK does not apply to module `$ROOT/outer/ws/tools`"
        ),
        "expected pinned workspace membership error, got:\n{stderr}"
    );
}

#[test]
fn test_pinned_workspace_path_rejects_work_use_from_unlisted_outer_module() {
    let dir = nested_workspace_under_unrelated_module_dir();

    let stderr = get_err_stderr_with_envs(
        &dir,
        ["-C", "outer", "work", "use", "ws/app"],
        [(
            MOON_WORK_ENV,
            dir.join("outer/ws/moon.work")
                .to_string_lossy()
                .into_owned(),
        )],
    );

    assert!(
        stderr.contains(
            "pinned workspace `$ROOT/outer/ws/moon.work` from MOON_WORK does not apply to module `$ROOT/outer`"
        ),
        "expected pinned workspace membership error, got:\n{stderr}"
    );
}

#[test]
fn test_pinned_workspace_path_selects_outer_module_when_listed() {
    let dir = nested_workspace_under_unrelated_module_dir();
    write_file(
        &dir.join("outer/ws/moon.work"),
        r#"members = [
  "../",
]
"#,
    );

    let stdout = get_stdout_with_envs(
        &dir,
        ["-C", "outer/ws", "build", "--dry-run", "--sort-input"],
        [(
            MOON_WORK_ENV,
            dir.join("outer/ws/moon.work")
                .to_string_lossy()
                .into_owned(),
        )],
    );

    assert!(
        stdout.contains("alice/outer/outer"),
        "expected pinned workspace root to select the listed outer module, got:\n{stdout}"
    );
    assert!(
        !stdout.contains("alice/app/main"),
        "expected pinned workspace root to avoid unlisted app module, got:\n{stdout}"
    );
}

#[test]
fn test_legacy_workspace_disable_env_warns_and_still_works() {
    let dir = TestDir::new("workspace_basic.in");

    let stderr = get_err_stderr_with_envs(
        &dir,
        ["build", "--dry-run", "--sort-input"],
        [(MOON_NO_WORKSPACE, "1")],
    );

    assert!(
        stderr.contains(
            "`MOON_NO_WORKSPACE` is deprecated. Use `MOON_WORK=off` to disable workspace mode."
        ),
        "expected deprecation warning, got:\n{stderr}"
    );
    assert_workspace_disabled_without_module(&stderr);
}

#[test]
fn test_moon_work_wins_over_legacy_workspace_disable_env() {
    let dir = TestDir::new("workspace_basic.in");

    let stdout = get_stdout_with_envs(
        &dir,
        ["build", "--dry-run", "--sort-input"],
        [(MOON_WORK_ENV, "auto"), (MOON_NO_WORKSPACE, "1")],
    );

    assert!(
        stdout.contains("alice/app/main"),
        "expected MOON_WORK to override deprecated env, got:\n{stdout}"
    );

    let stderr = get_stderr_with_envs(
        &dir,
        ["build", "--dry-run", "--sort-input"],
        [(MOON_WORK_ENV, "auto"), (MOON_NO_WORKSPACE, "1")],
    );
    assert!(
        stderr
            .contains("`MOON_NO_WORKSPACE` is deprecated and ignored because `MOON_WORK` is set."),
        "expected precedence warning, got:\n{stderr}"
    );
}

#[test]
fn test_workspace_root_beats_unrelated_outer_module_boundary() {
    let dir = nested_workspace_under_unrelated_module_dir();

    let stdout = get_stdout(
        &dir,
        ["-C", "outer/ws", "build", "--dry-run", "--sort-input"],
    );
    assert!(
        stdout.contains("alice/app/main"),
        "expected workspace-root build to select the nearer workspace member, got:\n{stdout}"
    );
    assert!(
        stdout.contains("-workspace-path ./app"),
        "expected workspace-root build to keep workspace-aware package layout, got:\n{stdout}"
    );
    assert!(
        !stdout.contains("alice/outer/outer"),
        "expected workspace-root build to ignore the unrelated outer module, got:\n{stdout}"
    );

    let stderr = get_err_stderr(&dir, ["-C", "outer/ws", "package", "--list"]);
    assert!(
        stderr
            .contains("`moon package` cannot infer a target module in workspace `$ROOT/outer/ws`"),
        "expected the unrelated outer module not to become the selected member, got:\n{stderr}"
    );
}

#[test]
fn test_package_targets_workspace_member_from_member_dir() {
    let dir = TestDir::new("workspace_basic.in");

    let stderr = get_stderr(&dir, ["-C", "app", "package", "--list"]);
    assert!(
        stderr.contains("src/main/main.mbt"),
        "expected package command to list the app member contents, got:\n{stderr}"
    );
    assert!(
        stderr.contains("Package to $ROOT/_build/publish/alice-app-0.1.0.zip"),
        "expected package command to write the app member archive, got:\n{stderr}"
    );
    assert!(
        !stderr.contains("liba/src/lib/lib.mbt"),
        "expected package command to target only the app member, got:\n{stderr}"
    );
}

#[test]
fn test_prove_targets_member_module_with_workspace_resolution() {
    let dir = TestDir::new("workspace_basic.in");

    let stderr = get_err_stderr(&dir, ["prove", "--dry-run"]);
    assert_requires_target_module(&stderr, "prove");

    let stdout = get_stdout(&dir, ["-C", "app", "prove", "--dry-run"]);
    assert!(
        stdout.contains(" ./app/src/main/main.mbt -whyml-output-path "),
        "expected app prove dry-run to target the app member, got:\n{stdout}"
    );
    assert!(
        stdout.contains("-workspace-path ./app"),
        "expected app prove dry-run to keep the app workspace path, got:\n{stdout}"
    );
    assert!(
        stdout.contains("alice/liba/lib"),
        "expected app prove dry-run to keep workspace-local dependency resolution, got:\n{stdout}"
    );

    let stdout = get_stdout(&dir, ["-C", "liba", "prove", "--dry-run"]);
    assert!(
        stdout.contains("alice/liba/lib"),
        "expected prove dry-run to target the liba module, got:\n{stdout}"
    );
}

#[test]
fn test_doc_targets_member_module_with_workspace_resolution() {
    let dir = TestDir::new("workspace_basic.in");

    let stderr = get_err_stderr(&dir, ["doc", "--dry-run"]);
    assert_requires_target_module(&stderr, "doc");

    let stdout = get_stdout(&dir, ["-C", "app", "doc", "--dry-run"]);
    assert!(
        stdout.contains("moondoc ./app -o ./_build/doc"),
        "expected doc dry-run to use the app module as moondoc root, got:\n{stdout}"
    );
    assert!(
        stdout.contains("-packages-json ./_build/wasm/debug/check/packages.json"),
        "expected doc dry-run to pass workspace metadata to moondoc, got:\n{stdout}"
    );
    assert!(
        stdout.contains("./_build/wasm/debug/check/alice/app/main/main.mi"),
        "expected doc dry-run to keep the workspace build layout for the app module, got:\n{stdout}"
    );
    assert!(
        stdout.contains("./_build/wasm/debug/check/alice/liba/lib/lib.mi"),
        "expected doc dry-run to keep the workspace build layout for dependencies, got:\n{stdout}"
    );

    let stdout = get_stdout(&dir, ["-C", "app", "doc", "--serve", "--dry-run"]);
    assert!(
        stdout.contains("moondoc ./app -o ./_build/doc"),
        "expected doc --serve dry-run to use the app module as moondoc root, got:\n{stdout}"
    );
    assert!(
        stdout.contains("-serve-mode"),
        "expected doc --serve dry-run to enable serve mode for moondoc, got:\n{stdout}"
    );

    let stdout = get_stdout(&dir, ["-C", "app/src/main", "doc", "--dry-run"]);
    assert!(
        stdout.contains("moondoc ./app -o ./_build/doc"),
        "expected nested doc dry-run to resolve the app module like `moon publish`, got:\n{stdout}"
    );

    let _ = get_stderr(&dir, ["-C", "app", "doc"]);
    assert!(
        dir.join("_build/doc/alice/app/main/members.md").exists(),
        "expected member docs to be generated under the app module"
    );

    let metadata =
        std::fs::read_to_string(scoped_packages_json_path(&dir, "wasm", "debug")).unwrap();
    let metadata = replace_dir(&metadata, &dir);
    let metadata: serde_json::Value = serde_json::from_str(&metadata).unwrap();

    assert_eq!(metadata["source_dir"], "$ROOT");
    assert_eq!(metadata["name"], "workspace");
    assert_eq!(metadata["deps"], serde_json::json!(["alice/liba"]));

    let packages = metadata["packages"].as_array().unwrap();
    let app_pkg = packages
        .iter()
        .find(|pkg| pkg["root"] == "alice/app" && pkg["rel"] == "main")
        .unwrap();
    assert_eq!(app_pkg["is-third-party"], serde_json::json!(false));
    assert_eq!(
        app_pkg["artifact"],
        serde_json::json!("$ROOT/_build/wasm/debug/check/alice/app/main/main.mi")
    );

    let lib_pkg = packages
        .iter()
        .find(|pkg| pkg["root"] == "alice/liba" && pkg["rel"] == "lib")
        .unwrap();
    assert_eq!(lib_pkg["is-third-party"], serde_json::json!(false));
    assert_eq!(
        lib_pkg["artifact"],
        serde_json::json!("$ROOT/_build/wasm/debug/check/alice/liba/lib/lib.mi")
    );
}
