use super::*;

const PREFERRED_TARGET_CONFLICT_WARNING: &str = "Multiple local modules specify different preferred targets; pass `--target` to choose one explicitly";

#[test]
fn test_target_backend_cli_wiring_smoke() {
    let dir = TestDir::new("target_backend");
    check(
        get_stdout(&dir, ["build", "--dry-run"]),
        expect![[r#"
            moonc build-package ./lib/hello.mbt -o ./_build/wasm/debug/build/lib/lib.core -pkg hello/lib -pkg-type library -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.mi:prelude' -pkg-sources hello/lib:./lib -target wasm -g -O0 -workspace-path . -all-pkgs ./_build/wasm/debug/build/all_pkgs.json
            moonc build-package ./main/main.mbt -o ./_build/wasm/debug/build/main/main.core -pkg hello/main -pkg-type executable -i ./_build/wasm/debug/build/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.mi:prelude' -pkg-sources hello/main:./main -target wasm -g -O0 -workspace-path . -all-pkgs ./_build/wasm/debug/build/all_pkgs.json
            moonc link-core '$MOON_HOME/lib/core/_build/wasm/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/cancellable_queue/cancellable_queue.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/aqueue/aqueue.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/cond_var/cond_var.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/external_loop_integration/external_loop_integration.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/c_buffer/c_buffer.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/env_util/env_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/errno_util/errno_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/os_error/os_error.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/fd_util/fd_util.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/encoding/utf16/utf16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/internal/os_string/os_string.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/internal/event_loop/event_loop.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/semaphore/semaphore.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/async.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/runtime_internal/runtime_internal.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/wasm/release/bundle/prelude/prelude.core' ./_build/wasm/debug/build/lib/lib.core ./_build/wasm/debug/build/main/main.core -main hello/main -o ./_build/wasm/debug/build/main/main.wasm -pkg-sources hello/lib:./lib -pkg-sources hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target wasm -g -O0 -wasi
        "#]],
    );
    moon_cmd(&dir)
        .args(["run", "main", "--dry-run", "--target", "js"])
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
moonc build-package ./lib/hello.mbt -o ./_build/js/debug/build/lib/lib.core -pkg hello/lib -pkg-type library -i '$MOON_HOME/lib/core/_build/js/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/js/release/bundle/prelude/prelude.mi:prelude' -pkg-sources hello/lib:./lib -target js -g -O0 -source-map -workspace-path . -all-pkgs ./_build/js/debug/build/all_pkgs.json
moonc build-package ./main/main.mbt -o ./_build/js/debug/build/main/main.core -pkg hello/main -pkg-type executable -i ./_build/js/debug/build/lib/lib.mi:lib -i '$MOON_HOME/lib/core/_build/js/release/bundle/builtin/builtin.mi:moonbitlang/core/builtin' -i '$MOON_HOME/lib/core/_build/js/release/bundle/prelude/prelude.mi:prelude' -pkg-sources hello/main:./main -target js -g -O0 -source-map -workspace-path . -all-pkgs ./_build/js/debug/build/all_pkgs.json
moonc link-core '$MOON_HOME/lib/core/_build/js/release/bundle/builtin/builtin.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/internal/cancellable_queue/cancellable_queue.core' '$MOON_HOME/lib/core/_build/js/release/bundle/float/float.core' '$MOON_HOME/lib/core/_build/js/release/bundle/int16/int16.core' '$MOON_HOME/lib/core/_build/js/release/bundle/buffer/buffer.core' '$MOON_HOME/lib/core/_build/js/release/bundle/double/double.core' '$MOON_HOME/lib/core/_build/js/release/bundle/uint64/uint64.core' '$MOON_HOME/lib/core/_build/js/release/bundle/internal/strconv/strconv.core' '$MOON_HOME/lib/core/_build/js/release/bundle/lexbuf/lexbuf.core' '$MOON_HOME/lib/core/_build/js/release/bundle/simd/simd.core' '$MOON_HOME/lib/core/_build/js/release/bundle/json/json.core' '$MOON_HOME/lib/core/_build/js/release/bundle/debug/debug.core' '$MOON_HOME/lib/core/_build/js/release/bundle/test/test.core' '$MOON_HOME/lib/core/_build/js/release/bundle/deque/deque.core' '$MOON_HOME/lib/core/_build/js/release/bundle/set/set.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/internal/coroutine/coroutine.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/aqueue/aqueue.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/cond_var/cond_var.core' '$MOON_HOME/lib/core/_build/js/release/bundle/env/env.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/internal/event_loop/event_loop.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/semaphore/semaphore.core' '$MOON_HOME/lib/core/_build/js/release/bundle/cmp/cmp.core' '$MOON_HOME/lib/core/_build/js/release/bundle/ref/ref.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/async.core' '$MOON_HOME/lib/core/_build/js/release/bundle/encoding/utf8/utf8.core' '$MOON_HOME/lib/core/_build/js/release/bundle/int/int.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/io/io.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/types/types.core' '$MOON_HOME/lib/core/_build/js/release/bundle/async/stdio/stdio.core' '$MOON_HOME/lib/core/_build/js/release/bundle/char/char.core' '$MOON_HOME/lib/core/_build/js/release/bundle/uint/uint.core' '$MOON_HOME/lib/core/_build/js/release/bundle/uint16/uint16.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bigint/bigint.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/shared_types/byte_set/byte_set.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/js/release/bundle/hashmap/hashmap.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/js/release/bundle/bytes/bytes.core' '$MOON_HOME/lib/core/_build/js/release/bundle/lazy/lazy.core' '$MOON_HOME/lib/core/_build/js/release/bundle/random/internal/random_source/random_source.core' '$MOON_HOME/lib/core/_build/js/release/bundle/random/random.core' '$MOON_HOME/lib/core/_build/js/release/bundle/math/math.core' '$MOON_HOME/lib/core/_build/js/release/bundle/math/complex/complex.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/shared_types/rechar_set/rechar_set.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/shared_types/shared_types.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/ast/ast.core' '$MOON_HOME/lib/core/_build/js/release/bundle/sorted_set/sorted_set.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/symbol_map/symbol_map.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_engine/regex_engine.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/internal/regex_parser/regex_parser.core' '$MOON_HOME/lib/core/_build/js/release/bundle/string/string.core' '$MOON_HOME/lib/core/_build/js/release/bundle/prelude/prelude.core' ./_build/js/debug/build/lib/lib.core ./_build/js/debug/build/main/main.core -main hello/main -o ./_build/js/debug/build/main/main.js -pkg-sources hello/lib:./lib -pkg-sources hello/main:./main -pkg-sources 'moonbitlang/core:$MOON_HOME/lib/core' -target js -g -O0 -source-map
[..]node[..] --enable-source-maps ./_build/js/debug/build/main/main.js

"#]],
        );
}

fn assert_contains_and_absent(output: &str, present: &[&str], absent: &[&str]) {
    for needle in present {
        assert!(
            output.contains(needle),
            "expected output to contain `{needle}`, got:\n{output}"
        );
    }
    for needle in absent {
        assert!(
            !output.contains(needle),
            "expected output to not contain `{needle}`, got:\n{output}"
        );
    }
}

fn assert_preferred_target_conflict_warning(stderr: &str) {
    assert!(
        stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {stderr}"
    );
}

fn assert_conflicting_workspace_preferred_targets_default_to_wasm(
    command: &str,
    stdout: &str,
    stderr: &str,
) {
    assert_preferred_target_conflict_warning(stderr);
    assert_contains_and_absent(
        stdout,
        &["./_build/wasm/", "-target wasm"],
        &[
            "./js_preferred/src/lib/extra.js.mbt",
            "./js_preferred/src/lib/extra.wasm-gc.mbt",
            "./native_preferred/src/lib/extra.native.mbt",
            "./native_preferred/src/lib/extra.wasm-gc.mbt",
        ],
    );
    assert!(
        stdout.contains("./js_preferred/src/lib/lib.mbt"),
        "{command} output did not include js_preferred sources:\n{stdout}"
    );
    assert!(
        stdout.contains("./native_preferred/src/lib/lib.mbt"),
        "{command} output did not include native_preferred sources:\n{stdout}"
    );
}

fn assert_conflicting_workspace_preferred_targets_build_uses_module_backends(
    stdout: &str,
    stderr: &str,
) {
    assert!(
        !stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {stderr}"
    );
    assert_contains_and_absent(
        stdout,
        &[
            "./_build/js/",
            "./_build/native/",
            "-target js",
            "-target native",
            "./js_preferred/src/lib/extra.js.mbt",
            "./native_preferred/src/lib/extra.native.mbt",
        ],
        &["./_build/wasm-gc/", "-target wasm-gc"],
    );
}

#[test]
fn test_mixed_backend_explicit_selection_rejects_unsupported_backend() {
    let dir = Fixture::readonly("mixed_backend_local_dep.in");

    let check_err = get_err_stderr(&dir, ["check", "server", "--target", "js", "--dry-run"]);
    assert!(
        check_err.contains("Package 'mixed/localdep/server' does not support target backend 'js'")
    );
    assert!(check_err.contains("Supported backends: [native]"));
}

#[test]
fn test_mixed_backend_explicit_multi_path_selection_filters_unsupported_packages() {
    let dir = Fixture::readonly("mixed_backend_local_dep.in");

    let check_out = get_stdout(
        &dir,
        [
            "check",
            "web",
            "server",
            "--target",
            "js",
            "--dry-run",
            "--sort-input",
        ],
    );
    assert_contains_and_absent(
        &check_out,
        &[
            "./shared/shared.mbt",
            "./web/main.mbt",
            "./deps/jsdep/lib/lib.mbt",
        ],
        &["./server/main.mbt", "./deps/nativedep/lib/lib.mbt"],
    );

    let build_out = get_stdout(
        &dir,
        [
            "build",
            "web",
            "server",
            "--target",
            "js",
            "--dry-run",
            "--sort-input",
        ],
    );
    assert_contains_and_absent(
        &build_out,
        &[
            "./shared/shared.mbt",
            "./web/main.mbt",
            "./deps/jsdep/lib/lib.mbt",
        ],
        &["./server/main.mbt", "./deps/nativedep/lib/lib.mbt"],
    );
}

#[test]
fn test_mixed_backend_explicit_multi_path_selection_warns_only_in_verbose_mode() {
    let dir = Fixture::readonly("mixed_backend_local_dep.in");

    let stderr = get_stderr(
        &dir,
        [
            "check",
            "web",
            "server",
            "--target",
            "js",
            "--dry-run",
            "--verbose",
        ],
    );
    assert!(
        stderr.contains("skipping path `server`"),
        "stderr: {stderr}"
    );
    assert!(stderr.contains("mixed/localdep/server"), "stderr: {stderr}");

    let stderr = get_stderr(
        &dir,
        ["check", "web", "server", "--target", "js", "--dry-run"],
    );
    assert!(
        !stderr.contains("skipping path `server`"),
        "stderr: {stderr}"
    );
}

#[test]
fn test_moon_build_package_selection_uses_user_log_policy() {
    let dir = Fixture::readonly("supported_targets_empty.in");
    let assert = moon_cmd(&dir)
        .args([
            "build",
            "lib",
            "never",
            "--verbose",
            "--target",
            "wasm-gc",
            "--dry-run",
        ])
        .assert()
        .success();
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr);
    let message = "skipping path `never` because package `supported/empty/never` does not support target backend `wasm-gc`. Supported backends: []";

    assert!(
        stderr.lines().any(|line| line == message),
        "stderr: {stderr}"
    );
    assert!(
        !stderr.contains(&format!("Info: {message}")),
        "stderr: {stderr}"
    );

    let stderr = get_stderr(
        &dir,
        ["build", "lib", "never", "--target", "wasm-gc", "--dry-run"],
    );
    assert!(!stderr.contains(message), "stderr: {stderr}");
}

