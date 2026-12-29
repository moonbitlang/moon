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

#![allow(clippy::disallowed_methods)] // These tests exercise manifest discovery.

use moonbuild_rupes_recta::{
    BuildConfiguration, CompileConfig, DiscoveredProject, DiscoveryConfig, ResolvedProject,
    RunMode,
    build_lower::lower_build_plan,
    build_plan::{ArtifactKey, InputDirective, build_plan},
    discover_synced_project,
    metadata::{CheckCommandMap, gen_metadata_json},
    model::{BackendConfig, BuildTarget, TargetKind},
    pkg_solve::{PackageResolutionError, PackageWarning},
    target_layout::{ArtifactPathResolver, TargetLayout, TargetLayoutMode},
};
use moonutil::{
    cond_expr::OptLevel,
    manifest::read_module_desc_file_in_dir,
    resolution::{DirSyncResult, ModuleDependencyGraph, ModuleSource},
    target::TargetBackend::{self, Js, LLVM, Native},
};

fn resolve(packages: &[(&str, &str)]) -> (tempfile::TempDir, ResolvedProject) {
    let (dir, discovered) = discover(packages);
    let resolved = discovered
        .resolve_packages(TargetBackend::all())
        .into_result()
        .unwrap();
    (dir, resolved)
}

fn discover(packages: &[(&str, &str)]) -> (tempfile::TempDir, DiscoveredProject) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("moon.mod"),
        "name = \"example/conditional\"\n",
    )
    .unwrap();
    for (path, manifest) in packages {
        let root = dir.path().join(path);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("moon.pkg"), manifest).unwrap();
    }
    let module = read_module_desc_file_in_dir(dir.path()).unwrap();
    let source = ModuleSource::from_local_module(&module, dir.path()).unwrap();
    let (module_graph, mid) = ModuleDependencyGraph::only_one_module(source, module);
    let mut module_dirs = DirSyncResult::new();
    module_dirs.insert(mid, dir.path().to_owned());
    let config = DiscoveryConfig::default();
    let discovered =
        discover_synced_project(&config, (module_graph, module_dirs), &mut Vec::new()).unwrap();
    (dir, discovered)
}

#[test]
fn empty_module_can_plan_documentation_and_bundle() {
    use moonbuild_rupes_recta::intent::UserIntent;

    let (dir, resolved) = resolve(&[]);
    let module = resolved.local_modules()[0];
    let configuration = BuildConfiguration::new(Js, OptLevel::Debug);
    let config = CompileConfig::new(
        configuration,
        BackendConfig::Js,
        RunMode::Check,
        ArtifactPathResolver::new(
            TargetLayout::from_resolved_project(
                dir.path().join("_build"),
                &resolved,
                configuration,
                RunMode::Check,
            ),
            None,
        ),
    );
    let plan = build_plan(
        &resolved,
        &config,
        [ArtifactKey::DocsDir { module }].into_iter(),
        &InputDirective::default(),
        None,
        &mut Vec::new(),
    )
    .unwrap();
    let execution = lower_build_plan(&resolved, &plan, &config, &[]).unwrap();
    assert_eq!(
        execution.action_ids().count(),
        1,
        "only documentation, no package checks"
    );

    let mut artifacts = Vec::new();
    UserIntent::Bundle {
        module,
        wasm_objects: false,
    }
    .append_artifacts(
        &resolved,
        &mut artifacts,
        &mut Vec::new(),
        &InputDirective::default(),
        config.backend(),
    )
    .unwrap();
    assert!(
        artifacts.is_empty(),
        "an existing empty module has nothing to bundle"
    );
}

