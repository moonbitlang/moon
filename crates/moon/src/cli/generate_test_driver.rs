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

use crate::cli::UniversalFlags;
use anyhow::{Context, bail};
use indexmap::IndexMap;
use moonutil::constants::{
    MOON_TEST_DELIMITER_BEGIN, MOON_TEST_DELIMITER_END, MOONBITLANG_CORE, MOONBITLANG_CORE_BUILTIN,
    MOONBITLANG_CORE_PRELUDE,
};
use std::path::PathBuf;

use crate::test_metadata::{FileName, MbtTestInfo, MooncGenTestInfo};

/// Render a test entry point from compiler-generated test metadata.
#[derive(Debug, clap::Parser)]
pub(super) struct GenerateTestDriverSubcommand {
    /// Test metadata produced by `moonc gen-test-info`.
    #[clap(long)]
    input_metadata: PathBuf,

    /// The output test driver `.mbt` file
    #[clap(long)]
    output_driver: PathBuf,

    /// The name of the package for which the test driver is generated for.
    #[clap(long)]
    pkg_name: String,

    /// Whether to generate the test driver in bench mode. Not providing this
    /// option will result in test mode.
    #[clap(long)]
    bench: bool,

    /// Whether coverage is enabled in this build. Enabling it will insert
    /// coverage-custom code at the end of the test..
    #[clap(long)]
    enable_coverage: bool,

    /// Override coverage package name; `@self` is a special value that means the package itself
    #[clap(long)]
    coverage_package_override: Option<String>,

    /// Max concurrent tests for `async test`
    #[clap(long)]
    max_concurrent_tests: Option<u32>,

    /// Package that provides the async test runtime
    #[clap(long)]
    async_runtime_package: String,
}

pub(super) fn generate_test_driver(
    cli: UniversalFlags,
    cmd: GenerateTestDriverSubcommand,
) -> anyhow::Result<i32> {
    if cli.dry_run {
        bail!("dry-run is not supported for generate-test-driver");
    }

    let metadata = MooncGenTestInfo::read(&cmd.input_metadata)?;
    let generated_content = generate_driver(
        &metadata,
        &cmd.pkg_name,
        cmd.enable_coverage,
        cmd.bench,
        cmd.coverage_package_override.as_deref(),
        cmd.max_concurrent_tests,
        &cmd.async_runtime_package,
    );
    if let Some(parent) = cmd.output_driver.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&cmd.output_driver, generated_content).with_context(|| {
        format!(
            "Failed to write test driver at {}",
            cmd.output_driver.display()
        )
    })?;

    Ok(0)
}

const TYPES_TEMPLATE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/template/test_driver_project/types.mbt"
));

const COMMON_TEMPLATE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/template/test_driver_project/common.mbt"
));

const ENTRY_TEMPLATE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/template/test_driver_project/entry.mbt"
));

const TEMPLATE_NO_ARGS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/template/test_driver_project/template_no_args.mbt"
));

const TEMPLATE_WITH_ARGS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/template/test_driver_project/template_with_args.mbt"
));

const TEMPLATE_ASYNC_RUNTIME: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/template/test_driver_project/template_async.mbt"
));

const TEMPLATE_NO_ARGS_ASYNC: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/template/test_driver_project/template_no_args_async.mbt"
));

const TEMPLATE_WITH_ARGS_ASYNC: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/template/test_driver_project/template_with_args_async.mbt"
));

const TEMPLATE_WITH_BENCH_ARGS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/template/test_driver_project/template_with_bench_args.mbt"
));

fn replace_template_initializer(template: &str, name: &str, replacement: &str) -> String {
    let marker = format!("// REPLACE ME: {name}");
    let mut markers = template.match_indices(&marker);
    let marker_start = markers
        .next()
        .unwrap_or_else(|| panic!("missing test driver template marker `{marker}`"))
        .0;
    assert!(
        markers.next().is_none(),
        "test driver template marker `{marker}` appears more than once"
    );

    let initializer_start = template[..marker_start]
        .rfind('=')
        .map(|position| position + 1)
        .unwrap_or_else(|| panic!("test driver template marker `{marker}` has no initializer"));

    let mut result = String::with_capacity(template.len() + replacement.len());
    result.push_str(&template[..initializer_start]);
    result.push(' ');
    result.push_str(replacement);
    result.push_str(&template[marker_start + marker.len()..]);
    result
}

