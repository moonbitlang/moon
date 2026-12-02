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
    assert_eq!(diagnostic["error_code"], 5000);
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
[E5000] Error: `pkgtype(kind: "library")` conflicts with `is-main: true`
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
fn package_kind_warning_has_the_same_source_range_in_both_json_formats() {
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
fn is_main_warns_at_its_key_and_fix_preserves_the_package_kind() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/mainflag\"\n").unwrap();
    std::fs::write(dir.join("main.mbt"), "fn main {}\n").unwrap();
    let path = dir.join("moon.pkg");
    let before = "// 猫\r\noptions(\"is-main\": true); // keep\r\n";
    let after = "// 猫\r\npkgtype(kind: \"executable\"); // keep\r\n";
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
    assert_eq!(
        warning["fixes"][0]["edits"][0]["expect"],
        "options(\"is-main\": true);"
    );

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

    moon_cmd(&dir)
        .args(["fix", "--diff", "--warn-list=-27"])
        .assert()
        .success()
        .stdout_eq("");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    moon_cmd(&dir).args(["fix", "."]).assert().success();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), after);
    moon_cmd(&dir)
        .args(["check", "--output-json", "--quiet"])
        .assert()
        .success()
        .stdout_eq("");

    // These two declarations may both propose edits in one round.
    std::fs::write(&path, "options(is_main: true, link: true)\n").unwrap();
    moon_cmd(&dir).args(["fix", "."]).assert().success();
    let fixed = std::fs::read_to_string(&path).unwrap();
    assert!(fixed.contains("pkgtype(kind: \"executable\")"), "{fixed}");
    assert!(
        !fixed.contains("is_main") && !fixed.contains("link"),
        "{fixed}"
    );
    moon_cmd(&dir)
        .args(["check", "--quiet", "--output-json"])
        .assert()
        .success()
        .stdout_eq("");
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

    let result = moon_cmd(&dir)
        .args(["check", "--json", "--quiet"])
        .assert()
        .failure()
        .stderr_eq("");
    let report: serde_json::Value = serde_json::from_slice(&result.get_output().stdout).unwrap();
    assert_eq!(report["status"], "failure");
    let diagnostics = report["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0]["error_code"], 27);
    assert_eq!(diagnostics[0]["loc"], "1:9-1:13");
    assert_eq!(report["summary"]["diagnostic_warnings"], 1);
    assert!(report["messages"].as_array().unwrap().iter().any(|entry| {
        entry["message"]
            .as_str()
            .unwrap()
            .contains("Duplicate rule name `duplicate`")
    }));
}