#[test]
fn test_moon_build_package_selection_preserves_warning_labels() {
    let dir = Fixture::readonly("hello");

    moon_cmd(&dir)
        .args([
            "build",
            "--package",
            "moonbitlang/core/array",
            "--dry-run",
        ])
        .assert()
        .success()
        .stderr_eq(snapbox::str![[r#"
Warning: Package 'moonbitlang/core/array' matched by name 'moonbitlang/core/array' is not in the main module, it may not be accessible.

"#]]);
}

#[test]
fn test_mixed_backend_split_check_keeps_single_package_patch_file_rule() {
    let dir = Fixture::readonly("mixed_backend_local_dep.in");

    let stderr = get_err_stderr(
        &dir,
        [
            "check",
            "web",
            "server",
            "--patch-file",
            "patch.json",
            "--dry-run",
        ],
    );
    assert!(
        stderr.contains("`--patch-file` requires the selector to resolve to a single package"),
        "stderr: {stderr}"
    );
}

#[test]
fn test_mixed_backend_run_info_bundle_are_target_aware() {
    let dir = TestDir::new("mixed_backend_local_dep.in");

    let info_js = get_stdout(&dir, ["info", "--target", "js"]);
    assert!(!dir.join("shared").join(MBTI_GENERATED).exists());
    assert!(!dir.join("web").join(MBTI_GENERATED).exists());
    assert!(!dir.join("server").join(MBTI_GENERATED).exists());
    assert!(info_js.contains(
        "Package mixed/localdep/shared has requested interfaces different from canonical backend"
    ));
    assert!(info_js.contains("pub fn shared_banner() -> String"));
    assert!(info_js.contains("pub fn web_banner() -> String"));

    let info_native = get_stdout(&dir, ["info", "--target", "native"]);
    assert!(!dir.join("shared").join(MBTI_GENERATED).exists());
    assert!(!dir.join("web").join(MBTI_GENERATED).exists());
    assert!(!dir.join("server").join(MBTI_GENERATED).exists());
    assert!(info_native.contains(
        "Package mixed/localdep/shared has requested interfaces different from canonical backend"
    ));
    assert!(info_native.contains("pub fn shared_banner() -> String"));
    assert!(info_native.contains("pub fn server_banner() -> String"));

    let info_both = get_stdout(&dir, ["info", "--target", "js,native"]);
    assert!(!dir.join("shared").join(MBTI_GENERATED).exists());
    assert!(!dir.join("web").join(MBTI_GENERATED).exists());
    assert!(!dir.join("server").join(MBTI_GENERATED).exists());
    assert!(info_both.contains(
        "Package mixed/localdep/shared has requested interfaces different from canonical backend"
    ));
    assert!(info_both.contains("pub fn shared_banner() -> String"));
    assert!(info_both.contains("pub fn web_banner() -> String"));
    assert!(info_both.contains("pub fn server_banner() -> String"));

    let bundle_js = get_stdout(
        &dir,
        ["bundle", "--target", "js", "--dry-run", "--sort-input"],
    );
    assert_contains_and_absent(
        &bundle_js,
        &[
            "./shared/shared.mbt",
            "./web/main.mbt",
            "./deps/jsdep/lib/lib.mbt",
            "./deps/unuseddep/lib/lib.mbt",
        ],
        &["./server/main.mbt", "./deps/nativedep/lib/lib.mbt"],
    );

    let bundle_native = get_stdout(
        &dir,
        ["bundle", "--target", "native", "--dry-run", "--sort-input"],
    );
    assert_contains_and_absent(
        &bundle_native,
        &[
            "./shared/shared.mbt",
            "./server/main.mbt",
            "./deps/nativedep/lib/lib.mbt",
            "./deps/unuseddep/lib/lib.mbt",
        ],
        &["./web/main.mbt", "./deps/jsdep/lib/lib.mbt"],
    );
}

#[test]
fn test_build_conflicting_workspace_preferred_targets_do_not_warn() {
    let dir = Fixture::readonly("workspace_conflicting_preferred_targets.in");

    let default_stderr = get_stderr(&dir, ["build", "--dry-run", "--sort-input"]);
    assert!(
        !default_stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {default_stderr}"
    );

    let explicit_stderr = get_stderr(
        &dir,
        ["build", "--target", "js", "--dry-run", "--sort-input"],
    );
    assert!(
        !explicit_stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {explicit_stderr}"
    );
}

#[test]
fn test_build_without_target_respects_module_preferred_targets() {
    let dir = TestDir::new("workspace_conflicting_preferred_targets.in");

    let stdout = get_stdout(&dir, ["build", "--dry-run", "--sort-input"]);
    let stderr = get_stderr(&dir, ["build", "--dry-run", "--sort-input"]);
    assert_conflicting_workspace_preferred_targets_build_uses_module_backends(&stdout, &stderr);
}

#[test]
fn test_build_paths_split_by_module_preferred_targets() {
    let dir = TestDir::new("workspace_conflicting_preferred_targets.in");

    let stdout = get_stdout(
        &dir,
        [
            "build",
            "js_preferred/src/lib",
            "native_preferred/src/lib",
            "--dry-run",
            "--sort-input",
        ],
    );
    let stderr = get_stderr(
        &dir,
        [
            "build",
            "js_preferred/src/lib",
            "native_preferred/src/lib",
            "--dry-run",
            "--sort-input",
        ],
    );
    assert_conflicting_workspace_preferred_targets_build_uses_module_backends(&stdout, &stderr);
}

#[test]
fn test_supported_targets_empty_list_is_never_selected() {
    let dir = Fixture::readonly("supported_targets_empty.in");

    let explicit_err = get_err_stderr(&dir, ["check", "never", "--target", "js", "--dry-run"]);
    assert!(
        explicit_err
            .contains("Package 'supported/empty/never' does not support target backend 'js'")
    );
    assert!(explicit_err.contains("Supported backends: []"));
}

#[test]
fn test_moon_info_verbose_unsupported_path_is_bare_stderr() {
    let dir = TestDir::new("supported_targets_empty.in");
    let assert = moon_cmd(&dir)
        .args(["info", "lib", "never", "--verbose", "--target", "wasm-gc"])
        .assert()
        .success()
        .stdout_eq("");
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr);
    let message = "skipping path `never` because package `supported/empty/never` does not support target backend `wasm-gc`. Supported backends: []";

    assert!(
        stderr.lines().any(|line| line == message),
        "stderr: {stderr}"
    );
    assert!(
        !stderr.contains(&format!("Info: {message}")),
        "stderr: {stderr}"
    );
}

#[test]
fn test_moon_info_quiet_keeps_command_result_and_suppresses_user_log() {
    let dir = TestDir::new("mixed_backend_local_dep.in");
    let assert = moon_cmd(&dir)
        .args(["info", "--target", "js", "--quiet"])
        .assert()
        .success()
        .stderr_eq("");
    let stdout = String::from_utf8_lossy(&assert.get_output().stdout);

    assert!(
        stdout.contains(
            "Package mixed/localdep/shared has requested interfaces different from canonical backend"
        ),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("pub fn shared_banner() -> String"),
        "stdout: {stdout}"
    );
}

#[test]
fn test_module_supported_targets_intersects_package_supported_targets() {
    let dir = Fixture::readonly("supported_targets_module_intersection.in");

    let js_err = get_err_stderr(&dir, ["check", "lib", "--target", "js", "--dry-run"]);
    assert!(
        js_err.contains(
            "Package 'supported/mod-intersection/lib' does not support target backend 'js'"
        )
    );

    let wasm_err = get_err_stderr(&dir, ["check", "lib", "--target", "wasm", "--dry-run"]);
    assert!(wasm_err.contains(
        "Package 'supported/mod-intersection/lib' does not support target backend 'wasm'"
    ));
}

#[test]
fn test_packages_json_contains_computed_supported_targets() {
    let dir = TestDir::new("supported_targets_module_intersection.in");

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["check", "--target", "wasm-gc", "--sort-input"])
        .assert()
        .success();

    let packages_json: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(scoped_packages_json_path(&dir, "wasm-gc", "debug")).unwrap(),
    )
    .unwrap();
    let packages = packages_json["packages"].as_array().unwrap();

    let lib = packages.iter().find(|pkg| pkg["rel"] == "lib").unwrap();
    assert_eq!(
        lib["supported-targets"],
        serde_json::json!(["WasmGC", "Native", "LLVM"])
    );

    let main = packages.iter().find(|pkg| pkg["rel"] == "main").unwrap();
    assert_eq!(
        main["supported-targets"],
        serde_json::json!(["Wasm", "WasmGC", "Native", "LLVM"])
    );
}

