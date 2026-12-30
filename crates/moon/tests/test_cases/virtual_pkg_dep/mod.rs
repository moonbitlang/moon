use super::*;

#[test]
fn test_indirect_depend_virtual() {
    let dir = TestDir::new("virtual_pkg_dep/indirect_depend_virtual");
    // Omit native toolchain commands and their MSVC environment because they
    // are platform dependent. Use `--release` so `link-core` uses the same
    // generated-C target across hosts while verifying virtual-package wiring.
    let dry_run = get_stdout(
        &dir,
        [
            "run",
            "src/main",
            "--target",
            "native",
            "--release",
            "--dry-run",
        ],
    )
    .lines()
    .filter(|line| {
        !(line.contains("cc")
            || line.contains("cl.exe")
            || line.contains("dsymutil")
            || line.contains("libruntime")
            || *line == "  env:"
            || line.starts_with("    LIB=")
            || line.starts_with("    PATH=")
            || line.starts_with("    INCLUDE="))
    })
    .collect::<Vec<_>>()
    .join("\n");

    snapbox::assert_data_eq!(
        dry_run,
        snapbox::str![[r#"
moonc build-interface ./src/virtual/pkg.mbti -o ./_build/native/release/build/virtual/virtual.mi -i '$MOON_HOME/lib/core/_build/native/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/native/release/bundle/prelude/prelude.mi:prelude' -pkg indirect_depend_virtual/virtual -pkg-sources indirect_depend_virtual/virtual:./src/virtual -virtual -error-format json
moonc build-package ./src/middle/p.mbt -o ./_build/native/release/build/middle/middle.core -pkg indirect_depend_virtual/middle -pkg-type library -i '$MOON_HOME/lib/core/_build/native/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/native/release/bundle/prelude/prelude.mi:prelude' -i ./_build/native/release/build/virtual/virtual.mi:virtual -pkg-sources indirect_depend_virtual/middle:./src/middle -target native -workspace-path . -all-pkgs ./_build/native/release/build/all_pkgs.json
moonc build-package ./src/main/main.mbt -o ./_build/native/release/build/main/main.core -pkg indirect_depend_virtual/main -pkg-type executable -i ./_build/native/release/build/middle/middle.mi:middle -i '$MOON_HOME/lib/core/_build/native/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/native/release/bundle/prelude/prelude.mi:prelude' -i ./_build/native/release/build/virtual/virtual.mi:virtual -pkg-sources indirect_depend_virtual/main:./src/main -target native -workspace-path . -all-pkgs ./_build/native/release/build/all_pkgs.json
moonc build-package ./src/impl/p.mbt -o ./_build/native/release/build/impl/impl.core -pkg indirect_depend_virtual/impl -pkg-type library -i '$MOON_HOME/lib/core/_build/native/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/native/release/bundle/prelude/prelude.mi:prelude' -pkg-sources indirect_depend_virtual/impl:./src/impl -target native -check-mi ./_build/native/release/build/virtual/virtual.mi -impl-virtual -pkg-sources indirect_depend_virtual/virtual:./src/virtual -workspace-path . -all-pkgs ./_build/native/release/build/all_pkgs.json
moonc link-core '$MOON_HOME/lib/core/_build/native/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/internal/cancellable_queue/cancellable_queue.core' '$MOON_HOME/lib/core/_build/native/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/native/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/native/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/native/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/native/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/native/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/native/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/native/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/native/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/native/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/native/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/native/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/native/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/aqueue/aqueue.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/cond_var/cond_var.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/external_loop_integration/external_loop_integration.core' '$MOON_HOME/lib/core/_build/native/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/internal/c_buffer/c_buffer.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/internal/env_util/env_util.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/internal/errno_util/errno_util.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/os_error/os_error.core' '$MOON_HOME/lib/core/_build/native/release/bundle/internal/os_string/os_string.core' '$MOON_HOME/lib/core/_build/native/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/internal/fd_util/fd_util.core' '$MOON_HOME/lib/core/_build/native/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/native/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/native/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/internal/event_loop/event_loop.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/semaphore/semaphore.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/async.core' '$MOON_HOME/lib/core/_build/native/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/runtime_internal/runtime_internal.core' '$MOON_HOME/lib/core/_build/native/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/native/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/native/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/native/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/native/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/native/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/native/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/native/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/native/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/native/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/native/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/native/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/native/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/native/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/native/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/native/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/native/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/native/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/native/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/native/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/native/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/native/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/native/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/native/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/native/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/native/release/bundle/prelude/prelude.core' ./_build/native/release/build/impl/impl.core ./_build/native/release/build/middle/middle.core ./_build/native/release/build/main/main.core -main indirect_depend_virtual/main -o ./_build/native/release/build/main/main.c.zst -pkg-sources indirect_depend_virtual/impl:./src/impl -pkg-sources indirect_depend_virtual/middle:./src/middle -pkg-sources indirect_depend_virtual/main:./src/main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target native
./_build/native/release/build/main/main[..]
"#]],
    );
    check(
        get_stdout(&dir, ["run", "src/main", "--target", "native"]),
        expect![[r#"
            43
            45
        "#]],
    );
}
