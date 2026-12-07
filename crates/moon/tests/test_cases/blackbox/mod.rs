use expect_test::{expect, expect_file};

use crate::{
    TestDir, build_graph, get_stdout, moon_cmd,
    util::{check, moon_bin},
};

#[test]
fn test_blackbox_test_core_override() {
    let dir = TestDir::new("blackbox_test_core_override.in");

    // Blackbox compilation must omit coverage instrumentation and the self override.
    build_graph::assert(
        moon_cmd(&dir).args([
            "test",
            "--target",
            "wasm-gc",
            "--enable-coverage",
            "--dry-run",
            "--sort-input",
        ]),
        expect_file!["test_blackbox_test_core_override.jsonl.snap"],
    )
    .stdout_eq(snapbox::str![[r#"
...
moonc build-package ./builtin/main_test.mbt ./_build/wasm-gc/debug/test/builtin/__generated_driver_for_blackbox_test.mbt -doctest-only ./builtin/main.mbt -o ./_build/wasm-gc/debug/test/builtin/builtin.blackbox_test.core -pkg moonbitlang/core/builtin_blackbox_test -pkg-type executable -i ./_build/wasm-gc/debug/test/builtin/builtin.mi:builtin -i ./_build/wasm-gc/debug/test/prelude/prelude.mi:prelude -pkg-sources moonbitlang/core/builtin_blackbox_test:./builtin -target wasm-gc -g -O0 -source-map -blackbox-test -include-doctests -no-mi -test-mode -workspace-path . -all-pkgs ./_build/wasm-gc/debug/test/all_pkgs.json
...
"#]]);
}

#[test]
fn test_blackbox_success() {
    let dir = TestDir::new("blackbox_success_test.in");

    build_graph::assert(
        moon_cmd(&dir).args([
            "test",
            "--target",
            "wasm-gc",
            "-p",
            "username/hello/A",
            "--file",
            "hello_test.mbt",
            "-i",
            "0",
            "--sort-input",
            "--dry-run",
        ]),
        expect_file!["test_blackbox_success_test.jsonl.snap"],
    );

    check(
        get_stdout(
            &dir,
            [
                "test",
                "--target",
                "wasm-gc",
                "-p",
                "username/hello/A",
                "--file",
                "hello_test.mbt",
                "-i",
                "0",
            ],
        ),
        expect![[r#"
            output from A/hello.mbt!
            output from C/hello.mbt!
            output from D/hello.mbt!
            Total tests: 1, passed: 1, failed: 0.
        "#]],
    );

    check(
        get_stdout(&dir, ["test", "--target", "wasm-gc"]),
        expect![[r#"
            output from A/hello.mbt!
            output from C/hello.mbt!
            output from D/hello.mbt!
            self.a: 33
            Total tests: 2, passed: 2, failed: 0.
        "#]],
    );

    build_graph::assert(
        moon_cmd(&dir).args(["check", "--target", "wasm-gc", "--sort-input", "--dry-run"]),
        expect_file!["test_blackbox_success_check.jsonl.snap"],
    );

    snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["check", "--target", "wasm-gc", "--sort-input"])
        .assert()
        .success();

    #[cfg(unix)]
    {
        use crate::util::replace_dir;

        let p = crate::scoped_packages_json_path(&dir, "wasm-gc", "debug");
        expect_file!["test_blackbox_success_packages.json.snap"]
            .assert_eq(&replace_dir(&std::fs::read_to_string(p).unwrap(), &dir));
    }
}

#[test]
fn test_blackbox_failed() {
    let dir = TestDir::new("blackbox_failed_test.in");

    let output = snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .arg("test")
        .assert()
        .failure()
        .get_output()
        .stderr
        .to_owned();

    let output = String::from_utf8_lossy(&output);
    // bbtest can not use private function in bbtest_import
    assert!(output.contains("Value _private_hello not found in package `A`"));
    // bbtest_import could no be used in _wbtest.mbt
    assert!(output.contains("Cannot use @C: package C is not imported."));

    let output = snapbox::cmd::Command::new(moon_bin())
        .current_dir(&dir)
        .args(["check"])
        .assert()
        .failure()
        .get_output()
        .stderr
        .to_owned();

    let output = String::from_utf8_lossy(&output);
    assert!(output.contains("Unused variable 'a'"));
    assert!(output.contains("Unused variable 'b'"));
    assert!(output.contains("Value _private_hello not found in package `A`"));
    assert!(output.contains("Cannot use @C: package C is not imported."));
}

#[test]
fn blackbox_alias_warning_uses_the_written_binding_and_warning_policy() {
    let dir = TestDir::new("blackbox_test_dedup_alias.in");
    // Keep the implicit self import, but remove the unrelated compiler error in this fixture.
    std::fs::write(dir.join("lib/hello_test.mbt"), "test { () }\n").unwrap();
    let manifest = dir.join("lib/moon.pkg");
    for (item, loc) in [
        (r#""username/hello/dir/lib""#, "2:3-2:27"),
        (r#""username/hello/dir/lib" @lib"#, "2:28-2:32"),
    ] {
        std::fs::write(
            &manifest,
            format!("import {{\n  {item},\n}} for \"test\"\n"),
        )
        .unwrap();
        let output = moon_cmd(&dir)
            .args(["check", "--json", "--target", "js,wasm-gc"])
            .assert()
            .success()
            .stderr_eq("");
        let report: serde_json::Value =
            serde_json::from_slice(&output.get_output().stdout).unwrap();
        // Moon reports the binding once. Each compiler invocation can also report
        // that the external package is unused for its own target backend.
        let mut manifest_warnings = report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|diagnostic| diagnostic.get("target_backend").is_none());
        let warning = manifest_warnings
            .next()
            .expect("missing Moon alias warning");
        assert!(manifest_warnings.next().is_none(), "{report}");
        assert_eq!(warning["level"], "warning");
        assert_eq!(warning["error_code"], 29);
        assert_eq!(warning["loc"], loc);
        assert_eq!(report["summary"]["moon_warnings"], 0);
    }
    // The same warning group controls Moon's alias diagnostic and moonc's unused import.
    std::fs::write(
        dir.join("moon.mod"),
        "name = \"username/hello\"\nwarnings = \"@29\"\n",
    )
    .unwrap();
    let denied = moon_cmd(&dir)
        .args(["check", "--json"])
        .assert()
        .code(1)
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&denied.get_output().stdout).unwrap();
    assert_eq!(report["diagnostics"][0]["error_code"], 29);
    assert_eq!(report["diagnostics"][0]["level"], "error");
    let disabled = moon_cmd(&dir)
        .args(["check", "--warn-list=-unused_package", "--json"])
        .assert()
        .success()
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&disabled.get_output().stdout).unwrap();
    assert_eq!(report["diagnostics"], serde_json::json!([]));
    assert_eq!(report["summary"]["moon_warnings"], 0);
}

#[test]
fn blackbox_alias_warning_preserves_separate_cfg_imports() {
    use snapbox::IntoData;

    let dir = TestDir::new("blackbox_test_dedup_alias.in");
    std::fs::write(
        dir.join("lib/moon.pkg"),
        r#"#cfg(target = "js")
import { "username/hello/dir/lib" @lib } for "test"
#cfg(target = "wasm-gc")
import { "username/hello/dir/lib" @lib } for "test"
"#,
    )
    .unwrap();
    moon_cmd(&dir)
        .args(["check", "--target", "js,wasm-gc", "--dry-run", "--no-render"])
        .assert()
        .success()
        .stderr_eq(snapbox::str![[r#"
Warning: [..]/lib/moon.pkg:2:35-2:39 [E0029] Blackbox tests implicitly import `username/hello/lib` as `@lib`. Give `username/hello/dir/lib` a different alias.
Warning: [..]/lib/moon.pkg:4:35-4:39 [E0029] Blackbox tests implicitly import `username/hello/lib` as `@lib`. Give `username/hello/dir/lib` a different alias.

"#]].unordered());
}

#[test]
fn test_blackbox_dedup_alias() {
    let dir = TestDir::new("blackbox_test_dedup_alias.in");
    moon_cmd(&dir)
        .arg("test")
        .assert()
        .failure()
        .stderr_eq(snapbox::str![[r#"
Warning: [0029]
   ╭─[ [..]/lib/moon.pkg:2:3 ]
   │
 2 │   "username/hello/dir/lib",
   │   ────────────┬───────────[..]
   │               ╰───────────── Blackbox tests implicitly import `username/hello/lib` as `@lib`. Give `username/hello/dir/lib` a different alias.
───╯
Error: [4021]
   ╭─[ [..]/lib/hello_test.mbt:3:3 ]
   │
 3 │   @lib.hello()
   │   ─────┬────[..]
   │        ╰────── Value hello not found in package `lib`.
───╯
Warning: [0029]
   ╭─[ [..]/lib/moon.pkg:2:3 ]
   │
 2 │   "username/hello/dir/lib",
   │   ────────────┬───────────[..]
   │               ╰───────────── Warning (unused_package): Unused package 'username/hello/dir/lib'
───╯

"#]]);
}
