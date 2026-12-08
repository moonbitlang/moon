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

//! Prepare, plan, and execute builds within a target-directory lifecycle.

mod config;
mod prebuild;
mod session;
mod standalone;

pub use config::{prepare_backend, prepare_config, select_configuration};
pub use session::{BuildRequest, BuildSession, MetadataOutput};
pub use standalone::{StandaloneWasm, build_standalone_wasm};

use anyhow::Context;
use moonbuild_rupes_recta::{
    CompileConfig, ResolvedProject,
    build_lower::lower_build_plan,
    build_plan::{self, ArtifactKey, BuildPlan, BuildPlanWarning, InputDirective},
    execution_plan::ExecutionPlan,
    model::BackendConfig,
    prebuild::PrebuildOutput,
};
use moonutil::user_log::UserLog;
use tracing::{debug, info, instrument};
use walkdir::WalkDir;

/// The output information of the compilation.
pub(super) struct CompileOutput {
    /// Executor-neutral concrete actions and declared outputs.
    pub(super) execution_plan: ExecutionPlan,

    /// The build plan, but only if we decided to export it.
    build_plan: Option<Box<BuildPlan>>,
}

/// Plan one backend, prepare its external inputs, and lower its complete graph.
#[instrument(skip_all)]
pub(super) fn compile(
    cx: &CompileConfig,
    resolved_project: &ResolvedProject,
    requested_artifacts: &[ArtifactKey],
    input_directive: &InputDirective,
    prebuild_config: Option<&PrebuildOutput>,
    user_log: &UserLog,
) -> anyhow::Result<CompileOutput> {
    info!(
        "Building compilation plan for {} requested artifacts",
        requested_artifacts.len()
    );

    let mut warnings = Vec::new();
    let plan = build_plan::build_plan(
        resolved_project,
        cx,
        requested_artifacts.iter().cloned(),
        input_directive,
        prebuild_config,
        &mut warnings,
    );
    report_build_plan_warnings(resolved_project, warnings, user_log);
    let plan = plan.context("Failed to build a build plan for the modules")?;

    info!("Build plan created successfully");
    debug!("Build plan contains {} actions", plan.action_count());

    // The backend alone does not imply C compilation: native checks and empty
    // plans must not inspect the include tree. Observe it once, after planning
    // has determined which actions actually need it.
    let mut toolchain_include_files = Vec::new();
    if plan.requires_toolchain_headers() {
        let (BackendConfig::Native { compiler_paths, .. }
        | BackendConfig::Llvm { compiler_paths, .. }) = cx.backend()
        else {
            unreachable!("native compilation requires compiler paths");
        };
        let root = &compiler_paths.include_path;
        for entry in WalkDir::new(root).follow_links(true).sort_by_file_name() {
            let entry = entry.with_context(|| {
                format!("failed to inspect MoonBit toolchain include directory {root}")
            })?;
            if entry.file_type().is_file() {
                toolchain_include_files.push(entry.into_path());
            }
        }
        toolchain_include_files.sort();
    }
    let execution_plan = lower_build_plan(resolved_project, &plan, cx, &toolchain_include_files)
        .context("Failed to lower the build plan")?;

    info!("Execution plan lowering completed successfully");

    Ok(CompileOutput {
        execution_plan,
        build_plan: cx.debug_export_build_plan.then(|| Box::new(plan)),
    })
}