#[test]
fn forbidden_import_source_survives_alias_replacement_and_project_drop() {
    let source = r#"#cfg(target = "js")
import { "example/conditional/other/internal/app" } for "test"
#cfg(target = "native")
import { "example/conditional/other/internal/app" @app } for "test"
"#;
    let import = r#""example/conditional/other/internal/app""#;
    for (backend, start) in [
        (Js, source.find(import).unwrap()),
        (Native, source.rfind(import).unwrap()),
    ] {
        let (dir, discovered) = discover(&[("app", source), ("other/internal/app", "")]);
        let path = dunce::canonicalize(dir.path().join("app/moon.pkg")).unwrap();
        dir.close().unwrap();
        let resolution = discovered.resolve_packages(&[backend]);
        let [
            PackageWarning::ImplicitBlackboxAlias {
                declaration: Some(declaration),
                ..
            },
        ] = resolution.warnings()
        else {
            panic!("unexpected warnings: {:?}", resolution.warnings());
        };
        let original = declaration.location.clone();
        // into_result drops the discovered project on failure. The error still
        // owns its location, including after the blackbox alias was replaced.
        let PackageResolutionError::Multiple(errors) = resolution.into_result().unwrap_err() else {
            panic!("expected a graph verification error");
        };
        let [
            PackageResolutionError::InternalImportForbidden {
                location: Some(location),
                ..
            },
        ] = errors.0.as_slice()
        else {
            panic!("expected one error for the written import: {errors:?}");
        };
        assert_eq!(location.as_ref(), &original);
        assert_eq!(dunce::simplified(&location.file), dunce::simplified(&path));
        let span = location.span.as_ref().unwrap();
        assert_eq!(span.bytes, start..start + import.len());
    }
}

#[test]
fn rr_entry_points_reject_an_unresolved_backend_and_can_retry() {
    use moonbuild_rupes_recta::{
        all_pkgs::gen_all_pkgs_json, build_plan::BuildPlan, intent::UserIntent,
    };

    let (dir, discovered) = discover(&[("app", "")]);
    let resolved = discovered.resolve_packages(&[Js]).into_result().unwrap();
    let package = target(&resolved, "app", TargetKind::Source).package;
    for backend in [BackendConfig::WasmGc { use_wat: false }, BackendConfig::Js] {
        let configuration = BuildConfiguration::new(backend.target_backend(), OptLevel::Debug);
        let config = CompileConfig::new(
            configuration,
            backend,
            RunMode::Check,
            ArtifactPathResolver::new(
                TargetLayout::from_resolved_project(
                    dir.path().join("_build"),
                    &resolved,
                    configuration,
                    RunMode::Check,
                ),
                None,
            ),
        );
        let plan = build_plan(
            &resolved,
            &config,
            std::iter::empty(),
            &InputDirective::default(),
            None,
            &mut Vec::new(),
        );
        let lowering = lower_build_plan(&resolved, &BuildPlan::default(), &config, &[]);
        let mut artifacts = Vec::new();
        let intent = UserIntent::Check(package).append_artifacts(
            &resolved,
            &mut artifacts,
            &mut Vec::new(),
            &InputDirective::default(),
            config.backend(),
        );
        let metadata = gen_metadata_json(
            &resolved,
            dir.path(),
            config.artifact_paths(),
            configuration,
            &CheckCommandMap::new(),
        );
        let all_pkgs = gen_all_pkgs_json(&resolved, config.artifact_paths(), configuration.backend);
        let expected = (configuration.backend != Js)
            .then_some("Package relationships for backend 'wasm-gc' have not been resolved");
        for (stage, error) in [
            ("planning", plan.err().map(|error| error.to_string())),
            ("lowering", lowering.err().map(|error| error.to_string())),
            ("intent", intent.err().map(|error| error.to_string())),
            ("metadata", metadata.err().map(|error| error.to_string())),
            ("all_pkgs", all_pkgs.err().map(|error| error.to_string())),
        ] {
            assert_eq!(
                error.as_deref(),
                expected,
                "{stage}: a rejected request must allow a valid retry"
            );
        }
        if expected.is_some() {
            assert!(
                artifacts.is_empty(),
                "reject the backend before appending partial artifacts"
            );
        }
    }
}

#[test]
fn resolved_project_already_contains_each_backends_graph() {
    let (_dir, resolved) = resolve(&[
        (
            "app",
            r#"#cfg(target = "native") import { "example/conditional/native" }"#,
        ),
        ("native", ""),
    ]);
    let app = target(&resolved, "app", TargetKind::Source);
    let native = target(&resolved, "native", TargetKind::Source);
    for &backend in TargetBackend::all() {
        assert_eq!(
            resolved.package_relations[&backend]
                .dep_graph
                .contains_edge(app, native),
            matches!(backend, Native | LLVM),
        );
    }
}

