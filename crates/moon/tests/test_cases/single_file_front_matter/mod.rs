use super::*;
use std::{fs, thread, time::Duration};

#[test]
fn test_standalone_mbt_warns_to_migrate_to_mbtx() {
    let dir = TestDir::new_empty();
    for command in ["check", "test", "run"] {
        // Legacy `.mbt` tests are libraries; scripts use an explicit main.
        let source = if command == "test" {
            "test { assert_eq(1, 1) }\n"
        } else {
            "fn main { println(\"hello\") }\ntest { assert_eq(1, 1) }\n"
        };
        fs::write(dir.join("script.mbt"), source).unwrap();
        let stderr = get_stderr(&dir, [command, "script.mbt"]);
        assert!(
            stderr.contains("Standalone `.mbt` files are deprecated. Use `.mbtx` for scripts"),
            "stderr: {stderr}"
        );
    }

    fs::rename(dir.join("script.mbt"), dir.join("script.mbtx")).unwrap();
    for command in ["check", "test", "run"] {
        let stderr = get_stderr(&dir, [command, "script.mbtx"]);
        assert!(!stderr.contains("deprecated"), "stderr: {stderr}");
    }
}

#[test]
fn test_single_file_requires_explicit_core_imports() {
    let dir = TestDir::new_empty();
    // Core packages follow the same explicit import rules as other packages.
    for header in ["", "----\nimport {}\n----\n"] {
        fs::write(
            dir.join("script.mbtx"),
            format!("{header}fn main {{ println(@int.MAX_VALUE) }}\n"),
        )
        .unwrap();
        for command in ["build", "check", "test", "run"] {
            let stderr = get_err_stderr(&dir, [command, "script.mbtx", "--deny-warn"]);
            assert!(
                stderr.contains("Cannot use `@int`: package int is not imported."),
                "stderr: {stderr}"
            );
        }
    }

    fs::write(
        dir.join("script.mbtx"),
        "----\nimport { \"moonbitlang/core/int\" }\n----\nfn main { println(@int.MAX_VALUE) }\n",
    )
    .unwrap();
    moon_cmd(&dir)
        .args(["run", "script.mbtx"])
        .assert()
        .success()
        .stdout_eq("2147483647\n");
}

#[test]
fn test_single_file_front_matter_import_ok() {
    let dir = TestDir::new("moon_test_single_file.in");
    let _ = get_stdout(&dir, ["check", "front_matter_import_ok.mbt.md"]);
}

#[test]
fn test_single_file_front_matter_import_missing_dep() {
    let dir = TestDir::new("moon_test_single_file.in");
    let stderr = get_err_stderr(&dir, ["check", "front_matter_import_missing_dep.mbt.md"]);
    assert!(stderr.contains("module 'moonbitlang/x' must include a version in moonbit.import"));
}

#[test]
fn test_single_file_front_matter_import_selects_declared_packages() {
    let dir = TestDir::new("moon_test_single_file.in");
    let stdout = get_stdout(
        &dir,
        [
            "check",
            "front_matter_import_missing_pkg.mbt.md",
            "--dry-run",
        ],
    );
    assert!(stdout.contains("stack/stack.mi:xstack"));
    assert!(!stdout.contains("crypto/crypto.mi"));
}

#[test]
fn test_single_file_front_matter_dependency_requires_explicit_import() {
    let dir = TestDir::new("moon_test_single_file.in");
    let path = dir.join("front_matter_import_version.mbt.md");
    let source = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        source.replace(
            "  import:\n    - moonbitlang/async@0.21.2/aqueue",
            "  deps:\n    moonbitlang/async: 0.21.2",
        ),
    )
    .unwrap();
    let stderr = get_err_stderr(&dir, ["check", "front_matter_import_version.mbt.md"]);
    assert!(
        stderr.contains("package aqueue is not imported."),
        "stderr: {stderr}"
    );

    fs::write(path, source).unwrap();
    let stdout = get_stdout(
        &dir,
        ["check", "front_matter_import_version.mbt.md", "--dry-run"],
    );
    assert!(stdout.contains("aqueue/aqueue.mi:aqueue"));
    assert!(!stdout.contains("gzip/gzip.mi"));

    let stderr = get_stderr(&dir, ["check", "front_matter_import_version.mbt.md"]);
    assert!(
        !stderr.contains("importing all packages"),
        "stderr: {stderr}"
    );
}

#[test]
fn test_single_file_front_matter_import_module_root() {
    let dir = TestDir::new("moon_test_single_file.in");
    let stdout = get_stdout(&dir, ["test", "t.mbt.md", "--no-parallelize"]);
    assert!(stdout.contains("Total tests: 2, passed: 2, failed: 0."));
}

