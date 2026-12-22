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

use std::path::Path;

use moonbuild_rupes_recta::discover::{DiscoverError, DiscoverResult, DiscoveryWarning};
use moonutil::{
    diagnostic::{DiagnosticReporter, IgnoreDiagnostics, ManifestWarning},
    manifest::read_module_manifest,
    package::SupportedTargetsDeclKind,
    resolution::{DirSyncResult, ModuleDependencyGraph, ModuleSource},
    user_log::UserLog,
};

// Exercise the production reporting adapter even when the preceding read fails.
fn read_package_desc_file_from_path_with_supported_targets_decl(
    path: &Path,
    log: &UserLog,
    allow_legacy: bool,
    is_project_owned: bool,
    reporter: &dyn DiagnosticReporter,
) -> anyhow::Result<(moonutil::package::MoonPkg, SupportedTargetsDeclKind)> {
    let mut warnings = Vec::new();
    let result = moonutil::manifest::read_package_desc_file_from_path_with_supported_targets_decl(
        path,
        allow_legacy,
        None,
        &mut warnings,
    );
    super::report_discovery_warnings(
        warnings
            .into_iter()
            .map(|warning| DiscoveryWarning::PackageManifest {
                is_project_owned,
                path: path.to_owned(),
                module_warn_list: None,
                warning,
            })
            .collect(),
        log,
        reporter,
    )?;
    result
}

fn discover_for_build(
    graph: &ModuleDependencyGraph,
    dirs: &DirSyncResult,
    jobs: Option<usize>,
    log: &UserLog,
    reporter: &dyn DiagnosticReporter,
) -> Result<DiscoverResult, DiscoverError> {
    let mut warnings = Vec::new();
    let result =
        moonbuild_rupes_recta::discover::discover_for_build(graph, dirs, jobs, &mut warnings);
    super::report_discovery_warnings(warnings, log, reporter).unwrap();
    result
}

#[test]
fn package_warnings_are_reported_before_a_later_validation_error() {
    let dir = tempfile::tempdir().unwrap();
    for (filename, source) in [
        (
            "moon.pkg",
            r#"import { "example/lib" *, "example/lib" }
options(link: false)
rule(name: "duplicate", command: "first")
rule(name: "duplicate", command: "second")"#,
        ),
        (
            "moon.pkg.json",
            r#"{"import": [{"path": "example/lib", "import-all": true}, "example/lib"],
                "link": false, "rule": [
                {"name": "duplicate", "command": "first"},
                {"name": "duplicate", "command": "second"}
            ]}"#,
        ),
    ] {
        let path = dir.path().join(filename);
        std::fs::write(&path, source).unwrap();
        for is_project_owned in [true, false] {
            let (log, capture) = UserLog::captured(log::LevelFilter::Warn);
            let error = read_package_desc_file_from_path_with_supported_targets_decl(
                &path,
                &log,
                true,
                is_project_owned,
                &log,
            )
            .unwrap_err();
            assert!(
                error
                    .root_cause()
                    .to_string()
                    .contains("Duplicate rule name `duplicate`"),
                "{error:#}"
            );
            let warnings: Vec<_> = capture
                .take()
                .into_iter()
                .map(|entry| entry.message)
                .collect();
            assert_eq!(
                warnings,
                if is_project_owned {
                    vec![
                        "Importing all symbols from `example/lib` with `*` is deprecated. Use qualified names or explicit `using` declarations.",
                        "Duplicate import of package `example/lib` in `import`.",
                        "`link: false` is deprecated; remove it.",
                    ]
                } else {
                    vec![]
                }
            );
        }
    }
}