#[test]
fn test_supported_targets_transitive_mismatch_fails_fast() {
    let dir = Fixture::readonly("supported_targets_transitive_mismatch.in");

    let check_err = get_err_stderr(&dir, ["check", "--target", "js", "--dry-run"]);
    assert!(check_err.contains("Failed to calculate build plan"));
    assert!(check_err.contains("failed to run check for target"));
    assert!(check_err.contains("incompatible with the dependency graph"));
    assert!(check_err.contains("'supported/mismatch/main' requires 'supported/mismatch/lib'"));
    assert!(check_err.contains("requires 'supported/mismatch/lib'"));
    assert!(check_err.contains("active dependency graph does not support this backend"));

    let build_err = get_err_stderr(&dir, ["build", "--target", "js", "--dry-run"]);
    assert!(build_err.contains("incompatible with the dependency graph"));
    assert!(build_err.contains("'supported/mismatch/main' requires 'supported/mismatch/lib'"));
    assert!(build_err.contains("requires 'supported/mismatch/lib'"));
    assert!(build_err.contains("active dependency graph does not support this backend"));

    let run_err = get_err_stderr(&dir, ["run", "main", "--target", "js", "--dry-run"]);
    assert!(run_err.contains("incompatible with the dependency graph"));
    assert!(run_err.contains("'supported/mismatch/main' requires 'supported/mismatch/lib'"));
    assert!(run_err.contains("requires 'supported/mismatch/lib'"));
    assert!(run_err.contains("active dependency graph does not support this backend"));
}

