use super::*;

#[cfg(unix)]
#[test]
fn test_mbtx_symlink_preserves_script_semantics() {
    let dir = TestDir::new_empty();
    std::fs::create_dir(dir.join("sources")).unwrap();
    std::fs::write(dir.join("sources/source.mbt"), "test { assert_eq(1, 1) }\n").unwrap();
    std::os::unix::fs::symlink("sources/source.mbt", dir.join("alias.mbtx")).unwrap();

    moon_cmd(&dir)
        .args(["test", "alias.mbtx"])
        .assert()
        .failure()
        .stderr_eq("Error: [4067] Executable packages must define a `fn main` entry point.\n");

    std::fs::write(
        dir.join("sources/source.mbt"),
        "----\nimport { \"moonbitlang/core/int\", }\n----\nfn main { println(\"script main ran\") }\ntest { assert_eq(@int.MAX_VALUE, 2147483647) }\n",
    )
    .unwrap();
    moon_cmd(&dir)
        .args(["test", "alias.mbtx"])
        .assert()
        .success()
        .stdout_eq("Total tests: 1, passed: 1, failed: 0.\n");

    for command in ["build", "check"] {
        moon_cmd(&dir)
            .args([command, "alias.mbtx"])
            .assert()
            .success();
    }
    moon_cmd(&dir)
        .args(["run", "alias.mbtx"])
        .assert()
        .success()
        .stdout_eq("script main ran\n");
}

#[cfg(unix)]
#[test]
fn test_markdown_symlink_preserves_source_format_and_library_semantics() {
    let dir = TestDir::new_empty();
    std::fs::write(
        dir.join("source.mbtx"),
        "---\nmoonbit:\n  backend: js\n---\n```mbt check\ntest { assert_eq(1, 1) }\n```\n",
    )
    .unwrap();
    std::os::unix::fs::symlink("source.mbtx", dir.join("alias.mbt.md")).unwrap();

    moon_cmd(&dir)
        .args(["test", "alias.mbt.md"])
        .assert()
        .success()
        .stdout_eq("Total tests: 1, passed: 1, failed: 0.\n");
}

#[test]
fn test_mbtx_requires_main() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("script.mbtx"), "test { assert_eq(1, 1) }\n").unwrap();
    moon_cmd(&dir)
        .args(["test", "script.mbtx"])
        .assert()
        .failure()
        .stderr_eq("Error: [4067] Executable packages must define a `fn main` entry point.\n");
}

#[test]
fn test_mbtx_runs_tests_without_running_main() {
    let dir = TestDir::new_empty();
    std::fs::write(
        dir.join("script.mbtx"),
        r#"----
import {
  "moonbitlang/core/int",
}
----

fn main { println("script main must not run") }

/// ```mbt check
/// test {
/// assert_eq(@single.maximum(), 2147483647)
/// }
/// ```
pub fn maximum() -> Int { @int.MAX_VALUE }

test "maximum" {
  assert_eq(maximum(), 2147483647)
}
"#,
    )
    .unwrap();

    for backend in ["wasm", "wasm-gc", "js", "native"] {
        moon_cmd(&dir)
            .args(["test", "script.mbtx", "--target", backend])
            .assert()
            .success()
            .stdout_eq("Total tests: 2, passed: 2, failed: 0.\n");
    }

    moon_cmd(&dir)
        .args(["test", "script.mbtx", "--target", "all"])
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
Total tests: 2, passed: 2, failed: 0. [wasm]
Total tests: 2, passed: 2, failed: 0. [wasm-gc]
Total tests: 2, passed: 2, failed: 0. [js]
Total tests: 2, passed: 2, failed: 0. [native]

"#]]);

    moon_cmd(&dir)
        .args(["test", "script.mbtx", "--target", "js,wasm"])
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
Total tests: 2, passed: 2, failed: 0. [wasm]
Total tests: 2, passed: 2, failed: 0. [js]

"#]]);
}