#[test]
fn package_kind_resolution_and_migration_warnings() {
    let dir = tempfile::tempdir().unwrap();
    for (fields, kind, expected) in [
        (
            r#""is-main": true"#,
            (true, false),
            vec!["`is-main: true` is deprecated; use `pkgtype(kind: \"executable\")` instead."],
        ),
        (
            r#""is-main": false"#,
            (false, false),
            vec!["`is-main: false` is deprecated; remove it."],
        ),
        (
            r#""link": true"#,
            (false, true),
            vec!["`link: true` is deprecated; use `pkgtype(kind: \"foreign_library\")` instead."],
        ),
        (
            r#""link": false"#,
            (false, false),
            vec!["`link: false` is deprecated; remove it."],
        ),
        (
            r#""is-main": true, "link": true"#,
            (true, true),
            vec![
                "`is-main: true` is deprecated; use `pkgtype(kind: \"executable\")` instead.",
                "`link: true` is deprecated; remove it from executable packages.",
            ],
        ),
        (
            r#""pkgtype": {"kind": "executable"}, "link": true"#,
            (true, false),
            vec![
                "Remove the deprecated `link: true` setting. The package kind is already declared as `executable`.",
            ],
        ),
        (
            r#""pkgtype": {"kind": "executable"}, "link": false"#,
            (true, false),
            vec![
                "Remove the deprecated `link: false` setting. The package kind is already declared as `executable`.",
            ],
        ),
        (
            r#""pkgtype": {"kind": "executable"}, "link": {"native": {"cc-link-flags": "-lm"}}"#,
            (true, false),
            vec![],
        ),
    ] {
        for filename in ["moon.pkg", "moon.pkg.json"] {
            let path = dir.path().join(filename);
            let source = if filename == "moon.pkg" {
                format!("options({fields})")
            } else {
                format!("{{{fields}}}")
            };
            std::fs::write(&path, source).unwrap();
            for is_project_owned in [true, false] {
                let (log, capture) = UserLog::captured(log::LevelFilter::Warn);
                let result = read_package_desc_file_from_path_with_supported_targets_decl(
                    &path,
                    &log,
                    true,
                    is_project_owned,
                    &|diagnostic: ManifestWarning| {
                        log.warn(diagnostic.message);
                        Ok(())
                    },
                );
                // The DSL requires a single package kind. Legacy JSON still needs
                // to load both flags so the formatter can migrate them.
                if filename == "moon.pkg"
                    && matches!(
                        fields,
                        r#""is-main": true, "link": true"#
                            | r#""pkgtype": {"kind": "executable"}, "link": true"#
                    )
                {
                    assert!(
                        result
                            .unwrap_err()
                            .to_string()
                            .contains("Duplicate key 'pkgtype'")
                    );
                    continue;
                }
                let (package, _) = result.unwrap();
                assert_eq!((package.is_main, package.force_link), kind);
                let actual: Vec<_> = capture
                    .take()
                    .into_iter()
                    .map(|entry| entry.message)
                    .collect();
                assert_eq!(
                    actual,
                    if is_project_owned {
                        expected.clone()
                    } else {
                        vec![]
                    }
                );
            }
        }
    }
}

