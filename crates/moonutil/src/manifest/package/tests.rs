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

mod package_kind;

use super::*;
use crate::{
    package::StringOrArray,
    target::TargetBackend::{Js, LLVM, Native},
};

fn convert_test_pkg_dsl(source: &str) -> anyhow::Result<(MoonPkg, SupportedTargetsDeclKind)> {
    parse_package_dsl(
        SourceText::shared(source),
        Path::new("moon.pkg"),
        &mut Vec::new(),
    )
}

fn convert_test_pkg_json(json: MoonPkgJSON) -> anyhow::Result<(MoonPkg, SupportedTargetsDeclKind)> {
    convert_pkg_json_to_package_with_supported_targets_decl(
        json,
        Path::new("moon.pkg.json"),
        &mut Vec::new(),
    )
}

fn assert_duplicate(error: anyhow::Error, field: &str, source: &str) {
    let error = error.downcast::<ManifestFieldError>().unwrap();
    assert_eq!(error.error_code, 4192);
    assert_eq!(
        error.message,
        format!("Duplicate key '{field}'"),
        "{source}"
    );
    let [repeated, first] = error.declarations.as_slice() else {
        panic!("expected two declarations in {source}")
    };
    assert!(first.1.bytes.end <= repeated.1.bytes.start);
    for (key, span) in [first, repeated] {
        assert_eq!(
            source[span.bytes.clone()].trim_matches('"'),
            key.name(),
            "{source}"
        );
    }
}

fn assert_package_type_error(source: &str, key: &str, value: &str, expected: &str) {
    let error = convert_test_pkg_dsl(source)
        .unwrap_err()
        .downcast::<ManifestFieldError>()
        .unwrap();
    assert_eq!(error.error_code, 4192);
    assert_eq!(error.message, format!("`{key}` must be {expected}"));
    let [(label, span)] = error.declarations.as_slice() else {
        panic!("expected one labelled value in {source}");
    };
    assert_eq!(label.to_string(), format!("value of `{key}`"));
    assert_eq!(&source[span.bytes.clone()], value);
}

fn assert_pkg_dsl_matches_json(source: &str, json: Value) {
    let mut dsl_warnings = Vec::new();
    let mut json_warnings = Vec::new();
    let (actual, actual_decl) = parse_package_dsl(
        SourceText::shared(source),
        Path::new("moon.pkg"),
        &mut dsl_warnings,
    )
    .unwrap();
    let (expected, expected_decl) = convert_pkg_json_to_package_with_supported_targets_decl(
        serde_json_lenient::from_value(json).unwrap(),
        Path::new("moon.pkg"),
        &mut json_warnings,
    )
    .unwrap();
    assert_eq!(
        serde_json_lenient::to_value(actual).unwrap(),
        serde_json_lenient::to_value(expected).unwrap(),
        "{source}",
    );
    assert_eq!(actual_decl, expected_decl, "{source}");
    // Only the DSL deprecates the options(...) spelling of warn-list.
    if source.starts_with(r#"options("warn-list":"#) {
        assert_eq!(dsl_warnings.len(), 1);
        assert!(dsl_warnings.remove(0).to_string().contains("warn-list"));
    }
    assert_eq!(
        dsl_warnings
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        json_warnings
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        "{source}",
    );
}

#[test]
fn convert_pkg_dsl_matches_json_fields_and_defaults() {
    assert_pkg_dsl_matches_json("", serde_json_lenient::json!({}));
    assert_pkg_dsl_matches_json(
        r#"
import { "example/first", "example/first" @again }
import { "example/second" }
import { "example/test" } for "test"
import { "example/whitebox" } for "wbtest"
pkgtype(kind: "foreign_library")
formatter(ignore: ["generated.mbt"])
warnings = "+1-2"
supported_targets = "all-js"
rule(name: "first", command: "first $input $output")
rule(name: "second", command: "second $input $output")
dev_build(rule: "first", input: "a", output: "b")
dev_build(input: "b", output: "c", command: "generate")
options(
  "is-main": false,
  link: { "wasm": { "heap-start-address": 2214592512 } },
  "proof-enabled": true,
  targets: { "native.mbt": "native" },
  "native-stub": ["stub.c"],
  virtual: { "has-default": true },
  implement: "example/virtual",
  overrides: ["example/impl"],
  "max-concurrent-tests": 8,
  "regex-backend": "table",
)
"#,
        serde_json_lenient::json!({
            "import": ["example/first", {"path": "example/first", "alias": "again"}, "example/second"],
            "test-import": ["example/test"],
            "wbtest-import": ["example/whitebox"],
            "pkgtype": {"kind": "foreign_library"},
            "formatter": {"ignore": ["generated.mbt"]},
            "warn-list": "+1-2",
            "supported-targets": "all-js",
            "rule": [
                {"name": "first", "command": "first $input $output"},
                {"name": "second", "command": "second $input $output"},
            ],
            "pre-build": [
                {"rule": "first", "input": "a", "output": "b"},
                {"input": "b", "output": "c", "command": "generate"},
            ],
            "is-main": false,
            "link": {"wasm": {"heap-start-address": 2214592512_u32}},
            "proof-enabled": true,
            "targets": {"native.mbt": "native"},
            "native-stub": ["stub.c"],
            "virtual": {"has-default": true},
            "implement": "example/virtual",
            "overrides": ["example/impl"],
            "max-concurrent-tests": 8,
            "regex-backend": "table",
        }),
    );
}