#[test]
fn test_run_conflicting_workspace_preferred_targets_uses_selected_module_backend() {
    let dir = TestDir::new("workspace_conflicting_run_preferred_targets.in");

    let js_stdout = get_stdout(
        &dir,
        ["run", "js_preferred/src/main", "--dry-run", "--sort-input"],
    );
    let js_stderr = get_stderr(
        &dir,
        ["run", "js_preferred/src/main", "--dry-run", "--sort-input"],
    );
    assert!(
        !js_stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {js_stderr}"
    );
    assert_contains_and_absent(
        &js_stdout,
        &["./_build/js/", "-target js"],
        &["./_build/wasm-gc/", "./_build/native/", "-target wasm-gc"],
    );

    let native_stdout = get_stdout(
        &dir,
        [
            "run",
            "native_preferred/src/main",
            "--dry-run",
            "--sort-input",
        ],
    );
    let native_stderr = get_stderr(
        &dir,
        [
            "run",
            "native_preferred/src/main",
            "--dry-run",
            "--sort-input",
        ],
    );
    assert!(
        !native_stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {native_stderr}"
    );
    assert_contains_and_absent(
        &native_stdout,
        &["./_build/native/", "-target native"],
        &["./_build/wasm-gc/", "./_build/js/", "-target wasm-gc"],
    );
}