#[test]
fn backend_exports_warn_including_empty_lists() {
    let dir = tempfile::tempdir().unwrap();
    let fields = r#""link": {
        "wasm": {"exports": ["hello:renamed"]},
        "wasm-gc": {"exports": []},
        "js": {"exports": ["hello"]},
        "native": {"exports": []}
    }"#;
    for filename in ["moon.pkg", "moon.pkg.json"] {
        let path = dir.path().join(filename);
        let source = if filename == "moon.pkg" {
            format!("options({fields})")
        } else {
            format!("{{{fields}}}")
        };
        std::fs::write(&path, source).unwrap();
        for is_project_owned in [true, false] {
            let (log, capture) = UserLog::captured(log::LevelFilter::Warn);
            let (package, _) = read_package_desc_file_from_path_with_supported_targets_decl(
                &path,
                &log,
                true,
                is_project_owned,
                &|diagnostic: ManifestWarning| {
                    log.warn(diagnostic.message);
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(
                package.link.unwrap().wasm.unwrap().exports.unwrap(),
                ["hello:renamed"]
            );
            let actual: Vec<_> = capture
                .take()
                .into_iter()
                .map(|entry| entry.message)
                .collect();
            let missing_kind = format!(
                "Package manifest `{}` configures `link` without declaring `pkgtype`. Declare the intended package kind explicitly.",
                path.display()
            );
            let expected = if is_project_owned {
                vec![
                    missing_kind.as_str(),
                    "`link.wasm.exports` is deprecated; use `#export_name` attributes in MoonBit source instead.",
                    "`link.wasm-gc.exports` is deprecated; use `#export_name` attributes in MoonBit source instead.",
                    "`link.js.exports` is deprecated; use `#export_name` attributes in MoonBit source instead.",
                    "`link.native.exports` is deprecated; use `#export_name` attributes in MoonBit source instead.",
                ]
            } else {
                vec![]
            };
            assert_eq!(actual, expected);
        }
    }
}

#[test]
fn removed_package_name_is_unknown_and_does_not_select_an_executable() {
    let dir = tempfile::tempdir().unwrap();
    for filename in ["moon.pkg", "moon.pkg.json"] {
        let path = dir.path().join(filename);
        for value in [r#""main""#, r#""other""#, "123"] {
            let source = if filename == "moon.pkg" {
                format!("options(name: {value})")
            } else {
                format!(r#"{{"name": {value}}}"#)
            };
            std::fs::write(&path, source).unwrap();
            for is_project_owned in [true, false] {
                let (log, capture) = UserLog::captured(log::LevelFilter::Warn);
                let (package, _) = read_package_desc_file_from_path_with_supported_targets_decl(
                    &path,
                    &log,
                    true,
                    is_project_owned,
                    &IgnoreDiagnostics,
                )
                .unwrap();
                assert!(!package.is_main);
                assert!(!package.force_link);
                let warnings = capture.take();
                assert_eq!(warnings.len(), usize::from(is_project_owned));
                if is_project_owned {
                    assert_eq!(
                        warnings[0].message,
                        format!("Unknown configuration key `name` in `{}`.", path.display())
                    );
                }
            }
        }
    }
}

#[test]
fn unknown_package_keys_warn_without_rejecting_the_package() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "moon.pkg",
            r#"options(
  future: {"opaque": true},
  "bin-name": 123,
  "bin-target": "removed-backend",
  pkgtype: {"kind": "library", "future": true},
  "virtual": {"has-default": true, "future": true},
  link: {"future": true, "native": {"cc_link_flags": "-lm"}, "wasm-gc": {
    "import-memory": {"module": "env", "name": "memory", "future": true}
  }},
  formatter: {"future": true},
  "import": [{"path": "test/dependency", "future": true}],
  "pre-build": [{"input": "a", "output": "b", "command": "echo", "future": true}]
)"#,
        ),
        (
            "moon.pkg.json",
            r#"{
  "future": {"opaque": true},
  "bin-name": 123,
  "bin-target": "removed-backend",
  "pkgtype": {"kind": "library", "future": true},
  "virtual": {"has-default": true, "future": true},
  "link": {"future": true, "native": {"cc_link_flags": "-lm"}, "wasm-gc": {
    "import-memory": {"module": "env", "name": "memory", "future": true}
  }},
  "formatter": {"future": true},
  "import": [{"path": "test/dependency", "future": true}],
  "pre-build": [{"input": "a", "output": "b", "command": "echo", "future": true}]
}"#,
        ),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, source).unwrap();
        for is_project_owned in [true, false] {
            let (log, capture) = UserLog::captured(log::LevelFilter::Warn);
            read_package_desc_file_from_path_with_supported_targets_decl(
                &path,
                &log,
                true,
                is_project_owned,
                &IgnoreDiagnostics,
            )
            .unwrap();
            let warnings = capture.take();
            assert_eq!(warnings.len(), if is_project_owned { 11 } else { 0 });
            for key in [
                "future",
                "bin-name",
                "bin-target",
                "pkgtype.future",
                "virtual.future",
                "link.future",
                "link.native.cc_link_flags",
                "link.wasm-gc.import-memory.future",
                "formatter.future",
                "import[0].future",
                "pre-build[0].future",
            ] {
                if is_project_owned {
                    assert!(
                        warnings
                            .iter()
                            .any(|warning| warning.message.contains(&format!("`{key}`"))),
                        "{warnings:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn removed_stub_link_settings_are_unknown_in_both_package_formats() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "moon.pkg",
            r#"pkgtype(kind: "library")
options(link: {"native": {
  "stub-cc-link-flags": "-lunused",
  "stub-lib-deps": ["unused.o"]
}})"#,
        ),
        // Removed fields accept arbitrary values, like other unknown keys.
        (
            "moon.pkg.json",
            r#"{"pkgtype": {"kind": "library"}, "link": {"native": {
  "stub-cc-link-flags": 123,
  "stub-lib-deps": ["unused.o"]
}}}"#,
        ),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, source).unwrap();
        for is_project_owned in [true, false] {
            let (log, capture) = UserLog::captured(log::LevelFilter::Warn);
            read_package_desc_file_from_path_with_supported_targets_decl(
                &path,
                &log,
                true,
                is_project_owned,
                &IgnoreDiagnostics,
            )
            .unwrap();
            let warnings: Vec<_> = capture
                .take()
                .into_iter()
                .map(|entry| entry.message)
                .collect();
            let expected = if is_project_owned {
                vec![
                    format!(
                        "Unknown configuration key `link.native.stub-cc-link-flags` in `{}`.",
                        path.display()
                    ),
                    format!(
                        "Unknown configuration key `link.native.stub-lib-deps` in `{}`.",
                        path.display()
                    ),
                ]
            } else {
                vec![]
            };
            assert_eq!(warnings, expected);
        }
    }
}

