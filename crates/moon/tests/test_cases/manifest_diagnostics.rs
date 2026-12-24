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

fn assert_manifest_error(
    command: snapbox::cmd::Command,
    path: &Path,
    loc: &str,
    message: &str,
) -> serde_json::Value {
    let output = command
        .args(["--quiet", "--json"])
        .assert()
        .code(1)
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
    assert_eq!(report["messages"], serde_json::json!([]));
    assert_eq!(report["summary"]["moon_errors"], 0);
    assert!(report["summary"]["tasks_executed"].is_null());
    assert_eq!(report["summary"]["diagnostic_errors"], 1);
    let [diagnostic] = report["diagnostics"].as_array().unwrap().as_slice() else {
        panic!("expected one diagnostic: {report}");
    };
    assert_eq!(
        diagnostic["error_code"],
        if path.ends_with("moon.mod") {
            4212
        } else {
            4192
        }
    );
    assert_eq!(diagnostic["level"], "error");
    assert_eq!(diagnostic["message"], message);
    assert_eq!(diagnostic["loc"], loc);
    assert_eq!(
        dunce::simplified(Path::new(diagnostic["path"].as_str().unwrap())),
        dunce::canonicalize(path).unwrap()
    );
    diagnostic.clone()
}

#[test]
fn undeclared_module_dependency_points_to_the_active_import() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.work"), "members = [\"./app\", \"./lib\"]\n").unwrap();
    for member in ["app", "lib"] {
        std::fs::create_dir(dir.join(member)).unwrap();
        std::fs::write(
            dir.join(format!("{member}/moon.mod")),
            format!("name = \"demo/{member}\"\n"),
        )
        .unwrap();
    }
    // Both modules are visible in the workspace, but app has no dependency on lib.
    std::fs::create_dir(dir.join("lib/math")).unwrap();
    std::fs::write(dir.join("lib/math/moon.pkg"), "").unwrap();
    let manifest = dir.join("app/moon.pkg");
    std::fs::write(
        &manifest,
        r#"#cfg(target = "js")
import { "demo/lib/math" @first }
#cfg(target = "native")
import { "demo/lib/math" @active }
"#,
    )
    .unwrap();
    assert_manifest_error(
        moon_cmd(&dir).args(["check", "--target", "native"]),
        &manifest,
        "4:10-4:25",
        "Module `demo/app` must declare a dependency on `demo/lib` to use package `demo/lib/math`",
    );
}

#[test]
fn virtual_implementation_error_points_to_the_import() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"demo/app\"\n").unwrap();
    std::fs::create_dir(dir.join("api")).unwrap();
    std::fs::write(dir.join("api/moon.pkg"), "virtual(has_default: false)\n").unwrap();
    std::fs::write(dir.join("api/pkg.mbti"), "package \"demo/app/api\"\n").unwrap();
    std::fs::create_dir(dir.join("impl")).unwrap();
    std::fs::write(
        dir.join("impl/moon.pkg"),
        "virtual(implement: \"demo/app/api\")\n",
    )
    .unwrap();
    // The implementation is valid. The importing package must name the virtual package.
    let manifest = dir.join("moon.pkg");
    std::fs::write(&manifest, "import {\n  \"demo/app/impl\" @app_impl,\n}\n").unwrap();
    assert_manifest_error(
        moon_cmd(&dir).arg("check"),
        &manifest,
        "2:3-2:18",
        "Import the virtual package instead of its implementation `demo/app/impl`",
    );
}

fn virtual_package_workspace(app: &str) -> TestDir {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.work"), "members = [\"./app\", \"./lib\"]\n").unwrap();
    let implementation = format!("virtual(implement: \"{app}/api\")\n");
    // The workspace makes lib visible without making it a dependency of app.
    for (package, manifest) in [
        ("lib/math", ""),
        ("app/regular", ""),
        ("app/api", "virtual(has_default: false)\n"),
        ("app/first", &implementation),
        ("app/second", &implementation),
    ] {
        std::fs::create_dir_all(dir.join(package)).unwrap();
        std::fs::write(dir.join(package).join("moon.pkg"), manifest).unwrap();
    }
    std::fs::write(dir.join("lib/moon.mod"), "name = \"demo/lib\"\n").unwrap();
    std::fs::write(dir.join("app/moon.mod"), format!("name = \"{app}\"\n")).unwrap();
    std::fs::write(
        dir.join("app/api/pkg.mbti"),
        format!("package \"{app}/api\"\n"),
    )
    .unwrap();
    dir
}

#[test]
fn virtual_implement_errors_point_to_the_target() {
    let dir = virtual_package_workspace("demo/app");
    let manifest = dir.join("app/moon.pkg");
    for (source, loc, message) in [
        (
            r#"virtual(implement: "demo/app/missing")"#,
            "1:20-1:38",
            "Cannot find package `demo/app/missing`",
        ),
        (
            r#"options(implement: "demo/lib/math")"#,
            "1:20-1:35",
            "Module `demo/app` must declare a dependency on `demo/lib` to use package `demo/lib/math`",
        ),
        (
            r#"virtual(implement: "demo/app/regular")"#,
            "1:20-1:38",
            "Package `demo/app/regular` is not a virtual package",
        ),
    ] {
        std::fs::write(&manifest, source).unwrap();
        assert_manifest_error(moon_cmd(&dir).arg("check"), &manifest, loc, message);
    }
}

#[test]
fn virtual_override_errors_point_to_the_invalid_entry() {
    let dir = virtual_package_workspace("demo/app");
    let manifest = dir.join("app/moon.pkg");
    // A valid first override must not be highlighted with the invalid second one.
    for (target, loc, message) in [
        (
            "demo/app/missing",
            "3:3-3:21",
            "Cannot find package `demo/app/missing`",
        ),
        (
            "demo/lib/math",
            "3:3-3:18",
            "Module `demo/app` must declare a dependency on `demo/lib` to use package `demo/lib/math`",
        ),
        (
            "demo/app/regular",
            "3:3-3:21",
            "Package `demo/app/regular` does not implement a virtual package",
        ),
    ] {
        let source = format!("options(overrides: [\n  \"demo/app/first\",\n  \"{target}\",\n])\n");
        std::fs::write(&manifest, source).unwrap();
        assert_manifest_error(moon_cmd(&dir).arg("check"), &manifest, loc, message);
    }
}

#[test]
fn virtual_override_conflict_points_to_both_entries() {
    // The first implementation must also be found for modules without a username.
    let dir = virtual_package_workspace("app");
    let manifest = dir.join("app/moon.pkg");
    // Repeating the same implementation still has two distinct source ranges.
    for (second, loc) in [("second", "3:3-3:15"), ("first", "3:3-3:14")] {
        let source = format!("options(overrides: [\n  \"app/first\",\n  \"app/{second}\",\n])\n");
        std::fs::write(&manifest, source).unwrap();
        let diagnostic = assert_manifest_error(
            moon_cmd(&dir).arg("check"),
            &manifest,
            loc,
            "Virtual package `app/api` is overridden more than once",
        );
        let [first] = diagnostic["children"].as_array().unwrap().as_slice() else {
            panic!("expected one related location: {diagnostic}");
        };
        assert_eq!(first["loc"], "2:3-2:14");
        assert_eq!(first["message"], "first override here");
    }
}

// Quiet JSON must still carry a diagnostic. A user log would disappear here.
fn assert_package_deprecation(source: &str, loc: &str, message: &str) {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/diagnostics\"\n").unwrap();
    std::fs::write(dir.join("moon.pkg"), source).unwrap();
    std::fs::write(dir.join("lib.mbt"), "pub fn answer() -> Int { 42 }\n").unwrap();
    let output = moon_cmd(&dir)
        .args(["check", "--quiet", "--json"])
        .assert()
        .success()
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
    assert_eq!(report["summary"]["diagnostic_warnings"], 1);
    assert_eq!(report["diagnostics"][0]["level"], "warning");
    assert_eq!(report["diagnostics"][0]["loc"], loc);
    let output = moon_cmd(&dir)
        .args(["check", "--quiet", "--output-json", "--warn-list=@27"])
        .assert()
        .code(1)
        .stderr_eq("");
    let warning: serde_json::Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
    assert_eq!(warning["$message_type"], "diagnostic");
    assert_eq!(warning["error_code"], 27);
    assert_eq!(warning["level"], "error");
    assert_eq!(warning["loc"], loc);
    assert_eq!(warning["message"], message);
    assert!(Path::new(warning["path"].as_str().unwrap()).ends_with("moon.pkg"));
    moon_cmd(&dir)
        .args(["check", "--quiet", "--output-json", "--warn-list=-27"])
        .assert()
        .success()
        .stdout_eq("")
        .stderr_eq("");
}