#[test]
fn test_run_without_module_preference_ignores_unrelated_module_preference() {
    let dir = TestDir::new("workspace_run_default_target_with_unrelated_preference.in");

    let stdout = get_stdout(&dir, ["run", "app/src/main", "--dry-run", "--sort-input"]);

    assert_contains_and_absent(
        &stdout,
        &["./_build/wasm/", "-target wasm"],
        &["./_build/js/", "-target js"],
    );
}

#[test]
fn test_supported_targets_virtual_root_dep_mismatch_fails_fast() {
    let dir = Fixture::readonly("supported_targets_virtual_root_mismatch.in");

    let check_err = get_err_stderr(&dir, ["check", "virtual", "--target", "js", "--dry-run"]);
    assert!(check_err.contains("incompatible with the dependency graph"));
    assert!(
        check_err
            .contains("'supported/virtual-root/virtual' requires 'supported/virtual-root/lib'")
    );
    assert!(check_err.contains("active dependency graph does not support this backend"));

    let build_err = get_err_stderr(&dir, ["build", "virtual", "--target", "js", "--dry-run"]);
    assert!(build_err.contains("incompatible with the dependency graph"));
    assert!(
        build_err
            .contains("'supported/virtual-root/virtual' requires 'supported/virtual-root/lib'")
    );
    assert!(build_err.contains("active dependency graph does not support this backend"));
}