#[test]
fn known_option_types_are_checked_even_when_warnings_are_suppressed() {
    let dir = tempfile::tempdir().unwrap();
    let log = UserLog::new(log::LevelFilter::Off);
    for source in [
        "warnings = 123",
        r#"options("warn-list": false)"#,
        "options = false",
        r#"options(link: {"native": {"cc-flags": 123}})"#,
        r#"options("pre-build": [{"input": "a", "output": "b", "rule": "generate", "command": 123}])"#,
        r#"options("pre-build": [{"input": "a", "output": "b", "command": "echo", "rule": null}])"#,
    ] {
        let path = dir.path().join("moon.pkg");
        std::fs::write(&path, source).unwrap();
        assert!(
            read_package_desc_file_from_path_with_supported_targets_decl(
                &path,
                &log,
                false,
                false,
                &IgnoreDiagnostics,
            )
            .is_err(),
            "{source}"
        );
    }
    for source in [
        "warnings = 123",
        "options = false",
        "options(\"warn-list\": false)",
    ] {
        std::fs::write(
            dir.path().join("moon.mod"),
            format!("name = \"test/diagnostics\"\n{source}"),
        )
        .unwrap();
        assert!(read_module_manifest(dir.path(), true).is_err(), "{source}");
    }
}

#[test]
fn package_compiler_options_are_not_unknown_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("moon.pkg");
    std::fs::write(
        &path,
        r#"
pkgtype(kind: "executable")
regex_backend = "table"
options(
  link: {"wasm-gc": {
    "use-js-builtin-string": true,
    "imported-string-constants": "strings"
  }}
)
"#,
    )
    .unwrap();
    let (log, capture) = UserLog::captured(log::LevelFilter::Warn);
    let (package, _) = read_package_desc_file_from_path_with_supported_targets_decl(
        &path,
        &log,
        false,
        true,
        &IgnoreDiagnostics,
    )
    .unwrap();
    assert!(package.is_main);
    assert!(!package.force_link);
    assert_eq!(
        package.link.unwrap().wasm_gc.unwrap().use_js_builtin_string,
        Some(true)
    );
    assert!(capture.take().is_empty());
}