/// Convert part of the driver metadata into MoonBit declaration code for
/// the test driver to use. Files without tests are omitted to avoid
/// generating ambiguous empty map literals.
fn section_to_mbt(section: &IndexMap<FileName, Vec<MbtTestInfo>>) -> String {
    use std::fmt::Write;

    if section.values().all(Vec::is_empty) {
        return "MoonBitTestDriverInternalTestMap(@moonbitlang/core/prelude.Default::default())"
            .into();
    }

    let mut result = String::new();

    // Writing to string cannot fail, so unwrap() is safe here.
    writeln!(result, "{{").unwrap();
    for (file, tests) in section.iter().filter(|(_, tests)| !tests.is_empty()) {
        // Rust's quoted debug strings also use valid MoonBit escapes.
        // Metadata names are raw strings and may contain quotes or newlines.
        writeln!(result, "  {file:?}: {{").unwrap();
        for test in tests {
            // tests with #skip attribute are also included in the driver, they will
            // eventually be skipped by using cli arguments to the driver executable
            writeln!(
                result,
                "    {}: ({}, \"{}\"),",
                test.index,
                test.func,
                test.name.as_deref().unwrap_or_default()
            )
            .unwrap();
        }
        writeln!(result, "  }},").unwrap();
    }
    writeln!(result, "}}").unwrap();

    result
}

fn generate_driver(
    data: &MooncGenTestInfo,
    pkgname: &str,
    enable_coverage: bool,
    enable_bench: bool,
    coverage_package_override: Option<&str>,
    max_concurrent_tests: Option<u32>,
    async_runtime_package: &str,
) -> String {
    // Driver selection : determine which templates to include
    let has_no_args = data.no_args_tests.values().any(|v| !v.is_empty());
    let has_with_args = data.with_args_tests.values().any(|v| !v.is_empty());
    let has_no_args_async = data.async_tests.values().any(|v| !v.is_empty());
    let has_with_args_async = data.async_tests_with_args.values().any(|v| !v.is_empty());
    let has_bench_args = data.with_bench_args_tests.values().any(|v| !v.is_empty());

    let has_any_async = has_no_args_async || has_with_args_async;

    // Adapt template code before interpolating filenames and test names.
    let adapt = |template| adapt_core_references_for_package(template, pkgname);
    let mut template = String::new();
    template.push_str(&adapt(TYPES_TEMPLATE));
    template.push_str(&adapt(COMMON_TEMPLATE));

    if enable_bench {
        if has_bench_args {
            template.push_str(&replace_template_initializer(
                &adapt(TEMPLATE_WITH_BENCH_ARGS),
                "moonbit_test_driver_internal_with_bench_args_tests",
                &section_to_mbt(&data.with_bench_args_tests),
            ));
        }
    } else {
        if has_no_args {
            template.push_str(&replace_template_initializer(
                &adapt(TEMPLATE_NO_ARGS),
                "moonbit_test_driver_internal_no_args_tests",
                &section_to_mbt(&data.no_args_tests),
            ));
        }
        if has_with_args {
            template.push_str(&replace_template_initializer(
                &adapt(TEMPLATE_WITH_ARGS),
                "moonbit_test_driver_internal_with_args_tests",
                &section_to_mbt(&data.with_args_tests),
            ));
        }
        if has_any_async {
            let async_runtime_template = adapt_async_runtime_references(
                adapt(TEMPLATE_ASYNC_RUNTIME),
                async_runtime_package,
            );
            template.push_str(&replace_template_initializer(
                &async_runtime_template,
                "moonbit_test_driver_internal_max_concurrent_tests",
                &max_concurrent_tests.unwrap_or(10).to_string(),
            ));
        }
        if has_no_args_async {
            template.push_str(&replace_template_initializer(
                &adapt(TEMPLATE_NO_ARGS_ASYNC),
                "moonbit_test_driver_internal_async_tests",
                &section_to_mbt(&data.async_tests),
            ));
        }
        if has_with_args_async {
            template.push_str(&replace_template_initializer(
                &adapt(TEMPLATE_WITH_ARGS_ASYNC),
                "moonbit_test_driver_internal_async_tests_with_args",
                &section_to_mbt(&data.async_tests_with_args),
            ));
        }
    }

    template.push_str(&adapt(ENTRY_TEMPLATE));

    let template = template.replace("\r\n", "\n");

    let coverage_end_template = if enable_coverage {
        let coverage_package_name =
            if let Some(coverage_package_override) = coverage_package_override {
                if coverage_package_override == "@self" {
                    "".into()
                } else {
                    format!("@{coverage_package_override}.")
                }
            } else {
                "@moonbitlang/core/coverage.".into()
            };
        format!("{coverage_package_name}end();")
    } else {
        "".into()
    };

    template
        .replace("{PACKAGE}", pkgname)
        .replace("{BEGIN_MOONTEST}", MOON_TEST_DELIMITER_BEGIN)
        .replace("{END_MOONTEST}", MOON_TEST_DELIMITER_END)
        .replace("// {COVERAGE_END}", &coverage_end_template)
}