#[test]
fn experimental_package_configuration() {
    for experimental in [false, true] {
        for allowance in ["false", "true", "[]", r#"["example/experimental"]"#] {
            let source = format!(
                "experimental = {experimental}\noptions(\"allow-experimental-packages\": {allowance})"
            );
            let json = serde_json_lenient::from_str(&format!(
                r#"{{"experimental": {experimental}, "allow-experimental-packages": {allowance}}}"#
            ))
            .unwrap();
            assert_pkg_dsl_matches_json(&source, json);
        }
    }
}

#[test]
fn experimental_package_configuration_rejects_invalid_values() {
    for (key, value) in [
        ("experimental", r#""true""#),
        ("experimental", "[]"),
        ("experimental", "1"),
        ("allow-experimental-packages", r#""example/experimental""#),
        ("allow-experimental-packages", "[true]"),
        ("allow-experimental-packages", "{}"),
        ("allow-experimental-packages", "1"),
        ("allow_experimental_packages", "[false]"),
    ] {
        let (source, expected) = if key == "experimental" {
            (format!("experimental = {value}"), "a boolean")
        } else {
            (
                format!("options(\"{key}\": {value})"),
                "a boolean or an array of package names",
            )
        };
        assert_package_type_error(&source, key, value, expected);
        assert!(
            serde_json_lenient::from_str::<MoonPkgJSON>(&format!(r#"{{"{key}": {value}}}"#))
                .is_err(),
            "{key}: {value}"
        );
    }
}

#[test]
fn convert_pkg_dsl_preserves_option_aliases_and_validation() {
    for (key, value) in [
        ("allow_experimental_packages", "true"),
        ("is_main", "true"),
        ("warn_list", r#""+1""#),
        ("proof_enabled", "true"),
        (
            "pre_build",
            r#"[{"input": "a", "output": "b", "command": "generate"}]"#,
        ),
        ("native_stub", r#"["stub.c"]"#),
        ("virtual_pkg", r#"{"has-default": true}"#),
        ("max_concurrent_tests", "4294967295"),
        ("regex_backend", r#""runtime""#),
    ] {
        let alias = if key == "virtual_pkg" {
            "virtual".to_string()
        } else {
            key.replace('_', "-")
        };
        for spelling in [key, &alias] {
            let source = format!(r#"options("{spelling}": {value})"#);
            let json = serde_json_lenient::from_str(&format!(r#"{{"{key}": {value}}}"#)).unwrap();
            assert_pkg_dsl_matches_json(&source, json);

            let source = format!(r#"options("{spelling}": {{}})"#);
            let json =
                serde_json_lenient::from_str::<MoonPkgJSON>(&format!(r#"{{"{key}": {{}}}}"#));
            assert!(json.is_err(), "{key}");
            assert!(convert_test_pkg_dsl(&source).is_err(), "{source}");
        }
        let source = format!(r#"options("{key}": {value}, "{alias}": {value})"#);
        let error = convert_test_pkg_dsl(&source).unwrap_err();
        assert_duplicate(error, key, &source);
    }
}

#[test]
fn package_warning_list_preserves_empty_spelling_and_decoded_strings() {
    for (source, expected) in [
        (r#"warnings = """#, None),
        (r#"options(warnings: "")"#, None),
        (r#"options("warn-list": "")"#, Some("")),
        (r#"options("warn_list": "")"#, Some("")),
        (r#"options("warn-list": "\u002b1")"#, Some("+1")),
    ] {
        let (pkg, _) = convert_test_pkg_dsl(source).unwrap();
        assert_eq!(pkg.warn_list.as_deref(), expected, "{source}");
    }
}

#[test]
fn warning_type_error_labels_the_written_value() {
    let source = "// options\r\noptions(\"猫\": {\"warn_list\": true}, \"warn_list\": [1, 2])";
    let error = convert_test_pkg_dsl(source)
        .unwrap_err()
        .downcast::<ManifestFieldError>()
        .unwrap();
    let [(label, span)] = error.declarations.as_slice() else {
        panic!("expected the value of the direct option");
    };
    assert_eq!(label.to_string(), "value of `warn_list`");
    assert_eq!(&source[span.bytes.clone()], "[1, 2]");
    let start = span.loc(source).start;
    assert_eq!((start.line, start.column), (2, 48));
}

#[test]
fn boolean_type_errors_label_the_written_value() {
    for (source, key, value) in [
        (r#"experimental = "yes""#, "experimental", r#""yes""#),
        ("proof_enabled = []", "proof_enabled", "[]"),
        (r#"options("proof-enabled": 7)"#, "proof-enabled", "7"),
        (r#"options("is-main": "true")"#, "is-main", r#""true""#),
        ("options(is_main: 0)", "is_main", "0"),
    ] {
        assert_package_type_error(source, key, value, "a boolean");
    }
}

#[test]
fn max_concurrent_tests_labels_invalid_limits() {
    for (source, key, value) in [
        ("max_concurrent_tests = -1", "max_concurrent_tests", "-1"),
        (
            r#"options("max-concurrent-tests": 4294967296)"#,
            "max-concurrent-tests",
            "4294967296",
        ),
        (
            r#"max_concurrent_tests = "4""#,
            "max_concurrent_tests",
            r#""4""#,
        ),
    ] {
        assert_package_type_error(source, key, value, "an unsigned 32-bit integer");
    }
}

#[test]
fn convert_pkg_dsl_rejects_duplicate_options() {
    for (declaration, option, field) in [
        (
            r#"pkgtype(kind: "library")"#,
            r#"pkgtype: { "kind": "library" }"#,
            "pkgtype",
        ),
        (
            r#"formatter(ignore: ["a.mbt"])"#,
            r#"formatter: { "ignore": [] }"#,
            "formatter",
        ),
        (r#"rule(name: "a", command: "echo a")"#, "rule: []", "rule"),
        ("experimental = false", "experimental: true", "experimental"),
        (r#"warnings = "+1""#, r#"warnings: "+1""#, "warnings"),
        // Even an ill-typed value declares the setting before decoding.
        (
            "warnings = 123",
            r#""猫": true, "warn-list": """#,
            "warn_list",
        ),
        (r#"warnings = """#, r#"warn_list: "+1""#, "warn_list"),
        (r#"warnings = "+1""#, r#""warn-list": "-2""#, "warn_list"),
        (
            r#"supported_targets = "js""#,
            r#"supported_targets: "js""#,
            "supported_targets",
        ),
        (
            r#"supported_targets = "js""#,
            r#""supported-targets": "+native""#,
            "supported_targets",
        ),
        (
            "proof_enabled = true",
            r#""proof-enabled": false"#,
            "proof_enabled",
        ),
        (
            "virtual(has_default: true)",
            r#"virtual: { "has-default": false }"#,
            "virtual",
        ),
        (
            "virtual(has_default: true)",
            r#"virtual_pkg: { "has-default": true }"#,
            "virtual_pkg",
        ),
        (
            r#"virtual(implement: "example/lib")"#,
            r#"implement: "example/other""#,
            "implement",
        ),
    ] {
        for source in [
            format!("{declaration}\noptions({option})"),
            format!("options({option})\n{declaration}"),
        ] {
            let error = convert_test_pkg_dsl(&source).unwrap_err();
            assert_duplicate(error, field, &source);
        }
    }
}

#[test]
fn convert_pkg_dsl_accepts_legacy_options() {
    for (source, json) in [
        (
            r#"options(link: true)"#,
            serde_json_lenient::json!({"link": true}),
        ),
        (
            r#"options(supported_targets: ["wasm", "js"])"#,
            serde_json_lenient::json!({"supported-targets": ["wasm", "js"]}),
        ),
    ] {
        assert_pkg_dsl_matches_json(source, json);
    }
}

#[test]
fn ignore_unknown_package_fields() {
    for key in ["sub-package", "sub_package", "unknown-option"] {
        let json = format!(r#"{{"is-main": true, "{key}": {{"files": []}}}}"#);
        let source = format!(r#"options("is-main": true, "{key}": {{"files": []}})"#);
        for (pkg, _) in [
            convert_test_pkg_json(serde_json_lenient::from_str(&json).unwrap()).unwrap(),
            convert_test_pkg_dsl(&source).unwrap(),
        ] {
            assert!(pkg.is_main);
            assert!(pkg.sub_package.is_none());
        }
    }
}

#[test]
fn ignore_unknown_import_fields() {
    for import_key in ["import", "wbtest-import", "test-import"] {
        for key in ["sub-package", "sub_package", "unknown-option"] {
            for value in ["true", "false"] {
                let imports = format!(r#"[{{"path": "example/dep", "{key}": {value}}}]"#);
                let json = format!(r#"{{"{import_key}": {imports}}}"#);
                let source = format!(r#"options("{import_key}": {imports})"#);
                for (pkg, _) in [
                    convert_test_pkg_json(serde_json_lenient::from_str(&json).unwrap()).unwrap(),
                    convert_test_pkg_dsl(&source).unwrap(),
                ] {
                    let imports = pkg
                        .imports
                        .into_iter()
                        .chain(pkg.wbtest_imports)
                        .chain(pkg.test_imports)
                        .collect::<Vec<_>>();
                    assert!(
                        matches!(imports.as_slice(), [Import::Simple(path)] if path.text == "example/dep")
                    );
                }
            }
        }
    }
}

#[test]
fn import_path_spans_follow_items_through_normalization() {
    let source = r#"
import { "z/regular" @alias }
options(
  test_import: { "z/last": "z", "a/first": "a" },
  "wbtest-import": ["w/simple", { "alias": "w", "path": "w/aliased" }],
)
"#;
    let (pkg, _) = convert_test_pkg_dsl(source).unwrap();
    let imports = pkg
        .imports
        .iter()
        .chain(&pkg.test_imports)
        .chain(&pkg.wbtest_imports);
    let tokens: Vec<_> = imports
        .map(|import| {
            let path = import.path();
            let location = path.source.as_ref().unwrap();
            let token = &source[location.location.span.as_ref().unwrap().bytes.clone()];
            assert_eq!(token, format!(r#""{}""#, path.text));
            let alias = location
                .alias
                .as_ref()
                .map(|span| &source[span.bytes.clone()]);
            (token, alias)
        })
        .collect();
    assert_eq!(
        tokens,
        [
            (r#""z/regular""#, Some("@alias")),
            (r#""z/last""#, Some(r#""z""#)),
            (r#""a/first""#, Some(r#""a""#)),
            (r#""w/simple""#, None),
            (r#""w/aliased""#, Some(r#""w""#)),
        ]
    );
}

#[test]
fn convert_pkg_imports_normalize_aliases() {
    for source in [
        r#"["example/lib"]"#,
        r#"{"example/lib": null}"#,
        r#"{"example/lib": ""}"#,
        r#"[{"path": "example/lib"}]"#,
        r#"[{"path": "example/lib", "alias": ""}]"#,
        r#"[{"path": "example/lib", "sub-package": false}]"#,
        r#"[{"path": "example/lib", "alias": "", "sub-package": false}]"#,
    ] {
        let imports =
            pkg_json_imports_to_imports(Some(serde_json_lenient::from_str(source).unwrap()));
        assert!(matches!(&imports[..], [Import::Simple(path)] if path.text == "example/lib"));
    }
}

#[test]
fn convert_pkg_imports_preserve_aliases() {
    let source = r#"import { "example/lib/default", "example/lib/named" @named }"#;
    let (dsl_pkg, _) = convert_test_pkg_dsl(source).unwrap();
    for imports in [
        r#"["example/lib/default", {"path": "example/lib/named", "alias": "named"}]"#,
        r#"{"example/lib/default": null, "example/lib/named": "named"}"#,
    ] {
        let json = serde_json_lenient::from_str(&format!(r#"{{"import": {imports}}}"#)).unwrap();
        let (json_pkg, _) = convert_test_pkg_json(json).unwrap();
        assert_eq!(
            serde_json_lenient::to_value(json_pkg.imports).unwrap(),
            serde_json_lenient::to_value(&dsl_pkg.imports).unwrap(),
        );
    }
}

const IMPORT_ALL_WARNING: &str = "Importing all symbols from `example/lib` with `*` is deprecated. Use qualified names or explicit `using` declarations.";

#[test]
fn deprecated_import_all_highlights_the_written_marker() {
    for (setting, marker) in [
        (r#"{"example/lib": "*"}"#, r#""*""#),
        (r#"[{"path": "example/lib", "alias": "*"}]"#, r#""*""#),
        (
            r#"[{"path": "example/lib", "alias": "lib", "import-all": true}]"#,
            r#""import-all""#,
        ),
    ] {
        let source = format!(r#"options("import": {setting})"#);
        let mut warnings = Vec::new();
        parse_package(&source, Path::new("moon.pkg"), &mut warnings).unwrap();
        let [
            PackageManifestWarning::DeprecatedSyntax {
                span: Some(option), ..
            },
            PackageManifestWarning::DeprecatedSyntax {
                span: Some(span), ..
            },
        ] = warnings.as_slice()
        else {
            panic!("expected deprecations for both the option and the marker: {warnings:?}");
        };
        assert_eq!(&source[option.bytes.clone()], r#""import""#);
        assert_eq!(&source[span.bytes.clone()], marker);
    }
}

#[test]
fn convert_pkg_imports_preserve_import_all() {
    for (alias_syntax, alias) in [("", None), ("@named", Some("named"))] {
        let source = format!(r#"import {{ "example/lib" {alias_syntax} * }}"#);
        let (dsl_pkg, _) = convert_test_pkg_dsl(&source).unwrap();
        assert!(matches!(
            &dsl_pkg.imports[..],
            [Import::Alias { alias: actual_alias, import_all: true, .. }]
                if actual_alias.as_deref() == alias
        ));
        let json = serde_json_lenient::from_value(serde_json_lenient::json!({
            "import": [{"path": "example/lib", "alias": alias, "import-all": true}],
        }))
        .unwrap();
        let (json_pkg, _) = convert_test_pkg_json(json).unwrap();
        assert_eq!(
            serde_json_lenient::to_value(json_pkg.imports).unwrap(),
            serde_json_lenient::to_value(dsl_pkg.imports).unwrap(),
        );
    }

    for source in [
        r#"{"example/lib": "*"}"#,
        r#"[{"path": "example/lib", "alias": "*"}]"#,
    ] {
        let json = serde_json_lenient::from_str(&format!(r#"{{"import": {source}}}"#)).unwrap();
        let mut warnings = Vec::new();
        let (pkg, _) = convert_pkg_json_to_package_with_supported_targets_decl(
            json,
            Path::new("moon.pkg.json"),
            &mut warnings,
        )
        .unwrap();
        assert!(matches!(
            &pkg.imports[..],
            [Import::Alias { alias: Some(alias), import_all: false, .. }] if alias == "*"
        ));
        let messages: Vec<_> = warnings.iter().map(ToString::to_string).collect();
        assert_eq!(messages, [IMPORT_ALL_WARNING]);
    }
}

#[test]
fn convert_pkg_dsl_combines_repeated_import_blocks() {
    for (suffix, key) in [
        ("", "import"),
        ("for \"test\"", "test-import"),
        ("for \"wbtest\"", "wbtest-import"),
    ] {
        for first in ["", r#""example/lib/first""#] {
            let source = format!(
                r#"
import {{ {first} }} {suffix}
import {{ "example/lib/second" }} {suffix}
"#,
            );
            let (pkg, _) = convert_test_pkg_dsl(&source).unwrap();
            let imports = match key {
                "import" => pkg.imports,
                "test-import" => pkg.test_imports,
                _ => pkg.wbtest_imports,
            };
            assert_eq!(
                imports.iter().map(Import::get_path).collect::<Vec<_>>(),
                if first.is_empty() {
                    vec!["example/lib/second"]
                } else {
                    vec!["example/lib/first", "example/lib/second"]
                },
            );
        }
    }
}

#[test]
fn convert_pkg_dsl_rejects_duplicate_import_option_spellings() {
    for kind in ["test", "wbtest"] {
        let source = format!(r#"options("{kind}-import": [], {kind}_import: [])"#);
        let error = convert_test_pkg_dsl(&source).unwrap_err();
        assert_duplicate(error, &format!("{kind}-import"), &source);
    }
}

#[test]
fn convert_pkg_imports_preserve_repeated_packages() {
    for (suffix, key) in [
        ("", "import"),
        ("for \"test\"", "test-import"),
        ("for \"wbtest\"", "wbtest-import"),
    ] {
        let json = serde_json_lenient::from_value(serde_json_lenient::json!({
            key: ["example/lib", {"path": "example/lib", "alias": "other"}],
        }))
        .unwrap();
        let (json_pkg, _) = convert_test_pkg_json(json).unwrap();
        let source = format!(r#"import {{ "example/lib", "example/lib" @other }} {suffix}"#);
        let (dsl_pkg, _) = convert_test_pkg_dsl(&source).unwrap();
        for pkg in [json_pkg, dsl_pkg] {
            let imports = match key {
                "import" => pkg.imports,
                "test-import" => pkg.test_imports,
                _ => pkg.wbtest_imports,
            };
            assert_eq!(
                imports.iter().map(Import::get_path).collect::<Vec<_>>(),
                ["example/lib", "example/lib"],
            );
        }
    }
}

#[test]
fn convert_pkg_json_imports_are_unconditional() {
    let json = serde_json_lenient::from_str(
        r#"{
          "import": [{
            "path": "example/lib/platform",
            "alias": "platform",
            "targets": ["native"]
          }]
        }"#,
    )
    .unwrap();
    let (pkg, _) = convert_test_pkg_json(json).unwrap();
    // Unknown JSON fields retain their existing behavior: they are ignored.
    for &backend in TargetBackend::all() {
        assert!(pkg.imports[0].supports_backend(backend));
    }
}

#[test]
fn convert_pkg_dsl_rejects_import_blocks_with_legacy_options() {
    for (source, field) in [
        (r#"import {} options("import": [])"#, "import"),
        (r#"options("import": []) import {}"#, "import"),
        (
            r#"options(test_import: []) import {} for "test""#,
            "test-import",
        ),
        (
            r#"import { "example/lib", "example/lib" } options("import": ["example/other"])"#,
            "import",
        ),
        (
            r#"import {} for "test" options(test_import: [])"#,
            "test-import",
        ),
        (
            r#"import { "example/lib" } for "test" options("test-import": [])"#,
            "test-import",
        ),
        (
            r#"import {} for "wbtest" options(wbtest_import: [])"#,
            "wbtest-import",
        ),
        (
            r#"import { "example/lib" } for "wbtest" options("wbtest-import": [])"#,
            "wbtest-import",
        ),
    ] {
        let mut warnings = Vec::new();
        let error = parse_package(source, Path::new("moon.pkg"), &mut warnings).unwrap_err();
        assert_duplicate(error, field, source);
        // Reject ambiguous declarations before producing duplicate-item warnings.
        assert!(warnings.is_empty());
    }
}

#[test]
fn convert_pkg_dsl_options_preserve_import_aliases() {
    let source = r#"options(
  test_import: ["example/lib/test"],
  wbtest_import: ["example/lib/wbtest"],
)"#;
    let (pkg, _) = convert_test_pkg_dsl(source).unwrap();
    assert_eq!(pkg.test_imports.len(), 1);
    assert_eq!(pkg.test_imports[0].get_path(), "example/lib/test");
    assert_eq!(pkg.wbtest_imports.len(), 1);
    assert_eq!(pkg.wbtest_imports[0].get_path(), "example/lib/wbtest");
}

#[test]
fn convert_pkg_dsl_conditional_imports() {
    let source = r#"
import { "example/lib/common" }
#cfg(target = "native")
import { "example/lib/native" @platform }
#cfg(not(target = "native"))
import { "example/lib/portable" @platform }
#cfg(any(target = "native", target = "js"))
import { "example/lib/test" } for "test"
#cfg(all(target = "native", true))
import { "example/lib/wbtest" } for "wbtest"
"#;
    let (pkg, _) = convert_test_pkg_dsl(source).unwrap();
    assert_eq!(
        pkg.imports.iter().map(Import::get_path).collect::<Vec<_>>(),
        [
            "example/lib/common",
            "example/lib/native",
            "example/lib/portable"
        ]
    );
    assert_eq!(pkg.test_imports[0].get_path(), "example/lib/test");
    assert_eq!(pkg.wbtest_imports[0].get_path(), "example/lib/wbtest");
    for &backend in TargetBackend::all() {
        assert!(pkg.imports[0].supports_backend(backend));
        assert_eq!(
            pkg.imports[1].supports_backend(backend),
            matches!(backend, Native | LLVM)
        );
        assert_eq!(
            pkg.imports[2].supports_backend(backend),
            !matches!(backend, Native | LLVM)
        );
        assert_eq!(
            pkg.test_imports[0].supports_backend(backend),
            matches!(backend, Native | LLVM | Js)
        );
        assert_eq!(
            pkg.wbtest_imports[0].supports_backend(backend),
            matches!(backend, Native | LLVM)
        );
    }
}

// Both declarations in these scenarios import example/lib with the same spelling.
fn repeated_import_warnings(kind: &str, deprecated: bool, duplicate: bool) -> Vec<String> {
    let mut expected = Vec::new();
    if deprecated {
        expected.extend([IMPORT_ALL_WARNING.to_owned(), IMPORT_ALL_WARNING.to_owned()]);
    }
    if duplicate {
        expected.push(format!(
            "Duplicate import of package `example/lib` in `{kind}`."
        ));
    }
    expected
}

#[test]
fn convert_pkg_imports_warns_and_preserves_duplicate_items() {
    for key in ["import", "test-import", "wbtest-import"] {
        for alias in ["", "@named", "*", "@named *"] {
            let source = format!(
                "import {{ \"example/lib\" {alias}, \"example/lib\" {alias} }} {}",
                match key {
                    "test-import" => "for \"test\"",
                    "wbtest-import" => "for \"wbtest\"",
                    _ => "",
                },
            );
            let mut warnings = Vec::new();
            let (pkg, _) = parse_package_dsl(
                SourceText::shared(source),
                Path::new("moon.pkg"),
                &mut warnings,
            )
            .unwrap();
            let imports = match key {
                "import" => pkg.imports,
                "test-import" => pkg.test_imports,
                _ => pkg.wbtest_imports,
            };
            assert_eq!(imports.len(), 2);
            let messages: Vec<_> = warnings.iter().map(ToString::to_string).collect();
            assert_eq!(
                messages,
                repeated_import_warnings(key, alias.ends_with('*'), true),
            );
        }
        let json = serde_json_lenient::from_value(serde_json_lenient::json!({
            key: ["example/lib", {"path": "example/lib", "alias": ""}, {"path": "example/lib", "alias": "other"}],
        })).unwrap();
        let mut warnings = Vec::new();
        let (pkg, _) = convert_pkg_json_to_package_with_supported_targets_decl(
            json,
            Path::new("moon.pkg.json"),
            &mut warnings,
        )
        .unwrap();
        let imports = match key {
            "import" => pkg.imports,
            "test-import" => pkg.test_imports,
            _ => pkg.wbtest_imports,
        };
        assert_eq!(imports.len(), 3);
        assert!(matches!(&imports[0], Import::Simple(_)));
        assert!(
            matches!(&imports[2], Import::Alias { alias: Some(alias), .. } if alias == "other")
        );
        assert_eq!(warnings.len(), 1);
    }
}

#[test]
fn convert_pkg_dsl_import_options_allow_other_import_kinds() {
    assert_pkg_dsl_matches_json(
        r#"import { "example/lib" }
options(test_import: ["example/test"], wbtest_import: ["example/wbtest"])"#,
        serde_json_lenient::json!({
            "import": ["example/lib"],
            "test-import": ["example/test"],
            "wbtest-import": ["example/wbtest"],
        }),
    );
}

#[test]
fn convert_pkg_imports_preserves_alias_precedence() {
    let source = r#"import { "example/lib" @a, "example/lib" @b }
import { "example/lib" @a }"#;
    let (pkg, _) = convert_test_pkg_dsl(source).unwrap();
    let aliases = pkg
        .imports
        .iter()
        .map(|import| match import {
            Import::Alias {
                alias: Some(alias), ..
            } => alias.as_str(),
            _ => panic!("explicit alias was lost"),
        })
        .collect::<Vec<_>>();
    assert_eq!(aliases, ["a", "b", "a"]);
}

#[test]
fn convert_pkg_dsl_duplicate_warnings_respect_import_conditions() {
    for (suffix, key) in [
        ("", "import"),
        ("for \"test\"", "test-import"),
        ("for \"wbtest\"", "wbtest-import"),
    ] {
        for (first, second, overlaps) in [
            (r#"target = "native""#, r#"not(target = "native")"#, false),
            (r#"target = "native""#, r#"target = "llvm""#, true),
            (r#"not(target = "native")"#, r#"target = "llvm""#, false),
            (r#"target = "native""#, r#"not(target = "llvm")"#, true),
            ("false", "true", false),
            ("any()", "all()", false),
            ("true", r#"target = "native""#, true),
            (
                r#"any(target = "native", target = "js")"#,
                r#"target = "native""#,
                true,
            ),
            (r#"target = "native""#, r#"target = "native""#, true),
        ] {
            for alias in ["", "@named", "*", "@named *"] {
                let source = format!(
                    r#"
#cfg({first})
import {{ "example/lib" {alias} }} {suffix}
#cfg({second})
import {{ "example/lib" {alias} }} {suffix}
"#,
                );
                let mut warnings = Vec::new();
                let (pkg, _) = parse_package_dsl(
                    SourceText::shared(source),
                    Path::new("moon.pkg"),
                    &mut warnings,
                )
                .unwrap();
                let imports = match key {
                    "import" => pkg.imports,
                    "test-import" => pkg.test_imports,
                    _ => pkg.wbtest_imports,
                };
                assert_eq!(imports.len(), 2);
                let messages: Vec<_> = warnings.iter().map(ToString::to_string).collect();
                assert_eq!(
                    messages,
                    repeated_import_warnings(key, alias.ends_with('*'), overlaps),
                    "{first}, {second}, {alias}, {key}",
                );
            }
        }
    }
}

#[test]
fn convert_pkg_dsl_cfg_boolean_and_stacked_conditions() {
    let source = r#"
#cfg(all())
import { "example/lib/all" }
#cfg(any())
import { "example/lib/none" }
#cfg(false)
import { "example/lib/false" }
#cfg(any(target = "native", target = "js"))
#cfg(not(target = "js"))
import { "example/lib/native" * } for "test"
import { "example/lib/unconditional" }
"#;
    let (pkg, _) = convert_test_pkg_dsl(source).unwrap();
    for &backend in TargetBackend::all() {
        assert!(pkg.imports[0].supports_backend(backend));
        assert!(!pkg.imports[1].supports_backend(backend));
        assert!(!pkg.imports[2].supports_backend(backend));
        assert!(pkg.imports[3].supports_backend(backend));
        assert_eq!(
            pkg.test_imports[0].supports_backend(backend),
            matches!(backend, Native | LLVM)
        );
    }
    assert!(matches!(
        &pkg.test_imports[0],
        Import::Alias {
            import_all: true,
            ..
        }
    ));
}

#[test]
fn convert_pkg_dsl_supports_u32_values() {
    let source = r#"
options(
  link: { "wasm": { "heap-start-address": 2214592512 } },
)
"#;
    let (pkg, _) = convert_test_pkg_dsl(source).unwrap();

    assert_eq!(
        pkg.link.unwrap().wasm.unwrap().heap_start_address,
        Some(2_214_592_512)
    );
}

#[test]
fn convert_pkg_dsl_supports_leading_zero_integers() {
    let source = r#"options("max-concurrent-tests": 08)"#;
    let (pkg, _) = convert_test_pkg_dsl(source).unwrap();

    assert_eq!(pkg.max_concurrent_tests, Some(8));
}

#[test]
fn convert_pkg_dsl_rejects_values_above_u32() {
    let source = r#"
options(
  link: { "wasm": { "heap-start-address": 4294967297 } },
)
"#;
    assert!(convert_test_pkg_dsl(source).is_err());
}

#[test]
fn convert_pkg_dsl_supports_supported_targets_shorthand() {
    let source = r#"supported_targets = "js""#;
    let (pkg, decl_kind) = convert_test_pkg_dsl(source).unwrap();

    assert_eq!(
        pkg.supported_targets.iter().copied().collect::<Vec<_>>(),
        vec![Js]
    );
    assert_eq!(decl_kind, SupportedTargetsDeclKind::Expr);
}

#[test]
fn convert_pkg_dsl_supports_proof_enabled() {
    let source = r#"
options(
  "proof-enabled": true,
)
"#;
    let (pkg, _) = convert_test_pkg_dsl(source).unwrap();

    assert!(pkg.proof_enabled);
}

#[test]
fn convert_pkg_dsl_rejects_removed_use_async_io() {
    let source = r#"formatter(ignore: ["猫"]); use_async_io = true"#;
    let err = convert_test_pkg_dsl(source).unwrap_err();
    let field = err.downcast_ref::<ManifestFieldError>().unwrap();
    assert_eq!(field.error_code, 4192);
    assert_eq!(field.message, "Unexpected key 'use_async_io'");
    assert_eq!(field.path, Path::new("moon.pkg"));
    let [(name, span)] = field.declarations.as_slice() else {
        panic!("expected the unknown declaration");
    };
    assert_eq!(name.name(), "use_async_io");
    assert_eq!(&source[span.bytes.clone()], name.name());
    let start = span.loc(source).start;
    assert_eq!((start.line, start.column), (1, 27));
}

#[test]
fn duplicate_package_declaration_points_back_to_the_original() {
    let source =
        "pkgtype(kind: \"library\")\r\noptions(\"猫\": true); pkgtype = {\"kind\": \"executable\"}";
    let err = convert_test_pkg_dsl(source).unwrap_err();
    let field = err.downcast_ref::<ManifestFieldError>().unwrap();
    assert_eq!(field.error_code, 4192);
    assert_eq!(field.message, "Duplicate key 'pkgtype'");
    let locations: Vec<_> = field
        .declarations
        .iter()
        .map(|(name, span)| {
            assert_eq!(name.name(), "pkgtype");
            assert_eq!(&source[span.bytes.clone()], name.name());
            let loc = span.loc(source);
            (loc.start.line, loc.start.column, loc.end.column)
        })
        .collect();
    assert_eq!(locations, [(2, 21, 28), (1, 1, 8)]);
}

#[test]
fn import_option_conflict_points_back_to_the_first_block() {
    let source = r#"import {}
import {}
options("import": [])"#;
    let error = convert_test_pkg_dsl(source).unwrap_err();
    let error = error.downcast::<ManifestFieldError>().unwrap();
    let [option, first] = error.declarations.as_slice() else {
        panic!("expected the option and the first import block");
    };
    assert_eq!(&source[option.1.bytes.clone()], r#""import""#);
    assert_eq!(first.1.bytes, 0..6);
}

#[test]
fn convert_pkg_dsl_supports_dev_build_rule() {
    let source = r#"
dev_build(rule: "rule1", input: "abc", output: "def")
"#;

    let (pkg, _) = convert_test_pkg_dsl(source).unwrap();
    let pre_build = pkg.pre_build.unwrap();
    let MoonPkgGenerate::Rule {
        rule,
        input,
        output,
        ..
    } = &pre_build[0]
    else {
        panic!("expected rule pre-build");
    };
    assert_eq!(rule, "rule1");
    let StringOrArray::String(input) = input else {
        panic!("expected string input");
    };
    assert_eq!(input, "abc");
    let StringOrArray::String(output) = output else {
        panic!("expected string output");
    };
    assert_eq!(output, "def");
}

#[test]
fn convert_pkg_dsl_supports_package_local_rules() {
    let source = r#"
rule(name: "rule1", command: "exe1 $input -o $output")
dev_build(rule: "rule1", input: "abc", output: "def")
"#;

    let (pkg, _) = convert_test_pkg_dsl(source).unwrap();
    let rules = pkg.local_rules.as_ref().expect("expected local rules");
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].name, "rule1");
    assert_eq!(rules[0].command, "exe1 $input -o $output");
}

#[test]
fn convert_pkg_dsl_rejects_duplicate_package_local_rule_names() {
    let source = r#"
rule(name: "rule1", command: "exe1")
rule(name: "rule1", command: "exe2")
"#;

    let err = convert_test_pkg_dsl(source).unwrap_err();
    assert_eq!(
        ManifestFieldError::in_chain(&err).unwrap().message,
        "Duplicate rule name `rule1`"
    );
}

#[test]
fn convert_pkg_dsl_rejects_mixed_dev_build_and_pre_build() {
    for (option, field) in [
        ("dev_build", "dev_build"),
        ("pre-build", "pre_build"),
        ("pre_build", "pre_build"),
    ] {
        let source = format!(
            r#"
dev_build(rule: "rule1", input: "abc", output: "def")
options("{option}": [])
"#
        );
        let err = convert_test_pkg_dsl(&source).unwrap_err();
        assert_duplicate(err, field, &source);
    }
}

#[test]
fn convert_pkg_json_supports_proof_enabled_hyphenated() {
    let json: MoonPkgJSON = serde_json_lenient::from_str(
        r#"
{
  "proof-enabled": true
}
"#,
    )
    .unwrap();
    let (pkg, _) = convert_test_pkg_json(json).unwrap();

    assert!(pkg.proof_enabled);
}