#[test]
fn test_check_skips_unrealizable_test_targets_when_source_supports_backend() {
    let dir = Fixture::readonly("supported_targets_test_target_mismatch.in");

    let check_out = get_stdout(
        &dir,
        ["check", "--target", "js", "--dry-run", "--sort-input"],
    );
    assert_contains_and_absent(
        &check_out,
        &["./lib/lib.mbt"],
        &["./lib/lib_test.mbt", "./lib/lib_wbtest.mbt"],
    );
}

#[test]
fn test_test_skips_unrealizable_test_targets_when_source_supports_backend() {
    let dir = Fixture::readonly("supported_targets_test_target_mismatch.in");

    let test_out = get_stdout(&dir, ["test", "--target", "js", "-v", "--no-parallelize"]);
    assert_contains_and_absent(
        &test_out,
        &["inline js test", "Total tests: 1, passed: 1, failed: 0."],
        &["blackbox should be skipped", "whitebox should be skipped"],
    );
}

#[test]
fn test_test_reports_backend_incompatible_test_targets_as_info() {
    let dir = Fixture::readonly("supported_targets_test_target_unrealizable.in");

    let stderr = get_stderr(&dir, ["test", "--target", "js", "-v", "--no-parallelize"]);
    assert!(stderr.contains("Skipping whitebox tests for package"));
    assert!(stderr.contains("Skipping blackbox tests for package"));
    assert!(stderr.contains("supported/test-target-unrealizable/lib"));
    assert!(stderr.contains("its active dependency graph does not support this backend"));
    assert!(!stderr.contains("Warning: Skipping"));
}

#[test]
fn test_check_skips_backend_mismatched_tests_as_info() {
    // Empty and nonempty cross-backend intersections both mean only that this
    // backend cannot run the tests. Neither case should produce a warning.
    for fixture in [
        "supported_targets_test_target_mismatch.in",
        "supported_targets_test_target_unrealizable.in",
    ] {
        let dir = Fixture::readonly(fixture);
        let stderr = get_stderr(&dir, ["check", "--target", "js", "--dry-run"]);
        assert!(!stderr.contains("Skipping"), "{stderr}");

        let verbose_stderr = get_stderr(&dir, ["check", "--target", "js", "--dry-run", "-v"]);
        assert!(verbose_stderr.contains("Skipping whitebox tests for package"));
        assert!(verbose_stderr.contains("Skipping blackbox tests for package"));
        assert!(
            verbose_stderr.contains("its active dependency graph does not support this backend")
        );
        assert!(!verbose_stderr.contains("Warning: Skipping"));
        assert!(!verbose_stderr.contains("Info: Skipping"));
    }
}

#[test]
fn test_missing_supported_targets_root_warns_when_dep_declares() {
    let dir = Fixture::readonly("supported_targets_missing_root_warning.in");
    let stderr = get_stderr(&dir, ["check", "--target", "js", "--dry-run"]);
    assert!(stderr.contains("does not declare `supported_targets`"));
    assert!(stderr.contains("supported/missing-root/main"));
    assert!(stderr.contains("supported/missing-root/lib"));
}

