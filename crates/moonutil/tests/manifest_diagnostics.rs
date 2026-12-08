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

use moonutil::manifest::{
    read_dependency_module_manifest, read_module_manifest, warn_module_manifest,
};
use moonutil::user_log::UserLog;

#[test]
fn module_target_aliases_reject_duplicate_declarations() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("moon.mod");
    for (canonical, legacy) in [
        ("preferred_target", "preferred-target"),
        ("supported_targets", "supported-targets"),
    ] {
        // Both spellings remain usable on their own.
        for declaration in [
            format!("{canonical} = \"wasm\""),
            format!("options(\"{legacy}\": \"wasm\")"),
        ] {
            std::fs::write(&path, format!("name = \"test/aliases\"\n{declaration}")).unwrap();
            read_module_manifest(dir.path(), false).unwrap();
        }
        // Equal values and malformed values must not disappear behind an alias.
        for value in [r#""wasm""#, r#""js""#, "123", "false"] {
            for declaration in [
                format!("{canonical} = \"wasm\"\noptions(\"{legacy}\": {value})"),
                format!("options({canonical}: \"wasm\", \"{legacy}\": {value})"),
            ] {
                std::fs::write(&path, format!("name = \"test/aliases\"\n{declaration}")).unwrap();
                let error = read_module_manifest(dir.path(), false).unwrap_err();
                assert_eq!(
                    error.to_string(),
                    format!("Duplicate key '{canonical}' found in moon.mod.")
                );
            }
        }
    }
}

#[test]
fn removed_packaging_fields_are_errors_in_both_module_formats() {
    for name in ["moon.mod", "moon.mod.json"] {
        let dir = tempfile::tempdir().unwrap();
        for field in ["include", "exclude"] {
            // Presence is an error, including empty or null values. These
            // controls must not silently stop filtering published files.
            for value in [r#"["src/**"]"#, "[]", "null", "123"] {
                if name == "moon.mod" && value == "null" {
                    continue; // null is not part of the module DSL syntax.
                }
                let source = if name == "moon.mod" {
                    format!("name = \"test/removed\"\noptions({field}: {value})")
                } else {
                    format!(r#"{{"name": "test/removed", "{field}": {value}}}"#)
                };
                std::fs::write(dir.path().join(name), source).unwrap();
                let err = read_module_manifest(dir.path(), true).unwrap_err();
                assert_eq!(
                    err.root_cause().to_string(),
                    format!(
                        "`{field}` is no longer supported in module manifests; use `.gitignore` or `.moonignore` to control packaged files. `.moonignore` overrides `.gitignore` in the same directory."
                    )
                );
                if name == "moon.mod" {
                    read_dependency_module_manifest(dir.path()).unwrap();
                }
            }
        }
    }
}

#[test]
fn module_unknown_key_warnings_reuse_the_parsed_manifest() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "moon.mod",
            r#"name = "test/diagnostics"
options(future: true, checksum: 123, scripts: {
  "postadd": "echo installed",
  "prebuild": "echo unused",
  "postbuild": "echo unused"
})
rule(name: "generate", command: "echo", typo: true)
"#,
        ),
        (
            "moon.mod.json",
            r#"{
  "name": "test/diagnostics",
  "future": true,
  "checksum": 123,
  "scripts": {"postadd": "echo installed", "prebuild": "echo unused", "postbuild": "echo unused"},
  "rule": [{"name": "generate", "command": "echo", "typo": true}]
}"#,
        ),
        (
            "moon.mod.json",
            r#"{
  "name": "test/diagnostics",
  "future": true,
  "checksum": 123,
  "scripts": {"postadd": "echo installed", "prebuild": "echo unused", "postbuild": "echo unused"},
  "rule": {"name": "generate", "command": "echo", "typo": true}
}"#,
        ),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, source).unwrap();
        let (format, module) = read_module_manifest(dir.path(), true).unwrap();
        std::fs::remove_file(path).unwrap();
        let (log, capture) = UserLog::captured(log::LevelFilter::Warn);
        warn_module_manifest(dir.path(), format, &module, &log);
        let warnings = capture.take();
        assert_eq!(warnings.len(), 5, "{warnings:?}");
        for key in [
            "future",
            "checksum",
            "scripts.prebuild",
            "scripts.postbuild",
            "rule[0].typo",
        ] {
            assert!(
                warnings
                    .iter()
                    .any(|warning| warning.message.contains(&format!("`{key}`"))),
                "{warnings:?}"
            );
        }
    }
}

#[test]
fn module_imports_reject_repeated_dependencies() {
    let dir = tempfile::tempdir().unwrap();
    for version in ["1.0.0", "2.0.0"] {
        for declarations in [
            format!("import {{ \"test/dep@1.0.0\", \"test/dep@{version}\" }}"),
            format!(
                "import {{ \"test/dep@{version}\" }}\noptions(deps: {{\"test/dep\": \"1.0.0\"}})"
            ),
        ] {
            std::fs::write(
                dir.path().join("moon.mod"),
                format!("name = \"test/duplicates\"\n{declarations}"),
            )
            .unwrap();
            let error = read_module_manifest(dir.path(), false).unwrap_err();
            assert_eq!(
                error.to_string(),
                "Duplicate dependency `test/dep` found in moon.mod."
            );
        }
    }
}

#[test]
fn module_warning_aliases_reject_duplicate_declarations() {
    let dir = tempfile::tempdir().unwrap();
    for (warnings, legacy) in [
        (r#""+a""#, r#""+a""#),
        (r#""+a""#, r#""-a""#),
        (r#""""#, r#""""#),
        (r#""+a""#, "false"),
    ] {
        for declaration in [
            format!("warnings = {warnings}\noptions(\"warn-list\": {legacy})"),
            format!("options(warnings: {warnings}, \"warn-list\": {legacy})"),
        ] {
            std::fs::write(
                dir.path().join("moon.mod"),
                format!("name = \"test/warnings\"\n{declaration}"),
            )
            .unwrap();
            let error = read_module_manifest(dir.path(), false).unwrap_err();
            assert_eq!(
                error.to_string(),
                "Duplicate key 'warnings' found in moon.mod."
            );
        }
    }
}

#[test]
fn module_warning_spellings_remain_individually_supported() {
    let dir = tempfile::tempdir().unwrap();
    for (filename, source) in [
        ("moon.mod", "name = \"test/warnings\"\nwarnings = \"+a-b\""),
        (
            "moon.mod",
            "name = \"test/warnings\"\noptions(warnings: \"+a-b\")",
        ),
        (
            "moon.mod",
            "name = \"test/warnings\"\noptions(\"warn-list\": \"+a-b\")",
        ),
        (
            "moon.mod.json",
            r#"{"name": "test/warnings", "warn-list": "+a-b"}"#,
        ),
    ] {
        let path = dir.path().join(filename);
        std::fs::write(&path, source).unwrap();
        let (_, module) = read_module_manifest(dir.path(), true).unwrap();
        assert_eq!(module.warn_list.as_deref(), Some("+a-b"));
        std::fs::remove_file(path).unwrap();
    }
}