#[test]
fn removed_alert_list_warns_only_for_project_owned_packages() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("moon.pkg", r#"options("alert-list": "-foo")"#),
        ("moon.pkg.json", r#"{"alert-list": false}"#),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, source).unwrap();
        for project_owned in [true, false] {
            let (log, capture) = UserLog::captured(log::LevelFilter::Warn);
            let (reporter, diagnostics) = UserLog::captured(log::LevelFilter::Warn);
            let (package, _) = read_package_desc_file_from_path_with_supported_targets_decl(
                &path,
                &log,
                true,
                project_owned,
                &reporter,
            )
            .unwrap();
            assert!(package.warn_list.is_none());
            assert!(capture.take().is_empty());
            let warnings = diagnostics.take();
            assert_eq!(warnings.len(), usize::from(project_owned));
            if project_owned {
                assert!(
                    warnings[0]
                        .message
                        .contains(r#"`warnings = "-alert_foo"` for `-foo`"#)
                );
            }
        }
    }
}

#[test]
fn json_duplicate_known_fields_remain_errors() {
    let dir = tempfile::tempdir().unwrap();
    let log = UserLog::new(log::LevelFilter::Off);
    let path = dir.path().join("moon.pkg.json");
    for source in [
        r#"{"is-main": true, "is-main": false}"#,
        r#"{"link": {"native": {"cc": "clang", "cc": "gcc"}}}"#,
        r#"{"import": [{"path": "a/b", "path": "c/d"}]}"#,
        r#"{"pre-build": [{"input": "a", "output": "b", "command": "echo", "command": "other"}]}"#,
    ] {
        std::fs::write(&path, source).unwrap();
        assert!(
            read_package_desc_file_from_path_with_supported_targets_decl(
                &path,
                &log,
                true,
                false,
                &IgnoreDiagnostics
            )
            .is_err(),
            "accepted duplicate fields in {source}"
        );
    }
    let source = r#"{"name": "test/first", "name": "test/second"}"#;
    std::fs::write(dir.path().join("moon.mod.json"), source).unwrap();
    let error = read_module_manifest(dir.path(), true).unwrap_err();
    assert!(format!("{error:#}").contains("duplicate field `name`"));
}

#[test]
fn prebuild_entries_reject_command_with_rule() {
    let dir = tempfile::tempdir().unwrap();
    let log = UserLog::new(log::LevelFilter::Off);
    for (filename, source) in [
        (
            "moon.pkg",
            r#"dev_build(input: "a", output: "b", command: "echo", rule: "generate")"#,
        ),
        (
            "moon.pkg",
            r#"options("pre-build": [{"input": "a", "output": "b", "command": "echo", "rule": "generate"}])"#,
        ),
        (
            "moon.pkg.json",
            r#"{"pre-build": [{"input": "a", "output": "b", "command": "echo", "rule": "generate"}]}"#,
        ),
    ] {
        let path = dir.path().join(filename);
        std::fs::write(&path, source).unwrap();
        let error = read_package_desc_file_from_path_with_supported_targets_decl(
            &path,
            &log,
            true,
            false,
            &IgnoreDiagnostics,
        )
        .unwrap_err();
        assert!(
            format!("{error:#}").contains("`command` and `rule` cannot be used together"),
            "{error:#}"
        );
    }
}

#[test]
fn manifest_warnings_follow_module_role_not_directory_name() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root_dir = dir.path().join(".mooncakes/project");
    let dependency_dir = dir.path().join("local-dependency");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../moonbuild-rupes-recta/tests/fixtures/manifest_warning_roles");
    for relative in [".mooncakes/project", "local-dependency"] {
        let target = dir.path().join(relative);
        std::fs::create_dir_all(&target)?;
        for file in ["moon.mod", "moon.pkg"] {
            std::fs::copy(fixture.join(relative).join(file), target.join(file))?;
        }
    }
    let root_dir = std::fs::canonicalize(root_dir)?;
    let root = moonutil::manifest::read_module_desc_file_in_dir(&root_dir)?;
    let dependency = moonutil::manifest::read_dependency_module_manifest(&dependency_dir)?;
    let (mut graph, root_id) = ModuleDependencyGraph::only_one_module(
        ModuleSource::from_local_module(&root, &root_dir)?,
        root,
    );
    let dependency_id = graph.add_module(
        ModuleSource::from_local_module(&dependency, &dependency_dir)?,
        std::sync::Arc::new(dependency),
    );
    let mut dirs = DirSyncResult::default();
    dirs.insert(root_id, root_dir.clone());
    dirs.insert(dependency_id, dependency_dir.clone());

    for level in [log::LevelFilter::Warn, log::LevelFilter::Error] {
        let (log, capture) = UserLog::captured(level);
        let diagnostics = std::sync::Mutex::new(Vec::new());
        discover_for_build(
            &graph,
            &dirs,
            Some(2),
            &log,
            &|diagnostic: moonutil::diagnostic::ManifestWarning| {
                diagnostics.lock().unwrap().push(diagnostic);
                Ok(())
            },
        )?;
        let diagnostics = diagnostics.into_inner().unwrap();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].path, root_dir.join("moon.pkg"));
        assert!(diagnostics[0].message.contains("supported-targets"));
        let warnings = capture.take();
        let messages: Vec<_> = warnings
            .iter()
            .map(|warning| warning.message.as_str())
            .collect();
        if level == log::LevelFilter::Warn {
            assert_eq!(
                messages,
                [
                    format!(
                        "Unknown configuration key `project-future` in `{}`.",
                        root_dir.join("moon.mod").display()
                    )
                    .as_str(),
                    format!(
                        "Unknown configuration key `project-future` in `{}`.",
                        root_dir.join("moon.pkg").display()
                    )
                    .as_str(),
                ]
            );
        } else {
            assert!(messages.is_empty());
        }
    }
    // Suppressing a dependency's author-facing warnings must not suppress
    // its parse errors.
    std::fs::copy(
        fixture.join("local-dependency/moon.pkg.invalid"),
        dependency_dir.join("moon.pkg"),
    )?;
    assert!(matches!(
        discover_for_build(
            &graph,
            &dirs,
            Some(2),
            &UserLog::new(log::LevelFilter::Warn),
            &IgnoreDiagnostics,
        ),
        Err(super::DiscoverError::CantReadPackageFile { .. })
    ));
    Ok(())
}