fn adapt_async_runtime_references(template: String, async_runtime_package: &str) -> String {
    template.replace("@moonbitlang/async.", &format!("@{async_runtime_package}."))
}

fn adapt_core_references_for_package(template: &str, pkgname: &str) -> String {
    if pkgname == MOONBITLANG_CORE_BUILTIN {
        template
            .replace(&format!("@{MOONBITLANG_CORE_PRELUDE}."), "")
            .replace(&format!("@{MOONBITLANG_CORE_BUILTIN}."), "")
    } else if pkgname.starts_with(MOONBITLANG_CORE) {
        template.replace(
            &format!("@{MOONBITLANG_CORE_PRELUDE}."),
            &format!("@{MOONBITLANG_CORE_BUILTIN}."),
        )
    } else {
        template.to_owned()
    }
}

#[test]
fn test_base16() {
    /// This function is currently unused.
    /// It is retained for documentation purposes, particularly for test name encoding.
    fn base16_encode_lower(bytes: &[u8]) -> String {
        fn to_char(x: u8) -> char {
            if x < 10 {
                (b'0' + x) as char
            } else {
                (b'a' + x - 10) as char
            }
        }

        let mut result = String::with_capacity(bytes.len() * 2);
        for &b in bytes {
            let high = to_char(b >> 4);
            let low = to_char(b & 0xf);
            result.push(high);
            result.push(low);
        }
        result
    }

    use expect_test::expect;

    fn check(a: &str, b: expect_test::Expect) {
        let bytes = a.as_bytes();
        let b16 = base16_encode_lower(bytes);
        b.assert_eq(&b16)
    }

    check(
        "abcdefghijklmnopqrstuvwxyz0123456789",
        expect!["6162636465666768696a6b6c6d6e6f707172737475767778797a30313233343536373839"],
    );
    check(
        "一个中文字符串的编码",
        expect!["e4b880e4b8aae4b8ade69687e5ad97e7aca6e4b8b2e79a84e7bc96e7a081"],
    );
    check(
        "(){}[].+-*/='\"\\|~_:",
        expect!["28297b7d5b5d2e2b2d2a2f3d27225c7c7e5f3a"],
    );
    check("filename.mbt", expect!["66696c656e616d652e6d6274"]);
}

#[test]
fn empty_test_sections_are_not_rendered() {
    use indexmap::IndexMap;

    let empty = IndexMap::new();
    let data = MooncGenTestInfo {
        no_args_tests: empty.clone(),
        with_args_tests: empty.clone(),
        with_bench_args_tests: empty.clone(),
        async_tests: empty.clone(),
        async_tests_with_args: empty,
    };

    let generated = generate_driver(
        &data,
        "username/test",
        false,
        false,
        None,
        None,
        "moonbitlang/core/async",
    );
    assert!(!generated.contains("REPLACE ME:"));
}