#[test]
fn test_import_and_supported_targets_warnings_are_local_only() {
    let dir = TestDir::new("supported_targets_legacy_warning.in");
    let moon_home = tempfile::tempdir().unwrap();
    // The registry wrapper imports another `lib` with explicit target support.
    // This triggers both the implicit blackbox alias collision and the missing
    // supported_targets warning when the wrapper is built as a project root.
    let files = ["moon.mod", "wrapper/lib/moon.pkg", "lib/moon.pkg"]
        .map(|path| (path, std::fs::read(dir.join("dep").join(path)).unwrap()));
    cache_registry_package(moon_home.path(), "local/jsdep", "0.1.0", &files);
    moon_cmd(&dir)
        .env("MOON_HOME", moon_home.path())
        .args(["check", "--target", "js", "--dry-run"])
        .assert()
        .success()
        .stderr_eq(snapbox::str![[r#"
Using cached local/jsdep@0.1.0
Warning: `options("supported-targets": ...)` in `moon.pkg` is deprecated. Please use `supported_targets = ...` instead.
Warning: Package `mixed/localdep/web` uses legacy array syntax for `supported_targets`; use expression syntax like `<backend>` instead

"#]]);
}

#[test]
fn test_check_conflicting_workspace_preferred_targets_do_not_warn() {
    let dir = Fixture::readonly("workspace_conflicting_preferred_targets.in");

    let default_stderr = get_stderr(&dir, ["check", "--dry-run", "--sort-input"]);
    assert!(
        !default_stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {default_stderr}"
    );

    let explicit_stderr = get_stderr(
        &dir,
        ["check", "--target", "js", "--dry-run", "--sort-input"],
    );
    assert!(
        !explicit_stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {explicit_stderr}"
    );
}

#[test]
fn test_check_without_target_respects_module_preferred_targets() {
    let dir = TestDir::new("workspace_conflicting_preferred_targets.in");

    let stdout = get_stdout(&dir, ["check", "--dry-run", "--sort-input"]);
    let stderr = get_stderr(&dir, ["check", "--dry-run", "--sort-input"]);
    assert!(
        !stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {stderr}"
    );
    assert_contains_and_absent(
        &stdout,
        &[
            "./_build/js/",
            "./_build/native/",
            "-target js",
            "-target native",
            "./js_preferred/src/lib/extra.js.mbt",
            "./native_preferred/src/lib/extra.native.mbt",
        ],
        &[
            "./_build/wasm-gc/",
            "-target wasm-gc",
            "./js_preferred/src/lib/extra.wasm-gc.mbt",
            "./native_preferred/src/lib/extra.wasm-gc.mbt",
        ],
    );
}

#[test]
fn test_check_paths_split_by_module_preferred_targets() {
    let dir = TestDir::new("workspace_conflicting_preferred_targets.in");

    let stdout = get_stdout(
        &dir,
        [
            "check",
            "js_preferred/src/lib",
            "native_preferred/src/lib",
            "--dry-run",
            "--sort-input",
        ],
    );
    assert_contains_and_absent(
        &stdout,
        &[
            "./_build/js/",
            "./_build/native/",
            "-target js",
            "-target native",
            "./js_preferred/src/lib/extra.js.mbt",
            "./native_preferred/src/lib/extra.native.mbt",
        ],
        &["./_build/wasm-gc/", "-target wasm-gc"],
    );
}

#[test]
fn test_check_publishes_backend_scoped_packages_json() {
    let dir = TestDir::new("workspace_conflicting_preferred_targets.in");

    get_stdout(&dir, ["check", "--sort-input"]);
    let packages_selector: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(packages_selector_path(&dir)).unwrap())
            .unwrap();
    let packages_index: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(packages_index_path(&dir)).unwrap()).unwrap();
    let js_packages_json: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(scoped_packages_json_path(&dir, "js", "debug")).unwrap(),
    )
    .unwrap();
    let native_packages_json: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(scoped_packages_json_path(&dir, "native", "debug")).unwrap(),
    )
    .unwrap();

    assert_eq!(
        packages_selector,
        serde_json::json!({
            "backend": "native",
            "opt_level": "debug"
        })
    );
    assert_eq!(packages_index, serde_json::json!(["js", "native"]));
    assert_eq!(js_packages_json["backend"], serde_json::json!("js"));
    assert_eq!(native_packages_json["backend"], serde_json::json!("native"));
    assert_eq!(js_packages_json["opt_level"], serde_json::json!("debug"));
    assert_eq!(
        native_packages_json["opt_level"],
        serde_json::json!("debug")
    );
}

#[test]
fn test_conflicting_workspace_preferred_targets_default_to_wasm_across_other_commands() {
    let dir = TestDir::new("workspace_conflicting_preferred_targets.in");
    let commands = [("bundle", &["bundle", "--dry-run", "--sort-input"][..])];

    for (command, args) in commands {
        let stdout = get_stdout(&dir, args.iter().copied());
        let stderr = get_stderr(&dir, args.iter().copied());
        assert_conflicting_workspace_preferred_targets_default_to_wasm(command, &stdout, &stderr);
    }
}

#[test]
fn test_test_conflicting_workspace_preferred_targets_do_not_warn() {
    let dir = Fixture::readonly("workspace_conflicting_preferred_targets.in");

    let default_stderr = get_stderr(&dir, ["test", "--dry-run", "--sort-input"]);
    assert!(
        !default_stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {default_stderr}"
    );

    let explicit_stderr = get_stderr(
        &dir,
        ["test", "--target", "js", "--dry-run", "--sort-input"],
    );
    assert!(
        !explicit_stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {explicit_stderr}"
    );
}

#[test]
fn test_bench_conflicting_workspace_preferred_targets_do_not_warn() {
    let dir = Fixture::readonly("workspace_conflicting_preferred_targets.in");

    let default_stderr = get_stderr(&dir, ["bench", "--dry-run", "--sort-input"]);
    assert!(
        !default_stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {default_stderr}"
    );

    let explicit_stderr = get_stderr(
        &dir,
        ["bench", "--target", "js", "--dry-run", "--sort-input"],
    );
    assert!(
        !explicit_stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {explicit_stderr}"
    );
}