#[test]
fn discovery_warns_for_packages_named_like_major_version_modules() -> anyhow::Result<()> {
    for (name, version, warning_count) in [
        ("a/b", "0.1.0", 2),
        ("a/b/v2", "2.0.0", 0),
        ("moonbitlang/core", "0.1.0", 0),
    ] {
        let dir = tempfile::tempdir()?;
        std::fs::write(
            dir.path().join("moon.mod"),
            format!("name = \"{name}\"\nversion = \"{version}\"\noptions(\"source\": \"src\")\n"),
        )?;
        for package in ["", "c", "v0", "v1", "v2", "v3", "v02", "vx", "v2/c", "c/v2"] {
            let path = dir.path().join("src").join(package);
            std::fs::create_dir_all(&path)?;
            std::fs::write(path.join("moon.pkg"), "")?;
        }
        let module = moonutil::manifest::read_module_desc_file_in_dir(dir.path())?;
        let source = if name == "moonbitlang/core" {
            ModuleSource::from_stdlib(&module, dir.path())?
        } else {
            ModuleSource::from_local_module(&module, dir.path())?
        };
        let (module_graph, id) = ModuleDependencyGraph::only_one_module(source, module);
        let mut dirs = DirSyncResult::default();
        dirs.insert(id, dir.path().to_owned());

        for level in [log::LevelFilter::Warn, log::LevelFilter::Error] {
            let (user_log, capture) = UserLog::captured(level);
            let discovered =
                discover_for_build(&module_graph, &dirs, Some(2), &user_log, &IgnoreDiagnostics)?;
            assert!(
                discovered
                    .get_package_id_by_name(&format!("{name}/v2"))
                    .is_some()
            );
            let warnings = capture.take();
            let expected_count = if level == log::LevelFilter::Warn {
                warning_count
            } else {
                0
            };
            assert_eq!(warnings.len(), expected_count, "{warnings:?}");
            if expected_count != 0 {
                assert_eq!(
                    warnings[0].message,
                    "Package `a/b/v2` in module `a/b` has the same import path as a major-version module. Consider renaming package `v2` to avoid ambiguity."
                );
                assert_eq!(
                    warnings[1].message,
                    "Package `a/b/v3` in module `a/b` has the same import path as a major-version module. Consider renaming package `v3` to avoid ambiguity."
                );
            }
        }
    }
    Ok(())
}

#[test]
fn discovery_does_not_warn_consumers_about_dependency_package_names() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let app_dir = dir.path().join("app");
    let dep_dir = dir.path().join("dep");
    std::fs::create_dir_all(&app_dir)?;
    std::fs::create_dir_all(dep_dir.join("v2"))?;
    std::fs::write(app_dir.join("moon.mod"), "name = \"test/app\"\n")?;
    std::fs::write(
        dep_dir.join("moon.mod"),
        "name = \"a/b\"\nversion = \"0.1.0\"\n",
    )?;
    std::fs::write(dep_dir.join("v2/moon.pkg"), "")?;
    let app = moonutil::manifest::read_module_desc_file_in_dir(&app_dir)?;
    let dep = moonutil::manifest::read_module_desc_file_in_dir(&dep_dir)?;

    for source in [
        ModuleSource::from_local_module(&dep, &dep_dir)?,
        ModuleSource::from_version(
            "a/b".into(),
            dep.version
                .clone()
                .expect("test dependency declares a version"),
        )?,
    ] {
        let (mut module_graph, app_id) = ModuleDependencyGraph::only_one_module(
            ModuleSource::from_local_module(&app, &app_dir)?,
            app.clone(),
        );
        let dep_id = module_graph.add_module(source, std::sync::Arc::new(dep.clone()));
        let mut dirs = DirSyncResult::default();
        dirs.insert(app_id, app_dir.clone());
        dirs.insert(dep_id, dep_dir.clone());
        let (user_log, capture) = UserLog::captured(log::LevelFilter::Warn);

        let discovered =
            discover_for_build(&module_graph, &dirs, Some(2), &user_log, &IgnoreDiagnostics)?;
        assert!(discovered.get_package_id_by_name("a/b/v2").is_some());
        assert!(capture.take().is_empty());
    }
    Ok(())
}