#[test]
fn test_drivers_select_async_runtime_from_active_imports() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/conditional_async_runtime");
    let module = read_module_desc_file_in_dir(&root).unwrap();
    let source = ModuleSource::from_local_module(&module, &root).unwrap();
    let (module_graph, mid) = ModuleDependencyGraph::only_one_module(source, module);
    let mut module_dirs = DirSyncResult::new();
    module_dirs.insert(mid, root);
    let preparation = DiscoveryConfig::default();
    let resolved =
        discover_synced_project(&preparation, (module_graph, module_dirs), &mut Vec::new())
            .unwrap()
            .resolve_packages(&[Js, TargetBackend::WasmGC])
            .into_result()
            .unwrap();
    let target_dir = tempfile::tempdir().unwrap();
    for backend in [BackendConfig::Js, BackendConfig::WasmGc { use_wat: false }] {
        let config = {
            let configuration = BuildConfiguration::new(backend.target_backend(), OptLevel::Debug);
            CompileConfig::new(
                configuration,
                backend,
                RunMode::Test,
                ArtifactPathResolver::new(
                    TargetLayout::new(
                        target_dir.path().to_owned(),
                        TargetLayoutMode::Mono {
                            main_module: resolved.module_graph.module_source(mid).clone(),
                        },
                        configuration,
                        RunMode::Test,
                    ),
                    None,
                ),
            )
        };
        // Ordinary imports are inherited by all test kinds. Test-only imports
        // must affect only their own driver, and inactive imports affect none.
        for (name, uses_legacy) in [
            ("moonbitlang/async", [true, true, true]),
            ("moonbitlang/async/regular", [true, true, true]),
            ("moonbitlang/async/whitebox", [false, true, false]),
            ("moonbitlang/async/blackbox", [false, false, true]),
            ("moonbitlang/async/transitive", [false, false, false]),
        ] {
            let package = resolved.pkg_dirs.get_package_id_by_name(name).unwrap();
            for (kind, uses_legacy) in [
                TargetKind::InlineTest,
                TargetKind::WhiteboxTest,
                TargetKind::BlackboxTest,
            ]
            .into_iter()
            .zip(uses_legacy)
            {
                let plan = build_plan(
                    &resolved,
                    &config,
                    [ArtifactKey::GeneratedTestDriver {
                        package,
                        target_kind: kind,
                    }]
                    .into_iter(),
                    &InputDirective::default(),
                    None,
                    &mut Vec::new(),
                )
                .unwrap();
                let execution_plan = lower_build_plan(&resolved, &plan, &config, &[]).unwrap();
                let runtimes = execution_plan
                    .action_ids()
                    .flat_map(|id| execution_plan.action(id).command().args().windows(2))
                    .filter(|args| args[0] == "--async-runtime-package")
                    .map(|args| args[1].as_str())
                    .collect::<Vec<_>>();
                let expected = if name == "moonbitlang/async"
                    || (config.configuration().backend == Js && uses_legacy)
                {
                    "moonbitlang/async"
                } else {
                    "moonbitlang/core/async"
                };
                assert_eq!(
                    runtimes,
                    [expected],
                    "{name} {kind:?} {:?}",
                    config.configuration().backend
                );
            }
        }
    }
}