#[test]
fn removed_alert_list_points_to_the_quoted_key() {
    assert_package_deprecation(
        "options(\n  \"alert-list\": \"-foo\",\n)\n",
        "2:3-2:15",
        r#"`alert-list` is no longer supported by Moon. Use `warnings` in `moon.pkg`, for example `warnings = "-alert_foo"` for `-foo`."#,
    );
}

#[test]
fn deprecated_link_exports_points_to_the_nested_key() {
    assert_package_deprecation(
        r#"pkgtype(kind: "library")
options(link: {
  "js": { "exports": [] }
})"#,
        "3:11-3:20",
        "`link.js.exports` is deprecated; use `#export_name` attributes in MoonBit source instead.",
    );
}

#[test]
fn wildcard_imports_are_rejected_before_compilation() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/diagnostics\"\n").unwrap();
    let path = dir.join("moon.pkg");
    for (source, loc) in [
        (r#"import { "moonbitlang/core/math" * }"#, "1:34-1:35"),
        (r#"import { "moonbitlang/core/math" @lib * }"#, "1:39-1:40"),
    ] {
        std::fs::write(&path, source).unwrap();
        assert_manifest_error(
            moon_cmd(&dir).arg("check"),
            &path,
            loc,
            "unrecognized token",
        );
    }
}

#[test]
fn fmt_reports_legacy_package_kind_warnings_before_migration() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/diagnostics\"\n").unwrap();
    let source = r#"{"is-main": true, "link": true, "warn-list": "@27"}"#;
    std::fs::write(dir.join("moon.pkg.json"), source).unwrap();

    // Only fmt accepts legacy manifests. Promoting 27 must stop the migration.
    moon_cmd(&dir)
        .args(["fmt", "--quiet"])
        .assert()
        .code(1)
        .stdout_eq("")
        .stderr_eq(snapbox::str![[r#"
Error: [0027] [..]/moon.pkg.json: `is-main: true` is deprecated; use `pkgtype(kind: "executable")` instead.
Error: [0027] [..]/moon.pkg.json: `link: true` is deprecated; remove it from executable packages.

"#]]);
    assert_eq!(
        std::fs::read_to_string(dir.join("moon.pkg.json")).unwrap(),
        source
    );
    assert!(!dir.join("moon.pkg").exists());
}

#[test]
fn build_commands_finish_manifest_diagnostics_before_stopping() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/diagnostics\"\n").unwrap();
    std::fs::write(
        dir.join("moon.pkg"),
        "options(is_main: true, link: false)\n",
    )
    .unwrap();
    // No command may reach the compiler after the discovery phase is rejected.
    std::fs::write(dir.join("main.mbt"), "this is deliberately invalid\n").unwrap();
    for command in ["build", "run", "test", "bench", "bundle"] {
        let output = moon_cmd(&dir)
            .arg(command)
            .args((command == "run").then_some("."))
            .args(["--output-json", "--quiet", "--deny-warn"])
            .assert()
            .code(1)
            .stderr_eq("");
        let diagnostics = serde_json::Deserializer::from_slice(&output.get_output().stdout)
            .into_iter::<serde_json::Value>()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(diagnostics.len(), 2, "{command}: {diagnostics:?}");
        for diagnostic in diagnostics {
            assert_eq!(diagnostic["error_code"], 27);
            assert_eq!(diagnostic["level"], "error");
        }
    }
}

