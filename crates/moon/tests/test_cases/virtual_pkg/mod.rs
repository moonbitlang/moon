use super::*;

#[test]
fn test_virtual_pkg() {
    let dir = TestDir::new("virtual_pkg.in");

    let virtual_pkg = dir.join("virtual");

    check(
        get_stdout(
            &virtual_pkg,
            ["run", "--target", "wasm-gc", "main", "--dry-run"],
        ),
        expect![[r#"
            moonc build-interface ./lib3/pkg.mbti -o ./_build/wasm-gc/debug/build/lib3/lib3.mi -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg username/hello/lib3 -pkg-sources username/hello/lib3:./lib3 -virtual -error-format json
            moonc build-interface ./lib1/pkg.mbti -o ./_build/wasm-gc/debug/build/lib1/lib1.mi -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg username/hello/lib1 -pkg-sources username/hello/lib1:./lib1 -virtual -error-format json
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg username/hello/main -pkg-type executable -i ./_build/wasm-gc/debug/build/lib1/lib1.mi:lib1 -i ./_build/wasm-gc/debug/build/lib3/lib3.mi:lib3 -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/main:./main -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc build-package ./lib4/hello.mbt -o ./_build/wasm-gc/debug/build/lib4/lib4.core -pkg username/hello/lib4 -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/lib4:./lib4 -target wasm-gc -g -O0 -source-map -check-mi ./_build/wasm-gc/debug/build/lib3/lib3.mi -impl-virtual -pkg-sources username/hello/lib3:./lib3 -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc build-package ./dummy_lib/hello.mbt -o ./_build/wasm-gc/debug/build/dummy_lib/dummy_lib.core -pkg username/hello/dummy_lib -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/dummy_lib:./dummy_lib -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc build-package ./lib2/hello.mbt -o ./_build/wasm-gc/debug/build/lib2/lib2.core -pkg username/hello/lib2 -pkg-type library -i ./_build/wasm-gc/debug/build/dummy_lib/dummy_lib.mi:dummy_lib -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources username/hello/lib2:./lib2 -target wasm-gc -g -O0 -source-map -check-mi ./_build/wasm-gc/debug/build/lib1/lib1.mi -impl-virtual -pkg-sources username/hello/lib1:./lib1 -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/build/dummy_lib/dummy_lib.core ./_build/wasm-gc/debug/build/lib2/lib2.core ./_build/wasm-gc/debug/build/lib4/lib4.core ./_build/wasm-gc/debug/build/main/main.core -main username/hello/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources username/hello/dummy_lib:./dummy_lib -pkg-sources username/hello/lib2:./lib2 -pkg-sources username/hello/lib4:./lib4 -pkg-sources username/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm-gc -g -O0 -source-map
            '$MOONRUN_OVERRIDE' ./_build/wasm-gc/debug/build/main/main.wasm --
        "#]],
    );
    check(
        get_stdout(&virtual_pkg, ["run", "--target", "wasm-gc", "main"]),
        expect![[r#"
            another impl for f1 in lib2: 1
            another impl for f2 in lib2: 2
            another impl for f3 in lib4
        "#]],
    );
    check(
        get_stdout(
            &virtual_pkg,
            ["test", "--target", "wasm-gc", "--no-parallelize"],
        ),
        expect![[r#"
            bb test
            default impl for f1 in lib1: 1
            another impl for f3 in lib4
            internal test
            default impl for f1 in lib1: 1
            another impl for f3 in lib4
            wb test
            default impl for f1 in lib1: 1
            another impl for f3 in lib4
            Total tests: 3, passed: 3, failed: 0.
        "#]],
    );

    let user = dir.join("user");
    check(
        get_stdout(&user, ["run", "--target", "wasm-gc", "main"]),
        expect![[r#"
            user impl for f1 in lib: 1
            user impl for f2 in lib: 2
            another impl for f3 in lib4
        "#]],
    );
    check(
        get_err_stdout(&user, ["test", "--no-parallelize"])
            .lines()
            .take(19)
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
        expect![[r#"
            bb test
            default impl for f1 in lib1: 1
            another impl for f3 in lib4
            internal test
            default impl for f1 in lib1: 1
            another impl for f3 in lib4
            wb test
            default impl for f1 in lib1: 1
            another impl for f3 in lib4
            bb test
            default impl for f1 in lib1: 1
            another impl for f3 in lib4
            internal test
            default impl for f1 in lib1: 1
            another impl for f3 in lib4
            wb test
            default impl for f1 in lib1: 1
            another impl for f3 in lib4
            [username/xxx] test lib2/hello_test.mbt:2 (#0) failed: Error
        "#]],
    );
}

#[test]
fn test_virtual_pkg_err() {
    let dir = TestDir::new("virtual_pkg.in");

    let err = dir.join("err");
    let content = get_err_stderr(&err, ["check"]);
    println!("Error output:\n{}", content);
    assert!(content.contains("$ROOT/lib1/pkg.mbti:5:1"));
    assert!(content.contains("$ROOT/lib1/pkg.mbti:3:1"));

    // moon build will not build default impl for lib1 if no pkg depend on this default impl
    // so here just report error for missing impl for f2(diy impl in lib2), no report error for missing impl for f1(default impl in lib1)
    check(
        get_err_stderr(&err, ["build"]),
        expect![[r#"
            Error: [4159]
               ╭─[ $ROOT/lib1/pkg.mbti:5:1 ]
               │
             5 │ fn f2(String) -> Unit
               │ ──────────┬──────────  
               │           ╰──────────── Missing implementation for function f2.
            ───╯
            Failed with 0 warnings, 1 errors.
            Error: failed when building project
        "#]],
    );
}