#[test]
fn fix_removes_only_the_selected_packages_redundant_link() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/fixlink\"\n").unwrap();
    let source = "pkgtype(kind: \"library\")\noptions(link: false, \"future\": true)\n";
    std::fs::write(dir.join("moon.pkg"), source).unwrap();
    std::fs::write(dir.join("a.mbt"), "pub fn answer() -> Int { 42 }\n").unwrap();
    moon_cmd(&dir)
        .args(["fix", "--diff", "a.mbt"])
        .assert()
        .success()
        .stdout_eq("");
    moon_cmd(&dir)
        .args(["fix", "--diff", "--warn-list=-27"])
        .assert()
        .success()
        .stdout_eq("");
    moon_cmd(&dir)
        .args(["fix", "--diff"])
        .assert()
        .success()
        .stdout_eq(snapbox::str![[r#"
--- a/moon.pkg
+++ b/moon.pkg
@@ -1,2 +1,2 @@
 pkgtype(kind: "library")
-options(link: false, "future": true)
+options("future": true)

"#]]);
    assert_eq!(
        std::fs::read_to_string(dir.join("moon.pkg")).unwrap(),
        source
    );
    let sibling = dir.join("sibling");
    std::fs::create_dir(&sibling).unwrap();
    std::fs::write(sibling.join("moon.pkg"), source).unwrap();
    std::fs::write(sibling.join("a.mbt"), "pub fn answer() -> Int { 17 }\n").unwrap();
    moon_cmd(&dir).args(["fix", "."]).assert().success();
    assert_eq!(
        std::fs::read_to_string(dir.join("moon.pkg")).unwrap(),
        source.replace("link: false, ", "")
    );
    assert_eq!(
        std::fs::read_to_string(sibling.join("moon.pkg")).unwrap(),
        source
    );
    moon_cmd(&dir)
        .args(["fix", "--diff", "."])
        .assert()
        .success()
        .stdout_eq("");
}

#[test]
fn fix_preserves_package_kind_and_surrounding_manifest_text() {
    let dir = TestDir::new_empty();
    std::fs::write(dir.join("moon.mod"), "name = \"test/manifestfix\"\n").unwrap();
    std::fs::write(dir.join("lib.mbt"), "pub fn answer() -> Int { 42 }\n").unwrap();
    let path = dir.join("moon.pkg");
    for (before, after) in [
        (
            "options(link: true); // keep\r\n",
            "pkgtype(kind: \"foreign_library\"); // keep\r\n",
        ),
        (
            "// 猫\r\noptions(\"é\": true, link: true, \"末\": true)\r\n",
            "pkgtype(kind: \"foreign_library\")\r\n// 猫\r\noptions(\"é\": true, \"末\": true)\r\n",
        ),
        ("options(is_main: false); // keep\r\n", " // keep\r\n"),
        (
            "pkgtype(kind: \"library\")\noptions(\"is-main\": false, \"future\": true)\n",
            "pkgtype(kind: \"library\")\noptions(\"future\": true)\n",
        ),
        (
            "options(is_main: // keep\n false)\n",
            "options(is_main: // keep\n false)\n",
        ),
        // A structured link requires choosing a kind. Even a boolean migration
        // must preserve a comment between the key and its value.
        ("options(link: {})\n", "options(link: {})\n"),
        (
            "options(link: // keep\n false)\n",
            "options(link: // keep\n false)\n",
        ),
    ] {
        std::fs::write(&path, before).unwrap();
        moon_cmd(&dir).args(["fix", "."]).assert().success();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), after);
        moon_cmd(&dir)
            .args(["fix", "--diff"])
            .assert()
            .success()
            .stdout_eq("");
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
        r#"regex_backend = "table"
options(
  "is-main": true,
  "alert-list": "+all",
  "bin-name": "obsolete-name",
  link: {
    "native": { "cc_link_flags": "-lm" },
    "wasm-gc": { "exports": [] }
  }
)
"#,
    )
    .unwrap();
    // A real build also checks that compiler-consumed options remain usable.
    moon_cmd(&dir)
        .args(["build", "--target", "wasm-gc"])
        .assert()
        .success()
        .stderr_eq(snapbox::str![[r#"
Warning: Unknown configuration key `checksum` in `[..]/moon.mod`.
Warning: Unknown configuration key `scripts.prebuild` in `[..]/moon.mod`.
Warning: Legacy stdin JSON for prebuild script `build.js` in module `test/diagnostics` is deprecated and will be removed; read `MOON_MOD`, `MOON_BUILD_DIR`, and the other `MOON_*` environment variables instead.
Warning: Unknown configuration key `bin-name` in `[..]/moon.pkg`.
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
Warning: `link.wasm-gc.exports` is deprecated; use `#export_name` attributes in MoonBit source instead.
Finished. moon: ran 2 tasks, now up to date

"#]]);
    moon_cmd(&dir)
        .args(["build", "--target", "wasm-gc", "--quiet"])
        .assert()
        .success()
        .stderr_eq("");

    std::fs::write(dir.join("moon.pkg"), "warnings = 123").unwrap();
    moon_cmd(&dir)
        .args(["check", "--quiet"])
        .assert()
        .failure()
        .stderr_eq(snapbox::str![[r#"
Error: Failed to calculate build plan

Caused by:
    0: Failed when discovering packages
    1: Unable to read `moon.pkg` for module 'test/diagnostics@0.0.0 (local [..])' package '' at path '[..]'
    2: `warnings` in moon.pkg must be a string
    3: invalid type: integer `123`, expected a string

"#]]);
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
        .failure()
        .stderr_eq(snapbox::str![[r#"
Error: Failed to calculate build plan

Caused by:
    0: Failed to resolve the module dependency graph
    1: Duplicate key 'preferred_target' found in moon.mod.

"#]]);
}