fn minimal_core_with_internal_package(dir: &TestDir) -> std::path::PathBuf {
    let core = dir.join("core");
    for package in ["builtin", "prelude", "internal/hidden"] {
        let path = core.join(package);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("moon.pkg"), "").unwrap();
    }
    fs::write(core.join("moon.mod"), "name = \"moonbitlang/core\"\n").unwrap();
    core
}

#[test]
fn missing_front_matter_import_reports_the_original_input() {
    let dir = TestDir::new_empty();
    let core = minimal_core_with_internal_package(&dir);
    // The script tracks the quoted path after its shebang. YAML only tracks the file.
    for (file, source, loc) in [
        (
            "script.mbtx",
            "#!/usr/bin/env moonx\n---\nimport { \"moonbitlang/core/missing\" @x }\n---\nfn main {}\n",
            "3:10-3:36",
        ),
        (
            "script.mbt.md",
            "---\nmoonbit:\n  import:\n    - moonbitlang/core/missing\n---\n",
            "0:0-0:0",
        ),
    ] {
        let path = dir.join(file);
        fs::write(&path, source).unwrap();
        let output = moon_cmd(&dir)
            .env("MOON_CORE_OVERRIDE", &core)
            .args(["check", file, "--quiet", "--output-json"])
            .assert()
            .code(1)
            .stderr_eq("");
        let diagnostic: serde_json::Value =
            serde_json::from_slice(&output.get_output().stdout).unwrap();
        assert_eq!(diagnostic["$message_type"], "diagnostic");
        assert_eq!(diagnostic["error_code"], 4192);
        assert_eq!(diagnostic["level"], "error");
        assert_eq!(
            diagnostic["message"],
            "Cannot find package `moonbitlang/core/missing`"
        );
        assert_eq!(diagnostic["loc"], loc);
        assert_eq!(
            dunce::simplified(Path::new(diagnostic["path"].as_str().unwrap())),
            dunce::canonicalize(&path).unwrap()
        );
    }
    moon_cmd(&dir)
        .env("MOON_CORE_OVERRIDE", &core)
        .args(["check", "script.mbtx", "--quiet"])
        .assert()
        .code(1)
        .stdout_eq("")
        .stderr_eq(snapbox::str![[r#"
[E4192] Error: Cannot find package `moonbitlang/core/missing`
   ╭─[ [..]/script.mbtx:3:10 ]
   │
 3 │ import { "moonbitlang/core/missing" @x }
   │          ─────────────┬────────────[..]
   │                       ╰────────────── package referenced here
───╯

"#]]);
}

#[test]
fn mbtx_forbidden_import_reports_the_original_script_range() {
    let dir = TestDir::new_empty();
    let core = minimal_core_with_internal_package(&dir);
    let script = dir.join("script.mbtx");
    fs::write(
        &script,
        r#"#!/usr/bin/env moonx
---
import { "moonbitlang/core/internal/hidden" }
---
fn main {}
"#,
    )
    .unwrap();

    for format in ["--output-json", "--json"] {
        let output = moon_cmd(&dir)
            .env("MOON_CORE_OVERRIDE", &core)
            .args(["check", "script.mbtx", format, "--quiet"])
            .assert()
            .code(1)
            .stderr_eq("");
        let report: serde_json::Value =
            serde_json::from_slice(&output.get_output().stdout).unwrap();
        let diagnostic = if format == "--json" {
            assert_eq!(report["summary"]["diagnostic_errors"], 1);
            assert_eq!(report["summary"]["moon_errors"], 0);
            assert_eq!(report["diagnostics"].as_array().unwrap().len(), 1);
            &report["diagnostics"][0]
        } else {
            &report
        };
        assert_eq!(diagnostic["error_code"], 4192);
        assert_eq!(diagnostic["level"], "error");
        assert!(
            diagnostic["message"]
                .as_str()
                .unwrap()
                .contains("Cannot import internal package moonbitlang/core/internal/hidden")
        );
        assert_eq!(
            dunce::simplified(Path::new(diagnostic["path"].as_str().unwrap())),
            dunce::canonicalize(&script).unwrap()
        );
        assert_eq!(diagnostic["loc"], "3:10-3:44");
    }
    moon_cmd(&dir)
        .env("MOON_CORE_OVERRIDE", &core)
        .args(["check", "script.mbtx", "--quiet"])
        .assert()
        .code(1)
        .stdout_eq("")
        .stderr_eq(snapbox::str![[r#"
[E4192] Error: Cannot import internal package moonbitlang/core/internal/hidden@0.0.0 in moon/test/single@0.0.1 due to internal visibility rules
   ╭─[ [..]/script.mbtx:3:10 ]
   │
 3 │ import { "moonbitlang/core/internal/hidden" }
   │          ─────────────────┬────────────────[..]
   │                           ╰────────────────── package referenced here
───╯

"#]]);
}

fn assert_mbtx_error(source: &str, loc: &str, message: &str, related: Option<&str>) {
    let dir = TestDir::new_empty();
    let path = dir.join("bad.mbtx");
    fs::write(&path, source).unwrap();
    let output = moon_cmd(&dir)
        .args(["check", "bad.mbtx", "--quiet", "--json"])
        .assert()
        .code(1)
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
    assert_eq!(report["messages"], serde_json::json!([]));
    assert_eq!(report["summary"]["moon_errors"], 0);
    assert_eq!(report["summary"]["diagnostic_errors"], 1);
    let [error] = report["diagnostics"].as_array().unwrap().as_slice() else {
        panic!("expected one diagnostic: {report}");
    };
    assert_eq!(error["error_code"], 4192);
    assert_eq!(error["level"], "error");
    assert_eq!(error["message"], message);
    assert_eq!(error["loc"], loc);
    assert_eq!(
        dunce::simplified(Path::new(error["path"].as_str().unwrap())),
        dunce::canonicalize(path).unwrap()
    );
    assert_eq!(error["children"][0]["loc"].as_str(), related);
}

#[test]
fn mbtx_header_syntax_uses_original_script_ranges() {
    // The parser's EOF is the start of the closing fence, before the script body.
    for (source, loc, message) in [
        (
            "#!/usr/bin/env moonx\r\n---\r\nimport { \"猫/\\q\" }\r\n---\r\nfn main {}\n",
            "3:13-3:15",
            "cannot decode string escape",
        ),
        (
            "#!/usr/bin/env moonx\n---\nimport {\n---\nfn main {}\n",
            "4:1-4:1",
            "unexpected token <EOF>",
        ),
        (
            "#!/usr/bin/env moonx\n----\npermission()\n",
            "2:1-2:5",
            "Unterminated .mbtx front matter: expected a closing `---` line.",
        ),
        (
            "---\npermission(x: 1, x: 2)\n---\n",
            "2:18-2:19",
            "duplicate key `x`",
        ),
    ] {
        assert_mbtx_error(source, loc, message, None);
    }
}

#[test]
fn mbtx_header_field_errors_point_to_the_written_declarations() {
    for (header, loc, message, related) in [
        (
            "warnings = 42",
            "2:12-2:14",
            "`warnings` in .mbtx front matter must be a string",
            None,
        ),
        (
            "options()",
            "2:1-2:8",
            "Unexpected key `options` in .mbtx front matter.",
            None,
        ),
        (
            "warnings = \"\"\nwarnings = \"-2\"",
            "3:1-3:9",
            "Duplicate `warnings` declaration in .mbtx front matter.",
            Some("2:1-2:9"),
        ),
        (
            "permission()\npermission()",
            "3:1-3:11",
            "Duplicate `permission` declaration in .mbtx front matter.",
            Some("2:1-2:11"),
        ),
    ] {
        assert_mbtx_error(
            &format!("---\n{header}\n---\nfn main {{}}\n"),
            loc,
            message,
            related,
        );
    }
}

#[test]
fn mbtx_header_unsupported_imports_point_to_the_modifier() {
    for (header, loc, message) in [
        (
            r#"#cfg(target = "wasm") import { "a/b" }"#,
            "2:1-2:22",
            "Conditional imports are only supported in moon.pkg.",
        ),
        (
            r#"import {} for "test""#,
            "2:15-2:21",
            "`test-import` and `wbtest-import` are not supported in .mbtx front matter",
        ),
        (
            r#"import {} for "wbtest""#,
            "2:15-2:23",
            "`test-import` and `wbtest-import` are not supported in .mbtx front matter",
        ),
    ] {
        assert_mbtx_error(
            &format!("---\n{header}\n---\nfn main {{}}\n"),
            loc,
            message,
            None,
        );
    }
}

#[test]
fn mbtx_header_import_errors_point_to_the_written_paths() {
    for (path, loc, message) in [
        (
            "moonbitlang/core@0.1.0/json",
            "2:10-2:39",
            "moonbitlang/core imports must not specify a version",
        ),
        (
            "demo/lib@/missing",
            "2:10-2:29",
            "import path 'demo/lib@/missing' must be in the form 'username/module@version[/package/path]': version must not be empty or contain path separators",
        ),
        (
            "demo/lib@bad/a",
            "2:10-2:26",
            "invalid version 'bad' for module 'demo/lib': unexpected character 'b' while parsing major version number",
        ),
    ] {
        assert_mbtx_error(
            &format!("---\nimport {{ \"{path}\" }}\n---\nfn main {{}}\n"),
            loc,
            message,
            None,
        );
    }

    assert_mbtx_error(
        r#"#!/usr/bin/env moonx
---
import { "demo/lib@1.0.0/a" }
import { "demo/lib@2.0.0/b" }
---
fn main {}
"#,
        "4:10-4:28",
        "multiple versions specified for module 'demo/lib': '1.0.0' and '2.0.0'",
        Some("3:10-3:28"),
    );
}

#[test]
fn mbtx_imports_outside_front_matter_are_left_to_the_compiler() {
    let dir = TestDir::new_empty();
    for (header, loc) in [("", "1:1-1:41"), ("---\npermission()\n---\n", "4:1-4:41")] {
        // In front matter this version would trigger E4192 before moonc runs.
        fs::write(
            dir.join("bad.mbtx"),
            format!("{header}import {{ \"moonbitlang/core@0.1.0/json\" }}\nfn main {{}}\n"),
        )
        .unwrap();
        moon_cmd(&dir)
            .args(["check", "bad.mbtx", "--dry-run"])
            .assert()
            .success();
        let output = moon_cmd(&dir)
            .args(["check", "bad.mbtx", "--quiet", "--json"])
            .assert()
            .code(1)
            .stderr_eq("");
        let report: serde_json::Value =
            serde_json::from_slice(&output.get_output().stdout).unwrap();
        assert_eq!(report["messages"], serde_json::json!([]));
        let [error] = report["diagnostics"].as_array().unwrap().as_slice() else {
            panic!("expected only the compiler error: {report}");
        };
        assert_eq!(error["error_code"], 3001);
        assert_eq!(error["loc"], loc);
    }
}

#[test]
fn mbtx_lexical_error_uses_the_original_script_position() {
    let dir = TestDir::new_empty();
    // The fragment starts after a shebang and a fence. The multibyte character
    // before the invalid escape counts as one column in the original script.
    fs::write(
        dir.join("bad.mbtx"),
        "#!/usr/bin/env moonx\r\n---\r\nimport { \"猫/\\q\" }\r\n---\r\nfn main {}\n",
    )
    .unwrap();
    moon_cmd(&dir)
        .args(["check", "bad.mbtx", "--quiet"])
        .with_assert(
            snapbox::Assert::new()
                .action_env(snapbox::assert::DEFAULT_ACTION_ENV)
                .normalize_paths(false),
        )
        .assert()
        .code(1)
        .stdout_eq("")
        .stderr_eq(snapbox::str![[r#"
[E4192] Error: cannot decode string escape
   ╭─[ [..]bad.mbtx:3:13 ]
   │
 3 │ import { "猫/\q" }
   │              ─┬[..]
   │               ╰── here
───╯

"#]]);
}

#[test]
fn markdown_forbidden_import_reports_the_input_without_a_range() {
    let dir = TestDir::new_empty();
    let core = minimal_core_with_internal_package(&dir);
    // YAML imports have a file identity even though their decoder has no spans.
    let markdown = dir.join("script.mbt.md");
    fs::write(
        &markdown,
        "---\nmoonbit:\n  import:\n    - moonbitlang/core/internal/hidden\n---\n",
    )
    .unwrap();
    let output = moon_cmd(&dir)
        .env("MOON_CORE_OVERRIDE", &core)
        .args(["check", "script.mbt.md", "--output-json"])
        .assert()
        .code(1)
        .stderr_eq("");
    let diagnostic: serde_json::Value =
        serde_json::from_slice(&output.get_output().stdout).unwrap();
    assert_eq!(diagnostic["error_code"], 4192);
    assert_eq!(diagnostic["loc"], "0:0-0:0");
    assert_eq!(
        dunce::simplified(Path::new(diagnostic["path"].as_str().unwrap())),
        dunce::canonicalize(&markdown).unwrap()
    );
}

#[test]
fn mbtx_alias_conflict_relates_original_declarations_once() {
    let dir = TestDir::new_empty();
    let core = minimal_core_with_internal_package(&dir);
    fs::write(
        dir.join("script.mbtx"),
        r#"#!/usr/bin/env moonx
---
import {
  "moonbitlang/core/builtin" @x,
  "moonbitlang/core/prelude" @x,
}
---
fn main {}
"#,
    )
    .unwrap();
    let output = moon_cmd(&dir)
        .env("MOON_CORE_OVERRIDE", core)
        .args(["check", "script.mbtx", "--json", "--quiet"])
        .assert()
        .code(1)
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
    assert_eq!(report["summary"]["diagnostic_errors"], 1);
    assert_eq!(report["summary"]["moon_errors"], 0);
    assert_eq!(report["diagnostics"].as_array().unwrap().len(), 1);
    let diagnostic = &report["diagnostics"][0];
    assert_eq!(diagnostic["error_code"], 4192);
    assert_eq!(diagnostic["loc"], "5:30-5:32");
    assert_eq!(diagnostic["children"][0]["loc"], "4:30-4:32");
    assert_eq!(diagnostic["children"][0]["path"], diagnostic["path"]);
}

#[test]
fn test_single_file_mbtx_run() {
    let dir = TestDir::new("moon_test_single_file.in");
    let stdout = get_stdout(&dir, ["run", "import_ok.mbtx"]);
    assert!(stdout.contains("hello"));
    assert!(
        standalone_target_dir(&dir, "import_ok.mbtx")
            .join(".mooncakes/moonbitlang/x")
            .is_dir()
    );
    assert!(!dir.join(".mooncakes").exists());
}

#[test]
fn test_single_file_mbtx_run_uses_embedded_permission() {
    let dir = TestDir::new("moon_test_single_file.in");

    moon_cmd(&dir)
        .args(["run", "front_matter_permission.mbtx", "--target", "wasm"])
        .assert()
        .success()
        .stdout_eq("embedded\n");
}

#[test]
fn test_moonrun_policy_reader_accepts_mbtx_shebang() {
    let dir = TestDir::new("moon_test_single_file.in");
    moon_cmd(&dir)
        .args(["build", "front_matter_permission.mbtx", "--target", "wasm"])
        .assert()
        .success();

    // Add the shebang only for policy loading. Compilation uses the original
    // fixture so this test makes no assumptions about compiler shebang support.
    let source = fs::read_to_string(dir.join("front_matter_permission.mbtx")).unwrap();
    fs::write(
        dir.join("front_matter_permission.mbtx"),
        format!("#!/usr/bin/env moonx\n{source}"),
    )
    .unwrap();

    snapbox::cmd::Command::new(moonrun_bin())
        .current_dir(&dir)
        .args(["--policy", "front_matter_permission.mbtx"])
        .arg(
            standalone_target_dir(&dir, "front_matter_permission.mbtx")
                .join("wasm/debug/build/single/single.wasm"),
        )
        .assert()
        .success()
        .stdout_eq("embedded\n");
}

#[test]
fn test_single_file_mbtx_front_matter_compiles_and_runs() {
    let dir = TestDir::new("moon_test_single_file.in");
    for command in ["check", "test"] {
        moon_cmd(&dir)
            .args([command, "front_matter_permission.mbtx", "--target", "wasm"])
            .assert()
            .success();
    }
    for target in ["wasm", "wasm-gc"] {
        moon_cmd(&dir)
            .args(["run", "front_matter_permission.mbtx", "--target", target])
            .assert()
            .success()
            .stdout_eq("embedded\n");
    }

    let source = fs::read_to_string(dir.join("front_matter_permission.mbtx")).unwrap();
    moon_cmd(&dir)
        .args(["run", "-", "--target", "wasm"])
        .stdin(source)
        .assert()
        .success()
        .stdout_eq("embedded\n");
}

#[test]
fn mbtx_warnings_follow_package_and_command_line_precedence() {
    let dir = TestDir::new_empty();
    fs::write(
        dir.join("script.mbtx"),
        "---\nwarnings = \"-unused_value\"\n---\nfn main {\n  let unused = 42\n}\n",
    )
    .unwrap();

    // The script disables the warning, so even a strict check succeeds.
    let _ = get_stderr(&dir, ["check", "script.mbtx", "--deny-warn"]);

    // Re-enabling the same warning on the command line makes that check fail.
    let stderr = get_err_stderr(
        &dir,
        [
            "check",
            "script.mbtx",
            "--warn-list",
            "+unused_value",
            "--deny-warn",
        ],
    );
    assert!(stderr.contains("Unused variable 'unused'"), "{stderr}");
}

#[test]
fn test_single_file_mbtx_dry_run_reads_front_matter() {
    let dir = TestDir::new("moon_test_single_file.in");
    for command in ["build", "check", "test", "run"] {
        let stdout = get_stdout(
            &dir,
            [
                command,
                "front_matter_permission.mbtx",
                "--target",
                "wasm",
                "--dry-run",
            ],
        );

        assert!(
            stdout.contains("env.mi:env"),
            "front matter import missing from {command}:\n{stdout}"
        );
        if command == "run" {
            assert!(
                stdout.lines().last().is_some_and(|line| {
                    line.contains("--policy") && line.contains("front_matter_permission.mbtx")
                }),
                "expected the script itself to be forwarded as the policy source:\n{stdout}"
            );
        }
    }
}

#[test]
fn test_stdin_mbtx_uses_embedded_permission() {
    let fixture_dir = TestDir::new("moon_test_single_file.in");
    let dir = TestDir::new_empty();
    let source = fs::read_to_string(fixture_dir.join("front_matter_permission.mbtx")).unwrap();

    moon_cmd(&dir)
        .args(["run", "-", "--target", "wasm"])
        .stdin(source)
        .assert()
        .success()
        .stdout_eq("embedded\n");
}

#[test]
fn test_stdin_mbtx_policy_keeps_the_invocation_directory() {
    let fixture_dir = TestDir::new("moon_test_single_file.in");
    let dir = TestDir::new_empty();
    let source = fs::read_to_string(fixture_dir.join("front_matter_permission.mbtx")).unwrap();
    let output = moon_cmd(&dir)
        .args(["run", "-", "--target", "wasm", "--dry-run"])
        .stdin(source)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let stdout = String::from_utf8(output).unwrap();

    assert!(
        stdout.lines().last().is_some_and(|line| {
            line.contains("--policy")
                && line.contains("stdin.mbtx")
                && line.contains("--policy-source-dir")
        }),
        "expected stdin to preserve the logical policy source directory:\n{stdout}"
    );
}

#[test]
fn test_single_file_mbtx_explicit_policy_overrides_embedded_policy() {
    let dir = TestDir::new("moon_test_single_file.in");
    fs::write(
        dir.join("explicit-policy.json"),
        r#"{"env":{"set":{"MBTX_POLICY":"explicit"}}}"#,
    )
    .unwrap();

    moon_cmd(&dir)
        .args([
            "run",
            "front_matter_permission.mbtx",
            "--target",
            "wasm",
            "--wasm-policy",
            "explicit-policy.json",
        ])
        .assert()
        .success()
        .stdout_eq("explicit\n");
}

#[test]
fn test_single_file_mbtx_explicit_policy_skips_malformed_embedded_policy() {
    let dir = TestDir::new("moon_test_single_file.in");
    fs::write(
        dir.join("explicit-policy.json"),
        r#"{"env":{"set":{"MBTX_POLICY":"explicit"}}}"#,
    )
    .unwrap();

    moon_cmd(&dir)
        .args([
            "run",
            "malformed_embedded_policy.mbtx",
            "--target",
            "wasm",
            "--wasm-policy",
            "explicit-policy.json",
        ])
        .assert()
        .success()
        .stdout_eq("explicit\n");
}

#[test]
fn test_single_file_mbtx_non_wasm_paths_skip_malformed_embedded_policy() {
    let dir = TestDir::new("moon_test_single_file.in");

    for target in ["js", "native"] {
        moon_cmd(&dir)
            .args([
                "run",
                "malformed_embedded_policy.mbtx",
                "--target",
                target,
                "--dry-run",
            ])
            .assert()
            .success();
    }
}

#[test]
fn test_single_file_mbtx_build_only_skips_malformed_embedded_policy() {
    let dir = TestDir::new("moon_test_single_file.in");

    moon_cmd(&dir)
        .args([
            "run",
            "malformed_embedded_policy.mbtx",
            "--target",
            "wasm",
            "--build-only",
        ])
        .assert()
        .success();
}

#[test]
fn test_single_file_mbtx_rejects_effective_malformed_embedded_policy() {
    let dir = TestDir::new("moon_test_single_file.in");

    moon_cmd(&dir)
        .args(["run", "malformed_embedded_policy.mbtx", "--target", "wasm"])
        .assert()
        .failure();
}

#[test]
fn test_single_file_mbtx_check() {
    let dir = TestDir::new("moon_test_single_file.in");
    let _ = get_stdout(&dir, ["check", "import_ok.mbtx"]);
}

#[test]
fn test_single_file_mbtx_build() {
    let dir = TestDir::new("moon_test_single_file.in");
    let stdout = get_stdout(&dir, ["build", "moonx_args.mbtx", "--dry-run"]);

    assert!(stdout.contains("moonx_args.mbtx"), "stdout: {stdout}");
    assert!(
        stdout.contains("-ignore-import-declaration"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("moonc link-core"), "stdout: {stdout}");
    assert!(
        stdout.contains("_build/moonx_args.mbtx/wasm/"),
        "stdout: {stdout}"
    );
    assert!(!stdout.contains("moonrun"), "stdout: {stdout}");
}

#[test]
fn test_single_file_mbtx_build_accepts_multiple_targets() {
    let dir = TestDir::new("moon_test_single_file.in");
    let _ = get_stdout(&dir, ["build", "moonx_args.mbtx", "--target", "wasm,js"]);

    assert!(
        dir.join("_build/moonx_args.mbtx/wasm/debug/build/single/single.wasm")
            .is_file()
    );
    assert!(
        dir.join("_build/moonx_args.mbtx/js/debug/build/single/single.js")
            .is_file()
    );
}

#[test]
fn test_project_mbtx_builds_standalone_input() {
    let dir = TestDir::new("test_filter/test_filter");
    fs::write(
        dir.join("A/script.mbtx"),
        r#"fn main {
  println("hello")
}
"#,
    )
    .unwrap();

    let stdout = get_stdout(
        &dir,
        ["build", "A/script.mbtx", "--target", "wasm", "--dry-run"],
    );

    assert!(stdout.contains("script.mbtx"), "stdout: {stdout}");
    assert!(!stdout.contains("hello.mbt"), "stdout: {stdout}");
}

#[test]
fn test_project_mbtx_check_uses_standalone_input() {
    let dir = TestDir::new("test_filter/test_filter");
    fs::write(
        dir.join("A/script.mbtx"),
        r#"fn main {
  println("hello")
}
"#,
    )
    .unwrap();

    moon_cmd(&dir)
        .args(["check", "A/script.mbtx", "--target", "wasm"])
        .assert()
        .success();

    let target_dir = standalone_target_dir(dir.join("A"), "script.mbtx");
    let metadata = target_scoped_packages_json_path(target_dir, "wasm", "debug");
    assert!(
        metadata.is_file(),
        "standalone check should publish file-scoped package metadata"
    );
}

#[test]
fn test_single_file_mbtx_run_does_not_warn_about_supported_targets() {
    let dir = TestDir::new("moon_test_single_file.in");
    let stderr = get_stderr(&dir, ["run", "import_ok.mbtx"]);

    assert!(
        !stderr.contains("Package `moon/test/single` does not declare `supported_targets`"),
        "stderr: {stderr}"
    );
}

#[test]
fn test_standalone_mbtx_run_rejects_relative_dependency_cache() {
    let dir = TestDir::new("moon_test_single_file.in");

    moon_cmd(&dir)
        .env("MOON_DEP_CACHE", "relative")
        .args(["run", "with_main.mbtx"])
        .assert()
        .failure()
        .stderr_eq(
            "Error: Failed to resolve the module dependency graph\n\nCaused by:\n    MOON_DEP_CACHE must be an absolute path or `off`\n",
        );
}

#[test]
fn test_single_file_run_inputs_share_immutable_dependency_sources() {
    let mbtx_dir = TestDir::new("moon_test_single_file.in");
    let inline_dir = TestDir::new_empty();
    let stdin_dir = TestDir::new_empty();
    let dependency_cache = tempfile::TempDir::new().unwrap();
    let source = fs::read_to_string(mbtx_dir.join("import_ok.mbtx")).unwrap();

    moon_cmd(&mbtx_dir)
        .env("MOON_DEP_CACHE", dependency_cache.path())
        .args(["run", "import_ok.mbtx"])
        .assert()
        .success()
        .stdout_eq("hello\n");

    assert!(!mbtx_dir.join(".mooncakes/moonbitlang/x").exists());
    let cached_source = dependency_cache
        .path()
        .join("v1/sources/moonbitlang/x/0.5.5");
    assert!(cached_source.join("moon.mod").is_file());
    let checksum = fs::read_to_string(cached_source.join(".moon-source-archive-checksum")).unwrap();
    assert_eq!(checksum.len(), 64);
    assert!(checksum.bytes().all(|byte| byte.is_ascii_hexdigit()));

    moon_cmd(&inline_dir)
        .env("MOON_DEP_CACHE", dependency_cache.path())
        .args(["run", "--frozen"])
        .arg(format!("-e={source}"))
        .assert()
        .success()
        .stdout_eq("hello\n");
    assert!(!inline_dir.join(".mooncakes/moonbitlang/x").exists());

    moon_cmd(&stdin_dir)
        .env("MOON_DEP_CACHE", dependency_cache.path())
        .args(["run", "--frozen", "-"])
        .stdin(source)
        .assert()
        .success()
        .stdout_eq("hello\n");
    assert!(!stdin_dir.join(".mooncakes/moonbitlang/x").exists());
}

#[test]
fn test_single_file_mbtx_dry_run_prints_dependencies_before_script() {
    let dir = TestDir::new("moon_test_single_file.in");
    let stdout = get_stdout(
        &dir,
        ["run", "import_ok.mbtx", "--target", "wasm", "--dry-run"],
    );
    let dependency_command = stdout
        .lines()
        .position(|line| line.contains(".mooncakes/moonbitlang/x/stack/stack.mbt"))
        .expect("dry run should print the dependency package command");
    let script_command = stdout
        .lines()
        .position(|line| line.contains("-pkg moon/test/single "))
        .expect("dry run should print the script package command");

    assert!(
        dependency_command < script_command,
        "dependency commands should be printed before script commands:\n{stdout}"
    );
}

#[test]
fn test_single_file_mbtx_reuses_dependency_graph_after_script_change() {
    let dir = TestDir::new("moon_test_single_file.in");
    let args = ["run", "import_ok.mbtx", "--target", "wasm"];
    let stdout = get_stdout(&dir, args);
    assert!(stdout.contains("hello"));

    let build_dir = dir.join("_build/import_ok.mbtx/wasm/debug/build");
    let dependency_core = build_dir.join(".mooncakes/moonbitlang/x/stack/stack.core");
    let n2_db = dir.join("_build/import_ok.mbtx/.moon_db");
    assert!(dependency_core.is_file());
    assert!(n2_db.is_file());

    let dependency_modified = fs::metadata(&dependency_core)
        .expect("dependency artifact should have metadata")
        .modified()
        .expect("dependency artifact should have a modification time");
    thread::sleep(Duration::from_millis(100));
    let script = dir.join("import_ok.mbtx");
    let source = fs::read_to_string(&script).expect("script fixture should be readable");
    let original_output = r#"println("hello")"#;
    assert_eq!(
        source.matches(original_output).count(),
        1,
        "script fixture should contain exactly one output to replace",
    );
    let source = source.replacen(original_output, r#"println("updated script")"#, 1);
    fs::write(&script, source).expect("script fixture should be writable");

    let stdout = get_stdout(&dir, args);
    assert!(stdout.contains("updated script"));
    assert_eq!(
        fs::metadata(dependency_core)
            .expect("dependency artifact should still have metadata")
            .modified()
            .expect("dependency artifact should still have a modification time"),
        dependency_modified,
        "changing only the script should not rebuild dependency packages",
    );
}

#[test]
fn test_single_file_mbtx_run_block_import() {
    let dir = TestDir::new("moon_test_single_file.in");
    let stdout = get_stdout(&dir, ["run", "import_block_ok.mbtx"]);
    assert!(stdout.contains("hello"));
}

#[test]
fn test_single_file_mbtx_builds_original_source() {
    let dir = TestDir::new("moon_test_single_file.in");
    let stdout = get_stdout(&dir, ["run", "import_ok.mbtx", "--dry-run"]);
    let command = stdout
        .lines()
        .find(|line| line.contains("-pkg moon/test/single "))
        .expect("dry-run should contain the synthetic package build");

    assert!(command.contains("import_ok.mbtx"), "command: {command}");
    assert!(
        command.contains("-ignore-import-declaration"),
        "command: {command}"
    );
}

#[test]
fn mbtx_import_all_obeys_header_and_command_warning_settings() {
    let dir = TestDir::new_empty();
    fs::write(
        dir.join("script.mbtx"),
        r#"----
warnings = "-27"
import {
  "moonbitlang/core/math" *
}
----
fn main { println(pow(2.0, 3.0)) }
"#,
    )
    .unwrap();
    moon_cmd(&dir)
        .args(["check", "script.mbtx", "--quiet", "--output-json"])
        .assert()
        .success()
        .stdout_eq("")
        .stderr_eq("");
    let output = moon_cmd(&dir)
        .args([
            "check",
            "script.mbtx",
            "--quiet",
            "--output-json",
            "--warn-list=+27@27",
        ])
        .assert()
        .code(1)
        .stderr_eq("");
    let diagnostic: serde_json::Value =
        serde_json::from_slice(&output.get_output().stdout).unwrap();
    assert_eq!(diagnostic["error_code"], 27);
    assert_eq!(diagnostic["level"], "error");
    assert_eq!(diagnostic["loc"], "4:27-4:28");
    assert!(std::path::Path::new(diagnostic["path"].as_str().unwrap()).ends_with("script.mbtx"));
}

#[test]
fn test_single_file_mbtx_run_multiple_import_all_aliases() {
    let dir = TestDir::new("moon_test_single_file.in");
    moon_cmd(&dir)
        .args(["run", "import_all_alias.mbtx"])
        .assert()
        .success()
        .stdout_eq("8\nhello\n")
        .stderr_eq(snapbox::str![[r#"
Warning: [0027]
   ╭─[ [..]/import_all_alias.mbtx:3:27 ]
   │
 3 │   "moonbitlang/core/math" *,
   │                           ┬[..]
   │                           ╰── Importing all symbols from `moonbitlang/core/math` with `*` is deprecated. Use qualified names or explicit `using` declarations.
───╯
Warning: [0027]
   ╭─[ [..]/import_all_alias.mbtx:4:36 ]
   │
 4 │   "moonbitlang/core/encoding/utf8" *,
   │                                    ┬[..]
   │                                    ╰── Importing all symbols from `moonbitlang/core/encoding/utf8` with `*` is deprecated. Use qualified names or explicit `using` declarations.
───╯

"#]]);
}

#[test]
fn test_single_file_mbtx_dry_run_preserves_import_all_alias() {
    let dir = TestDir::new("moon_test_single_file.in");
    let stdout = get_stdout(&dir, ["run", "import_all_alias.mbtx", "--dry-run"]);
    let command = stdout
        .lines()
        .find(|line| line.contains("-pkg moon/test/single "))
        .expect("dry-run should contain the synthetic package build");

    assert!(command.contains("math/math.mi:*math"), "command: {command}");
    assert!(command.contains("utf8/utf8.mi:*utf8"), "command: {command}");
}

#[test]
fn test_single_file_check_rejects_patch_file() {
    let dir = TestDir::new("moon_test_single_file.in");

    let patch_stderr = get_err_stderr(
        &dir,
        [
            "check",
            "front_matter_import_ok.mbt.md",
            "--patch-file",
            "patch.json",
        ],
    );
    assert!(
        patch_stderr.contains("does not support `--patch-file`"),
        "stderr: {patch_stderr}"
    );
}
