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

use moonutil::manifest::{ManifestFieldError, module_manifest_warnings, read_module_manifest};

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
                    error.downcast_ref::<ManifestFieldError>().unwrap().message,
                    format!("Duplicate key '{canonical}'")
                );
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
options(future: true, checksum: 123, include: ["src/**"], exclude: [], scripts: {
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
  "include": ["src/**"],
  "exclude": null,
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
  "include": ["src/**"],
  "exclude": null,
  "scripts": {"postadd": "echo installed", "prebuild": "echo unused", "postbuild": "echo unused"},
  "rule": {"name": "generate", "command": "echo", "typo": true}
}"#,
        ),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, source).unwrap();
        let (format, module) = read_module_manifest(dir.path(), true).unwrap();
        std::fs::remove_file(path).unwrap();
        let warnings = module_manifest_warnings(dir.path(), format, &module);
        assert_eq!(warnings.len(), 7, "{warnings:?}");
        for key in [
            "future",
            "checksum",
            "include",
            "exclude",
            "scripts.prebuild",
            "scripts.postbuild",
            "rule[0].typo",
        ] {
            assert!(
                warnings
                    .iter()
                    .any(|warning| warning.to_string().contains(&format!("`{key}`"))),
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
            let field = error.downcast_ref::<ManifestFieldError>().unwrap();
            assert_eq!(
                field.message,
                "Duplicate dependency `test/dep` found in moon.mod."
            );
            assert_eq!(field.declarations.len(), 2);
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
                error.downcast_ref::<ManifestFieldError>().unwrap().message,
                "Duplicate key 'warnings'"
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

#[test]
fn parse_module_matches_file_reader_warnings_and_errors() {
    use moonutil::manifest::{parse_module, read_module_manifest_with_warnings};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("moon.mod");
    let source =
        "name = \"test/parity\"\noptions(\"warn-list\": \"+a\", deps: {})\nversion = 123\n";
    std::fs::write(&path, source).unwrap();

    let mut file_warnings = Vec::new();
    let file_err = read_module_manifest_with_warnings(dir.path(), false, &mut file_warnings)
        .unwrap_err()
        .to_string();

    let mut mem_warnings = Vec::new();
    let mem_err = parse_module(source, &path, &mut mem_warnings)
        .unwrap_err()
        .to_string();

    assert_eq!(mem_err, file_err);
    assert_eq!(
        mem_warnings
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        file_warnings
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    );
}

#[test]
fn parse_package_matches_file_reader() {
    use moonutil::manifest::{
        SupportedTargetsDeclKind, parse_package,
        read_package_desc_file_from_path_with_supported_targets_decl,
    };

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("moon.pkg");
    let valid = "supported_targets = \"wasm + js\"\n";
    std::fs::write(&path, valid).unwrap();

    let mut file_warnings = Vec::new();
    let (_, file_kind) = read_package_desc_file_from_path_with_supported_targets_decl(
        &path,
        false,
        None,
        &mut file_warnings,
    )
    .unwrap();
    let mut mem_warnings = Vec::new();
    let (_, mem_kind) = parse_package(valid, &path, &mut mem_warnings).unwrap();
    assert_eq!(mem_kind, SupportedTargetsDeclKind::Expr);
    assert_eq!(mem_kind, file_kind);
    assert!(mem_warnings.is_empty());
    assert!(file_warnings.is_empty());

    let invalid =
        "options(\"warn-list\": \"+a\", \"alert-list\": \"+b\")\nimport { \"a/b\" } = 123\n";
    std::fs::write(&path, invalid).unwrap();
    let mut file_warnings = Vec::new();
    let file_err = read_package_desc_file_from_path_with_supported_targets_decl(
        &path,
        false,
        None,
        &mut file_warnings,
    )
    .unwrap_err()
    .to_string();
    let mut mem_warnings = Vec::new();
    let mem_err = parse_package(invalid, &path, &mut mem_warnings)
        .unwrap_err()
        .to_string();
    assert_eq!(mem_err, file_err);
    assert_eq!(
        mem_warnings
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        file_warnings
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    );
}
