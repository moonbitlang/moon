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

use super::*;

#[test]
fn test_moon_pkg_normalizes_import_blocks() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"example/import_blocks\"\n").unwrap();
    for package in ["a", "b", "lib", "main"] {
        std::fs::create_dir(dir.join(package)).unwrap();
    }
    for (package, value) in [("a", 20), ("b", 22)] {
        std::fs::write(dir.join(format!("{package}/moon.pkg")), "").unwrap();
        std::fs::write(
            dir.join(format!("{package}/lib.mbt")),
            format!("pub fn value() -> Int {{ {value} }}\n"),
        )
        .unwrap();
    }
    std::fs::write(
        dir.join("main/moon.pkg"),
        "pkgtype(kind: \"executable\")\nimport { \"example/import_blocks/lib\" }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main/main.mbt"),
        "fn main { println(@lib.value()) }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lib/lib.mbt"),
        "pub fn value() -> Int { @a.value() + @b.value() }\n",
    )
    .unwrap();

    for (imports, duplicate) in [
        (
            r#"
import { "example/import_blocks/a" }
import { "example/import_blocks/b" }
"#,
            false,
        ),
        (
            r#"
import { "example/import_blocks/a" @a, "example/import_blocks/a" @b }
import { "example/import_blocks/a" @a, "example/import_blocks/b" @b }
"#,
            true,
        ),
    ] {
        std::fs::write(dir.join("lib/moon.pkg"), imports).unwrap();
        // Exercise normalization independently of compiler support for repeated
        // blocks in moon.pkg.
        let result = moon_cmd(&dir)
            .args(["run", "main", "--target", "wasm-gc", "--dry-run"])
            .assert()
            .success();
        if duplicate {
            result.stderr_eq(
                "Warning: Duplicate import of package `example/import_blocks/a` in `import`.\n",
            );
        } else {
            result.stderr_eq("");
        }
    }
    // Exercise the shared conversion path with a compiler-supported manifest.
    std::fs::write(
        dir.join("lib/moon.pkg"),
        "import { \"example/import_blocks/a\", \"example/import_blocks/b\" }\n",
    )
    .unwrap();
    moon_cmd(&dir)
        .args(["run", "main", "--target", "wasm-gc"])
        .assert()
        .success()
        .stdout_eq("42\n");
    // Preserve the resolver's first-edge ordering for explicit self-imports.
    std::fs::write(
        dir.join("lib/moon.pkg"),
        r#"
import { "example/import_blocks/a", "example/import_blocks/b" }
import {
  "example/import_blocks/a" @lib,
  "example/import_blocks/lib" @lib,
  "example/import_blocks/a" @lib,
} for "test"
"#,
    )
    .unwrap();
    moon_cmd(&dir)
        .args(["check", "--target", "wasm-gc", "--dry-run"])
        .assert()
        .success();
    moon_cmd(&dir)
        .env("MOONBIT_NEW_NATIVE", "0")
        .args(["build", "--target", "native", "--dry-run"])
        .assert()
        .success();
}