#[test]
fn terminal_commands_finish_manifest_diagnostics_before_side_effects() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/diagnostics\"\n").unwrap();
    std::fs::write(
        dir.join("moon.pkg"),
        "warnings = \"@27\"\noptions(is_main: true, link: false)\n",
    )
    .unwrap();
    let source = "fn main{println(\"hello\")}\n";
    std::fs::write(dir.join("main.mbt"), source).unwrap();
    for args in [
        &["fmt"][..],
        &["info"][..],
        &["doc"][..],
        &["tree", "--package"][..],
    ] {
        moon_cmd(&dir)
            .args(args)
            .arg("--quiet")
            .assert()
            .code(1)
            .stdout_eq("")
            .stderr_eq(snapbox::str![[r#"
Error: [0027]
   ╭─[ [..]moon.pkg:2:9 ]
   │
 2 │ options(is_main: true, link: false)
   │         ───┬───[..]
   │            ╰───── `is-main: true` is deprecated; use `pkgtype(kind: "executable")` instead.
───╯
Error: [0027]
   ╭─[ [..]moon.pkg:2:24 ]
   │
 2 │ options(is_main: true, link: false)
   │                        ──┬─[..]
   │                          ╰─── `link: false` is deprecated; remove it.
───╯

"#]]);
        assert_eq!(
            std::fs::read_to_string(dir.join("main.mbt")).unwrap(),
            source
        );
        assert!(!dir.join("pkg.generated.mbti").exists());
    }
    // The aggregate format preserves errors in its existing field, including
    // every promoted warning, without producing a partial dependency tree.
    let output = moon_cmd(&dir)
        .args(["tree", "--package", "--json", "--quiet"])
        .assert()
        .failure()
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
    assert_eq!(report["status"], "failure");
    assert_eq!(
        report["error"],
        "`is-main: true` is deprecated; use `pkgtype(kind: \"executable\")` instead.\n`link: false` is deprecated; remove it."
    );
    assert_eq!(report["logs"], serde_json::json!([]));
    assert_eq!(report["nodes"], serde_json::json!([]));
}

#[test]
fn denied_manifest_warnings_are_all_reported_before_stopping_check() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/diagnostics\"\n").unwrap();
    std::fs::write(
        dir.join("moon.pkg"),
        "options(is_main: true, link: false)\n",
    )
    .unwrap();
    // Compilation must not start after discovery reports denied warnings.
    std::fs::write(dir.join("main.mbt"), "this is deliberately invalid\n").unwrap();

    for format in ["--json", "--output-json"] {
        let output = moon_cmd(&dir)
            .args(["check", format, "--quiet", "--deny-warn"])
            .assert()
            .code(1)
            .stderr_eq("");
        let diagnostics: Vec<serde_json::Value> = if format == "--json" {
            let report: serde_json::Value =
                serde_json::from_slice(&output.get_output().stdout).unwrap();
            assert_eq!(report["messages"], serde_json::json!([]));
            assert_eq!(report["summary"]["diagnostic_errors"], 2);
            assert!(report["summary"]["tasks_executed"].is_null());
            report["diagnostics"].as_array().unwrap().clone()
        } else {
            serde_json::Deserializer::from_slice(&output.get_output().stdout)
                .into_iter()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(diagnostics.len(), 2);
        for diagnostic in diagnostics {
            assert_eq!(diagnostic["error_code"], 27);
            assert_eq!(diagnostic["level"], "error");
        }
    }
}

#[test]
fn denied_package_warning_does_not_hide_a_resolution_error() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/diagnostics\"\n").unwrap();
    for (package, manifest) in [
        (
            "app",
            "import { \"test/diagnostics/b\" @x, \"test/diagnostics/c\" @x }\nimport { \"test/diagnostics/other/app\" @app } for \"test\"\n",
        ),
        ("other/app", ""),
        ("b", "pkgtype(kind: \"executable\")\nexperimental = true\n"),
        ("c", ""),
    ] {
        let root = dir.join(package);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("moon.pkg"), manifest).unwrap();
    }
    // Resolution discovers both the implicit blackbox alias warning and the
    // conflicting @x imports. Promoting the former must not replace the latter.
    for (command, format) in [
        ("check", "--json"),
        ("check", "--output-json"),
        ("build", "--output-json"),
        ("test", "--output-json"),
        ("bench", "--output-json"),
        ("bundle", "--output-json"),
    ] {
        let output = moon_cmd(&dir)
            .args([command, format, "--quiet", "--deny-warn", "--target", "js"])
            .assert()
            .code(1)
            .stderr_eq("");
        let diagnostics: Vec<serde_json::Value> = if format == "--json" {
            let report: serde_json::Value =
                serde_json::from_slice(&output.get_output().stdout).unwrap();
            assert_eq!(report["messages"], serde_json::json!([]));
            report["diagnostics"].as_array().unwrap().clone()
        } else {
            serde_json::Deserializer::from_slice(&output.get_output().stdout)
                .into_iter()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        let mut codes = diagnostics
            .iter()
            .map(|diagnostic| {
                assert_eq!(diagnostic["level"], "error");
                diagnostic["error_code"].as_u64().unwrap()
            })
            .collect::<Vec<_>>();
        codes.sort_unstable();
        assert_eq!(codes, [29, 4192]);
    }

    // Unnumbered package warnings are also delivered before the resolution error.
    // Their display remains controlled by the User Log, independently of --deny-warn.
    moon_cmd(&dir)
        .args(["build", "--output-json", "--target", "js", "--deny-warn"])
        .assert()
        .code(1)
        .stderr_eq(snapbox::str![[r#"
Warning: Package `test/diagnostics/app` depends on executable package `test/diagnostics/b` via `import` in package directory "[..]/app". This dependency will become an error in a future release. Move reusable APIs into a library package and keep executable packages as entrypoints.
Warning: Package `test/diagnostics/app` depends on experimental package `test/diagnostics/b`. Set `options("allow-experimental-packages": ["test/diagnostics/b"])` in the importing package's moon.pkg to acknowledge this dependency.

"#]]);

    // Tree's aggregate JSON has no diagnostic array: both messages must survive
    // in its error field even when resolution itself fails.
    std::fs::write(
        dir.join("moon.mod"),
        "name = \"test/diagnostics\"\nwarnings = \"@29\"\n",
    )
    .unwrap();
    let output = moon_cmd(&dir)
        .args(["tree", "--package", "--json", "--quiet", "--target", "js"])
        .assert()
        .failure()
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&output.get_output().stdout).unwrap();
    let error = report["error"].as_str().unwrap();
    assert!(error.starts_with(
        "Blackbox tests implicitly import `test/diagnostics/app` as `@app`. Give `test/diagnostics/other/app` a different alias.\n"
    ));
    assert!(error.contains("Conflicting import alias:"));
    assert_eq!(report["logs"], serde_json::json!([]));
    assert_eq!(report["nodes"], serde_json::json!([]));
}

#[test]
fn conflicting_package_fields_reach_terminal_and_json() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/conflict\"\n").unwrap();
    std::fs::write(
        dir.join("moon.pkg"),
        "pkgtype(kind: \"library\")\r\noptions(\"猫\": false, is_main: true)\r\n",
    )
    .unwrap();
    let report = moon_cmd(&dir)
        .args(["check", "--json", "--quiet"])
        .assert()
        .failure()
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&report.get_output().stdout).unwrap();
    assert_eq!(report["summary"]["diagnostic_errors"], 1);
    assert_eq!(report["messages"], serde_json::json!([]));
    let diagnostics = report["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1);
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic["error_code"], 4192);
    assert!(diagnostic.get("fixes").is_none());
    assert_eq!(diagnostic["level"], "error");
    assert_eq!(diagnostic["loc"], "1:1-1:8");
    assert_eq!(diagnostic["children"][0]["loc"], "2:21-2:28");
    let stream = moon_cmd(&dir)
        .args(["check", "--output-json", "--quiet"])
        .assert()
        .failure()
        .stderr_eq("");
    assert_eq!(
        &serde_json::from_slice::<serde_json::Value>(&stream.get_output().stdout).unwrap(),
        diagnostic
    );
    moon_cmd(&dir)
        .args(["check", "--quiet"])
        .assert()
        .code(1)
        .stdout_eq("")
        .stderr_eq(snapbox::str![[r#"
[E4192] Error: `pkgtype(kind: "library")` conflicts with `is-main: true`
   ╭─[ [..]moon.pkg:1:1 ]
   │
 1 │ pkgtype(kind: "library")
   │ ───┬───[..]
   │    ╰───── `pkgtype` declared here
 2 │ options("猫": false, is_main: true)
   │                      ───┬───[..]
   │                         ╰───── `is_main` declared here
───╯

"#]]);
}

#[test]
fn package_kind_warning_has_the_same_source_range_in_raw_and_json_output() {
    let dir = TestDir::new_empty();
    let manifest = dir.join("moon.pkg");
    std::fs::write(dir.join("moon.mod"), "name = \"test/diagnostics\"\n").unwrap();
    std::fs::write(dir.join("lib.mbt"), "pub fn answer() -> Int { 42 }\n").unwrap();
    // The quoted key starts at column 36 in Unicode scalars, after both a CJK
    // character and a surrogate pair in UTF-16. A comment mentions it first.
    std::fs::write(
        &manifest,
        "// link\r\nformatter(ignore: [\"日😀\"]); options(\"link\": {})\r\n",
    )
    .unwrap();

    let stream = moon_cmd(&dir)
        .args(["check", "--output-json", "--quiet"])
        .assert()
        .success();
    let diagnostic: serde_json::Value =
        serde_json::from_slice(&stream.get_output().stdout).unwrap();
    assert_eq!(diagnostic["$message_type"], "diagnostic");
    assert_eq!(diagnostic["level"], "warning");
    assert_eq!(diagnostic["error_code"], 27);
    assert_eq!(diagnostic["loc"], "2:36-2:42");
    assert_eq!(
        Path::new(diagnostic["path"].as_str().unwrap()),
        dunce::canonicalize(manifest).unwrap()
    );
    assert!(diagnostic["message"].as_str().unwrap().contains("pkgtype"));

    // An up-to-date check still diagnoses its manifest once, independently of
    // compiler actions. The aggregate counts it alongside source diagnostics.
    let report = moon_cmd(&dir)
        .args(["check", "--json", "--quiet"])
        .assert()
        .success()
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&report.get_output().stdout).unwrap();
    assert_eq!(report["diagnostics"], serde_json::json!([diagnostic]));
    assert_eq!(report["summary"]["diagnostic_warnings"], 1);
    assert_eq!(report["summary"]["moon_warnings"], 0);

    moon_cmd(&dir)
        .args(["check", "--no-render", "--deny-warn", "--quiet"])
        .assert()
        .code(1)
        .stdout_eq("")
        .stderr_eq(snapbox::str![[r#"
Error: [..]/moon.pkg:2:36-2:42 [E0027] Package manifest `[..]/moon.pkg` configures `link` without declaring `pkgtype`. Declare the intended package kind explicitly.

"#]]);

    // Declaring an executable keeps the old boolean redundant. A structured
    // link alongside that declaration is supported and clears the diagnostic.
    std::fs::write(dir.join("lib.mbt"), "fn main {}\n").unwrap();
    for (link, warnings) in [("false", 1), ("{}", 0)] {
        std::fs::write(
            dir.join("moon.pkg"),
            format!("pkgtype(kind: \"executable\")\noptions(link: {link})\n"),
        )
        .unwrap();
        let report = moon_cmd(&dir)
            .args(["check", "--json", "--target", "wasm-gc,js"])
            .assert()
            .success()
            .stderr_eq("");
        let report: serde_json::Value =
            serde_json::from_slice(&report.get_output().stdout).unwrap();
        assert_eq!(report["diagnostics"].as_array().unwrap().len(), warnings);
        assert_eq!(report["summary"]["diagnostic_warnings"], warnings);
        if warnings == 1 {
            assert_eq!(report["diagnostics"][0]["loc"], "2:9-2:13");
        }
    }
}

#[test]
fn is_main_warning_points_to_its_key_in_json() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/mainflag\"\n").unwrap();
    std::fs::write(dir.join("main.mbt"), "fn main {}\n").unwrap();
    let path = dir.join("moon.pkg");
    let before = "// 猫\r\noptions(\"is-main\": true); // keep\r\n";
    std::fs::write(&path, before).unwrap();
    let stream = moon_cmd(&dir)
        .args(["check", "--output-json", "--quiet"])
        .assert()
        .success()
        .stderr_eq("");
    let warning: serde_json::Value = serde_json::from_slice(&stream.get_output().stdout).unwrap();
    assert_eq!(warning["error_code"], 27);
    assert_eq!(warning["level"], "warning");
    assert_eq!(warning["loc"], "2:9-2:18");
    // The warning labels the key. The fix replaces the declaration up to
    // the semicolon, preserving the trailing comment.
    let edit = &warning["fixes"][0]["edits"][0];
    assert_eq!(edit["loc"], "2:1-2:26");
    assert_eq!(edit["expect"], "options(\"is-main\": true);");

    let report = moon_cmd(&dir)
        .args(["check", "--json", "--quiet", "--deny-warn"])
        .assert()
        .code(1)
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&report.get_output().stdout).unwrap();
    assert_eq!(report["diagnostics"][0]["level"], "error");
    assert_eq!(report["diagnostics"][0]["loc"], warning["loc"]);
    assert_eq!(report["summary"]["diagnostic_errors"], 1);
    assert_eq!(report["messages"], serde_json::json!([]));
}

#[test]
fn warning_27_obeys_module_package_and_command_settings() {
    let dir = TestDir::new_empty();
    std::fs::write(
        dir.join("moon.mod"),
        "name = \"test/settings\"\nwarnings = \"-27\"\n",
    )
    .unwrap();
    let manifest = dir.join("moon.pkg");
    let source = "options(link: false)\n";
    std::fs::write(&manifest, source).unwrap();

    // An explicit package setting can re-enable the module's disabled warning.
    moon_cmd(&dir)
        .args(["check", "--quiet", "--output-json"])
        .assert()
        .success()
        .stdout_eq("");
    std::fs::write(
        &manifest,
        format!("warnings = \"+deprecated_syntax\"\n{source}"),
    )
    .unwrap();
    moon_cmd(&dir)
        .args([
            "check",
            "--quiet",
            "--output-json",
            "--warn-list=-26..28",
            "--deny-warn",
        ])
        .assert()
        .success()
        .stdout_eq("")
        .stderr_eq("");

    let aggregate = moon_cmd(&dir)
        .args(["check", "--quiet", "--json", "--deny-warn"])
        .assert()
        .code(1)
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&aggregate.get_output().stdout).unwrap();
    assert_eq!(report["messages"], serde_json::json!([]));
    assert_eq!(report["diagnostics"].as_array().unwrap().len(), 1);
    assert_eq!(report["summary"]["diagnostic_errors"], 1);
    let denied = &report["diagnostics"][0];
    assert_eq!(denied["level"], "error");
    assert_eq!(denied["error_code"], 27);
    let stream = moon_cmd(&dir)
        .args(["check", "--quiet", "--output-json", "--warn-list=@27"])
        .assert()
        .code(1)
        .stderr_eq("");
    assert_eq!(
        &serde_json::from_slice::<serde_json::Value>(&stream.get_output().stdout).unwrap(),
        denied
    );

    let limited = moon_cmd(&dir)
        .args(["check", "--json", "--diagnostic-limit", "0"])
        .assert()
        .success()
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&limited.get_output().stdout).unwrap();
    assert_eq!(report["diagnostics"], serde_json::json!([]));
    assert_eq!(report["summary"]["hidden_diagnostic_warnings"], 1);
}

