use super::*;

#[test]
fn test_empty_name() {
    let dir = TestDir::new("packages/empty_name");
    let err = get_err_stderr(&dir, ["check"]);
    println!("Error output:\n{}", err);
    assert!(err.contains("`name` should not be empty"));
}

#[test]
fn test_error_duplicate_alias() {
    let dir = TestDir::new("packages/error_duplicate_alias");
    // Disabling the blackbox self-import warning cannot permit two written bindings.
    let out = get_err_stderr(&dir, ["check", "--warn-list=-29"]);
    assert!(
        out.contains("[E4192] Error: Conflicting import alias"),
        "{out}"
    );
}

#[test]
fn side_effect_imports_run_each_initializer_without_unused_warnings() {
    // Given two libraries imported only for their initialization. An unused
    // package warning in main would be a compilation error.
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/init\"\n").unwrap();
    // First is also a dependency of second, so it must initialize once and first.
    for (name, imports) in [
        ("first", ""),
        ("second", r#"import { "test/init/first" @_ }"#),
    ] {
        std::fs::create_dir(dir.join(name)).unwrap();
        std::fs::write(dir.join(format!("{name}/moon.pkg")), imports).unwrap();
        std::fs::write(
            dir.join(format!("{name}/init.mbt")),
            format!("fn init {{ println(\"{name}\") }}\n"),
        )
        .unwrap();
    }
    let manifest = r#"pkgtype(kind: "executable")
warnings = "@unused_package"
import { "test/init/first" @_, "test/init/second" @_ }
"#;
    std::fs::write(dir.join("moon.pkg"), manifest).unwrap();
    std::fs::write(dir.join("main.mbt"), "fn main { println(\"main\") }\n").unwrap();

    // When the WasmGC executable runs, both initializers execute before main.
    moon_cmd(&dir)
        .args(["run", ".", "--target", "wasm-gc", "--release"])
        .assert()
        .success()
        .stdout_eq("first\nsecond\nmain\n")
        .stderr_eq("");

    // With only the second import changed to a named one, only it is unused.
    std::fs::write(
        dir.join("moon.pkg"),
        manifest.replace(r#""test/init/second" @_"#, r#""test/init/second""#),
    )
    .unwrap();
    moon_cmd(&dir)
        .args([
            "check",
            ".",
            "--target",
            "wasm-gc",
            "--no-render",
            "--quiet",
        ])
        .assert()
        .failure()
        .stdout_eq(snapbox::str![[r#"
[..]moon.pkg:3:32-3:50 [E0029] Error Warning (unused_package): Unused package 'test/init/second'

"#]]);
}

#[test]
fn side_effect_imports_preserve_implicit_interfaces_for_test_drivers() {
    // Generated test drivers need both interfaces even when the manifest
    // declares only side-effect imports and the test has an empty body.
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), r#"name = "test/implicit""#).unwrap();
    std::fs::write(
        dir.join("moon.pkg"),
        r#"import { "moonbitlang/core/builtin" @_, "moonbitlang/core/prelude" @_ }"#,
    )
    .unwrap();
    std::fs::write(dir.join("lib.mbt"), r#"test "empty" { () }"#).unwrap();

    moon_cmd(&dir)
        .args(["test", "--target", "wasm-gc"])
        .assert()
        .success()
        .stdout_eq("Total tests: 1, passed: 1, failed: 0.\n")
        .stderr_eq("");
}

#[test]
fn test_import_all_with_named_alias_dry_run() {
    let dir = TestDir::new("packages/import_all_with_named_alias");
    let out = get_stdout(&dir, ["build", "--target", "wasm-gc", "--dry-run"]);
    assert!(
        out.contains("./_build/wasm-gc/debug/build/dep/dep.mi:*dep"),
        "{out}"
    );
}

#[test]
fn test_import_all_with_named_alias_conflicts_with_alias() {
    let dir = TestDir::new("packages/import_all_with_named_alias_conflict");
    let out = get_err_stderr(&dir, ["check", "--dry-run"]);
    assert!(out.contains("same alias 'dep'"), "{out}");
}

#[test]
fn test_import_all_with_named_alias_blackbox_self_alias_rewrite() {
    let dir = TestDir::new("packages/import_all_with_named_alias");
    let out = get_stdout(&dir, ["test", "lib", "--target", "wasm-gc", "--dry-run"]);
    assert!(
        out.contains(
            "./_build/wasm-gc/debug/test/dep/dep.mi:*test/import_all_with_named_alias/dep"
        ),
        "{out}"
    );
}

#[test]
fn test_core_order() {
    let dir = TestDir::new("packages/core_order");
    check(
        get_stdout(&dir, ["build", "--target", "wasm-gc", "--dry-run"]),
        expect![[r#"
            moonc build-package ./T/t.mbt -o ./_build/wasm-gc/debug/build/T/T.core -pkg lijunchen/hello/T -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources lijunchen/hello/T:./T -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc build-package ./B/b.mbt -o ./_build/wasm-gc/debug/build/B/B.core -pkg lijunchen/hello/B -pkg-type library -i ./_build/wasm-gc/debug/build/T/T.mi:T -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources lijunchen/hello/B:./B -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc build-package ./A/a.mbt -o ./_build/wasm-gc/debug/build/A/A.core -pkg lijunchen/hello/A -pkg-type library -i ./_build/wasm-gc/debug/build/T/T.mi:T -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources lijunchen/hello/A:./A -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc build-package ./main/main.mbt -o ./_build/wasm-gc/debug/build/main/main.core -pkg lijunchen/hello/main -pkg-type executable -i ./_build/wasm-gc/debug/build/A/A.mi:A -i ./_build/wasm-gc/debug/build/B/B.mi:B -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.mi:prelude' -pkg-sources lijunchen/hello/main:./main -target wasm-gc -g -O0 -source-map -workspace-path . -all-pkgs ./_build/wasm-gc/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm-gc/release/bundle/prelude/prelude.core' ./_build/wasm-gc/debug/build/T/T.core ./_build/wasm-gc/debug/build/A/A.core ./_build/wasm-gc/debug/build/B/B.core ./_build/wasm-gc/debug/build/main/main.core -main lijunchen/hello/main -o ./_build/wasm-gc/debug/build/main/main.wasm -pkg-sources lijunchen/hello/T:./T -pkg-sources lijunchen/hello/A:./A -pkg-sources lijunchen/hello/B:./B -pkg-sources lijunchen/hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm-gc -g -O0 -source-map
        "#]],
    );
}
