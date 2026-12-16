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

use moonutil::manifest::{PackageManifestWarning, parse_package, parse_package_json};

fn parse(source: &str) -> anyhow::Result<moonutil::manifest::MoonPkg> {
    moonutil::manifest::parse_package(source, std::path::Path::new("moon.pkg"), &mut Vec::new())
}

fn run(source: &str) -> String {
    parse(source)
        .map(|pkg| format!("{pkg:#?}"))
        .unwrap_or_else(|e| format!("Error: {e:?}"))
}

#[test]
fn in_memory_package_warnings_retain_source_locations() {
    let path = std::path::Path::new("in-memory/moon.pkg");
    let source = "options(link: {}, unknown: true)";
    let mut warnings = Vec::new();
    let package = parse_package(source, path, &mut warnings).unwrap();
    assert!(!package.is_main);
    let [
        PackageManifestWarning::UnknownField {
            path: warning_path,
            key,
        },
        PackageManifestWarning::DeprecatedSyntax {
            span: Some(span), ..
        },
    ] = warnings.as_slice()
    else {
        panic!("unexpected warnings: {warnings:?}")
    };
    assert_eq!(warning_path, path);
    assert_eq!(key, "unknown");
    assert_eq!(&source[span.bytes.clone()], "link");
    let loc = span.loc(source);
    assert_eq!((loc.start.line, loc.start.column), (1, 9));
    assert_eq!((loc.end.line, loc.end.column), (1, 13));
}

#[test]
fn failed_dsl_decode_retains_earlier_warnings_and_fixes() {
    let source = r#"import { "example/lib" * }
options(link: false)
warnings = "+27"
rule(name: "duplicate", command: "first")
rule(name: "duplicate", command: "second")"#;
    let mut warnings = Vec::new();
    let error = parse_package(source, std::path::Path::new("moon.pkg"), &mut warnings).unwrap_err();
    let field = moonutil::manifest::ManifestFieldError::in_chain(&error).unwrap();
    assert_eq!(field.message, "Duplicate rule name `duplicate`");
    let [
        PackageManifestWarning::DeprecatedSyntax {
            span: Some(star),
            source_text: Some(import_text),
            fix: None,
            message,
            ..
        },
        PackageManifestWarning::DeprecatedSyntax {
            span: Some(span),
            source_text: Some(text),
            warn_list,
            fix: Some(fix),
            ..
        },
    ] = warnings.as_slice()
    else {
        panic!("warnings before the error must survive: {warnings:?}")
    };
    assert_eq!(&source[star.bytes.clone()], "*");
    assert!(message.contains("`example/lib`"));
    assert!(std::sync::Arc::ptr_eq(import_text, text));
    assert_eq!(text.as_str(), source);
    assert!(std::sync::Arc::ptr_eq(
        text,
        field.source_text.as_ref().unwrap()
    ));
    assert_eq!(&source[span.bytes.clone()], "link");
    assert_eq!(warn_list, "+27");
    assert_eq!(fix.edits.len(), 1);
    assert_eq!(fix.edits[0].expect, "options(link: false)");
    assert_eq!(fix.edits[0].new_text, "");
}

#[test]
fn failed_json_decode_retains_earlier_warnings() {
    let source = r#"{
        "import": [{"path": "example/lib", "import-all": true}],
        "link": false,
        "rule": [
            {"name": "duplicate", "command": "first"},
            {"name": "duplicate", "command": "second"}
        ]
    }"#;
    let mut warnings = Vec::new();
    let error = parse_package_json(source, std::path::Path::new("moon.pkg.json"), &mut warnings)
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Duplicate rule name `duplicate` found in moon.pkg."
    );
    let [
        PackageManifestWarning::DeprecatedSyntax {
            span: None,
            message: import,
            fix: None,
            ..
        },
        PackageManifestWarning::DeprecatedSyntax {
            span: None,
            message: link,
            fix: None,
            ..
        },
    ] = warnings.as_slice()
    else {
        panic!("warnings before the error must survive: {warnings:?}")
    };
    assert!(import.contains("`example/lib`"));
    assert!(link.contains("`link: false`"));
}