#[test]
fn test_bench_without_target_respects_module_preferred_targets() {
    let dir = TestDir::new("workspace_conflicting_preferred_targets.in");

    let stdout = get_stdout(&dir, ["bench", "--dry-run", "--sort-input"]);
    let stderr = get_stderr(&dir, ["bench", "--dry-run", "--sort-input"]);
    assert!(
        !stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {stderr}"
    );
    assert_contains_and_absent(
        &stdout,
        &[
            "./_build/js/",
            "./_build/native/",
            "-target js",
            "-target native",
            "./js_preferred/src/lib/extra.js.mbt",
            "./native_preferred/src/lib/extra.native.mbt",
        ],
        &[
            "./_build/wasm-gc/",
            "-target wasm-gc",
            "./js_preferred/src/lib/extra.wasm-gc.mbt",
            "./native_preferred/src/lib/extra.wasm-gc.mbt",
        ],
    );
}

#[test]
fn test_test_without_target_respects_module_preferred_targets() {
    let dir = TestDir::new("workspace_conflicting_preferred_targets.in");

    let stdout = get_stdout(&dir, ["test", "--dry-run", "--sort-input"]);
    let stderr = get_stderr(&dir, ["test", "--dry-run", "--sort-input"]);
    assert!(
        !stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {stderr}"
    );
    assert_contains_and_absent(
        &stdout,
        &[
            "./_build/js/",
            "./_build/native/",
            "-target js",
            "-target native",
            "./js_preferred/src/lib/extra.js.mbt",
            "./native_preferred/src/lib/extra.native.mbt",
        ],
        &[
            "./_build/wasm-gc/",
            "-target wasm-gc",
            "./js_preferred/src/lib/extra.wasm-gc.mbt",
            "./native_preferred/src/lib/extra.wasm-gc.mbt",
        ],
    );
}

#[test]
fn test_test_split_package_selection_keeps_multi_package_file_guard() {
    let dir = Fixture::readonly("workspace_conflicting_preferred_targets.in");

    let stderr = get_err_stderr(
        &dir,
        [
            "test",
            "-p",
            "workspace/js_preferred/lib",
            "workspace/native_preferred/lib",
            "--file",
            "lib.mbt",
            "--dry-run",
        ],
    );

    assert!(
        stderr.contains("Cannot filter by file or index when multiple packages are specified."),
        "stderr: {stderr}"
    );
}

#[test]
fn test_test_paths_split_by_module_preferred_targets() {
    let dir = TestDir::new("workspace_conflicting_preferred_targets.in");

    let stdout = get_stdout(
        &dir,
        [
            "test",
            "js_preferred/src/lib",
            "native_preferred/src/lib",
            "--dry-run",
            "--sort-input",
        ],
    );
    assert_contains_and_absent(
        &stdout,
        &[
            "./_build/js/",
            "./_build/native/",
            "-target js",
            "-target native",
            "./js_preferred/src/lib/extra.js.mbt",
            "./native_preferred/src/lib/extra.native.mbt",
        ],
        &["./_build/wasm-gc/", "-target wasm-gc"],
    );
}

#[test]
fn test_info_without_target_respects_module_preferred_targets() {
    let dir = TestDir::new("workspace_conflicting_preferred_targets.in");

    let stderr = get_stderr(&dir, ["info"]);
    assert!(
        !stderr.contains(PREFERRED_TARGET_CONFLICT_WARNING),
        "stderr: {stderr}"
    );

    let js_mbti =
        std::fs::read_to_string(dir.join("js_preferred/src/lib").join(MBTI_GENERATED)).unwrap();
    assert_contains_and_absent(
        &js_mbti,
        &["pub fn js_value() -> Int", "pub fn js_extra() -> Int"],
        &["js_wasm_gc_extra", "native_extra", "native_wasm_gc_extra"],
    );

    let native_mbti =
        std::fs::read_to_string(dir.join("native_preferred/src/lib").join(MBTI_GENERATED)).unwrap();
    assert_contains_and_absent(
        &native_mbti,
        &[
            "pub fn native_value() -> Int",
            "pub fn native_extra() -> Int",
        ],
        &["native_wasm_gc_extra", "js_extra", "js_wasm_gc_extra"],
    );
}

#[test]
fn test_info_paths_split_by_module_preferred_targets() {
    let dir = TestDir::new("workspace_conflicting_preferred_targets.in");

    get_stdout(
        &dir,
        ["info", "js_preferred/src/lib", "native_preferred/src/lib"],
    );

    let js_mbti =
        std::fs::read_to_string(dir.join("js_preferred/src/lib").join(MBTI_GENERATED)).unwrap();
    assert_contains_and_absent(
        &js_mbti,
        &["pub fn js_value() -> Int", "pub fn js_extra() -> Int"],
        &["js_wasm_gc_extra", "native_extra", "native_wasm_gc_extra"],
    );

    let native_mbti =
        std::fs::read_to_string(dir.join("native_preferred/src/lib").join(MBTI_GENERATED)).unwrap();
    assert_contains_and_absent(
        &native_mbti,
        &[
            "pub fn native_value() -> Int",
            "pub fn native_extra() -> Int",
        ],
        &["native_wasm_gc_extra", "js_extra", "js_wasm_gc_extra"],
    );
}