#[test]
fn test_moon_pkg() {
    let dir = TestDir::new("moon_pkg.in");
    check(
        get_stdout(&dir, ["check", "--target", "wasm-gc", "--dry-run"]),
        expect![[r#"
            moonc check ./pkg/pkg.mbt -w -unused_value-todo -o ./_build/wasm-gc/debug/check/pkg/pkg.mi -pkg user/mod/pkg -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources user/mod/pkg:./pkg -target wasm-gc -workspace-path . -all-pkgs ./_build/wasm-gc/debug/check/all_pkgs.json
            moonc check ./pkg/pkg_test.mbt -doctest-only ./pkg/pkg.mbt -include-doctests -w -unused_value-todo -o ./_build/wasm-gc/debug/check/pkg/pkg.blackbox_test.mi -pkg user/mod/pkg_blackbox_test -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i ./_build/wasm-gc/debug/check/pkg/pkg.mi:pkg -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources user/mod/pkg_blackbox_test:./pkg -target wasm-gc -blackbox-test -workspace-path . -all-pkgs ./_build/wasm-gc/debug/check/all_pkgs.json
            moonc check ./main/main.mbt -o ./_build/wasm-gc/debug/check/main/main.mi -pkg user/mod/main -pkg-type executable -i ./_build/wasm-gc/debug/check/pkg/pkg.mi:lib -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources user/mod/main:./main -target wasm-gc -workspace-path . -all-pkgs ./_build/wasm-gc/debug/check/all_pkgs.json
            moonc check -doctest-only ./main/main.mbt -include-doctests -o ./_build/wasm-gc/debug/check/main/main.blackbox_test.mi -pkg user/mod/main_blackbox_test -pkg-type library -i ./_build/wasm-gc/debug/check/pkg/pkg.mi:lib -i ./_build/wasm-gc/debug/check/main/main.mi:main -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources user/mod/main_blackbox_test:./main -target wasm-gc -blackbox-test -workspace-path . -all-pkgs ./_build/wasm-gc/debug/check/all_pkgs.json
            moon tool exec --shell 'cat ./pkg/pkg.mbt > ./pkg/gen.txt'
              cwd: .
        "#]],
    );
    check(
        get_stdout(&dir, ["build", "--target", "wasm-gc", "--dry-run"]),
        expect![[r#"
            moonc build-package ./pkg/pkg.mbt -w -unused_value-todo -o ./_build/wasm-gc/debug/build/pkg/pkg.core -pkg user/mod/pkg -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources user/mod/pkg:./pkg -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/build/pkg/pkg.core -main user/mod/pkg -o ./_build/wasm-gc/debug/build/pkg/pkg.wasm -pkg-sources user/mod/pkg:./pkg -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm-gc -g -O0 -source-map
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg user/mod/main -pkg-type executable -i ./_build/wasm-gc/debug/build/pkg/pkg.mi:lib -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources user/mod/main:./main -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/build/pkg/pkg.core ./_build/wasm-gc/debug/build/main/main.core -main user/mod/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources user/mod/pkg:./pkg -pkg-sources user/mod/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm-gc -g -O0 -source-map
            moon tool exec --shell 'cat ./pkg/pkg.mbt > ./pkg/gen.txt'
              cwd: .
        "#]],
    );

    let output = get_stdout(&dir, ["build", "--target", "wasm", "--dry-run"]);
    assert!(output.contains("-heap-start-address 2214592512"));
}

#[test]
fn test_need_link() {
    let dir = TestDir::new("need_link.in");
    check(
        get_stdout(
            &dir,
            ["build", "--target", "wasm-gc", "--dry-run", "--sort-input"],
        ),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/debug/build/lib/lib.core -pkg username/hello/lib -pkg-type foreign_library -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/lib:./lib -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg username/hello/main -pkg-type executable -i ./_build/wasm-gc/debug/build/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/main:./main -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/build/lib/lib.core ./_build/wasm-gc/debug/build/main/main.core -main username/hello/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources username/hello/lib:./lib -pkg-sources username/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm-gc -g -O0 -source-map
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/build/lib/lib.core -main username/hello/lib -o ./_build/wasm-gc/debug/build/lib/lib.wasm -pkg-sources username/hello/lib:./lib -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm-gc -g -O0 -source-map
        "#]],
    );
}

#[test]
fn test_no_work_to_do() {
    let dir = TestDir::new("moon_new/plain");
    let out = get_stderr(&dir, ["check"]);
    assert!(out.contains("now up to date"));

    let out = get_stderr(&dir, ["check"]);
    assert!(out.contains("moon: no work to do"));

    let out = get_stderr(&dir, ["build"]);
    assert!(out.contains("now up to date"));
    let out = get_stderr(&dir, ["build"]);
    assert!(out.contains("moon: no work to do"));
}

#[test]
fn test_no_block_params() {
    let dir = TestDir::new("no_block_params.in");
    check(
        get_stdout(
            &dir,
            ["build", "--target", "wasm-gc", "--dry-run", "--sort-input"],
        ),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/debug/build/lib/lib.core -pkg username/hello/lib -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/lib:./lib -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg username/hello/main -pkg-type executable -i ./_build/wasm-gc/debug/build/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/main:./main -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/build/lib/lib.core ./_build/wasm-gc/debug/build/main/main.core -main username/hello/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources username/hello/lib:./lib -pkg-sources username/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm-gc -g -O0 -source-map -no-block-params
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
            moonc link-core '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/cancellable_queue/cancellable_queue.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/aqueue/aqueue.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/cond_var/cond_var.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/external_loop_integration/external_loop_integration.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/c_buffer/c_buffer.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/env_util/env_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/errno_util/errno_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/os_error/os_error.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/fd_util/fd_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/encoding/utf16/utf16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/internal/os_string/os_string.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/event_loop/event_loop.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/semaphore/semaphore.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/async.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/runtime_internal/runtime_internal.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.core' ./_build/wasm/debug/build/lib/lib.core ./_build/wasm/debug/build/main/main.core -main username/hello/main -o ./_build/wasm/debug/build/main/main.wasm -pkg-sources username/hello/lib:./lib -pkg-sources username/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm -g -O0 -wasi -no-block-params
        "#]],
    );

    check(
        get_stdout(
            &dir,
            ["build", "--dry-run", "--sort-input", "--target", "js"],
        ),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/js/debug/build/lib/lib.core -pkg username/hello/lib -pkg-type library -i '$MOON_HOME/lib/core/_build/js/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/js/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/lib:./lib -target js -g -O0 -source-map -workspace-path . -all-pkgs ./_build/js/debug/build/all_pkgs.json
            moonc build-package ./main/main.mbt -o ./_build/js/debug/build/main/main.core -pkg username/hello/main -pkg-type executable -i ./_build/js/debug/build/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/js/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/js/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/main:./main -target js -g -O0 -source-map -workspace-path . -all-pkgs ./_build/js/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/js/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/internal/cancellable_queue/cancellable_queue.core' '$MOON_HOME/lib/core/_build/js/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/js/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/js/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/js/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/js/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/js/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/js/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/js/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/js/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/js/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/js/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/js/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/js/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/aqueue/aqueue.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/cond_var/cond_var.core' '$MOON_HOME/lib/core/_build/js/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/js/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/internal/event_loop/event_loop.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/semaphore/semaphore.core' '$MOON_HOME/lib/core/_build/js/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/async.core' '$MOON_HOME/lib/core/_build/js/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/js/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/js/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/js/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/js/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/js/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/js/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/js/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/js/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/js/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/js/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/js/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/js/release/bundle/prelude/prelude.core' ./_build/js/debug/build/lib/lib.core ./_build/js/debug/build/main/main.core -main username/hello/main -o ./_build/js/debug/build/main/main.js -pkg-sources username/hello/lib:./lib -pkg-sources username/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target js -g -O0 -source-map
        "#]],
    );
}

#[test]
fn test_check_failed_should_write_pkg_json() {
    let dir = TestDir::new("check_failed_should_write_pkg_json.in");
    moon_cmd(&dir).args(["check"]).assert().failure();

    let pkg_json = packages_selector_path(&dir);
    assert!(pkg_json.exists());
    assert!(packages_index_path(&dir).exists());
}

#[test]
fn test_packages_json_full_check_and_focused_check_behavior() {
    let dir = TestDir::new("hello");
    let pkg_json = packages_selector_path(&dir);
    let index_json = packages_index_path(&dir);
    let scoped_pkg_json = scoped_packages_json_path(&dir, "wasm-gc", "release");
    std::fs::create_dir_all(pkg_json.parent().unwrap()).unwrap();
    std::fs::write(&pkg_json, "existing metadata").unwrap();
    std::fs::write(&index_json, "existing index").unwrap();

    moon_cmd(&dir)
        .args(["check", "--target", "wasm-gc", "--release"])
        .assert()
        .success();
    assert_ne!(
        std::fs::read_to_string(&pkg_json).unwrap(),
        "existing metadata"
    );
    let packages_selector: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&pkg_json).unwrap()).unwrap();
    assert_eq!(
        packages_selector,
        serde_json::json!({
            "backend": "wasm-gc",
            "opt_level": "release"
        })
    );
    let packages_index: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&index_json).unwrap()).unwrap();
    assert_eq!(packages_index, serde_json::json!(["wasm-gc"]));
    let scoped_metadata: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&scoped_pkg_json).unwrap()).unwrap();
    assert_eq!(scoped_metadata["backend"], serde_json::json!("wasm-gc"));
    assert_eq!(scoped_metadata["opt_level"], serde_json::json!("release"));

    std::fs::write(&pkg_json, "existing metadata").unwrap();
    std::fs::write(&index_json, "existing index").unwrap();
    std::fs::write(&scoped_pkg_json, "existing scoped metadata").unwrap();

    moon_cmd(&dir)
        .args(["check", "main", "--target", "wasm-gc", "--release"])
        .assert()
        .success();
    assert_eq!(
        std::fs::read_to_string(&pkg_json).unwrap(),
        "existing metadata"
    );
    assert_eq!(
        std::fs::read_to_string(&index_json).unwrap(),
        "existing index"
    );
    assert_eq!(
        std::fs::read_to_string(&scoped_pkg_json).unwrap(),
        "existing scoped metadata"
    );
}