fn report_build_plan_warnings(
    project: &ResolvedProject,
    warnings: Vec<BuildPlanWarning>,
    user_log: &UserLog,
) {
    for warning in warnings {
        let message = match warning {
            BuildPlanWarning::NativeCompilerOverride {
                package,
                cc,
                stub_cc,
            } => {
                let fields = [
                    cc.then_some("`link.native.cc`"),
                    stub_cc.then_some("`link.native.stub-cc`"),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
                format!(
                    "`MOON_CC` overrides {} configured by package `{}`.",
                    fields.join(" and "),
                    project.pkg_dirs.fqn(package)
                )
            }
            BuildPlanWarning::MissingSupportedTargets {
                package,
                dependency,
            } => format!(
                "Package `{}` does not declare `supported_targets`, but depends on `{}` which declares it. Consider declaring `supported_targets` explicitly",
                project.pkg_dirs.fqn(package),
                project.pkg_dirs.fqn(dependency)
            ),
            BuildPlanWarning::ExecutableBlackboxInputs {
                package,
                test_files,
                markdown_files,
            } => {
                let package = project.pkg_dirs.get_package(package);
                let inputs = [
                    test_files.then_some("`_test.mbt` files"),
                    markdown_files.then_some("`.mbt.md` files"),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
                format!(
                    "Main package `{}` uses blackbox-only test inputs ({}) in package directory \"{}\". \
                     Main packages will stop generating blackbox tests in a future release. \
                     Move public behavior into a non-main package and keep the main package as an entrypoint.",
                    package.fqn,
                    inputs.join(", "),
                    package.root_path.display()
                )
            }
            BuildPlanWarning::PrebuildOutputOutsidePackage { package, output } => format!(
                "Prebuild output '{}' is not in the package directory of package {}. \
                 Such behavior is not supported. \
                 The build system will not add it to the list of MoonBit files to compile. \
                 If you really intend to generate files for another package, \
                 please move the prebuild command to that package instead.",
                output,
                project.pkg_dirs.fqn(package)
            ),
            BuildPlanWarning::PrebuildOutputManifest { package, output } => format!(
                "Prebuild output '{}' of package {} looks like a package manifest file. \
                 Overwriting package manifests is not supported and may lead to unexpected behavior.",
                output,
                project.pkg_dirs.fqn(package)
            ),
        };
        user_log.warn(message);
    }
}

#[cfg(test)]
mod tests {
    use moonbuild_rupes_recta::{
        DiscoveryConfig, RunMode, discover_synced_project,
        model::TargetKind,
        target_layout::{ArtifactPathResolver, TargetLayout, TargetLayoutMode},
    };
    use moonutil::{
        compiler_flags::{CompilerPaths, NativeAllocator},
        cond_expr::OptLevel,
        manifest::read_module_manifest,
        resolution::{DEFAULT_VERSION, DirSyncResult, ModuleDependencyGraph, ModuleSource},
        target::TargetBackend,
        user_log::user_log_level,
    };

    use super::*;

    #[test]
    fn failed_planning_retains_and_reports_prebuild_warnings() {
        use moonbuild_rupes_recta::build_plan::BuildPlanConstructError;

        // The outputs are suspicious before rule lookup fails. Both notices
        // must survive that failure, and output filtering must not change it.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("moon.mod"), "name = \"test/warnings\"\n").unwrap();
        std::fs::write(
            dir.path().join("moon.pkg"),
            "dev_build(rule: \"missing\", input: [], output: [\"../generated.mbt\", \"moon.pkg\"])\n",
        )
        .unwrap();
        let (_, manifest) = read_module_manifest(dir.path(), false).unwrap();
        let source = ModuleSource::from_local_module(&manifest, dir.path()).unwrap();
        let (modules, module_id) = ModuleDependencyGraph::only_one_module(source, manifest);
        let mut dirs = DirSyncResult::default();
        dirs.insert(module_id, dir.path().to_owned());
        let resolved = discover_synced_project(
            &DiscoveryConfig::default(),
            (modules, dirs),
            None,
            &mut Vec::new(),
        )
        .unwrap()
        .resolve_packages(&[TargetBackend::Js])
        .into_result()
        .unwrap();
        let package = resolved
            .pkg_dirs
            .get_package_id_by_name("test/warnings")
            .unwrap();
        let configuration =
            moonbuild_rupes_recta::BuildConfiguration::new(TargetBackend::Js, OptLevel::Debug);
        let config = CompileConfig::new(
            configuration,
            BackendConfig::Js,
            moonbuild_rupes_recta::RunMode::Check,
            ArtifactPathResolver::new(
                TargetLayout::new(
                    dir.path().join("_build"),
                    TargetLayoutMode::Workspace,
                    configuration,
                    moonbuild_rupes_recta::RunMode::Check,
                ),
                None,
            ),
        );
        let artifacts = [ArtifactKey::CheckMi {
            package,
            target_kind: TargetKind::Source,
        }];
        let mut warnings = Vec::new();
        let result = build_plan::build_plan(
            &resolved,
            &config,
            artifacts.iter().cloned(),
            &InputDirective::default(),
            None,
            &mut warnings,
        );
        assert!(matches!(
            result,
            Err(BuildPlanConstructError::InvalidPrebuildRule { .. })
        ));
        assert_eq!(
            warnings,
            [
                BuildPlanWarning::PrebuildOutputOutsidePackage {
                    package,
                    output: "../generated.mbt".into()
                },
                BuildPlanWarning::PrebuildOutputManifest {
                    package,
                    output: "moon.pkg".into()
                },
            ]
        );

        for level in [log::LevelFilter::Warn, log::LevelFilter::Error] {
            let (user_log, capture) = UserLog::captured(level);
            let error = compile(
                &config,
                &resolved,
                &artifacts,
                &InputDirective::default(),
                None,
                &user_log,
            )
            .err()
            .expect("unknown rule must fail regardless of log level");
            assert!(matches!(
                error.downcast_ref::<BuildPlanConstructError>(),
                Some(BuildPlanConstructError::InvalidPrebuildRule { .. })
            ));
            let messages: Vec<_> = capture
                .take()
                .into_iter()
                .map(|entry| entry.message)
                .collect();
            if level == log::LevelFilter::Error {
                assert!(messages.is_empty());
            } else {
                assert_eq!(
                    messages,
                    [
                        "Prebuild output '../generated.mbt' is not in the package directory of package test/warnings. Such behavior is not supported. The build system will not add it to the list of MoonBit files to compile. If you really intend to generate files for another package, please move the prebuild command to that package instead.",
                        "Prebuild output 'moon.pkg' of package test/warnings looks like a package manifest file. Overwriting package manifests is not supported and may lead to unexpected behavior.",
                    ]
                );
            }
        }
    }

    #[test]
    fn compile_observes_headers_only_for_c_compilation() {
        // Planning runtime objects requires an installed MoonBit toolchain and
        // a host C compiler, but this test never executes the planned commands.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("moon.mod"), "name = \"test/headers\"\n").unwrap();
        std::fs::write(dir.path().join("moon.pkg"), "").unwrap();
        std::fs::write(dir.path().join("main.mbt"), "fn main {}\n").unwrap();
        let module = ModuleSource::local_path(
            "test/headers".parse().unwrap(),
            dir.path().to_owned(),
            DEFAULT_VERSION.clone(),
        )
        .unwrap();
        let (_, manifest) = read_module_manifest(dir.path(), false).unwrap();
        let (modules, module_id) = ModuleDependencyGraph::only_one_module(module, manifest);
        let mut dirs = DirSyncResult::default();
        dirs.insert(module_id, dir.path().to_owned());
        let user_log = UserLog::new(user_log_level(false, true));
        let resolved = discover_synced_project(
            &DiscoveryConfig::default(),
            (modules, dirs),
            None,
            &mut Vec::new(),
        )
        .unwrap()
        .resolve_packages(&[TargetBackend::Native])
        .into_result()
        .unwrap();
        let package = resolved
            .pkg_dirs
            .get_package_id_by_name("test/headers")
            .unwrap();
        let target_dir = dir.path().join("_build");
        let include_dir = dir.path().join("include");
        let mut config = {
            let backend = BackendConfig::Native {
                direct_object_candidate: None,
                collect_ref_cycle: false,
                allocator: NativeAllocator::Default,
                compiler_paths: CompilerPaths {
                    include_path: include_dir.display().to_string(),
                    lib_path: dir.path().join("lib").display().to_string(),
                },
            };
            let configuration = moonbuild_rupes_recta::BuildConfiguration::new(
                backend.target_backend(),
                OptLevel::Debug,
            );
            let mut config = CompileConfig::new(
                configuration,
                backend,
                RunMode::Build,
                ArtifactPathResolver::new(
                    TargetLayout::new(
                        target_dir,
                        TargetLayoutMode::Workspace,
                        configuration,
                        RunMode::Build,
                    ),
                    None,
                ),
            );
            config.debug_export_build_plan = true;
            config
        };
        for requested in [
            vec![],
            vec![ArtifactKey::CheckMi {
                package,
                target_kind: TargetKind::Source,
            }],
            vec![ArtifactKey::CoreIr {
                package,
                target_kind: TargetKind::Source,
            }],
        ] {
            let output = compile(
                &config,
                &resolved,
                &requested,
                &InputDirective::default(),
                None,
                &user_log,
            )
            .expect("plans without C compilation must not read the absent include directory");
            let plan = output
                .build_plan
                .expect("debug export should retain the complete plan");
            assert!(!plan.requires_toolchain_headers());
            assert_eq!(
                plan.action_count(),
                output.execution_plan.action_ids().count()
            );
        }

        // A runtime build does need the tree. A missing tree must be reported,
        // not silently replaced by an empty input list.
        let requested = [ArtifactKey::RuntimeLibrary];
        let error = compile(
            &config,
            &resolved,
            &requested,
            &InputDirective::default(),
            None,
            &user_log,
        )
        .err()
        .expect("C compilation must report an unreadable include directory");
        assert!(
            error
                .to_string()
                .contains("failed to inspect MoonBit toolchain include directory"),
            "{error:#}"
        );

        std::fs::create_dir_all(include_dir.join("internal")).unwrap();
        let mut headers = vec![
            include_dir.join("internal/runtime.h"),
            include_dir.join("moonbit.h"),
        ];
        for header in &headers {
            std::fs::write(header, "/* test header */").unwrap();
        }
        #[cfg(unix)]
        {
            let alias = include_dir.join("runtime-alias.h");
            std::os::unix::fs::symlink(&headers[0], &alias).unwrap();
            headers.push(alias);
        }
        headers.sort();
        config.debug_export_build_plan = false;
        let output = compile(
            &config,
            &resolved,
            &requested,
            &InputDirective::default(),
            None,
            &user_log,
        )
        .unwrap();
        assert!(output.build_plan.is_none());
        let execution = &output.execution_plan;
        let mut runtime_objects = 0;
        for id in execution.action_ids() {
            let action = execution.action(id);
            let is_runtime_object = action.outputs().iter().any(|path| {
                matches!(
                    execution
                        .declared_output(path)
                        .and_then(|output| output.artifact()),
                    Some(ArtifactKey::RuntimeObject { .. })
                )
            });
            let observed_headers = action
                .inputs()
                .iter()
                .filter(|path| path.starts_with(&include_dir))
                .cloned()
                .collect::<Vec<_>>();
            if is_runtime_object {
                runtime_objects += 1;
                assert_eq!(observed_headers, headers);
            } else {
                assert!(
                    observed_headers.is_empty(),
                    "archiving should not consume toolchain headers"
                );
            }
        }
        assert!(runtime_objects > 0);
    }
}