#[test]
fn check_json_keeps_a_manifest_warning_when_discovery_fails() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/diagnostics\"\n").unwrap();
    // Reading this manifest reports the legacy link before validating local rules.
    std::fs::write(
        dir.join("moon.pkg"),
        r#"options(link: {})
rule(name: "duplicate", command: "first")
rule(name: "duplicate", command: "second")
"#,
    )
    .unwrap();

    for denied in [false, true] {
        let result = moon_cmd(&dir)
            .args(["check", "--json", "--quiet"])
            .args(denied.then_some("--deny-warn"))
            .assert()
            .failure()
            .stderr_eq("");
        let report: serde_json::Value =
            serde_json::from_slice(&result.get_output().stdout).unwrap();
        assert_eq!(report["status"], "failure");
        let diagnostics = report["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 2);
        let link = diagnostics.iter().find(|d| d["error_code"] == 27).unwrap();
        assert_eq!(link["loc"], "1:9-1:13");
        let duplicate = diagnostics
            .iter()
            .find(|d| d["error_code"] == 4192)
            .unwrap();
        assert_eq!(duplicate["level"], "error");
        assert_eq!(duplicate["message"], "Duplicate rule name `duplicate`");
        assert_eq!(duplicate["loc"], "3:12-3:23");
        assert_eq!(duplicate["children"][0]["loc"], "2:12-2:23");
        assert_eq!(
            report["summary"]["diagnostic_warnings"],
            usize::from(!denied)
        );
        assert_eq!(
            report["summary"]["diagnostic_errors"],
            1 + usize::from(denied)
        );
        assert_eq!(report["summary"]["moon_errors"], 0);
        assert_eq!(report["messages"], serde_json::json!([]));
    }
}