#[test]
fn test_driver_template_replacement_depends_only_on_marker() {
    let template = "let value : Int = any_valid_placeholder() // REPLACE ME: generated_value\n";

    assert_eq!(
        replace_template_initializer(template, "generated_value", "42"),
        "let value : Int = 42\n"
    );
}

#[test]
fn formatted_test_driver_templates_have_replaceable_initializers() {
    for (template, name) in [
        (
            TEMPLATE_NO_ARGS,
            "moonbit_test_driver_internal_no_args_tests",
        ),
        (
            TEMPLATE_WITH_ARGS,
            "moonbit_test_driver_internal_with_args_tests",
        ),
        (
            TEMPLATE_NO_ARGS_ASYNC,
            "moonbit_test_driver_internal_async_tests",
        ),
        (
            TEMPLATE_WITH_ARGS_ASYNC,
            "moonbit_test_driver_internal_async_tests_with_args",
        ),
        (
            TEMPLATE_WITH_BENCH_ARGS,
            "moonbit_test_driver_internal_with_bench_args_tests",
        ),
    ] {
        let replaced = replace_template_initializer(template, name, "Default::default()");
        assert!(replaced.contains("] = Default::default()\n"));
        assert!(!replaced.contains("REPLACE ME:"));
    }
}

#[test]
fn test_driver_default_reference_is_adapted_for_core_packages() {
    const INITIALIZER: &str =
        "MoonBitTestDriverInternalTestMap(@moonbitlang/core/prelude.Default::default())";

    assert_eq!(
        adapt_core_references_for_package(INITIALIZER, "username/test"),
        INITIALIZER
    );
    assert_eq!(
        adapt_core_references_for_package(INITIALIZER, MOONBITLANG_CORE_PRELUDE),
        "MoonBitTestDriverInternalTestMap(@moonbitlang/core/builtin.Default::default())"
    );
    assert_eq!(
        adapt_core_references_for_package(INITIALIZER, MOONBITLANG_CORE_BUILTIN),
        "MoonBitTestDriverInternalTestMap(Default::default())"
    );
}

#[test]
fn async_runtime_references_use_selected_package() {
    let template = "@moonbitlang/async.run_async_main(() => ())".to_string();

    assert_eq!(
        adapt_async_runtime_references(template, "moonbitlang/core/async"),
        "@moonbitlang/core/async.run_async_main(() => ())"
    );
}

#[cfg(test)]
mod tests {
    use expect_test::expect;

    use super::*;

    #[test]
    fn section_to_mbt_omits_files_without_tests() {
        let section = IndexMap::from([
            ("empty.mbt".into(), vec![]),
            (
                "tests.mbt".into(),
                vec![MbtTestInfo {
                    index: 2,
                    func: "__test_tests_2".into(),
                    name: Some("works".into()),
                    line_number: Some(3),
                    attrs: vec![],
                }],
            ),
        ]);

        expect![[r#"
            {
              "tests.mbt": {
                2: (__test_tests_2, "works"),
              },
            }
        "#]]
        .assert_eq(&section_to_mbt(&section));
    }

    #[test]
    fn section_to_mbt_escapes_file_names() {
        let section = IndexMap::from([(
            "quote\"'\\line\nbreak\ttab:测试.mbt".into(),
            vec![MbtTestInfo {
                index: 0,
                func: "__test_0".into(),
                name: None,
                line_number: None,
                attrs: vec![],
            }],
        )]);
        expect![[r#"
            {
              "quote\"'\\line\nbreak\ttab:测试.mbt": {
                0: (__test_0, ""),
              },
            }
        "#]]
        .assert_eq(&section_to_mbt(&section));
    }

    #[test]
    fn section_to_mbt_uses_default_when_all_files_are_omitted() {
        expect!["MoonBitTestDriverInternalTestMap(@moonbitlang/core/prelude.Default::default())"]
            .assert_eq(&section_to_mbt(&IndexMap::from([(
                "empty.mbt".into(),
                vec![],
            )])));
    }
}