#[test]
fn test_mbtx_tests_filter_fail_and_update() {
    let dir = TestDir::new_empty();
    std::fs::write(
        dir.join("script.mbtx"),
        r#"fn main { println("script main must not run") }

test "selected" { assert_eq(1 + 1, 2) }
test "update" { inspect(2, content="1") }
"#,
    )
    .unwrap();

    moon_cmd(&dir)
        .args(["test", "script.mbtx", "--target", "wasm,js", "--update"])
        .assert()
        .failure()
        .stderr_eq("Error: cannot update test on multiple targets\n");

    moon_cmd(&dir)
        .args(["test", "script.mbtx", "--filter", "selected"])
        .assert()
        .success()
        .stdout_eq("Total tests: 1, passed: 1, failed: 0.\n");

    moon_cmd(&dir)
        .args(["test", "script.mbtx", "--index", "1"])
        .assert()
        .failure()
        .stdout_eq(snapbox::str![[r#"
[moon/test] test single/script.mbtx:4 ("update") failed
expect test failed at [..]/script.mbtx:4:17-4:40
Diff: (- expected, + actual)
----
-1
+2
----

Total tests: 1, passed: 0, failed: 1.

"#]]);

    moon_cmd(&dir)
        .args(["test", "script.mbtx", "--index", "1", "--update"])
        .assert()
        .success()
        .stdout_eq("Total tests: 1, passed: 1, failed: 0.\n");
    expect![[r#"
        fn main { println("script main must not run") }

        test "selected" { assert_eq(1 + 1, 2) }
        test "update" { inspect(2, content=(
          #|2
        )) }
    "#]]
    .assert_eq(&read(dir.join("script.mbtx")));

    moon_cmd(&dir)
        .args(["test", "script.mbtx"])
        .assert()
        .success()
        .stdout_eq("Total tests: 2, passed: 2, failed: 0.\n");
}

#[test]
fn test_mbtx_explicit_selection_inside_project() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/project\"\n").unwrap();
    std::fs::write(dir.join("moon.pkg"), "\n").unwrap();
    std::fs::write(
        dir.join("control.mbt"),
        "test \"package\" { println(\"package test ran\") }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("script.mbtx"),
        "fn main { println(\"script main must not run\") }\ntest \"script\" { println(\"script test ran\") }\n",
    )
    .unwrap();
    std::fs::write(dir.join("ignored.mbtx"), "not valid MoonBit").unwrap();

    // Package discovery continues to exclude standalone scripts.
    for args in [vec!["test"], vec!["test", "."], vec!["test", "control.mbt"]] {
        moon_cmd(&dir)
            .args(args)
            .assert()
            .success()
            .stdout_eq("package test ran\nTotal tests: 1, passed: 1, failed: 0.\n");
    }

    moon_cmd(&dir)
        .args(["test", "script.mbtx"])
        .assert()
        .success()
        .stdout_eq("script test ran\nTotal tests: 1, passed: 1, failed: 0.\n");

    // Without relative imports the script ignores surrounding manifests.
    std::fs::write(dir.join("moon.mod"), "not a valid manifest").unwrap();
    moon_cmd(&dir)
        .args(["test", "script.mbtx"])
        .assert()
        .success()
        .stdout_eq("script test ran\nTotal tests: 1, passed: 1, failed: 0.\n");

    for paths in [["script.mbtx", "."], ["script.mbtx", "ignored.mbtx"]] {
        moon_cmd(&dir)
            .arg("test")
            .args(paths)
            .assert()
            .failure()
            .stderr_eq("Error: standalone `.mbtx` `moon test` expects exactly one `PATH`\n");
    }
}

#[test]
fn test_mbtx_relative_import_allows_at_in_local_paths() {
    let dir = TestDir::new_empty();
    std::fs::create_dir_all(dir.join("@src/lib")).unwrap();
    std::fs::write(
        dir.join("moon.mod"),
        "name = \"test/project\"\nsource = \"@src\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("@src/lib/moon.pkg"), "").unwrap();
    std::fs::write(dir.join("@src/lib/lib.mbt"), "pub fn value() -> Int { 42 }").unwrap();
    std::fs::write(
        dir.join("task.mbtx"),
        "----\nimport { \"./@src/lib\" }\n----\nfn main { println(@lib.value()) }\n",
    )
    .unwrap();

    moon_cmd(&dir)
        .args(["run", "task.mbtx"])
        .assert()
        .success()
        .stdout_eq("42\n");
}

#[test]
fn test_mbtx_relative_import_keeps_single_alias() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/project\"\n").unwrap();
    for pkg in ["single", "other"] {
        std::fs::create_dir(dir.join(pkg)).unwrap();
        std::fs::write(dir.join(format!("{pkg}/moon.pkg")), "").unwrap();
        std::fs::write(
            dir.join(format!("{pkg}/lib.mbt")),
            format!("pub fn name() -> String {{ \"{pkg}\" }}"),
        )
        .unwrap();
    }
    std::fs::write(
        dir.join("task.mbtx"),
        r#"----
import { "./single", "./other" @single_1 }
----
fn main { println(@single.name() + " " + @single_1.name()) }
test { assert_eq(@single.name(), "single") }

/// ```mbt check
/// test {
///   assert_eq(@single_2.name(), "script")
/// }
/// ```
pub fn name() -> String { "script" }
"#,
    )
    .unwrap();

    moon_cmd(&dir)
        .args(["run", "task.mbtx", "--deny-warn"])
        .assert()
        .success()
        .stdout_eq("single other\n")
        .stderr_eq("");
    moon_cmd(&dir)
        .args(["test", "task.mbtx", "--deny-warn"])
        .assert()
        .success()
        .stdout_eq("Total tests: 2, passed: 2, failed: 0.\n");
}

#[test]
fn test_mbtx_relative_import_keeps_the_script_entry_in_a_workspace() {
    use std::fs;

    // The script belongs to the second workspace member, an unversioned app
    // with a real package called single. Both imports must use this same copy.
    let dir = TestDir::new("workspace_basic.in");
    let write = |file: &str, text: &str| fs::write(dir.join(file), text).unwrap();
    write("moon.work", r#"members = ["./liba", "./app"]"#);
    write(
        "app/moon.mod",
        r#"name = "alice/app"
source = "src"
import { "alice/liba@0.1.0" }
"#,
    );
    fs::create_dir(dir.join("app/src/single")).unwrap();
    write("app/src/single/moon.pkg", "");
    write("app/src/single/lib.mbt", "pub fn value() -> Int { 42 }");

    // A transitive request for a published app must still reach the local copy.
    write(
        "liba/moon.mod",
        r#"name = "alice/liba"
version = "0.1.1"
source = "src"
import { "alice/app@0.21.2" }
"#,
    );
    write("liba/src/lib/moon.pkg", r#"import { "alice/app/single" }"#);
    write(
        "liba/src/lib/lib.mbt",
        "pub fn indirect() -> Int { @single.value() }",
    );
    let script = "app/src/main/task.mbtx";
    write(
        script,
        r#"----
import { "alice/liba/lib", "../single" @direct }
----
fn main {
  println(@direct.value())
  println(@lib.indirect())
}
test { assert_eq(@lib.indirect(), @direct.value()) }
"#,
    );

    // Checking and building the script must skip the enclosing package's source.
    write("app/src/main/main.mbt", "fn main { missing() }");
    for command in ["check", "build"] {
        moon_cmd(&dir)
            .args([command, script, "--target", "wasm-gc"])
            .assert()
            .success();
    }
    // A change to the local source must affect both calls on the next Wasm-GC run.
    let run = || {
        moon_cmd(&dir)
            .args(["run", script, "--target", "wasm-gc"])
            .assert()
            .success()
    };
    run().stdout_eq("42\n42\n");
    write("app/src/single/lib.mbt", "pub fn value() -> Int { 73 }");
    run().stdout_eq("73\n73\n");
    moon_cmd(&dir)
        .args(["test", script, "--target", "wasm-gc"])
        .assert()
        .success()
        .stdout_eq("Total tests: 1, passed: 1, failed: 0.\n");
}

#[test]
fn test_mbtx_relative_import_rejects_other_members_and_script_versions() {
    let dir = TestDir::new("workspace_basic.in");
    let script = "app/task.mbtx";
    for (imports, error) in [
        (
            r#""../liba/src/lib""#,
            "relative import '../liba/src/lib' must name a package in the same module",
        ),
        (
            r#""alice/liba@0.1.0/lib", "./src/main""#,
            "move the dependency version from 'alice/liba@0.1.0/lib' to moon.mod when using relative imports",
        ),
    ] {
        std::fs::write(
            dir.join(script),
            format!("----\nimport {{ {imports} }}\n----\nfn main {{}}\n"),
        )
        .unwrap();
        moon_cmd(&dir)
            .args(["run", script])
            .assert()
            .failure()
            .stderr_eq(format!("Error: Failed to parse single file front matter configuration\n\nCaused by:\n    {error}\n"));
    }
}

#[cfg(unix)]
#[test]
fn test_mbtx_relative_import_follows_symlinks_within_its_module() {
    use std::os::unix::fs::symlink;

    let dir = TestDir::new("workspace_basic.in");
    // Both the invoked script and the imported directory are links.
    symlink("liba/task.mbtx", dir.join("alias.mbtx")).unwrap();
    std::fs::write(
        dir.join("liba/task.mbtx"),
        "----\nimport { \"./link\" @lib }\n----\nfn main { println(@lib.hello()) }\n",
    )
    .unwrap();
    let link = dir.join("liba/link");
    symlink("src/lib", &link).unwrap();
    moon_cmd(&dir)
        .args(["run", "alias.mbtx"])
        .assert()
        .success()
        .stdout_eq("workspace\n");

    // A link to a sibling workspace member is still a cross-module import.
    std::fs::remove_file(&link).unwrap();
    symlink("../app/src/main", &link).unwrap();
    moon_cmd(&dir)
        .args(["run", "alias.mbtx"])
        .assert()
        .failure()
        .stderr_eq(snapbox::str![[r#"
Error: Failed to parse single file front matter configuration

Caused by:
    relative import './link' must name a package in the same module

"#]]);
}

#[test]
fn test_mbtx_directory_selects_package() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/project\"\n").unwrap();
    for package in ["foo.mbtx", "other"] {
        std::fs::create_dir(dir.join(package)).unwrap();
        std::fs::write(dir.join(package).join("moon.pkg"), "\n").unwrap();
        std::fs::write(
            dir.join(package).join("test.mbt"),
            "test { assert_eq(1, 1) }\n",
        )
        .unwrap();
    }

    // The shared script selector must leave package directories to each command.
    for command in ["build", "check", "test"] {
        moon_cmd(&dir)
            .args([command, "foo.mbtx"])
            .assert()
            .success();
        moon_cmd(&dir)
            .args([command, "foo.mbtx", "other"])
            .assert()
            .success();
    }

    moon_cmd(&dir)
        .args(["test", "foo.mbtx"])
        .assert()
        .success()
        .stdout_eq("Total tests: 1, passed: 1, failed: 0.\n");
}

#[test]
fn test_markdown_tests_do_not_require_main() {
    let dir = TestDir::new_empty();
    std::fs::write(
        dir.join("test.mbt.md"),
        "```mbt check\ntest { assert_eq(1, 1) }\n```\n",
    )
    .unwrap();
    moon_cmd(&dir)
        .args(["test", "test.mbt.md"])
        .assert()
        .success()
        .stdout_eq("Total tests: 1, passed: 1, failed: 0.\n");
}