#[test]
fn manifest_diagnostics_reach_build_commands() {
    let dir = TestDir::new_empty();
    std::fs::write(
        dir.join("moon.mod"),
        "name = \"test/diagnostics\"\noptions(checksum: \"obsolete\", scripts: {\"prebuild\": \"unused-command\"}, \"--moonbit-unstable-prebuild\": \"build.js\")",
    )
    .unwrap();
    std::fs::write(dir.join("main.mbt"), "fn main {}\n").unwrap();
    std::fs::write(
        dir.join("moon.pkg"),
        r#"warnings = "-alert_foo"
options(
  "is-main": true,
  "alert-list": "-foo",
  "bin-name": "obsolete-name",
  link: {
    "native": { "cc_link_flags": "-lm" },
    "wasm-gc": { "exports": [] }
  },
  "test-import-all": "ignored",
)
"#,
    )
    .unwrap();
    let dry_run = get_stdout(&dir, ["build", "--target", "wasm-gc", "--dry-run"]);
    let compile = dry_run
        .lines()
        .find(|line| line.contains("build-package"))
        .unwrap();
    let argv = shlex::split(compile).expect("valid command arguments");
    assert!(argv.windows(2).any(|pair| pair == ["-w", "-alert_foo"]));
    assert!(!argv.iter().any(|arg| arg == "-alert"));
    moon_cmd(&dir)
        .args(["build", "--target", "wasm-gc"])
        .assert()
        .success()
        .stderr_eq(snapbox::str![[r#"
Warning: Unknown configuration key `checksum` in `[..]/moon.mod`.
Warning: Unknown configuration key `scripts.prebuild` in `[..]/moon.mod`.
Warning: [0027]
   ╭─[ [..]/moon.pkg:4:3 ]
   │
 4 │   "alert-list": "-foo",
   │   ──────┬─────[..]
   │         ╰─────── `alert-list` is no longer supported by Moon. Use `warnings` in `moon.pkg`, for example `warnings = "-alert_foo"` for `-foo`.
───╯
Warning: Unknown configuration key `bin-name` in `[..]/moon.pkg`.
Warning: Unknown configuration key `test-import-all` in `[..]/moon.pkg`.
Warning: [0027]
   ╭─[ [..]/moon.pkg:3:3 ]
   │
 3 │   "is-main": true,
   │   ────┬────[..]
   │       ╰────── `is-main: true` is deprecated; use `pkgtype(kind: "executable")` instead.
───╯
Warning: [0027]
   ╭─[ [..]/moon.pkg:6:3 ]
   │
 6 │   link: {
   │   ──┬─[..]
   │     ╰─── Package manifest `[..]/moon.pkg` configures `link` without declaring `pkgtype`. Declare the intended package kind explicitly.
───╯
Warning: Unknown configuration key `link.native.cc_link_flags` in `[..]/moon.pkg`.
Warning: [0027]
   ╭─[ [..]/moon.pkg:8:18 ]
   │
 8 │     "wasm-gc": { "exports": [] }
   │                  ────┬────[..]
   │                      ╰────── `link.wasm-gc.exports` is deprecated; use `#export_name` attributes in MoonBit source instead.
───╯
Finished. moon: ran 2 tasks, now up to date

"#]]);
    moon_cmd(&dir)
        .args(["build", "--target", "wasm-gc", "--quiet"])
        .assert()
        .success()
        .stderr_eq("");
}

#[test]
fn invalid_package_warning_values_reach_terminal_and_json() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/diagnostics\"\n").unwrap();
    for (source, key, loc, terminal) in [
        (
            "warnings = 123",
            "warnings",
            "1:12-1:15",
            snapbox::str![[r#"
[E4192] Error: `warnings` must be a string
   ╭─[ [..]moon.pkg:1:12 ]
   │
 1 │ warnings = 123
   │            ─┬─[..]
   │             ╰─── value of `warnings`
───╯

"#]],
        ),
        (
            r#"options("warn-list": 123)"#,
            "warn-list",
            "1:22-1:25",
            snapbox::str![[r#"
[E4192] Error: `warn-list` must be a string
   ╭─[ [..]moon.pkg:1:22 ]
   │
 1 │ options("warn-list": 123)
   │                      ─┬─[..]
   │                       ╰─── value of `warn-list`
───╯

"#]],
        ),
    ] {
        std::fs::write(dir.join("moon.pkg"), source).unwrap();
        moon_cmd(&dir)
            .args(["check", "--quiet"])
            .assert()
            .code(1)
            .stdout_eq("")
            .stderr_eq(terminal);
        let report = moon_cmd(&dir)
            .args(["check", "--json", "--quiet"])
            .assert()
            .code(1)
            .stderr_eq("");
        let report: serde_json::Value =
            serde_json::from_slice(&report.get_output().stdout).unwrap();
        assert_eq!(report["summary"]["diagnostic_errors"], 1);
        let diagnostics = report["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0]["error_code"], 4192);
        assert_eq!(diagnostics[0]["loc"], loc);
        assert_eq!(
            diagnostics[0]["message"],
            format!("`{key}` must be a string")
        );
    }
}

#[test]
fn package_syntax_error_at_eof_after_a_newline() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/diagnostics\"\n").unwrap();
    std::fs::write(dir.join("moon.pkg"), "warnings = // missing value\r\n").unwrap();
    moon_cmd(&dir)
        .args(["check", "--quiet"])
        .assert()
        .code(1)
        .stdout_eq("")
        .stderr_eq(snapbox::str![[r#"
[E4192] Error: unexpected token <EOF>
   ╭─[ [..]/moon.pkg:2:1 ]
   │
 2 │[..]
   │ │[..]
   │ ╰─ here
───╯

"#]]);
}

#[test]
fn invalid_package_values_are_check_json_diagnostics() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/diagnostics\"\n").unwrap();
    for (source, message, loc) in [
        (
            r#"options(link: {"js": {}, "js": {}})"#,
            "duplicate key `js`",
            "1:26-1:30",
        ),
        (
            "formatter(ignore: [], ignore: [])",
            "duplicate key `ignore`",
            "1:23-1:29",
        ),
        (
            "max_concurrent_tests = 18446744073709551616",
            "integer literal `18446744073709551616` is out of range",
            "1:24-1:44",
        ),
        (
            "#cfg(not()) import {}",
            "`not` requires exactly one cfg expression",
            "1:6-1:9",
        ),
        (
            r#"#cfg(target = "bogus") import {}"#,
            "invalid backend: bogus, only support wasm, wasm-gc, js, native, llvm",
            "1:15-1:22",
        ),
        ("options(import: 42)", "unexpected token import", "1:9-1:15"),
        (
            r#"import "test" { "missing/pkg" }"#,
            r#"unexpected token "test""#,
            "1:8-1:14",
        ),
        (
            r#"import "wbtest" { "missing/pkg" }"#,
            r#"unexpected token "wbtest""#,
            "1:8-1:16",
        ),
        (
            r#"import { "e/pkg" as @old }"#,
            "unexpected token as",
            "1:18-1:20",
        ),
        (
            "warnings = // missing value\r\n",
            "unexpected token <EOF>",
            "2:1-2:1",
        ),
        (
            "#cfg(true) options()",
            "`#cfg` can only be used before an import block",
            "1:1-1:11",
        ),
        (
            "#cfg() import {}",
            "`#cfg` requires exactly one cfg expression",
            "1:1-1:5",
        ),
        ("// hi\r\n  ?", "unrecognized token", "2:3-2:4"),
        (
            r#"warnings = "猫\q""#,
            "cannot decode string escape",
            "1:14-1:16",
        ),
        (
            r#"warnings = "abc"#,
            "unterminated string literal",
            "1:16-1:16",
        ),
        (
            r#"options(rule: [{"name": "copy", "command": "a"}, {"name": "copy", "command": "b"}])"#,
            "Duplicate rule name `copy`",
            "1:59-1:65",
        ),
        (
            r#"virtual(implement: "example/lib", has_default: true)"#,
            "`virtual(implement: ...)` cannot also set `has_default`",
            "1:35-1:46",
        ),
        (
            r#"options("import": 42)"#,
            "invalid `import` in `options`: expected an array of imports or an object mapping package paths to aliases",
            "1:19-1:21",
        ),
        (
            r#"options(wbtest_import: [{"alias":"lib"}])"#,
            r#"invalid `wbtest_import` in `options`: expected package path strings or import objects such as `{"path": "example/lib", "alias": "lib"}`"#,
            "1:24-1:41",
        ),
        (
            r#"options("test-import": {"example/lib": true})"#,
            "invalid `test-import` in `options`: expected a string alias for each package path",
            "1:24-1:45",
        ),
        (
            "options(implement: 42)",
            "`implement` must be a string",
            "1:20-1:22",
        ),
        (
            "virtual(implement: false)",
            "`implement` must be a string",
            "1:20-1:25",
        ),
        (
            "options(rule: 42)",
            r#"`rule` must be an array in `options`, e.g. `[{"name": "gen", "command": "generate"}]`"#,
            "1:15-1:17",
        ),
        (
            r#"rule(name: "ok", command: "generate")
rule(name: "bad")"#,
            "invalid `rule`: missing field `command`",
            "2:1-2:5",
        ),
        (
            r#"options(rule: [{"name":"ok","command":"generate"}, {"name":"bad"}])"#,
            "invalid `rule`: missing field `command`",
            "1:15-1:67",
        ),
        (
            r#"options("pre-build": 42)"#,
            "`pre-build` must be an array",
            "1:22-1:24",
        ),
        (
            r#"options(pre_build: [{"input": "a", "output": "b"}])"#,
            "invalid `pre_build`: expected `command` or `rule`",
            "1:20-1:51",
        ),
        (
            r#"dev_build(input: "a", output: "b", command: "ok")
dev_build(input: "b", output: "c")"#,
            "invalid `dev_build`: expected `command` or `rule`",
            "2:1-2:10",
        ),
        (
            r#"options(link: "true")"#,
            "`link` must be a boolean or an object",
            "1:15-1:21",
        ),
        (
            r#"options(link: { "js": { "exports": 42 } })"#,
            "invalid `link`: invalid type: integer `42`, expected a sequence",
            "1:15-1:42",
        ),
        (
            r#"supported_targets = 42"#,
            "`supported_targets` must be a string",
            "1:21-1:23",
        ),
        (
            r#"supported_targets = "all+bogus""#,
            "invalid `supported_targets` expression `all+bogus`: unknown token `bogus`. Valid examples: `js` or `all-js+wasm-gc`.",
            "1:21-1:32",
        ),
        (
            r#"supported_targets = ["js", "bogus"]"#,
            "`supported_targets` must be a string",
            "1:21-1:36",
        ),
        (
            r#"options(targets: 42)"#,
            "`targets` must be an object",
            "1:18-1:20",
        ),
        (
            r#"options(targets: {"x.mbt": []})"#,
            "invalid `targets`: failed to parse conditional expression",
            "1:18-1:31",
        ),
        (
            r#"regex_backend = "jit""#,
            "invalid `regex_backend`: unknown variant `jit`, expected one of `auto`, `direct`, `block`, `table`, `runtime`",
            "1:17-1:22",
        ),
        (
            r#"options("regex-backend": "jit")"#,
            "invalid `regex-backend`: unknown variant `jit`, expected one of `auto`, `direct`, `block`, `table`, `runtime`",
            "1:26-1:31",
        ),
        (
            r#"options = "oops""#,
            "use `options(...)` instead of assigning to `options`",
            "1:11-1:17",
        ),
        (
            r#"options("native-stub": "stub.c")"#,
            "`native-stub` must be an array of file paths",
            "1:24-1:32",
        ),
        (
            r#"options(native_stub: ["stub.c", false])"#,
            "`native_stub` must be an array of file paths",
            "1:22-1:39",
        ),
        (
            r#"options(overrides: "example/impl")"#,
            "`overrides` must be an array of package names",
            "1:20-1:34",
        ),
        (
            r#"options(overrides: ["example/impl", 42])"#,
            "`overrides` must be an array of package names",
            "1:20-1:40",
        ),
        (
            r#"experimental = "yes""#,
            "`experimental` must be a boolean",
            "1:16-1:21",
        ),
        (
            r#"options("proof-enabled": 7)"#,
            "`proof-enabled` must be a boolean",
            "1:26-1:27",
        ),
        (
            r#"options("is-main": "yes")"#,
            "`is-main` must be a boolean",
            "1:20-1:25",
        ),
        (
            r#"options("allow-experimental-packages": [true])"#,
            "`allow-experimental-packages` must be a boolean or an array of package names",
            "1:40-1:46",
        ),
        (
            r#"options("max-concurrent-tests": 4294967296)"#,
            "`max-concurrent-tests` must be an unsigned 32-bit integer",
            "1:33-1:43",
        ),
        (
            r#"pkgtype(kind: "binary")"#,
            "invalid `pkgtype`: unknown variant `binary`, expected one of `library`, `executable`, `foreign_library`",
            "1:1-1:8",
        ),
        (
            "pkgtype()",
            "invalid `pkgtype`: missing field `kind`",
            "1:1-1:8",
        ),
        (
            "options(pkgtype: true)",
            "`pkgtype` must be an object",
            "1:18-1:22",
        ),
        (
            "formatter(ignore: [true])",
            "invalid `formatter`: invalid type: boolean `true`, expected a string",
            "1:1-1:10",
        ),
        (
            "formatter = true",
            "`formatter` must be an object",
            "1:13-1:17",
        ),
        (
            r#"virtual(has_default: "yes")"#,
            r#"invalid `virtual`: invalid type: string "yes", expected a boolean"#,
            "1:1-1:8",
        ),
        (
            "options(virtual: {})",
            "invalid `virtual`: missing field `has_default`",
            "1:18-1:20",
        ),
        (
            "options(virtual_pkg: 7)",
            "`virtual_pkg` must be an object",
            "1:22-1:23",
        ),
    ] {
        std::fs::write(dir.join("moon.pkg"), source).unwrap();
        let output = moon_cmd(&dir)
            .args(["check", "--json"])
            .assert()
            .failure()
            .stderr_eq("");
        let report: serde_json::Value =
            serde_json::from_slice(&output.get_output().stdout).unwrap();
        assert_eq!(report["messages"], serde_json::json!([]), "{source}");
        assert_eq!(report["summary"]["moon_errors"], 0, "{source}");
        assert_eq!(report["summary"]["diagnostic_errors"], 1, "{source}");
        let diagnostics = report["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1, "{source}");
        let diagnostic = &diagnostics[0];
        assert_eq!(diagnostic["level"], "error", "{source}");
        assert_eq!(diagnostic["error_code"], 4192, "{source}");
        assert_eq!(diagnostic["message"], message, "{source}");
        assert_eq!(diagnostic["loc"], loc, "{source}");
    }
}

#[test]
fn removed_package_name_requires_explicit_pkgtype() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/removed-name\"\n").unwrap();
    std::fs::write(dir.join("moon.pkg"), "options(name: \"main\")\n").unwrap();
    std::fs::write(dir.join("main.mbt"), "fn main { println(\"ok\") }\n").unwrap();

    moon_cmd(&dir)
        .args(["run", ".", "--target", "wasm-gc"])
        .assert()
        .failure()
        .stderr_eq(snapbox::str![[r#"
Warning: Unknown configuration key `name` in `[..]/moon.pkg`.
Error: `.` is not a main package

"#]]);

    std::fs::write(dir.join("moon.pkg"), "pkgtype(kind: \"executable\")\n").unwrap();
    moon_cmd(&dir)
        .args(["run", ".", "--target", "wasm-gc", "--quiet"])
        .assert()
        .success()
        .stdout_eq("ok\n")
        .stderr_eq("");
}

#[test]
fn module_declarations_are_checked_before_resolving_imports() {
    let dir = TestDir::new_empty();
    let path = dir.join("moon.mod");
    for (declaration, loc, message) in [
        (
            "source = \"猫/\\q\"",
            "2:13-2:15",
            "cannot decode string escape",
        ),
        ("import {\r\n", "3:1-3:1", "unexpected token <EOF>"),
        (
            "#cfg(true)\nimport {}",
            "2:1-2:11",
            "`#cfg` is not supported in moon.mod",
        ),
        (
            "#cfg(target = \"js\")\nimport { \"unknown/dep@1.2.3\" }",
            "2:1-2:20",
            "`#cfg` is not supported in moon.mod",
        ),
        (
            "import {} for \"test\"",
            "2:15-2:21",
            "test imports are not supported in moon.mod",
        ),
        (
            "import {} for \"wbtest\"",
            "2:15-2:23",
            "test imports are not supported in moon.mod",
        ),
        ("unknown = 1", "2:1-2:8", "Unexpected key 'unknown'"),
    ] {
        std::fs::write(&path, format!("name = \"demo/app\"\r\n{declaration}")).unwrap();
        assert_manifest_error(moon_cmd(&dir).arg("check"), &path, loc, message);
    }
    std::fs::write(&path, "private = true\n").unwrap();
    assert_manifest_error(
        moon_cmd(&dir).arg("check"),
        &path,
        "2:1-2:1",
        "missing field `name` in moon.mod",
    );
}

#[test]
fn module_import_errors_point_to_the_invalid_item() {
    let dir = TestDir::new_empty();
    let path = dir.join("moon.mod");
    for (item, loc, message) in [
        (
            r#""test/dep@1.2.3" @dep"#,
            "4:20-4:24",
            "import aliases are not supported in moon.mod",
        ),
        (
            r#""test/dep""#,
            "4:3-4:13",
            "moon.mod only supports versioned registry dependencies in `import`, found `test/dep`",
        ),
        (
            r#""test/dep@bad""#,
            "4:3-4:17",
            "invalid version `bad` for dependency `test/dep`, expected a semantic version such as `1.2.3`",
        ),
    ] {
        std::fs::write(
            &path,
            format!("name = \"test/app\"\nimport {{\n  \"test/first@1.0.0\",\n  {item}\n}}\n"),
        )
        .unwrap();
        assert_manifest_error(moon_cmd(&dir).arg("check"), &path, loc, message);
    }
}

#[test]
fn duplicate_module_dependencies_show_both_declarations_in_source_order() {
    let dir = TestDir::new_empty();
    let path = dir.join("moon.mod");
    let import = r#"import { "test/dep@1.0.0" }"#;
    let deps = r#"options(deps: {"test/other": "1.0.0", "test/dep": "1.0.0"})"#;
    for (source, first, second) in [
        (
            "import {\n  \"test/dep@1.0.0\",\n  \"test/dep@1.1.0\"\n}".to_owned(),
            "3:3-3:19",
            "4:3-4:19",
        ),
        (format!("{deps}\n{import}"), "2:39-2:49", "3:10-3:26"),
        (format!("{import}\n{deps}"), "2:10-2:26", "3:39-3:49"),
    ] {
        std::fs::write(&path, format!("name = \"test/app\"\n{source}\n")).unwrap();
        let diagnostic = assert_manifest_error(
            moon_cmd(&dir).arg("check"),
            &path,
            second,
            "Duplicate dependency `test/dep` found in moon.mod.",
        );
        assert_eq!(diagnostic["children"][0]["loc"], first);
    }
}

#[test]
fn module_dependency_version_errors_point_to_the_import() {
    let dir = TestDir::new_empty();
    let path = dir.join("moon.mod");
    for (spec, loc, message) in [
        (
            "test/dep/v1@1.0.0",
            "4:3-4:22",
            "module `test/dep/v1` major-version suffix must be /v2 or higher",
        ),
        (
            "test/dep@2.0.0",
            "4:3-4:19",
            "module `test/dep` with version 2.0.0 requires a /v2 suffix",
        ),
        (
            "test/dep/v2@1.0.0",
            "4:3-4:22",
            "module `test/dep/v2` requires major version 2, but got 1.0.0",
        ),
    ] {
        std::fs::write(
            &path,
            format!(
                r#"name = "test/app"
import {{
  "test/first@1.0.0",
  "{spec}"
}}
options(deps: {{"test/other": "1.0.0"}})
"#
            ),
        )
        .unwrap();
        assert_manifest_error(moon_cmd(&dir).arg("check"), &path, loc, message);
    }
}

#[test]
fn duplicate_module_settings_show_both_declarations() {
    let dir = TestDir::new_empty();
    let path = dir.join("moon.mod");
    for (declaration, key, first, second) in [
        ("import {}\nimport {}", "import", "2:1-2:7", "3:1-3:7"),
        ("name = \"demo/other\"", "name", "1:1-1:5", "2:1-2:5"),
        (
            "options(name: \"demo/other\")",
            "name",
            "1:1-1:5",
            "2:9-2:13",
        ),
        ("options(options: true)", "options", "2:1-2:8", "2:9-2:16"),
        (
            "options(\"warn-list\": \"-2\")\nwarnings = \"-2\"",
            "warnings",
            "2:9-2:20",
            "3:1-3:9",
        ),
        (
            "supported_targets = \"js\"\noptions(\"supported-targets\": \"js\")",
            "supported_targets",
            "2:1-2:18",
            "3:9-3:28",
        ),
    ] {
        std::fs::write(&path, format!("name = \"demo/app\"\n{declaration}\n")).unwrap();
        let diag = assert_manifest_error(
            moon_cmd(&dir).arg("check"),
            &path,
            second,
            &format!("Duplicate key '{key}'"),
        );
        assert_eq!(diag["children"][0]["loc"], first);
    }
}

#[test]
fn module_configuration_types_are_checked_without_moonc() {
    let dir = TestDir::new_empty();
    let path = dir.join("moon.mod");
    for (declaration, loc, message) in [
        (
            "options = {}",
            "2:11-2:13",
            "use `options(...)` instead of assigning to `options`",
        ),
        ("private = 42", "2:11-2:13", "`private` must be a boolean"),
        (
            "options(private: \"yes\")",
            "2:18-2:23",
            "`private` must be a boolean",
        ),
        (
            "warnings = true",
            "2:12-2:16",
            "`warnings` must be a string",
        ),
        (
            "preferred_target = 3",
            "2:20-2:21",
            "`preferred_target` must be a string",
        ),
        (
            "supported_targets = [\"js\"]",
            "2:21-2:27",
            "`supported_targets` must be a string",
        ),
    ] {
        std::fs::write(&path, format!("name = \"demo/app\"\n{declaration}\n")).unwrap();
        assert_manifest_error(moon_cmd(&dir).arg("check"), &path, loc, message);
    }
}

#[test]
fn package_configuration_errors_stop_before_compilation() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"demo/app\"\n").unwrap();
    let path = dir.join("moon.pkg");
    for (source, loc, message) in [
        (
            "options = {}",
            "1:11-1:13",
            "use `options(...)` instead of assigning to `options`",
        ),
        (
            "options(options: true)",
            "1:9-1:16",
            "Duplicate key 'options'",
        ),
        (
            "supported_targets = [\"js\"]",
            "1:21-1:27",
            "`supported_targets` must be a string",
        ),
        (
            "pkgtype(kind: \"executable\")\noptions(is_main: true)",
            "2:9-2:16",
            "Duplicate key 'pkgtype'",
        ),
        (
            "options(link: true)\npkgtype(kind: \"foreign_library\")",
            "2:1-2:8",
            "Duplicate key 'pkgtype'",
        ),
        (
            "options(is_main: true, link: true)",
            "1:24-1:28",
            "Duplicate key 'pkgtype'",
        ),
    ] {
        std::fs::write(&path, source).unwrap();
        assert_manifest_error(moon_cmd(&dir).arg("check"), &path, loc, message);
    }
}

#[test]
fn deprecated_module_aliases_suggest_top_level_declarations() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.pkg"), "").unwrap();
    for (option, key, loc, replacement) in [
        ("deps: {}", "deps", "2:9-2:13", "import { ... }"),
        (r#""import": []"#, "import", "2:9-2:17", "import { ... }"),
        (r#""root-dir": ".""#, "root-dir", "2:9-2:19", "source = ..."),
    ] {
        std::fs::write(
            dir.join("moon.mod"),
            format!("name = \"demo/app\"\noptions({option})\n"),
        )
        .unwrap();
        let output = moon_cmd(&dir)
            .args(["check", "--quiet", "--json"])
            .assert()
            .success()
            .stderr_eq("");
        let report: serde_json::Value =
            serde_json::from_slice(&output.get_output().stdout).unwrap();
        assert_eq!(report["messages"], serde_json::json!([]));
        let [warning] = report["diagnostics"].as_array().unwrap().as_slice() else {
            panic!("expected one warning for {key}: {report}");
        };
        assert_eq!(warning["level"], "warning");
        assert_eq!(warning["error_code"], 27);
        assert_eq!(warning["loc"], loc);
        assert_eq!(
            warning["message"],
            format!(
                "`{key}` in `options(...)` is deprecated. Use `{replacement}` at the top level instead."
            )
        );
    }
}

#[test]
fn deprecated_module_options_are_located_before_compiling() {
    let dir = TestDir::new_empty();
    let path = dir.join("moon.mod");
    std::fs::write(dir.join("moon.pkg"), "").unwrap();
    let source = r#"name = "demo/app"
options(
  private: true,
  readme: "README.md",
  repository: "https://example.com",
  license: "MIT",
  keywords: ["demo"],
  description: "example",
  source: ".",
  "supported-targets": "all",
  "preferred-target": "js",
  "warn-list": "+27",
  "import": [],
)
"#;
    std::fs::write(&path, source).unwrap();
    let report = moon_cmd(&dir)
        .args(["check", "--json", "--deny-warn"])
        .assert()
        .code(1)
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&report.get_output().stdout).unwrap();
    assert_eq!(report["messages"], serde_json::json!([]));
    assert_eq!(report["summary"]["diagnostic_errors"], 11);
    assert!(report["summary"]["tasks_executed"].is_null());
    for (index, diag) in report["diagnostics"].as_array().unwrap().iter().enumerate() {
        let line = source.lines().nth(index + 2).unwrap();
        let key = line.split_once(':').unwrap().0.trim().trim_matches('"');
        assert_eq!(diag["error_code"], 27);
        assert_eq!(diag["level"], "error");
        assert!(diag["message"].as_str().unwrap().contains(key), "{diag}");
        assert_eq!(
            diag["loc"],
            format!(
                "{}:3-{}:{}",
                index + 3,
                index + 3,
                line.find(':').unwrap() + 1
            )
        );
        assert_eq!(
            dunce::simplified(Path::new(diag["path"].as_str().unwrap())),
            dunce::canonicalize(&path).unwrap()
        );
    }
    std::fs::write(&path, source.replace("+27", "-27")).unwrap();
    moon_cmd(&dir)
        .args(["check", "--dry-run"])
        .assert()
        .success()
        .stderr_eq("");
}

#[test]
fn deprecated_package_options_highlight_keys_before_compiling() {
    let dir = TestDir::new_empty();
    let path = dir.join("moon.pkg");
    std::fs::write(dir.join("moon.mod"), "name = \"demo/app\"\n").unwrap();
    std::fs::write(dir.join("x.mbt"), "pub fn x() -> Int { 1 }\n").unwrap();
    let source = r#"options(
  "warn-list": "-3",
  "supported-targets": "all",
  formatter: {},
  "import": [],
  "test-import": [],
  "wbtest-import": [],
)
"#;
    std::fs::write(&path, source).unwrap();
    let report = moon_cmd(&dir)
        .args(["check", "--json", "--deny-warn"])
        .assert()
        .code(1)
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&report.get_output().stdout).unwrap();
    assert_eq!(report["messages"], serde_json::json!([]));
    assert!(report["summary"]["tasks_executed"].is_null());
    assert_eq!(report["summary"]["diagnostic_errors"], 6);
    let diagnostics = report["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 6);
    for (diag, (key, loc)) in diagnostics.iter().zip([
        ("warn-list", "2:3-2:14"),
        ("supported-targets", "3:3-3:22"),
        ("formatter", "4:3-4:12"),
        ("import", "5:3-5:11"),
        ("test-import", "6:3-6:16"),
        ("wbtest-import", "7:3-7:18"),
    ]) {
        assert_eq!(diag["loc"], loc);
        assert_eq!(diag["error_code"], 27);
        assert_eq!(diag["level"], "error");
        assert!(diag["message"].as_str().unwrap().contains(key), "{diag}");
        assert_eq!(
            dunce::simplified(Path::new(diag["path"].as_str().unwrap())),
            dunce::canonicalize(&path).unwrap()
        );
    }
    std::fs::write(&path, source.replace("-3", "-27")).unwrap();
    let report = moon_cmd(&dir).args(["check", "--json"]).assert().success();
    let report: serde_json::Value = serde_json::from_slice(&report.get_output().stdout).unwrap();
    assert_eq!(report["diagnostics"], serde_json::json!([]));
}

#[test]
fn module_identity_errors_point_to_the_declared_value() {
    let dir = TestDir::new_empty();
    let path = dir.join("moon.mod");
    for (source, loc, message) in [
        ("name = 1", "1:8-1:9", "`name` must be a string"),
        ("name = \"\"", "1:8-1:10", "`name` should not be empty"),
        (
            "name = \"a/b\"\nversion = false",
            "2:11-2:16",
            "`version` must be a string",
        ),
        (
            "name = \"a/b\"\nversion = \"1.x\"",
            "2:11-2:16",
            "`version` bad format",
        ),
        (
            "name = \"a/b/v1\"",
            "1:8-1:16",
            "module `a/b/v1` major-version suffix must be /v2 or higher",
        ),
        (
            "name = \"a/b\"\nversion = \"2.0.0\"",
            "1:8-1:13",
            "module `a/b` with version 2.0.0 requires a /v2 suffix",
        ),
        (
            "name = \"a/b/v2\"\nversion = \"1.0.0\"",
            "2:11-2:18",
            "module `a/b/v2` requires major version 2, but got 1.0.0",
        ),
    ] {
        std::fs::write(&path, source).unwrap();
        assert_manifest_error(moon_cmd(&dir).arg("check"), &path, loc, message);
    }
}

#[test]
fn missing_source_directory_points_to_the_module_setting() {
    let dir = TestDir::new_empty();
    let path = dir.join("moon.mod");
    std::fs::write(&path, "name = \"demo/app\"\nsource = \"missing\"\n").unwrap();
    assert_manifest_error(
        moon_cmd(&dir).arg("check"),
        &path,
        "2:10-2:19",
        "Source directory `missing` does not exist",
    );
}

#[test]
fn source_file_points_to_the_written_directory_alias() {
    let dir = TestDir::new_empty();
    let path = dir.join("moon.mod");
    std::fs::write(dir.join("src.mbt"), "").unwrap();
    std::fs::write(
        &path,
        "name = \"demo/app\"\noptions(\"root-dir\": \"src.mbt\")\n",
    )
    .unwrap();
    assert_manifest_error(
        moon_cmd(&dir).args(["check", "--warn-list=-27"]),
        &path,
        "2:21-2:30",
        "Source path `src.mbt` is not a directory",
    );
}

#[test]
fn escaping_native_stub_points_to_the_offending_path() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"demo/app\"\n").unwrap();
    let path = dir.join("moon.pkg");
    std::fs::write(&path, r#"options("native-stub": ["ok.c", "../bad.c"])"#).unwrap();
    assert_manifest_error(
        moon_cmd(&dir).arg("check"),
        &path,
        "1:33-1:43",
        "Native stub `../bad.c` must be inside the package directory",
    );
}

#[test]
fn unknown_dev_build_rule_points_to_the_reference() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"demo/app\"\n").unwrap();
    std::fs::write(dir.join("input.txt"), "").unwrap();
    let path = dir.join("moon.pkg");
    for (source, loc) in [
        (
            r#"dev_build(command: "unused", input: "input.txt", output: "ok.mbt")
dev_build(rule: "missing", input: "input.txt", output: "bad.mbt")"#,
            "2:17-2:26",
        ),
        (
            r#"options("pre-build": [{ "input": "input.txt", "output": "bad.mbt", "rule": "missing" }])"#,
            "1:76-1:85",
        ),
    ] {
        std::fs::write(&path, source).unwrap();
        assert_manifest_error(
            moon_cmd(&dir).arg("check"),
            &path,
            loc,
            "Unknown dev_build rule `missing` in moon.pkg.",
        );
    }
}

#[test]
fn module_metadata_errors_preserve_the_written_key() {
    let dir = TestDir::new_empty();
    let path = dir.join("moon.mod");
    for (declaration, loc, message) in [
        ("readme = 123", "2:10-2:13", "`readme` must be a string"),
        ("license = 123", "2:11-2:14", "`license` must be a string"),
        (
            "repository = 123",
            "2:14-2:17",
            "`repository` must be a string",
        ),
        (
            "description = 123",
            "2:15-2:18",
            "`description` must be a string",
        ),
        ("source = 123", "2:10-2:13", "`source` must be a string"),
        (
            "keywords = [\"ok\", 42]",
            "2:12-2:22",
            "`keywords` must be an array of strings",
        ),
        (
            r#"options("compile-flags": 42)"#,
            "2:26-2:28",
            "`compile-flags` must be an array of strings",
        ),
        (
            r#"options("compile-flags": ["-g", false])"#,
            "2:26-2:39",
            "`compile-flags` must be an array of strings",
        ),
        (
            r#"options("link-flags": "-g")"#,
            "2:23-2:27",
            "`link-flags` must be an array of strings",
        ),
        (
            r#"options("link-flags": ["-g", 1])"#,
            "2:23-2:32",
            "`link-flags` must be an array of strings",
        ),
        (
            "options(scripts: [])",
            "2:18-2:20",
            "`scripts` must be an object mapping script names to strings",
        ),
        (
            r#"options(scripts: {"postadd": false})"#,
            "2:18-2:36",
            "`scripts` must be an object mapping script names to strings",
        ),
        (
            r#"options("--moonbit-unstable-prebuild": 42)"#,
            "2:40-2:42",
            "`--moonbit-unstable-prebuild` must be a string",
        ),
        (
            "source = \"bad?\"",
            "2:10-2:16",
            "`source` should not contain invalid chars `['?']`",
        ),
        (
            "options(\"root-dir\": \"/abs\")",
            "2:21-2:27",
            "`source` not a subdirectory of the parent directory",
        ),
    ] {
        std::fs::write(&path, format!("name = \"a/b\"\n{declaration}")).unwrap();
        assert_manifest_error(moon_cmd(&dir).arg("check"), &path, loc, message);
    }
}

#[test]
fn module_target_errors_explain_the_invalid_value() {
    let dir = TestDir::new_empty();
    let path = dir.join("moon.mod");
    for (declaration, loc, message) in [
        (
            "preferred_target = \"jss\"",
            "2:20-2:25",
            "invalid backend: jss, only support wasm, wasm-gc, js, native, llvm",
        ),
        (
            "supported_targets = \"js+bad\"",
            "2:21-2:29",
            "invalid `supported_targets` expression `js+bad`: unknown token `bad`. Valid examples: `js` or `all-js+wasm-gc`.",
        ),
        (
            "options(\"supported-targets\": 42)",
            "2:30-2:32",
            "expected a target expression or an array of target names",
        ),
        (
            "options(\"supported-targets\": [\"jss\"])",
            "2:30-2:37",
            "invalid backend: jss, only support wasm, wasm-gc, js, native, llvm",
        ),
    ] {
        std::fs::write(&path, format!("name = \"a/b\"\n{declaration}")).unwrap();
        assert_manifest_error(moon_cmd(&dir).arg("check"), &path, loc, message);
    }
}

#[test]
fn module_rule_errors_point_to_the_failing_declaration() {
    let dir = TestDir::new_empty();
    let path = dir.join("moon.mod");
    for (declaration, loc, message) in [
        (
            "options(rule: 42)",
            "2:15-2:17",
            "`rule` must be an array in `options(...)`",
        ),
        (
            "rule(name: \"ok\", command: \"build\")\nrule(name: \"bad\")",
            "3:1-3:5",
            "invalid `rule`: missing field `command`",
        ),
    ] {
        std::fs::write(&path, format!("name = \"a/b\"\n{declaration}")).unwrap();
        assert_manifest_error(moon_cmd(&dir).arg("check"), &path, loc, message);
    }

    std::fs::write(
        &path,
        r#"name = "a/b"
rule(name: "copy", command: "first")
rule(name: "copy", command: "second")"#,
    )
    .unwrap();
    let diagnostic = assert_manifest_error(
        moon_cmd(&dir).arg("check"),
        &path,
        "3:12-3:18",
        "Duplicate rule name `copy` found in module manifest.",
    );
    assert_eq!(diagnostic["children"][0]["loc"], "2:12-2:18");
}

#[test]
fn duplicate_module_target_aliases_are_errors_even_when_quiet() {
    let dir = TestDir::new_empty();
    std::fs::write(
        dir.join("moon.mod"),
        "name = \"test/aliases\"\npreferred_target = \"wasm\"\noptions(\"preferred-target\": 123)\n",
    )
    .unwrap();
    std::fs::write(dir.join("moon.pkg"), "").unwrap();
    moon_cmd(&dir)
        .args(["check", "--quiet"])
        .assert()
        .code(1)
        .stdout_eq("")
        .stderr_eq(snapbox::str![[r#"
[E4212] Error: Duplicate key 'preferred_target'
   ╭─[ [..]/moon.mod:3:9 ]
   │
 2 │ preferred_target = "wasm"
   │ ────────┬───────[..]
   │         ╰───────── `preferred_target` declared here
 3 │ options("preferred-target": 123)
   │         ─────────┬────────[..]
   │                  ╰────────── `preferred-target` declared here
───╯

"#]]);
}