#[test]
fn conditional_imports_reach_compiler_commands_and_metadata() {
    let (dir, resolved) = resolve(&[
        (
            "app",
            r#"
supported_targets = "all"
#cfg(target = "native")
import { "example/conditional/native" @platform }
#cfg(not(target = "native"))
import { "example/conditional/portable" @platform }
#cfg(target = "native")
import { "example/conditional/helper" } for "wbtest"
#cfg(target = "native")
import { "example/conditional/helper" } for "test"
"#,
        ),
        ("native", r#"supported_targets = "native""#),
        ("portable", r#"supported_targets = "all-native""#),
        ("helper", r#"supported_targets = "native""#),
    ]);
    let app = target(&resolved, "app", TargetKind::Source).package;
    for (backend, implementation) in [
        (
            BackendConfig::Native {
                direct_object_candidate: None,
                collect_ref_cycle: false,
                compressed_c: true,
                allocator: moonutil::compiler_flags::NativeAllocator::System,
                compiler_paths: moonutil::compiler_flags::CompilerPaths::from_moon_dirs(),
            },
            "native",
        ),
        (BackendConfig::Js, "portable"),
    ] {
        let target_dir = dir.path().join("_build");
        let config = {
            let configuration = BuildConfiguration::new(backend.target_backend(), OptLevel::Debug);
            CompileConfig::new(
                configuration,
                backend,
                RunMode::Check,
                ArtifactPathResolver::new(
                    TargetLayout::new(
                        target_dir.clone(),
                        TargetLayoutMode::Mono {
                            main_module: resolved
                                .module_graph
                                .module_source(resolved.local_modules()[0])
                                .clone(),
                        },
                        configuration,
                        RunMode::Check,
                    ),
                    None,
                ),
            )
        };
        let backend = config.configuration().backend;
        let expected_mi = format!(
            "{}:platform",
            config
                .artifact_paths()
                .mi_of_build_target(
                    &resolved.pkg_dirs,
                    &target(&resolved, implementation, TargetKind::Source),
                )
                .display()
        );
        for kind in [
            TargetKind::Source,
            TargetKind::WhiteboxTest,
            TargetKind::BlackboxTest,
        ] {
            let plan = build_plan(
                &resolved,
                &config,
                [ArtifactKey::CheckMi {
                    package: app,
                    target_kind: kind,
                }]
                .into_iter(),
                &InputDirective::default(),
                None,
                &mut Vec::new(),
            )
            .unwrap();
            let execution_plan = lower_build_plan(&resolved, &plan, &config, &[]).unwrap();
            let commands = execution_plan
                .action_ids()
                .map(|id| execution_plan.action(id).command().args())
                .collect::<Vec<_>>();
            let package_name = if kind == TargetKind::BlackboxTest {
                "example/conditional/app_blackbox_test"
            } else {
                "example/conditional/app"
            };
            let command = commands
                .iter()
                .find(|args| args.windows(2).any(|pair| pair == ["-pkg", package_name]))
                .unwrap();
            let imports = command
                .windows(2)
                .filter(|pair| pair[0] == "-i")
                .map(|pair| pair[1].as_str())
                .collect::<Vec<_>>();
            assert!(imports.contains(&expected_mi.as_str()), "{command:?}");
            assert_eq!(
                imports
                    .iter()
                    .filter(|arg| arg.ends_with(":platform"))
                    .count(),
                1
            );
            assert_eq!(
                imports.iter().any(|arg| arg.ends_with(":helper")),
                backend == Native && kind != TargetKind::Source
            );
        }
        let metadata = gen_metadata_json(
            &resolved,
            dir.path(),
            config.artifact_paths(),
            config.configuration(),
            &CheckCommandMap::new(),
        )
        .unwrap();
        let metadata = serde_json::to_value(metadata).unwrap();
        let app_metadata = metadata["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|pkg| pkg["rel"] == "app")
            .unwrap();
        assert_eq!(app_metadata["deps"].as_array().unwrap().len(), 1);
        assert_eq!(app_metadata["deps"][0]["alias"], "platform");
        assert_eq!(
            app_metadata["deps"][0]["path"],
            format!("example/conditional/{implementation}")
        );
        assert_eq!(
            app_metadata["wbtest-deps"].as_array().unwrap().len(),
            usize::from(backend == Native)
        );
        assert_eq!(
            app_metadata["test-deps"].as_array().unwrap().len(),
            usize::from(backend == Native)
        );
    }
}

fn target(resolved: &ResolvedProject, name: &str, kind: TargetKind) -> BuildTarget {
    resolved
        .pkg_dirs
        .get_package_id_by_name(&format!("example/conditional/{name}"))
        .unwrap()
        .build_target(kind)
}

fn imports(
    resolved: &ResolvedProject,
    name: &str,
    kind: TargetKind,
    backend: TargetBackend,
) -> Vec<(String, String)> {
    let mut imports = resolved.package_relations[&backend]
        .dep_graph
        .edges(target(resolved, name, kind))
        .map(|(_, to, edge)| {
            (
                resolved.pkg_dirs.fqn(to.package).package().to_string(),
                edge.display_alias().to_string(),
            )
        })
        .collect::<Vec<_>>();
    imports.sort();
    imports
}

#[test]
fn conditional_imports_select_aliases_and_propagate_backend_support() {
    let (_dir, resolved) = resolve(&[
        (
            "app",
            r#"
import { "example/conditional/common" }
#cfg(target = "native")
import { "example/conditional/native" @platform }
#cfg(target = "js")
import { "example/conditional/js" @platform }
#cfg(target = "native")
import { "example/conditional/common" @native_common }
"#,
        ),
        ("consumer", r#"import { "example/conditional/app" }"#),
        ("common", ""),
        ("native", r#"supported_targets = "native""#),
        ("js", r#"supported_targets = "js""#),
    ]);
    assert_eq!(
        imports(&resolved, "app", TargetKind::Source, Native),
        [
            ("common".into(), "native_common".into()),
            ("native".into(), "platform".into()),
        ]
    );
    assert_eq!(
        imports(&resolved, "app", TargetKind::Source, Js),
        [
            ("common".into(), "common".into()),
            ("js".into(), "platform".into()),
        ]
    );
    for &backend in TargetBackend::all() {
        let unsupported = resolved.package_relations[&backend]
            .unsupported_targets
            .contains(&target(&resolved, "consumer", TargetKind::Source));
        // The native import includes LLVM, but its dependency only supports Native C.
        assert_eq!(unsupported, backend == LLVM);
    }
}

#[test]
fn conditional_test_imports_preserve_inheritance_and_isolated_targets() {
    let (_dir, mut resolved) = resolve(&[
        (
            "app",
            r#"
#cfg(target = "native")
import { "example/conditional/native" @platform }
#cfg(target = "native")
import { "example/conditional/native" @whitebox } for "wbtest"
#cfg(target = "js")
import { "example/conditional/js" @blackbox } for "test"
"#,
        ),
        ("native", r#"supported_targets = "native""#),
        ("js", r#"supported_targets = "js""#),
    ]);
    assert_eq!(
        imports(&resolved, "app", TargetKind::InlineTest, Native),
        [("native".into(), "platform".into())]
    );
    assert_eq!(
        imports(&resolved, "app", TargetKind::WhiteboxTest, Native),
        [("native".into(), "whitebox".into())]
    );
    assert_eq!(
        imports(&resolved, "app", TargetKind::BlackboxTest, Js),
        [
            ("app".into(), "app".into()),
            ("js".into(), "blackbox".into())
        ]
    );
    assert!(imports(&resolved, "app", TargetKind::WhiteboxTest, Js).is_empty());
    let whitebox = target(&resolved, "app", TargetKind::WhiteboxTest);
    let package = resolved
        .discovered
        .pkg_dirs
        .get_package_mut(whitebox.package);
    let source = package.root_path.join("app_wbtest.mbt");
    std::fs::write(&source, "").unwrap();
    package.source_files.push(source);

    assert!(
        resolved.package_relations[&Js]
            .dep_graph
            .edges(whitebox)
            .next()
            .is_none()
    );
    let mut artifacts = Vec::new();
    moonbuild_rupes_recta::intent::UserIntent::Check(whitebox.package)
        .append_artifacts(
            &resolved,
            &mut artifacts,
            &mut Vec::new(),
            &InputDirective::default(),
            &moonbuild_rupes_recta::model::BackendConfig::Js,
        )
        .unwrap();
    assert!(artifacts.contains(&ArtifactKey::CheckMi {
        package: whitebox.package,
        target_kind: TargetKind::WhiteboxTest,
    }));
}

#[test]
fn intent_expansion_returns_backend_specific_skipped_tests() {
    let (dir, mut resolved) = resolve(&[
        (
            "app",
            r#"
import { "example/conditional/js" } for "wbtest"
import { "example/conditional/js" } for "test"
"#,
        ),
        ("js", r#"supported_targets = "js""#),
    ]);
    let package = target(&resolved, "app", TargetKind::Source).package;
    resolved
        .discovered
        .pkg_dirs
        .get_package_mut(package)
        .source_files
        .push(dir.path().join("app/app_wbtest.mbt"));
    for backend in [BackendConfig::Js, BackendConfig::WasmGc { use_wat: false }] {
        let mut artifacts = Vec::new();
        let mut skipped_tests = Vec::new();
        moonbuild_rupes_recta::intent::UserIntent::Check(package)
            .append_artifacts(
                &resolved,
                &mut artifacts,
                &mut skipped_tests,
                &InputDirective::default(),
                &backend,
            )
            .unwrap();
        let expected = if backend.target_backend() == Js {
            Vec::new()
        } else {
            vec![
                package.build_target(TargetKind::WhiteboxTest),
                package.build_target(TargetKind::BlackboxTest),
            ]
        };
        assert_eq!(skipped_tests, expected);
        for kind in [TargetKind::WhiteboxTest, TargetKind::BlackboxTest] {
            assert_eq!(
                artifacts.contains(&ArtifactKey::CheckMi {
                    package,
                    target_kind: kind
                }),
                backend.target_backend() == Js
            );
        }
        assert!(artifacts.contains(&ArtifactKey::CheckMi {
            package,
            target_kind: TargetKind::Source
        }));
    }
}

#[test]
fn package_warnings_survive_graph_validation_failure() {
    let source = r#"import { "example/conditional/b" @x, "example/conditional/c" @x }
import { "example/conditional/other/app" @app } for "test"
"#;
    let (dir, discovered) = discover(&[
        ("app", source),
        ("other/app", ""),
        ("b", "pkgtype(kind: \"executable\")\nexperimental = true\n"),
        ("c", ""),
    ]);
    // Resolution uses the declarations from discovery, even if the file disappears.
    let path = dir.path().join("app/moon.pkg");
    std::fs::remove_file(&path).unwrap();
    let app = discovered
        .pkg_dirs
        .get_package_id_by_name("example/conditional/app")
        .unwrap();
    let resolution = discovered.resolve_packages(&[Js]);
    let [
        PackageWarning::ImplicitBlackboxAlias {
            importer,
            dependency,
            declaration: Some(declaration),
        },
        PackageWarning::ExecutableDependency {
            importer: executable_importer,
            dependency: executable_dependency,
            import_kind: TargetKind::Source,
        },
        PackageWarning::ExperimentalDependency {
            importer: experimental_importer,
            dependency: experimental_dependency,
        },
    ] = resolution.warnings()
    else {
        panic!("unexpected warnings: {:?}", resolution.warnings());
    };
    assert_eq!(*importer, app);
    assert_eq!(
        &source[declaration.alias.as_ref().unwrap().bytes.clone()],
        "@app"
    );
    let packages = &resolution.discovered().pkg_dirs;
    assert!(
        packages
            .get_package(*importer)
            .config_path()
            .ends_with("app/moon.pkg")
    );
    assert_eq!(
        packages.fqn(*dependency).to_string(),
        "example/conditional/other/app"
    );
    assert_eq!(executable_importer, importer);
    assert_eq!(experimental_importer, importer);
    assert_eq!(
        packages.fqn(*executable_dependency).to_string(),
        "example/conditional/b"
    );
    assert_eq!(experimental_dependency, executable_dependency);
    let error = resolution.into_result().unwrap_err();
    assert!(error.to_string().contains("same alias 'x'"));
}

#[test]
fn warnings_from_an_earlier_backend_survive_a_later_failure() {
    let source = r#"#cfg(target = "native")
import { "example/conditional/other/app" @app } for "test"
#cfg(target = "js")
import { "example/conditional/missing" }
"#;
    let (dir, discovered) = discover(&[("app", source), ("other/app", "")]);
    // The returned attempt must retain declarations, without consulting files
    // or losing the first backend's warning when a later backend fails.
    dir.close().unwrap();
    let resolution = discovered.resolve_packages(&[Native, Native, Js]);
    let [
        PackageWarning::ImplicitBlackboxAlias {
            importer,
            dependency,
            declaration: Some(declaration),
        },
    ] = resolution.warnings()
    else {
        panic!("unexpected warnings: {:?}", resolution.warnings());
    };
    let packages = &resolution.discovered().pkg_dirs;
    assert_eq!(
        packages.fqn(*importer).to_string(),
        "example/conditional/app"
    );
    assert_eq!(
        packages.fqn(*dependency).to_string(),
        "example/conditional/other/app"
    );
    assert_eq!(
        &source[declaration.alias.as_ref().unwrap().bytes.clone()],
        "@app"
    );
    assert!(matches!(
        resolution.into_result(),
        Err(PackageResolutionError::ImportNotFound { ref import, .. })
            if import == "example/conditional/missing"
    ));
}

#[test]
fn resolution_only_solves_requested_backends() {
    let (_dir, discovered) = discover(&[(
        "app",
        r#"
#cfg(target = "js")
import { "example/conditional/missing" }
#cfg(false)
import { "example/conditional/never" }
"#,
    )]);
    let resolved = discovered
        .clone()
        .resolve_packages(&[Native, Native])
        .into_result()
        .unwrap();
    assert_eq!(
        resolved
            .package_relations
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        [Native]
    );
    assert!(imports(&resolved, "app", TargetKind::Source, Native).is_empty());

    // A failure in any requested backend fails resolution, in either ordering.
    for backends in [&[Js][..], &[Native, Js], &[Js, Native]] {
        let error = discovered
            .clone()
            .resolve_packages(backends)
            .into_result()
            .unwrap_err();
        assert!(
            matches!(error, PackageResolutionError::ImportNotFound { ref import, .. }
                if import == "example/conditional/missing")
        );
    }
}

#[test]
fn disjoint_conditional_import_cycles_are_valid() {
    let (_dir, resolved) = resolve(&[
        (
            "a",
            r#"#cfg(target = "native") import { "example/conditional/b" }"#,
        ),
        (
            "b",
            r#"#cfg(target = "js") import { "example/conditional/a" }"#,
        ),
    ]);
    assert_eq!(
        imports(&resolved, "a", TargetKind::Source, Native),
        [("b".into(), "b".into())]
    );
    assert!(imports(&resolved, "b", TargetKind::Source, Native).is_empty());
    assert!(imports(&resolved, "a", TargetKind::Source, Js).is_empty());
    assert_eq!(
        imports(&resolved, "b", TargetKind::Source, Js),
        [("a".into(), "a".into())]
    );
}

#[test]
fn overlapping_conditional_imports_still_report_errors() {
    for (app, other) in [
        (
            r#"#cfg(target = "native") import { "example/conditional/other" @same, "example/conditional/third" @same }"#,
            "",
        ),
        (
            r#"#cfg(target = "native") import { "example/conditional/other" }"#,
            r#"#cfg(target = "native") import { "example/conditional/app" }"#,
        ),
    ] {
        let (_dir, discovered) = discover(&[("app", app), ("other", other), ("third", "")]);
        assert!(
            discovered
                .clone()
                .resolve_packages(&[Native])
                .into_result()
                .is_err()
        );
        assert!(discovered.resolve_packages(&[Js]).into_result().is_ok());
    }
}

#[test]
fn each_backend_resolves_virtual_implementations_and_overrides() {
    let (_dir, discovered) = discover(&[
        ("contract", r#"options("virtual": { "has-default": true })"#),
        (
            "implementation",
            r#"options("implement": "example/conditional/contract")"#,
        ),
        (
            "app",
            r#"
#cfg(target = "native") import { "example/conditional/contract" }
options("overrides": ["example/conditional/implementation"])
"#,
        ),
    ]);
    let resolved = discovered
        .resolve_packages(&[Native, Js])
        .into_result()
        .unwrap();
    let app = target(&resolved, "app", TargetKind::Source);
    let contract = target(&resolved, "contract", TargetKind::Source);
    let implementation = target(&resolved, "implementation", TargetKind::Source).package;
    for backend in [Native, Js] {
        let relation = &resolved.package_relations[&backend];
        assert_eq!(relation.virt_impl[implementation], contract.package);
        assert_eq!(
            relation.virtual_users[app.package].overrides[contract.package],
            implementation
        );
        assert_eq!(
            relation.dep_graph.contains_edge(app, contract),
            backend == Native
        );
    }
}
