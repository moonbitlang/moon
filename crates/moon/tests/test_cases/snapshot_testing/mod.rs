use super::*;

fn normalize_test_output(output: &str) -> String {
    let parts: Vec<&str> = output.split("\n\n").collect();

    // Last part is usually the summary "Total tests: ..."
    let (blocks, summary) = if parts.last().is_some_and(|p| p.contains("Total tests:")) {
        (&parts[..parts.len() - 1], parts.last().unwrap())
    } else {
        (&parts[..], &"")
    };

    // Sort the test failure blocks
    let mut sorted_blocks: Vec<&str> = blocks.to_vec();
    sorted_blocks.sort();

    // Reconstruct
    let mut result = sorted_blocks.join("\n\n");
    if !summary.is_empty() {
        result.push_str("\n\n");
        result.push_str(summary);
    }

    result
}

#[test]
fn test_snapshot_test_target_js() {
    let dir = Fixture::copied("snapshot_testing.in");
    let output = get_err_stdout(
        &dir,
        ["test", "--target", "js", "--sort-input", "--no-parallelize"],
    );
    let normalized_output = normalize_test_output(&output);
    check(
        &normalized_output,
        expect![[r#"
            [username/hello] test lib/hello.mbt:10 ("test snapshot 1") failed
            expect test failed at $ROOT/src/lib/hello.mbt:14:3
            Diff: (- expected, + actual)
            ----
            +hello
            +snapshot
            +testing
            ----

            [username/hello] test lib/hello.mbt:17 ("test inspect 2") failed
            expect test failed at $ROOT/src/lib/hello.mbt:18:3-18:15
            Diff: (- expected, + actual)
            ----
            +c
            ----

            [username/hello] test lib/hello.mbt:22 ("test snapshot 2") failed
            expect test failed at $ROOT/src/lib/hello.mbt:26:3
            Diff: (- expected, + actual)
            ----
            +should
            +be
            +work
            ----

            [username/hello] test lib/hello.mbt:5 ("test inspect 1") failed
            expect test failed at $ROOT/src/lib/hello.mbt:6:3-6:15
            Diff: (- expected, + actual)
            ----
            +a
            ----

            [username/hello] test lib/hello_test.mbt:7 ("snapshot in blackbox test") failed
            expect test failed at $ROOT/src/lib/hello_test.mbt:9:3
            Diff: (- expected, + actual)
            ----
            +Hello, world!
            ----

            Total tests: 6, passed: 1, failed: 5.
        "#]],
    );
    // I'm not sure whether `moon test` should generate `package.json` in the _build directory
    // assert!(dir.join("_build/js/debug/test/package.json").exists());
    let output = get_stdout(
        &dir,
        [
            "test",
            "--target",
            "js",
            "-u",
            "--sort-input",
            "--no-parallelize",
        ],
    );

    assert!(output.contains("Total tests: 6, passed: 6, failed: 0."));

    check(
        read(dir.join("src/lib/hello.mbt")),
        expect![[r#"
            pub fn hello() -> String {
              "Hello, world!"
            }

            test "test inspect 1" {
              inspect("a", content=(#|a
              ))
              inspect("b", content=(#|b
              ))
            }

            test "test snapshot 1" (it : @test.Test) {
              it.writeln("hello")
              it.writeln("snapshot")
              it.writeln("testing")
              it.snapshot(filename="001.txt")
            }

            test "test inspect 2" {
              inspect("c", content=(#|c
              ))
              inspect("d", content=(#|d
              ))
            }

            test "test snapshot 2" (it : @test.Test) {
              it.writeln("should")
              it.writeln("be")
              it.writeln("work")
              it.snapshot(filename="002.txt")
            }
        "#]],
    );
    check(
        read(dir.join("src/lib/__snapshot__/001.txt")),
        expect![[r#"
        hello
        snapshot
        testing
    "#]],
    );
    check(
        read(dir.join("src/lib/__snapshot__/002.txt")),
        expect![[r#"
        should
        be
        work
    "#]],
    );
    check(
        read(dir.join("src/lib/__snapshot__/003.txt")),
        expect!["Hello, world!"],
    );
}

#[test]
fn test_snapshot_test() {
    let dir = Fixture::copied("snapshot_testing.in");
    let output = get_err_stdout(&dir, ["test", "--sort-input", "--no-parallelize"]);
    let normalized_output = normalize_test_output(&output);
    check(
        &normalized_output,
        expect![[r#"
            [username/hello] test lib/hello.mbt:10 ("test snapshot 1") failed
            expect test failed at $ROOT/src/lib/hello.mbt:14:3
            Diff: (- expected, + actual)
            ----
            +hello
            +snapshot
            +testing
            ----

            [username/hello] test lib/hello.mbt:17 ("test inspect 2") failed
            expect test failed at $ROOT/src/lib/hello.mbt:18:3-18:15
            Diff: (- expected, + actual)
            ----
            +c
            ----

            [username/hello] test lib/hello.mbt:22 ("test snapshot 2") failed
            expect test failed at $ROOT/src/lib/hello.mbt:26:3
            Diff: (- expected, + actual)
            ----
            +should
            +be
            +work
            ----

            [username/hello] test lib/hello.mbt:5 ("test inspect 1") failed
            expect test failed at $ROOT/src/lib/hello.mbt:6:3-6:15
            Diff: (- expected, + actual)
            ----
            +a
            ----

            [username/hello] test lib/hello_test.mbt:7 ("snapshot in blackbox test") failed
            expect test failed at $ROOT/src/lib/hello_test.mbt:9:3
            Diff: (- expected, + actual)
            ----
            +Hello, world!
            ----

            Total tests: 6, passed: 1, failed: 5.
        "#]],
    );

    let output_native = get_err_stdout(
        &dir,
        [
            "test",
            "--sort-input",
            "--no-parallelize",
            "--target",
            "native",
        ],
    );
    let normalized_output_native = normalize_test_output(&output_native);
    check(
        &normalized_output_native,
        expect![[r#"
            [username/hello] test lib/hello.mbt:10 ("test snapshot 1") failed
            expect test failed at $ROOT/src/lib/hello.mbt:14:3
            Diff: (- expected, + actual)
            ----
            +hello
            +snapshot
            +testing
            ----

            [username/hello] test lib/hello.mbt:17 ("test inspect 2") failed
            expect test failed at $ROOT/src/lib/hello.mbt:18:3-18:15
            Diff: (- expected, + actual)
            ----
            +c
            ----

            [username/hello] test lib/hello.mbt:22 ("test snapshot 2") failed
            expect test failed at $ROOT/src/lib/hello.mbt:26:3
            Diff: (- expected, + actual)
            ----
            +should
            +be
            +work
            ----

            [username/hello] test lib/hello.mbt:5 ("test inspect 1") failed
            expect test failed at $ROOT/src/lib/hello.mbt:6:3-6:15
            Diff: (- expected, + actual)
            ----
            +a
            ----

            [username/hello] test lib/hello_test.mbt:7 ("snapshot in blackbox test") failed
            expect test failed at $ROOT/src/lib/hello_test.mbt:9:3
            Diff: (- expected, + actual)
            ----
            +Hello, world!
            ----

            Total tests: 6, passed: 1, failed: 5.
        "#]],
    );

    let update_output = get_stdout(&dir, ["test", "-u", "--no-parallelize"]);
    assert!(update_output.contains("Total tests: 6, passed: 6, failed: 0."));

    check(
        read(dir.join("src/lib/hello.mbt")),
        expect![[r#"
            pub fn hello() -> String {
              "Hello, world!"
            }

            test "test inspect 1" {
              inspect("a", content=(#|a
              ))
              inspect("b", content=(#|b
              ))
            }

            test "test snapshot 1" (it : @test.Test) {
              it.writeln("hello")
              it.writeln("snapshot")
              it.writeln("testing")
              it.snapshot(filename="001.txt")
            }

            test "test inspect 2" {
              inspect("c", content=(#|c
              ))
              inspect("d", content=(#|d
              ))
            }

            test "test snapshot 2" (it : @test.Test) {
              it.writeln("should")
              it.writeln("be")
              it.writeln("work")
              it.snapshot(filename="002.txt")
            }
        "#]],
    );
    check(
        read(dir.join("src/lib/__snapshot__/001.txt")),
        expect![[r#"
        hello
        snapshot
        testing
    "#]],
    );
    check(
        read(dir.join("src/lib/__snapshot__/002.txt")),
        expect![[r#"
        should
        be
        work
    "#]],
    );
    check(
        read(dir.join("src/lib/__snapshot__/003.txt")),
        expect!["Hello, world!"],
    );
}

#[test]
fn test_snapshot_collision_update_fails_and_names_both_tests() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"demo/repro\"\n").unwrap();
    std::fs::write(
        dir.join("moon.pkg"),
        "import {\n  \"moonbitlang/core/test\",\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("s_test.mbt"),
        r#"test "case0" (t : @test.Test) {
  t.writeln(1)
  t.snapshot(filename="shared.txt")
}

test "case1" (t : @test.Test) {
  t.writeln(2)
  t.snapshot(filename="shared.txt")
}
"#,
    )
    .unwrap();

    let stderr = get_err_stderr(
        &dir,
        [
            "test",
            "--target",
            "wasm-gc",
            "--update",
            "--no-parallelize",
        ],
    );
    assert!(
        stderr.contains("conflicting snapshot updates"),
        "expected conflicting snapshot error, got:\n{stderr}"
    );
    assert!(
        stderr.contains("shared.txt"),
        "expected snapshot filename in error, got:\n{stderr}"
    );
    assert!(
        stderr.contains("case0") && stderr.contains("case1"),
        "expected both conflicting test names in error, got:\n{stderr}"
    );
    assert!(
        !stderr.contains("panicked"),
        "expected clean CLI error without panic, got:\n{stderr}"
    );
    assert!(
        !dir.join("__snapshot__/shared.txt").exists(),
        "conflicting snapshot update must not create shared.txt"
    );
}

#[test]
fn test_snapshot_collision_with_existing_matching_snapshot_fails() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"demo/repro\"\n").unwrap();
    std::fs::write(
        dir.join("moon.pkg"),
        "import {\n  \"moonbitlang/core/test\",\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("s_test.mbt"),
        r#"test "case0" (t : @test.Test) {
  t.writeln(1)
  t.snapshot(filename="shared.txt")
}

test "case1" (t : @test.Test) {
  t.writeln(2)
  t.snapshot(filename="shared.txt")
}
"#,
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("__snapshot__")).unwrap();
    std::fs::write(dir.join("__snapshot__/shared.txt"), "1\n").unwrap();

    let stderr = get_err_stderr(
        &dir,
        [
            "test",
            "--target",
            "wasm-gc",
            "--update",
            "--no-parallelize",
        ],
    );
    assert!(
        stderr.contains("conflicting snapshot updates"),
        "expected conflicting snapshot error when one test already matches disk, got:\n{stderr}"
    );
    assert!(
        stderr.contains("case0") && stderr.contains("case1"),
        "expected both test names in error, got:\n{stderr}"
    );
    assert_eq!(
        read(dir.join("__snapshot__/shared.txt")),
        "1\n",
        "existing snapshot must remain unchanged on conflict"
    );
}

#[test]
fn test_snapshot_shared_file_same_content_succeeds() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"demo/repro\"\n").unwrap();
    std::fs::write(
        dir.join("moon.pkg"),
        "import {\n  \"moonbitlang/core/test\",\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("s_test.mbt"),
        r#"test "case0" (t : @test.Test) {
  t.writeln(1)
  t.snapshot(filename="shared.txt")
}

test "case1" (t : @test.Test) {
  t.writeln(1)
  t.snapshot(filename="shared.txt")
}
"#,
    )
    .unwrap();

    let update_out = get_stdout(
        &dir,
        [
            "test",
            "--target",
            "wasm-gc",
            "--update",
            "--no-parallelize",
        ],
    );
    assert!(
        update_out.contains("Total tests: 2, passed: 2, failed: 0."),
        "expected update to pass when both tests write identical content, got:\n{update_out}"
    );
    assert_eq!(read(dir.join("__snapshot__/shared.txt")), "1\n");

    let run_out = get_stdout(&dir, ["test", "--target", "wasm-gc", "--no-parallelize"]);
    assert!(
        run_out.contains("Total tests: 2, passed: 2, failed: 0."),
        "expected subsequent test run to pass, got:\n{run_out}"
    );
}