#[test]
fn test_failed_to_fill_whole_buffer() {
    // TODO: Do we really need to test about database corruption?!

    let dir = TestDir::new("hello");
    check(
        get_stderr(&dir, ["check", "--target", "wasm-gc"]),
        expect![[r#"
            Finished. moon: ran 2 tasks, now up to date
        "#]],
    );

    // corrupt the DB intentionally
    let moon_db_path = dir.join("./_build/.moon_db");
    if moon_db_path.exists() {
        std::fs::remove_file(&moon_db_path).unwrap();
    }
    std::fs::write(&moon_db_path, "").unwrap();

    let stderr = get_err_stderr(&dir, ["check", "--target", "wasm-gc"]);
    println!("stderr: {}", stderr);
    assert!(stderr.contains("failed to fill whole buffer"));
}

#[test]
fn test_trace_001() {
    let dir = TestDir::new("hello");
    let _ = get_stdout(&dir, ["build", "--trace"]);
    assert!(dir.join("trace.json").exists());
}

#[test]
fn no_main_just_init() {
    let dir = TestDir::new("no_main_just_init.in");
    get_stdout(&dir, ["build", "--target", "wasm-gc"]);
    let file = dir.join("_build/wasm-gc/debug/build/lib/lib.wasm");
    assert!(file.exists());

    let out = snapbox::cmd::Command::new(moonrun_bin())
        .current_dir(&dir)
        .args(["./_build/wasm-gc/debug/build/lib/lib.wasm"])
        .assert()
        .success()
        .get_output()
        .stdout
        .to_owned();

    check(
        std::str::from_utf8(&out).unwrap(),
        expect![[r#"
            I am in fn init { ... }
        "#]],
    );
}

#[test]
#[ignore = "platform-dependent behavior"]
fn test_strip_debug() {
    let dir = TestDir::new("strip_debug.in");

    check(
        get_stdout(&dir, ["build", "--dry-run"]),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/debug/build/lib/lib.core -pkg moon_new/lib -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -g -O0 -source-map
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg moon_new/main -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/debug/build/lib/lib.mi:lib -pkg-sources moon_new/main:./main -target wasm-gc -g -O0 -source-map
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/debug/build/lib/lib.core ./_build/wasm-gc/debug/build/main/main.core -main moon_new/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/main:./main -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -target wasm-gc -g -O0 -source-map
        "#]],
    );
    check(
        get_stdout(&dir, ["build", "--no-strip", "--dry-run"]),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/debug/build/lib/lib.core -pkg moon_new/lib -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -g -O0 -source-map -g
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg moon_new/main -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/debug/build/lib/lib.mi:lib -pkg-sources moon_new/main:./main -target wasm-gc -g -O0 -source-map -g
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/debug/build/lib/lib.core ./_build/wasm-gc/debug/build/main/main.core -main moon_new/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/main:./main -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -target wasm-gc -g -O0 -source-map -g
        "#]],
    );
    check(
        get_stdout(&dir, ["build", "--debug", "--strip", "--dry-run"]),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/debug/build/lib/lib.core -pkg moon_new/lib -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -g -O0 -source-map -O0 -source-map
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg moon_new/main -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/debug/build/lib/lib.mi:lib -pkg-sources moon_new/main:./main -target wasm-gc -g -O0 -source-map -O0 -source-map
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/debug/build/lib/lib.core ./_build/wasm-gc/debug/build/main/main.core -main moon_new/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/main:./main -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -target wasm-gc -g -O0 -source-map -O0 -source-map
        "#]],
    );
    check(
        get_stdout(&dir, ["build", "--debug", "--no-strip", "--dry-run"]),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/debug/build/lib/lib.core -pkg moon_new/lib -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -g -O0 -source-map
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg moon_new/main -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/debug/build/lib/lib.mi:lib -pkg-sources moon_new/main:./main -target wasm-gc -g -O0 -source-map
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/debug/build/lib/lib.core ./_build/wasm-gc/debug/build/main/main.core -main moon_new/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/main:./main -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -target wasm-gc -g -O0 -source-map
        "#]],
    );
    check(
        get_stdout(&dir, ["build", "--debug", "--dry-run"]),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/debug/build/lib/lib.core -pkg moon_new/lib -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -g -O0 -source-map
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg moon_new/main -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/debug/build/lib/lib.mi:lib -pkg-sources moon_new/main:./main -target wasm-gc -g -O0 -source-map
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/debug/build/lib/lib.core ./_build/wasm-gc/debug/build/main/main.core -main moon_new/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/main:./main -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -target wasm-gc -g -O0 -source-map
        "#]],
    );

    check(
        get_stdout(&dir, ["test", "--dry-run"]),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/debug/test/lib/lib.core -pkg moon_new/lib -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -g -O0 -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/debug/test/main/__generated_driver_for_blackbox_test.mbt --output-metadata ./_build/wasm-gc/debug/test/main/__blackbox_test_info.json --doctest-only ./main/main.mbt --target wasm-gc --pkg-name moon_new/main --async-runtime-package moonbitlang/core/async --driver-kind blackbox
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/test/main/main.core -pkg moon_new/main -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/debug/test/lib/lib.mi:lib -pkg-sources moon_new/main:./main -target wasm-gc -g -O0 -source-map
            moonc build-package ./_build/wasm-gc/debug/test/main/__generated_driver_for_blackbox_test.mbt -doctest-only ./main/main.mbt -o ./_build/wasm-gc/debug/test/main/main.blackbox_test.core -pkg moon_new/main_blackbox_test -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/debug/test/main/main.mi:main -i ./_build/wasm-gc/debug/test/lib/lib.mi:lib -pkg-sources moon_new/main_blackbox_test:./main -target wasm-gc -g -O0 -source-map -blackbox-test -include-doctests -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/debug/test/lib/lib.core ./_build/wasm-gc/debug/test/main/main.core ./_build/wasm-gc/debug/test/main/main.blackbox_test.core -main moon_new/main_blackbox_test -o ./_build/wasm-gc/debug/test/main/main.blackbox_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/main:./main -pkg-sources moon_new/main_blackbox_test:./main -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -g -O0 -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/debug/test/lib/__generated_driver_for_blackbox_test.mbt --output-metadata ./_build/wasm-gc/debug/test/lib/__blackbox_test_info.json --doctest-only ./lib/hello.mbt --target wasm-gc --pkg-name moon_new/lib --async-runtime-package moonbitlang/core/async --driver-kind blackbox
            moonc build-package ./_build/wasm-gc/debug/test/lib/__generated_driver_for_blackbox_test.mbt -doctest-only ./lib/hello.mbt -o ./_build/wasm-gc/debug/test/lib/lib.blackbox_test.core -pkg moon_new/lib_blackbox_test -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/debug/test/lib/lib.mi:lib -pkg-sources moon_new/lib_blackbox_test:./lib -target wasm-gc -g -O0 -source-map -blackbox-test -include-doctests -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/debug/test/lib/lib.core ./_build/wasm-gc/debug/test/lib/lib.blackbox_test.core -main moon_new/lib_blackbox_test -o ./_build/wasm-gc/debug/test/lib/lib.blackbox_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/lib_blackbox_test:./lib -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -g -O0 -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/debug/test/lib/__generated_driver_for_internal_test.mbt --output-metadata ./_build/wasm-gc/debug/test/lib/__internal_test_info.json ./lib/hello.mbt --target wasm-gc --pkg-name moon_new/lib --async-runtime-package moonbitlang/core/async --driver-kind internal
            moonc build-package ./lib/hello.mbt ./_build/wasm-gc/debug/test/lib/__generated_driver_for_internal_test.mbt -o ./_build/wasm-gc/debug/test/lib/lib.internal_test.core -pkg moon_new/lib -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -g -O0 -source-map -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/debug/test/lib/lib.internal_test.core -main moon_new/lib -o ./_build/wasm-gc/debug/test/lib/lib.internal_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -g -O0 -source-map
        "#]],
    );
    check(
        get_stdout(&dir, ["test", "--debug", "--dry-run"]),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/debug/test/lib/lib.core -pkg moon_new/lib -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -g -O0 -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/debug/test/main/__generated_driver_for_blackbox_test.mbt --output-metadata ./_build/wasm-gc/debug/test/main/__blackbox_test_info.json --doctest-only ./main/main.mbt --target wasm-gc --pkg-name moon_new/main --async-runtime-package moonbitlang/core/async --driver-kind blackbox
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/test/main/main.core -pkg moon_new/main -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/debug/test/lib/lib.mi:lib -pkg-sources moon_new/main:./main -target wasm-gc -g -O0 -source-map
            moonc build-package ./_build/wasm-gc/debug/test/main/__generated_driver_for_blackbox_test.mbt -doctest-only ./main/main.mbt -o ./_build/wasm-gc/debug/test/main/main.blackbox_test.core -pkg moon_new/main_blackbox_test -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/debug/test/main/main.mi:main -i ./_build/wasm-gc/debug/test/lib/lib.mi:lib -pkg-sources moon_new/main_blackbox_test:./main -target wasm-gc -g -O0 -source-map -blackbox-test -include-doctests -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/debug/test/lib/lib.core ./_build/wasm-gc/debug/test/main/main.core ./_build/wasm-gc/debug/test/main/main.blackbox_test.core -main moon_new/main_blackbox_test -o ./_build/wasm-gc/debug/test/main/main.blackbox_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/main:./main -pkg-sources moon_new/main_blackbox_test:./main -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -g -O0 -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/debug/test/lib/__generated_driver_for_blackbox_test.mbt --output-metadata ./_build/wasm-gc/debug/test/lib/__blackbox_test_info.json --doctest-only ./lib/hello.mbt --target wasm-gc --pkg-name moon_new/lib --async-runtime-package moonbitlang/core/async --driver-kind blackbox
            moonc build-package ./_build/wasm-gc/debug/test/lib/__generated_driver_for_blackbox_test.mbt -doctest-only ./lib/hello.mbt -o ./_build/wasm-gc/debug/test/lib/lib.blackbox_test.core -pkg moon_new/lib_blackbox_test -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/debug/test/lib/lib.mi:lib -pkg-sources moon_new/lib_blackbox_test:./lib -target wasm-gc -g -O0 -source-map -blackbox-test -include-doctests -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/debug/test/lib/lib.core ./_build/wasm-gc/debug/test/lib/lib.blackbox_test.core -main moon_new/lib_blackbox_test -o ./_build/wasm-gc/debug/test/lib/lib.blackbox_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/lib_blackbox_test:./lib -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -g -O0 -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/debug/test/lib/__generated_driver_for_internal_test.mbt --output-metadata ./_build/wasm-gc/debug/test/lib/__internal_test_info.json ./lib/hello.mbt --target wasm-gc --pkg-name moon_new/lib --async-runtime-package moonbitlang/core/async --driver-kind internal
            moonc build-package ./lib/hello.mbt ./_build/wasm-gc/debug/test/lib/__generated_driver_for_internal_test.mbt -o ./_build/wasm-gc/debug/test/lib/lib.internal_test.core -pkg moon_new/lib -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -g -O0 -source-map -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/debug/test/lib/lib.internal_test.core -main moon_new/lib -o ./_build/wasm-gc/debug/test/lib/lib.internal_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -g -O0 -source-map
        "#]],
    );
    check(
        get_stdout(&dir, ["test", "--release", "--dry-run"]),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/release/test/lib/lib.core -pkg moon_new/lib -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/release/test/main/__generated_driver_for_blackbox_test.mbt --output-metadata ./_build/wasm-gc/release/test/main/__blackbox_test_info.json --doctest-only ./main/main.mbt --target wasm-gc --pkg-name moon_new/main --async-runtime-package moonbitlang/core/async --driver-kind blackbox
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/release/test/main/main.core -pkg moon_new/main -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/release/test/lib/lib.mi:lib -pkg-sources moon_new/main:./main -target wasm-gc -source-map
            moonc build-package ./_build/wasm-gc/release/test/main/__generated_driver_for_blackbox_test.mbt -doctest-only ./main/main.mbt -o ./_build/wasm-gc/release/test/main/main.blackbox_test.core -pkg moon_new/main_blackbox_test -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/release/test/main/main.mi:main -i ./_build/wasm-gc/release/test/lib/lib.mi:lib -pkg-sources moon_new/main_blackbox_test:./main -target wasm-gc -source-map -blackbox-test -include-doctests -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/release/test/lib/lib.core ./_build/wasm-gc/release/test/main/main.core ./_build/wasm-gc/release/test/main/main.blackbox_test.core -main moon_new/main_blackbox_test -o ./_build/wasm-gc/release/test/main/main.blackbox_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/main:./main -pkg-sources moon_new/main_blackbox_test:./main -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/release/test/lib/__generated_driver_for_blackbox_test.mbt --output-metadata ./_build/wasm-gc/release/test/lib/__blackbox_test_info.json --doctest-only ./lib/hello.mbt --target wasm-gc --pkg-name moon_new/lib --async-runtime-package moonbitlang/core/async --driver-kind blackbox
            moonc build-package ./_build/wasm-gc/release/test/lib/__generated_driver_for_blackbox_test.mbt -doctest-only ./lib/hello.mbt -o ./_build/wasm-gc/release/test/lib/lib.blackbox_test.core -pkg moon_new/lib_blackbox_test -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/release/test/lib/lib.mi:lib -pkg-sources moon_new/lib_blackbox_test:./lib -target wasm-gc -source-map -blackbox-test -include-doctests -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/release/test/lib/lib.core ./_build/wasm-gc/release/test/lib/lib.blackbox_test.core -main moon_new/lib_blackbox_test -o ./_build/wasm-gc/release/test/lib/lib.blackbox_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/lib_blackbox_test:./lib -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/release/test/lib/__generated_driver_for_internal_test.mbt --output-metadata ./_build/wasm-gc/release/test/lib/__internal_test_info.json ./lib/hello.mbt --target wasm-gc --pkg-name moon_new/lib --async-runtime-package moonbitlang/core/async --driver-kind internal
            moonc build-package ./lib/hello.mbt ./_build/wasm-gc/release/test/lib/__generated_driver_for_internal_test.mbt -o ./_build/wasm-gc/release/test/lib/lib.internal_test.core -pkg moon_new/lib -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -source-map -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/release/test/lib/lib.internal_test.core -main moon_new/lib -o ./_build/wasm-gc/release/test/lib/lib.internal_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -source-map
        "#]],
    );
    check(
        get_stdout(&dir, ["test", "--release", "--no-strip", "--dry-run"]),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/release/test/lib/lib.core -pkg moon_new/lib -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -g -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/release/test/main/__generated_driver_for_blackbox_test.mbt --output-metadata ./_build/wasm-gc/release/test/main/__blackbox_test_info.json --doctest-only ./main/main.mbt --target wasm-gc --pkg-name moon_new/main --async-runtime-package moonbitlang/core/async --driver-kind blackbox
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/release/test/main/main.core -pkg moon_new/main -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/release/test/lib/lib.mi:lib -pkg-sources moon_new/main:./main -target wasm-gc -g -source-map
            moonc build-package ./_build/wasm-gc/release/test/main/__generated_driver_for_blackbox_test.mbt -doctest-only ./main/main.mbt -o ./_build/wasm-gc/release/test/main/main.blackbox_test.core -pkg moon_new/main_blackbox_test -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/release/test/main/main.mi:main -i ./_build/wasm-gc/release/test/lib/lib.mi:lib -pkg-sources moon_new/main_blackbox_test:./main -target wasm-gc -g -source-map -blackbox-test -include-doctests -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/release/test/lib/lib.core ./_build/wasm-gc/release/test/main/main.core ./_build/wasm-gc/release/test/main/main.blackbox_test.core -main moon_new/main_blackbox_test -o ./_build/wasm-gc/release/test/main/main.blackbox_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/main:./main -pkg-sources moon_new/main_blackbox_test:./main -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -g -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/release/test/lib/__generated_driver_for_blackbox_test.mbt --output-metadata ./_build/wasm-gc/release/test/lib/__blackbox_test_info.json --doctest-only ./lib/hello.mbt --target wasm-gc --pkg-name moon_new/lib --async-runtime-package moonbitlang/core/async --driver-kind blackbox
            moonc build-package ./_build/wasm-gc/release/test/lib/__generated_driver_for_blackbox_test.mbt -doctest-only ./lib/hello.mbt -o ./_build/wasm-gc/release/test/lib/lib.blackbox_test.core -pkg moon_new/lib_blackbox_test -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/release/test/lib/lib.mi:lib -pkg-sources moon_new/lib_blackbox_test:./lib -target wasm-gc -g -source-map -blackbox-test -include-doctests -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/release/test/lib/lib.core ./_build/wasm-gc/release/test/lib/lib.blackbox_test.core -main moon_new/lib_blackbox_test -o ./_build/wasm-gc/release/test/lib/lib.blackbox_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/lib_blackbox_test:./lib -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -g -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/release/test/lib/__generated_driver_for_internal_test.mbt --output-metadata ./_build/wasm-gc/release/test/lib/__internal_test_info.json ./lib/hello.mbt --target wasm-gc --pkg-name moon_new/lib --async-runtime-package moonbitlang/core/async --driver-kind internal
            moonc build-package ./lib/hello.mbt ./_build/wasm-gc/release/test/lib/__generated_driver_for_internal_test.mbt -o ./_build/wasm-gc/release/test/lib/lib.internal_test.core -pkg moon_new/lib -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -g -source-map -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/release/test/lib/lib.internal_test.core -main moon_new/lib -o ./_build/wasm-gc/release/test/lib/lib.internal_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -g -source-map
        "#]],
    );
    check(
        get_stdout(&dir, ["test", "--debug", "--no-strip", "--dry-run"]),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm-gc/debug/test/lib/lib.core -pkg moon_new/lib -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -g -O0 -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/debug/test/main/__generated_driver_for_blackbox_test.mbt --output-metadata ./_build/wasm-gc/debug/test/main/__blackbox_test_info.json --doctest-only ./main/main.mbt --target wasm-gc --pkg-name moon_new/main --async-runtime-package moonbitlang/core/async --driver-kind blackbox
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/test/main/main.core -pkg moon_new/main -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/debug/test/lib/lib.mi:lib -pkg-sources moon_new/main:./main -target wasm-gc -g -O0 -source-map
            moonc build-package ./_build/wasm-gc/debug/test/main/__generated_driver_for_blackbox_test.mbt -doctest-only ./main/main.mbt -o ./_build/wasm-gc/debug/test/main/main.blackbox_test.core -pkg moon_new/main_blackbox_test -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/debug/test/main/main.mi:main -i ./_build/wasm-gc/debug/test/lib/lib.mi:lib -pkg-sources moon_new/main_blackbox_test:./main -target wasm-gc -g -O0 -source-map -blackbox-test -include-doctests -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/debug/test/lib/lib.core ./_build/wasm-gc/debug/test/main/main.core ./_build/wasm-gc/debug/test/main/main.blackbox_test.core -main moon_new/main_blackbox_test -o ./_build/wasm-gc/debug/test/main/main.blackbox_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/main:./main -pkg-sources moon_new/main_blackbox_test:./main -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -g -O0 -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/debug/test/lib/__generated_driver_for_blackbox_test.mbt --output-metadata ./_build/wasm-gc/debug/test/lib/__blackbox_test_info.json --doctest-only ./lib/hello.mbt --target wasm-gc --pkg-name moon_new/lib --async-runtime-package moonbitlang/core/async --driver-kind blackbox
            moonc build-package ./_build/wasm-gc/debug/test/lib/__generated_driver_for_blackbox_test.mbt -doctest-only ./lib/hello.mbt -o ./_build/wasm-gc/debug/test/lib/lib.blackbox_test.core -pkg moon_new/lib_blackbox_test -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -i ./_build/wasm-gc/debug/test/lib/lib.mi:lib -pkg-sources moon_new/lib_blackbox_test:./lib -target wasm-gc -g -O0 -source-map -blackbox-test -include-doctests -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/debug/test/lib/lib.core ./_build/wasm-gc/debug/test/lib/lib.blackbox_test.core -main moon_new/lib_blackbox_test -o ./_build/wasm-gc/debug/test/lib/lib.blackbox_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moon_new/lib_blackbox_test:./lib -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -g -O0 -source-map
            moon generate-test-driver --output-driver ./_build/wasm-gc/debug/test/lib/__generated_driver_for_internal_test.mbt --output-metadata ./_build/wasm-gc/debug/test/lib/__internal_test_info.json ./lib/hello.mbt --target wasm-gc --pkg-name moon_new/lib --async-runtime-package moonbitlang/core/async --driver-kind internal
            moonc build-package ./lib/hello.mbt ./_build/wasm-gc/debug/test/lib/__generated_driver_for_internal_test.mbt -o ./_build/wasm-gc/debug/test/lib/lib.internal_test.core -pkg moon_new/lib -is-main -std-path $MOON_HOME/lib/core/_build/wasm-gc/release/bundle -pkg-sources moon_new/lib:./lib -target wasm-gc -g -O0 -source-map -no-mi -test-mode
            moonc link-core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/abort/abort.core $MOON_HOME/lib/core/_build/wasm-gc/release/bundle/core.core ./_build/wasm-gc/debug/test/lib/lib.internal_test.core -main moon_new/lib -o ./_build/wasm-gc/debug/test/lib/lib.internal_test.wasm -test-mode -pkg-sources moon_new/lib:./lib -pkg-sources moonbitlang/core:$MOON_HOME/lib/core -exported_functions moonbit_test_driver_internal_execute,moonbit_test_driver_finish -target wasm-gc -g -O0 -source-map
        "#]],
    );
}

#[test]
fn test_exports_in_native_backend() {
    let dir = TestDir::new("native_exports.in");
    let _ = get_stdout_with_envs(
        &dir,
        ["build", "--target", "native", "--release"],
        [("MOON_COMPRESSED_C", "0")],
    );
    assert!(
        !dir.join(BUILD_DIR)
            .join("native")
            .join("release")
            .join("build")
            .join("lib")
            .join("lib.c")
            .exists()
    );
    let lib2_c = read(
        dir.join(BUILD_DIR)
            .join("native")
            .join("release")
            .join("build")
            .join("lib2")
            .join("lib2.c"),
    );
    assert!(lib2_c.contains("_M0FP38username5hello4lib25hello()"));

    // alias not works
    let lib3_c = read(
        dir.join(BUILD_DIR)
            .join("native")
            .join("release")
            .join("build")
            .join("lib3")
            .join("lib3.c"),
    );
    assert!(lib3_c.contains("_M0FP38username5hello4lib35hello()"));
}

#[test]
fn test_diag_source_map_remaps_generated_sources() {
    // A tiny DSL source is remapped from
    // generated `main.mbt` back to `toy.src`.
    let dir = TestDir::new("diag_loc_map_small.in");
    check(
        get_err_stderr(&dir, ["check"]),
        expect![[r#"
            Error: [4014]
               ╭─[ $ROOT/toy.src:2:7 ]
               │
             2 │ print "hello"
               │       ───┬───  
               │          ╰───── Expr Type Mismatch
                    has type : String
                    wanted   : Int
            ───╯
            Failed with 0 warnings, 1 errors.
            Error: failed when checking project
        "#]],
    );
}

#[test]
fn test_dont_link_third_party() {
    let dir = TestDir::new("dont_link_third_party.in");
    let moon_home = tempfile::tempdir().unwrap();
    let files = [
        "moon.mod",
        "src/main/moon.pkg",
        "src/main/main.mbt",
        "src/lib/moon.pkg",
        "src/lib/hello.mbt",
        "src/lib/hello_test.mbt",
    ]
    .map(|path| {
        (
            path,
            std::fs::read(dir.join("third_party").join(path)).unwrap(),
        )
    });
    cache_registry_package(moon_home.path(), "username/third_party", "0.2.0", &files);

    check(
        get_stdout_with_envs(
            &dir,
            ["build", "--target", "wasm-gc", "--dry-run", "--sort-input"],
            [("MOON_HOME", moon_home.path())],
        ),
        expect![[r#"
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg hello/main -pkg-type executable -i '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources hello/main:./main -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc link-core '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_TOOLCHAIN_ROOT/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/build/main/main.core -main hello/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_TOOLCHAIN_ROOT/lib/core' -target wasm-gc -g -O0 -source-map
        "#]],
    );
}

#[test]
fn test_no_warn_deps() {
    let dir = TestDir::new("no_warn_deps.in");

    let moon_home = tempfile::tempdir().unwrap();
    let files = [
        "moon.mod",
        "lib/moon.pkg",
        "lib/hello.mbt",
        "main/moon.pkg",
        "main/main.mbt",
    ]
    .map(|path| (path, std::fs::read(dir.join("deps.in").join(path)).unwrap()));
    cache_registry_package(moon_home.path(), "username/flash", "0.1.0", &files);

    check(
        get_stderr_with_envs(
            &dir,
            ["-C", "user.in", "check"],
            [("MOON_HOME", moon_home.path())],
        ),
        expect![[r#"
            Using cached username/flash@0.1.0
            Finished. moon: ran 7 tasks, now up to date
        "#]],
    );
    check(
        get_stderr_with_envs(
            &dir,
            ["-C", "user.in", "check", "--deny-warn"],
            [("MOON_HOME", moon_home.path())],
        ),
        expect![[r#"
            Finished. moon: ran 5 tasks, now up to date
        "#]],
    );
    moon_cmd(&dir)
        .args(["-C", "user.in", "build"])
        .env("MOON_HOME", moon_home.path())
        .envs(wasm_separate_compilation::WHOLE_PROGRAM)
        .assert()
        .success()
        .stderr_eq("Finished. moon: ran 3 tasks, now up to date\n");
}