#[test]
fn expect_import() {
    let pkg = parse(
        r#"
      import {
        "path/to/pkg1",
        "path/to/another1" @another1,
        "path/to/all1" @all1 *,
      }

      import {
        "path/to/pkg2",
        "path/to/another2" as @another2,
      } for "test"

      import {
        "path/to/pkg3",
        "path/to/another3" @another3,
      } for "wbtest"
    "#,
    )
    .unwrap();
    // Snapshot the normalized imports. The source ranges have their own tests.
    let imports = serde_json_lenient::json!({
        "import": pkg.imports,
        "wbtest-import": pkg.wbtest_imports,
        "test-import": pkg.test_imports,
    });
    expect_test::expect![[r#"
        {
          "import": [
            "path/to/pkg1",
            {
              "path": "path/to/another1",
              "alias": "another1",
              "sub_package": false,
              "import_all": false
            },
            {
              "path": "path/to/all1",
              "alias": "all1",
              "sub_package": false,
              "import_all": true
            }
          ],
          "wbtest-import": [
            "path/to/pkg3",
            {
              "path": "path/to/another3",
              "alias": "another3",
              "sub_package": false,
              "import_all": false
            }
          ],
          "test-import": [
            "path/to/pkg2",
            {
              "path": "path/to/another2",
              "alias": "another2",
              "sub_package": false,
              "import_all": false
            }
          ]
        }"#]]
    .assert_eq(&serde_json_lenient::to_string_pretty(&imports).unwrap());
}

#[test]
fn expect_is_main() {
    let actual = run(r#"
      options("is-main": true)
    "#);
    expect_test::expect![[r#"
        MoonPkg {
            experimental: false,
            allow_experimental_packages: None,
            is_main: true,
            force_link: false,
            sub_package: None,
            imports: [],
            wbtest_imports: [],
            test_imports: [],
            formatter: MoonPkgFormatter {
                ignore: {},
            },
            link: None,
            warn_list: None,
            proof_enabled: false,
            targets: None,
            pre_build: None,
            supported_targets: {
                Wasm,
                WasmGC,
                Js,
                Native,
                LLVM,
            },
            native_stub: None,
            virtual_pkg: None,
            implement: None,
            overrides: None,
            max_concurrent_tests: None,
            regex_backend: None,
            local_rules: None,
        }"#]]
    .assert_eq(&actual);
}

#[test]
fn expect_formatter() {
    let actual = run(r#"
    formatter(ignore: ["file1.mbt", "file2.mbt", "file3.mbt"])
    "#);
    expect_test::expect![[r#"
        MoonPkg {
            experimental: false,
            allow_experimental_packages: None,
            is_main: false,
            force_link: false,
            sub_package: None,
            imports: [],
            wbtest_imports: [],
            test_imports: [],
            formatter: MoonPkgFormatter {
                ignore: {
                    "file1.mbt",
                    "file2.mbt",
                    "file3.mbt",
                },
            },
            link: None,
            warn_list: None,
            proof_enabled: false,
            targets: None,
            pre_build: None,
            supported_targets: {
                Wasm,
                WasmGC,
                Js,
                Native,
                LLVM,
            },
            native_stub: None,
            virtual_pkg: None,
            implement: None,
            overrides: None,
            max_concurrent_tests: None,
            regex_backend: None,
            local_rules: None,
        }"#]]
    .assert_eq(&actual);

    let legacy_actual = run(r#"
    options(
      formatter: { "ignore": ["file1.mbt", "file2.mbt", "file3.mbt"] }
    )
    "#);
    assert_eq!(legacy_actual, actual);
}

#[test]
fn expect_supported_targets() {
    let actual = run(r#"
      options(
        "supported-targets": ["wasm", "js", "wasm-gc"]
      )
    "#);
    expect_test::expect![[r#"
        MoonPkg {
            experimental: false,
            allow_experimental_packages: None,
            is_main: false,
            force_link: false,
            sub_package: None,
            imports: [],
            wbtest_imports: [],
            test_imports: [],
            formatter: MoonPkgFormatter {
                ignore: {},
            },
            link: None,
            warn_list: None,
            proof_enabled: false,
            targets: None,
            pre_build: None,
            supported_targets: {
                Wasm,
                Js,
                WasmGC,
            },
            native_stub: None,
            virtual_pkg: None,
            implement: None,
            overrides: None,
            max_concurrent_tests: None,
            regex_backend: None,
            local_rules: None,
        }"#]]
    .assert_eq(&actual);
}

#[test]
fn expect_supported_targets_expr() {
    let actual = run(r#"
      options(
        "supported-targets": "js"
      )
    "#);
    expect_test::expect![[r#"
        MoonPkg {
            experimental: false,
            allow_experimental_packages: None,
            is_main: false,
            force_link: false,
            sub_package: None,
            imports: [],
            wbtest_imports: [],
            test_imports: [],
            formatter: MoonPkgFormatter {
                ignore: {},
            },
            link: None,
            warn_list: None,
            proof_enabled: false,
            targets: None,
            pre_build: None,
            supported_targets: {
                Js,
            },
            native_stub: None,
            virtual_pkg: None,
            implement: None,
            overrides: None,
            max_concurrent_tests: None,
            regex_backend: None,
            local_rules: None,
        }"#]]
    .assert_eq(&actual);
}

#[test]
fn expect_supported_targets_expr_with_wasm_gc() {
    let actual = run(r#"
      options(
        "supported-targets": "wasm-gc"
      )
    "#);
    expect_test::expect![[r#"
        MoonPkg {
            experimental: false,
            allow_experimental_packages: None,
            is_main: false,
            force_link: false,
            sub_package: None,
            imports: [],
            wbtest_imports: [],
            test_imports: [],
            formatter: MoonPkgFormatter {
                ignore: {},
            },
            link: None,
            warn_list: None,
            proof_enabled: false,
            targets: None,
            pre_build: None,
            supported_targets: {
                WasmGC,
            },
            native_stub: None,
            virtual_pkg: None,
            implement: None,
            overrides: None,
            max_concurrent_tests: None,
            regex_backend: None,
            local_rules: None,
        }"#]]
    .assert_eq(&actual);

    let actual = run(r#"
      options(
        "supported-targets": "-wasm-gc"
      )
    "#);
    expect_test::expect![[r#"
        MoonPkg {
            experimental: false,
            allow_experimental_packages: None,
            is_main: false,
            force_link: false,
            sub_package: None,
            imports: [],
            wbtest_imports: [],
            test_imports: [],
            formatter: MoonPkgFormatter {
                ignore: {},
            },
            link: None,
            warn_list: None,
            proof_enabled: false,
            targets: None,
            pre_build: None,
            supported_targets: {},
            native_stub: None,
            virtual_pkg: None,
            implement: None,
            overrides: None,
            max_concurrent_tests: None,
            regex_backend: None,
            local_rules: None,
        }"#]]
    .assert_eq(&actual);
}

#[test]
fn expect_build() {
    let actual = run(r#"
    options(
      "pre-build": [
        {
          "command": "exe1 $input -o $output",
          "input": "source1.mbt",
          "output": "output1.wasm",
        },
        {
          "command": "exe2 $input -o $output",
          "input": "source2.mbt",
          "output": "output2.wasm"
        }
      ] 
    )
    "#);
    expect_test::expect![[r#"
        MoonPkg {
            experimental: false,
            allow_experimental_packages: None,
            is_main: false,
            force_link: false,
            sub_package: None,
            imports: [],
            wbtest_imports: [],
            test_imports: [],
            formatter: MoonPkgFormatter {
                ignore: {},
            },
            link: None,
            warn_list: None,
            proof_enabled: false,
            targets: None,
            pre_build: Some(
                [
                    Direct {
                        input: String(
                            "source1.mbt",
                        ),
                        output: String(
                            "output1.wasm",
                        ),
                        command: "exe1 $input -o $output",
                        extra: {},
                    },
                    Direct {
                        input: String(
                            "source2.mbt",
                        ),
                        output: String(
                            "output2.wasm",
                        ),
                        command: "exe2 $input -o $output",
                        extra: {},
                    },
                ],
            ),
            supported_targets: {
                Wasm,
                WasmGC,
                Js,
                Native,
                LLVM,
            },
            native_stub: None,
            virtual_pkg: None,
            implement: None,
            overrides: None,
            max_concurrent_tests: None,
            regex_backend: None,
            local_rules: None,
        }"#]]
    .assert_eq(&actual);
}

#[test]
fn expect_warnings_rejects_duplicate_configuration() {
    let actual = run(r#"
    warnings = "+unused_variable"
    options(
      "warn-list": "-deprecated_syntax",
    )
    "#);
    expect_test::expect![[r#"
        Error: [E4192] Duplicate key 'warn_list' in moon.pkg.
          `warn-list` at moon.pkg:4:7
          `warnings` at moon.pkg:2:5"#]]
    .assert_eq(&actual);
}

#[test]
fn expect_supported_targets_rejects_duplicate_configuration() {
    let actual = run(r#"
    supported_targets = "js"
    options(
      "supported-targets": "+native",
    )
    "#);
    expect_test::expect![[r#"
        Error: [E4192] Duplicate key 'supported_targets' in moon.pkg.
          `supported-targets` at moon.pkg:4:7
          `supported_targets` at moon.pkg:2:5"#]]
    .assert_eq(&actual);
}

#[test]
fn expect_options() {
    let actual = run(r#"
    virtual(has_default: false)
    proof_enabled = true
    max_concurrent_tests = 4
    regex_backend = "table"

    options(
      "implement": "string",
      "overrides": [ "string1", "string2" ],
      "bin_name": "name",
      "bin_target": "wasm",
      "native_stub": [ "stub.c", "another_stub.c" ],
      "targets": {
        "file.mbt": "js",
        "platform_specific.mbt": ["or", ["and", "native", "release", ["not", "wasm"], ["not","debug"]], "llvm"]
      },
      "link": {
        "wasm": {
          "exports": ["f1", "f2"], 
          "heap_start_address": 100,
          "import_memory": {
            "module": "string",
            "name": "string",
          },
          "memory_limits": { "min": 1, "max": 10 },
          "shared_memory": true,
          "export_memory_name": "name",
          "flags": ["--flag1", "--flag2"]
        },
        "wasm_gc": {
          "exports": ["f1", "f2"],
          "import_memory": {
            "module": "string",
            "name": "string",
          },
          "memory_limits": { "min": 1, "max": 10 },
          "shared_memory": true,
          "export_memory_name": "name",
          "flags": ["--flag1", "--flag2"],
          "use_js_builtin_string": true,
          "imported_string_constants": "string",
        },
        "js": {
          "exports": ["f1", "f2"],
          "format": "esm", 
        },
        "native": {
          "exports": ["f1", "f2"],
          "cc": "gcc",
          "cflags": ["-flag1", "-flag2"],
          "cc_link_flags": "-flag1",
          "stub_cc": "gcc",
          "stub_cflags": "-flag2",
          "stub_cc_link_flags": "-flag1",
          "stub_lib_deps": ["lib1", "lib2"],
        },
      },
    )
    "#);
    expect_test::expect![[r#"
        MoonPkg {
            experimental: false,
            allow_experimental_packages: None,
            is_main: false,
            force_link: false,
            sub_package: None,
            imports: [],
            wbtest_imports: [],
            test_imports: [],
            formatter: MoonPkgFormatter {
                ignore: {},
            },
            link: Some(
                Link {
                    wasm: Some(
                        WasmLinkConfig {
                            exports: Some(
                                [
                                    "f1",
                                    "f2",
                                ],
                            ),
                            heap_start_address: None,
                            import_memory: None,
                            memory_limits: None,
                            shared_memory: None,
                            export_memory_name: None,
                            flags: Some(
                                [
                                    "--flag1",
                                    "--flag2",
                                ],
                            ),
                            extra: {
                                "heap_start_address": Number(100),
                                "import_memory": Object {
                                    "module": String("string"),
                                    "name": String("string"),
                                },
                                "memory_limits": Object {
                                    "min": Number(1),
                                    "max": Number(10),
                                },
                                "shared_memory": Bool(true),
                                "export_memory_name": String("name"),
                            },
                        },
                    ),
                    wasm_gc: None,
                    js: Some(
                        JsLinkConfig {
                            exports: Some(
                                [
                                    "f1",
                                    "f2",
                                ],
                            ),
                            format: Some(
                                ESM,
                            ),
                            extra: {},
                        },
                    ),
                    native: Some(
                        NativeLinkConfig {
                            exports: Some(
                                [
                                    "f1",
                                    "f2",
                                ],
                            ),
                            cc: Some(
                                "gcc",
                            ),
                            cc_flags: None,
                            cc_link_flags: None,
                            stub_cc: None,
                            stub_cc_flags: None,
                            extra: {
                                "cflags": Array [
                                    String("-flag1"),
                                    String("-flag2"),
                                ],
                                "cc_link_flags": String("-flag1"),
                                "stub_cc": String("gcc"),
                                "stub_cflags": String("-flag2"),
                                "stub_cc_link_flags": String("-flag1"),
                                "stub_lib_deps": Array [
                                    String("lib1"),
                                    String("lib2"),
                                ],
                            },
                        },
                    ),
                    extra: {
                        "wasm_gc": Object {
                            "exports": Array [
                                String("f1"),
                                String("f2"),
                            ],
                            "import_memory": Object {
                                "module": String("string"),
                                "name": String("string"),
                            },
                            "memory_limits": Object {
                                "min": Number(1),
                                "max": Number(10),
                            },
                            "shared_memory": Bool(true),
                            "export_memory_name": String("name"),
                            "flags": Array [
                                String("--flag1"),
                                String("--flag2"),
                            ],
                            "use_js_builtin_string": Bool(true),
                            "imported_string_constants": String("string"),
                        },
                    },
                },
            ),
            warn_list: None,
            proof_enabled: true,
            targets: Some(
                {
                    "file.mbt": Atom(
                        Target(
                            Js,
                        ),
                    ),
                    "platform_specific.mbt": Condition(
                        Or,
                        [
                            Condition(
                                And,
                                [
                                    Atom(
                                        Target(
                                            Native,
                                        ),
                                    ),
                                    Atom(
                                        OptLevel(
                                            Release,
                                        ),
                                    ),
                                    Condition(
                                        Not,
                                        [
                                            Atom(
                                                Target(
                                                    Wasm,
                                                ),
                                            ),
                                        ],
                                    ),
                                    Condition(
                                        Not,
                                        [
                                            Atom(
                                                OptLevel(
                                                    Debug,
                                                ),
                                            ),
                                        ],
                                    ),
                                ],
                            ),
                            Atom(
                                Target(
                                    LLVM,
                                ),
                            ),
                        ],
                    ),
                },
            ),
            pre_build: None,
            supported_targets: {
                Wasm,
                WasmGC,
                Js,
                Native,
                LLVM,
            },
            native_stub: Some(
                [
                    "stub.c",
                    "another_stub.c",
                ],
            ),
            virtual_pkg: Some(
                VirtualPkg {
                    has_default: false,
                    extra: {},
                },
            ),
            implement: Some(
                "string",
            ),
            overrides: Some(
                [
                    "string1",
                    "string2",
                ],
            ),
            max_concurrent_tests: Some(
                4,
            ),
            regex_backend: Some(
                Table,
            ),
            local_rules: None,
        }"#]]
    .assert_eq(&actual);
}

#[test]
fn expect_max_concurrent_tests() {
    let actual = run(r#"
      max_concurrent_tests = 1
    "#);
    expect_test::expect![[r#"
        MoonPkg {
            experimental: false,
            allow_experimental_packages: None,
            is_main: false,
            force_link: false,
            sub_package: None,
            imports: [],
            wbtest_imports: [],
            test_imports: [],
            formatter: MoonPkgFormatter {
                ignore: {},
            },
            link: None,
            warn_list: None,
            proof_enabled: false,
            targets: None,
            pre_build: None,
            supported_targets: {
                Wasm,
                WasmGC,
                Js,
                Native,
                LLVM,
            },
            native_stub: None,
            virtual_pkg: None,
            implement: None,
            overrides: None,
            max_concurrent_tests: Some(
                1,
            ),
            regex_backend: None,
            local_rules: None,
        }"#]]
    .assert_eq(&actual);
}

#[test]
fn expect_virtual_implement() {
    let actual = run(r#"
      virtual(implement: "path/to/virtual")
    "#);
    expect_test::expect![[r#"
        MoonPkg {
            experimental: false,
            allow_experimental_packages: None,
            is_main: false,
            force_link: false,
            sub_package: None,
            imports: [],
            wbtest_imports: [],
            test_imports: [],
            formatter: MoonPkgFormatter {
                ignore: {},
            },
            link: None,
            warn_list: None,
            proof_enabled: false,
            targets: None,
            pre_build: None,
            supported_targets: {
                Wasm,
                WasmGC,
                Js,
                Native,
                LLVM,
            },
            native_stub: None,
            virtual_pkg: None,
            implement: Some(
                "path/to/virtual",
            ),
            overrides: None,
            max_concurrent_tests: None,
            regex_backend: None,
            local_rules: None,
        }"#]]
    .assert_eq(&actual);

    let actual = run(r#"
      virtual(has_default: true, implement: "path/to/virtual")
    "#);
    expect_test::expect![[r#"
        Error: [E4192] `virtual(implement: ...)` cannot also set `has_default` in moon.pkg.
          `has_default` at moon.pkg:2:15
          `implement` at moon.pkg:2:34"#]]
    .assert_eq(&actual);
}
