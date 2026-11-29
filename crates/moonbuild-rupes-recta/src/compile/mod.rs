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

use moonutil::cond_expr::OptLevel;
use moonutil::target::TargetBackend;

use crate::{
    build_lower::WarningCondition,
    model::{BackendConfig, DebugInfoRequest, OperatingSystem},
    target_layout::ArtifactPathResolver,
};

/// Build operation selecting planning rules and the target-directory layout.
#[derive(Debug, Clone, PartialEq, Copy)]
pub enum RunMode {
    Bench,
    Build,
    Check,
    Prove,
    Run,
    Test,
    Bundle,
    Format,
}

impl RunMode {
    pub fn to_dir_name(self) -> &'static str {
        match self {
            Self::Bench => "bench",
            Self::Build | Self::Run => "build",
            Self::Check => "check",
            Self::Prove => "prove",
            Self::Test => "test",
            Self::Bundle => "bundle",
            Self::Format => "format",
        }
    }
}

/// Semantic choices fixed before package resolution and reused by each build phase.
///
/// A profile is a source-selection policy, not a C compiler optimization level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildConfiguration {
    pub backend: TargetBackend,
    pub profile: OptLevel,
    /// OS of the output artifacts. Wasm and JS use `OperatingSystem::None`.
    pub target_os: OperatingSystem,
}

impl BuildConfiguration {
    pub fn new(backend: TargetBackend, profile: OptLevel) -> Self {
        Self {
            backend,
            profile,
            target_os: if backend.is_native() {
                std::env::consts::OS
                    .parse()
                    .expect("supported native host OS")
            } else {
                OperatingSystem::None
            },
        }
    }

    /// moonc defaults to the host's Windows predicate for generated C.
    pub fn windows_cfg_override(self) -> Option<bool> {
        let windows = self.target_os == OperatingSystem::Windows;
        (self.backend == TargetBackend::Native && windows != cfg!(windows)).then_some(windows)
    }
}

/// Build configuration shared by planning and lowering.
pub struct CompileConfig {
    /// The backend and backend-specific configuration selected for this build.
    backend: BackendConfig,
    configuration: BuildConfiguration,
    /// The build operation selecting planning rules and the target-directory layout.
    action: RunMode,
    /// Debug information requested before the Native payload form is selected.
    pub debug_info: DebugInfoRequest,

    /// Physical artifact paths, including the selected target directory and
    /// optional installed standard-library root.
    artifact_paths: ArtifactPathResolver,
    // MAINTAINERS: consider moving some of these to per-package/module options.
    /// Whether to export the build plan graph in the compile output.
    /// This should only be used in debugging scenarios.
    pub debug_export_build_plan: bool,
    /// Enable code coverage instrumentation.
    pub enable_coverage: bool,
    /// Whether to output JSON or human-readable error code
    pub moonc_output_json: bool,
    /// Whether to output HTML for docs (in serve mode)
    pub docs_serve: bool,
    /// Whether to disallow all warnings
    pub warning_condition: WarningCondition,
    /// List of warnings to enable
    pub warn_list: Option<String>,
}

impl CompileConfig {
    /// Finish a configuration using already prepared backend settings and paths.
    /// Mismatched inputs are programming errors; semantic choices cannot be
    /// replaced after construction. Orchestration prepares these inputs together.
    pub fn new(
        configuration: BuildConfiguration,
        backend: BackendConfig,
        action: RunMode,
        artifact_paths: ArtifactPathResolver,
    ) -> Self {
        assert_eq!(configuration.backend, backend.target_backend());
        assert_eq!(
            configuration,
            artifact_paths.target_layout().configuration()
        );
        assert_eq!(action, artifact_paths.target_layout().run_mode());
        Self {
            configuration,
            backend,
            action,
            artifact_paths,
            debug_info: DebugInfoRequest::default(),
            debug_export_build_plan: false,
            enable_coverage: false,
            moonc_output_json: false,
            docs_serve: false,
            warning_condition: WarningCondition::Default,
            warn_list: None,
        }
    }

    pub fn configuration(&self) -> BuildConfiguration {
        self.configuration
    }

    pub fn backend(&self) -> &BackendConfig {
        &self.backend
    }

    pub fn action(&self) -> RunMode {
        self.action
    }

    pub fn artifact_paths(&self) -> &ArtifactPathResolver {
        &self.artifact_paths
    }

    pub fn into_artifact_paths(self) -> ArtifactPathResolver {
        self.artifact_paths
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use crate::RunMode;
    use moonutil::{
        cond_expr::OptLevel,
        manifest::MoonMod,
        module_name::ModuleName,
        package::{MoonPkg, MoonPkgFormatter, SupportedTargetsDeclKind},
        resolution::{DEFAULT_VERSION, DirSyncResult, ModuleDependencyGraph, ModuleSource},
        target::TargetBackend,
        user_log::UserLog,
    };

    use crate::{
        CompileConfig, ResolvedProject,
        build_lower::lower_build_plan,
        build_plan::{ArtifactKey, InputDirective, build_plan},
        discover::{DiscoverResult, DiscoveredPackage, SingleFileSourceKind},
        model::{
            BackendConfig, BuildPlanNode, DebugInfoRequest, DebugSymbols, DirectObjectTarget,
            TargetKind,
        },
        pkg_name::{PackageFQN, PackagePath},
        pkg_solve::{DepEdge, PackageRelations},
        target_layout::{ArtifactPathResolver, TargetLayout, TargetLayoutMode},
    };

    #[test]
    fn wasm_and_js_configurations_have_no_target_os() {
        for backend in [
            TargetBackend::Wasm,
            TargetBackend::WasmGC,
            TargetBackend::Js,
        ] {
            let config = super::BuildConfiguration::new(backend, OptLevel::Debug);
            assert_eq!(config.target_os, super::OperatingSystem::None);
            assert_eq!(config.windows_cfg_override(), None);
        }
    }

    fn moon_mod() -> MoonMod {
        MoonMod {
            name: "test/single".to_string(),
            version: None,
            private: None,
            deps: Default::default(),
            readme: None,
            repository: None,
            license: None,
            keywords: None,
            description: None,
            compile_flags: None,
            link_flags: None,
            source: None,
            rule: None,
            ext: Default::default(),
            warn_list: None,
            preferred_target: None,
            supported_targets: None,
            scripts: None,
            __moonbit_unstable_prebuild: None,
        }
    }

    fn moon_pkg(is_main: bool) -> MoonPkg {
        MoonPkg {
            experimental: false,
            allow_experimental_packages: None,
            is_main,
            force_link: false,
            sub_package: None,
            imports: Vec::new(),
            wbtest_imports: Vec::new(),
            test_imports: Vec::new(),
            formatter: MoonPkgFormatter {
                ignore: Default::default(),
            },
            link: None,
            warn_list: None,
            alert_list: None,
            proof_enabled: false,
            targets: None,
            pre_build: None,
            supported_targets: TargetBackend::all().iter().copied().collect(),
            native_stub: None,
            native_link_flags: None,
            virtual_pkg: None,
            implement: None,
            overrides: None,
            max_concurrent_tests: None,
            regex_backend: None,
            local_rules: None,
        }
    }

    fn package(
        module: moonutil::resolution::ModuleId,
        module_source: &ModuleSource,
        path: &str,
        is_single_file: bool,
        is_main: bool,
    ) -> DiscoveredPackage {
        let package_path = PackagePath::new(path).expect("test package path should parse");
        DiscoveredPackage {
            root_path: PathBuf::from(path),
            module,
            fqn: PackageFQN::new(module_source.clone(), package_path),
            single_file_source_kind: is_single_file.then_some(SingleFileSourceKind::Mbt),
            manifest_path: (!is_single_file).then(|| PathBuf::from(path).join("moon.pkg.json")),
            raw: Box::new(moon_pkg(is_main)),
            supported_targets_decl: SupportedTargetsDeclKind::Omitted,
            effective_supported_targets: TargetBackend::all().iter().copied().collect(),
            source_files: vec![PathBuf::from(path).join(format!("{path}.mbt"))],
            mbt_md_files: Vec::new(),
            mbtp_files: Vec::new(),
            c_stub_files: Vec::new(),
            c_stub_header_files: Vec::new(),
            virtual_mbti_files: Vec::new(),
            is_stdlib: false,
        }
    }

    #[test]
    fn native_debug_info_is_scoped_to_each_compiler() {
        // These are plans, not cross-compilations. An explicit candidate makes
        // direct-object coverage independent of the host and MOONBIT_NEW_NATIVE.
        for (candidate, c_flags, opt_level, generated_c) in [
            (None, None, OptLevel::Debug, true),
            (
                Some(DirectObjectTarget::X86_64UnknownLinuxGnu),
                None,
                OptLevel::Debug,
                false,
            ),
            (
                Some(DirectObjectTarget::X86_64UnknownLinuxGnu),
                Some("-DGENERATED_C_DEBUG_TEST"),
                OptLevel::Debug,
                true,
            ),
            (None, None, OptLevel::Release, true),
        ] {
            let module_source = ModuleSource::local_path(
                "test/single"
                    .parse()
                    .expect("test module name should parse"),
                PathBuf::from("."),
                DEFAULT_VERSION.clone(),
            )
            .expect("test module should have a valid version");
            let (modules, module) =
                ModuleDependencyGraph::only_one_module(module_source.clone(), moon_mod());
            let mut packages = DiscoverResult::default();
            packages.test_register_module(module, moon_mod());
            let mut main = package(module, &module_source, "main", false, true);
            main.c_stub_files = vec![PathBuf::from("main/stub.c")];
            if let Some(flags) = c_flags {
                main.raw.link = Some(moonutil::package::Link {
                    extra: Default::default(),
                    wasm: None,
                    wasm_gc: None,
                    js: None,
                    native: Some(moonutil::package::NativeLinkConfig {
                        extra: Default::default(),
                        exports: None,
                        cc: None,
                        cc_flags: Some(flags.into()),
                        cc_link_flags: None,
                        stub_cc: None,
                        stub_cc_flags: None,
                    }),
                });
            }
            let main = packages.test_add_package(
                module,
                PackagePath::new("main").expect("main package path should parse"),
                main,
            );
            let target = main.build_target(TargetKind::Source);
            let mut relationship = PackageRelations::default();
            relationship.dep_graph.add_node(target);
            let mut module_dirs = DirSyncResult::default();
            module_dirs.insert(module, PathBuf::from("."));
            let resolved = ResolvedProject {
                discovered: crate::resolve::DiscoveredProject {
                    module_graph: modules,
                    module_dirs,
                    pkg_dirs: packages,
                    enable_coverage: false,
                },
                package_relations: moonutil::target::TargetBackend::all()
                    .iter()
                    .map(|&b| (b, relationship.clone()))
                    .collect(),
            };
            for symbols in [
                DebugSymbols::None,
                DebugSymbols::Backtrace,
                DebugSymbols::Full,
            ] {
                let config = {
                    let backend = BackendConfig::Native {
                        direct_object_candidate: candidate,
                        collect_ref_cycle: false,
                        allocator: moonutil::compiler_flags::NativeAllocator::System,
                        compiler_paths: moonutil::compiler_flags::CompilerPaths::from_moon_dirs(),
                    };
                    let configuration =
                        crate::BuildConfiguration::new(backend.target_backend(), opt_level);
                    let mut config = CompileConfig::new(
                        configuration,
                        backend,
                        RunMode::Run,
                        ArtifactPathResolver::new(
                            TargetLayout::new(
                                PathBuf::from("_build"),
                                TargetLayoutMode::Mono {
                                    main_module: module_source.clone(),
                                },
                                configuration,
                                RunMode::Run,
                            ),
                            None,
                        ),
                    );
                    config.debug_info = DebugInfoRequest {
                        symbols,
                        runtime_backtrace: true,
                    };
                    config
                };
                let plan = build_plan(
                    &resolved,
                    &config,
                    [ArtifactKey::Executable {
                        package: main,
                        target_kind: TargetKind::Source,
                    }]
                    .into_iter(),
                    &InputDirective::default(),
                    None,
                    &UserLog::new(log::LevelFilter::Off),
                )
                .expect("native executable should plan");
                let headers = [PathBuf::from("/supplied/include/moonbit.h")];
                let execution_plan = lower_build_plan(&resolved, &plan, &config, &headers)
                    .expect("native executable should lower");
                for id in execution_plan.action_ids() {
                    let action = execution_plan.action(id);
                    let compiles_c = action.outputs().iter().any(|path| {
                        matches!(
                            execution_plan
                                .declared_output(path)
                                .and_then(|output| output.artifact()),
                            Some(
                                ArtifactKey::GeneratedCObject { .. }
                                    | ArtifactKey::CStubObject { .. }
                                    | ArtifactKey::RuntimeObject { .. }
                            )
                        )
                    });
                    assert_eq!(action.inputs().contains(&headers[0]), compiles_c);
                }
                let commands = execution_plan
                    .action_ids()
                    .map(|id| execution_plan.action(id).command().args())
                    .collect::<Vec<_>>();
                let moonc_debug = symbols == DebugSymbols::Full
                    || (symbols == DebugSymbols::Backtrace && generated_c);
                for command in ["build-package", "link-core"] {
                    let args = commands
                        .iter()
                        .find(|args| args.get(1).is_some_and(|arg| arg == command))
                        .expect("native executable should build and link MoonBit code");
                    assert_eq!(args.iter().any(|arg| arg == "-g"), moonc_debug, "{args:?}");
                    assert_eq!(
                        args.iter().any(|arg| arg == "-O0"),
                        opt_level == OptLevel::Debug,
                        "{args:?}"
                    );
                    assert_eq!(
                        args.iter().any(|arg| arg == "-stacktrace"),
                        !generated_c && symbols == DebugSymbols::Backtrace,
                        "{args:?}"
                    );
                    if command == "link-core" {
                        let output = args
                            .windows(2)
                            .find(|pair| pair[0] == "-o")
                            .expect("link-core should name its output");
                        assert_eq!(output[1].ends_with(".c"), generated_c, "{args:?}");
                        if !generated_c {
                            assert!(
                                output[1].ends_with(".o") || output[1].ends_with(".obj"),
                                "{args:?}"
                            );
                            assert!(
                                args.iter().any(|arg| arg == "x86_64-unknown-linux-gnu"),
                                "{args:?}"
                            );
                        }
                    }
                }
                let program = commands
                    .iter()
                    .find(|args| {
                        args.get(1).is_none_or(|arg| arg != "link-core")
                            && args.iter().any(|arg| {
                                matches!(
                                    Path::new(arg).file_name().and_then(|name| name.to_str()),
                                    Some("main.c") if generated_c
                                ) || (!generated_c
                                    && matches!(
                                        Path::new(arg).file_name().and_then(|name| name.to_str()),
                                        Some("main.o" | "main.obj")
                                    ))
                            })
                    })
                    .expect("native executable needs a compiler or linker action");
                if generated_c {
                    assert!(
                        program.iter().any(|arg| arg == "-c" || arg == "/c"),
                        "generated C must compile separately so compiler wrappers can cache it: {program:?}"
                    );
                    let execution = &execution_plan;
                    let link = execution
                        .action_ids()
                        .map(|id| execution.action(id))
                        .find(|action| {
                            action.outputs().iter().any(|path| {
                                matches!(
                                    execution
                                        .declared_output(path)
                                        .and_then(|output| output.artifact()),
                                    Some(ArtifactKey::Executable { .. })
                                )
                            })
                        })
                        .expect("executable must have a link action");
                    assert!(!link.command().args().iter().any(|arg| arg.ends_with(".c")));
                    assert!(
                        link.command()
                            .args()
                            .iter()
                            .any(|arg| { arg.ends_with("main.o") || arg.ends_with("main.obj") })
                    );
                    if let Some(flag) = c_flags {
                        assert!(program.iter().any(|arg| arg == flag));
                        assert!(
                            link.command().args().iter().any(|arg| arg == flag),
                            "compiler-driver flags retain their link effects"
                        );
                    }
                }
                assert_eq!(
                    program.iter().any(|arg| arg == "-g" || arg == "/Z7"),
                    generated_c && moonc_debug,
                    "{program:?}"
                );
                if generated_c && c_flags.is_none() {
                    let expected = match opt_level {
                        OptLevel::Debug => ["-Og", "/Od"],
                        OptLevel::Release => ["-O2", "/O2"],
                    };
                    assert!(
                        program.iter().any(|arg| expected.contains(&arg.as_str())),
                        "{program:?}"
                    );
                } else {
                    assert!(
                        !program
                            .iter()
                            .any(|arg| ["-O0", "-Og", "-O2", "/Od", "/O2"].contains(&arg.as_str())),
                        "link-only actions and custom C flags must not acquire compiler optimization defaults: {program:?}"
                    );
                }
                let stub = commands
                    .iter()
                    .find(|args| args.iter().any(|arg| arg.ends_with("stub.c")))
                    .expect("native executable should compile its C stub");
                assert_eq!(
                    stub.iter().any(|arg| arg == "-g" || arg == "/Z7"),
                    symbols == DebugSymbols::Full,
                    "C fallback must not enable stub debug info: {stub:?}"
                );
                let expected = match (opt_level, symbols == DebugSymbols::Full) {
                    (_, true) => ["-Og", "/Od"],
                    (OptLevel::Debug, false) => ["-O0", "/Od"],
                    (OptLevel::Release, false) => ["-O2", "/O2"],
                };
                assert!(
                    stub.iter().any(|arg| expected.contains(&arg.as_str())),
                    "{stub:?}"
                );
                let runtime = commands
                    .iter()
                    .find(|args| args.iter().any(|arg| arg.ends_with("runtime.c")))
                    .expect("native executable should compile the runtime");
                assert!(
                    runtime.iter().any(|arg| arg == "-g" || arg == "/Z7"),
                    "runtime debug info is independent: {runtime:?}"
                );
                assert!(
                    runtime.iter().any(|arg| arg == "-O2" || arg == "/O2"),
                    "runtime optimization is independent: {runtime:?}"
                );
            }
        }
    }

    #[test]
    fn native_payload_selection_uses_only_requested_executables() {
        use crate::{
            build_plan::{build_plan, resolve_native_backend_mode},
            model::DirectObjectTarget,
        };

        let module_source = ModuleSource::local_path(
            "test/single"
                .parse::<ModuleName>()
                .expect("test module should parse"),
            PathBuf::from("."),
            DEFAULT_VERSION.clone(),
        )
        .expect("test module should have a valid version");
        let (modules, module) =
            ModuleDependencyGraph::only_one_module(module_source.clone(), moon_mod());
        let mut packages = DiscoverResult::default();
        packages.test_register_module(module, moon_mod());
        let plain = packages.test_add_package(
            module,
            PackagePath::new("plain").expect("plain package path should parse"),
            package(module, &module_source, "plain", false, true),
        );
        let mut with_flags = package(module, &module_source, "with_flags", false, true);
        with_flags.raw.link = Some(moonutil::package::Link {
            extra: Default::default(),
            wasm: None,
            wasm_gc: None,
            js: None,
            native: Some(moonutil::package::NativeLinkConfig {
                extra: Default::default(),
                exports: None,
                cc: None,
                cc_flags: Some("-fno-inline".into()),
                cc_link_flags: None,
                stub_cc: None,
                stub_cc_flags: None,
            }),
        });
        let with_flags = packages.test_add_package(
            module,
            PackagePath::new("with_flags").expect("flagged package path should parse"),
            with_flags,
        );
        let resolved = ResolvedProject {
            discovered: crate::resolve::DiscoveredProject {
                module_graph: modules,
                module_dirs: DirSyncResult::default(),
                pkg_dirs: packages,
                enable_coverage: false,
            },
            package_relations: moonutil::target::TargetBackend::all()
                .iter()
                .map(|&b| (b, PackageRelations::default()))
                .collect(),
        };
        // Empty plans exercise capability forwarding without resolving host tools.
        // Include foreign targets and None so a planner-side host read cannot pass.
        for candidate in [
            None,
            Some(DirectObjectTarget::Aarch64AppleDarwin),
            Some(DirectObjectTarget::X86_64UnknownLinuxGnu),
            Some(DirectObjectTarget::X86_64PcWindowsMsvc),
        ] {
            for (opt_level, collect_ref_cycle) in [
                (OptLevel::Debug, false),
                (OptLevel::Debug, true),
                (OptLevel::Release, false),
                (OptLevel::Release, true),
            ] {
                let config = {
                    let backend = BackendConfig::Native {
                        direct_object_candidate: candidate,
                        collect_ref_cycle,
                        allocator: moonutil::compiler_flags::NativeAllocator::Default,
                        compiler_paths: moonutil::compiler_flags::CompilerPaths {
                            include_path: "/unused/include".into(),
                            lib_path: "/unused/lib".into(),
                        },
                    };
                    let configuration =
                        crate::BuildConfiguration::new(backend.target_backend(), opt_level);
                    CompileConfig::new(
                        configuration,
                        backend,
                        RunMode::Build,
                        ArtifactPathResolver::new(
                            TargetLayout::new(
                                PathBuf::from("_build"),
                                TargetLayoutMode::Workspace,
                                configuration,
                                RunMode::Build,
                            ),
                            None,
                        ),
                    )
                };
                let plan = build_plan(
                    &resolved,
                    &config,
                    std::iter::empty(),
                    &InputDirective::default(),
                    None,
                    &UserLog::new(log::LevelFilter::Off),
                )
                .expect("empty plan should not need host tools");
                assert_eq!(
                    plan.backend_plan().direct_object_target(),
                    candidate.filter(|_| opt_level == OptLevel::Debug),
                    "candidate={candidate:?}, opt_level={opt_level:?}, collect_ref_cycle={collect_ref_cycle}"
                );
            }
        }
        let plain_exe = ArtifactKey::Executable {
            package: plain,
            target_kind: TargetKind::Source,
        };
        let flagged_exe = ArtifactKey::Executable {
            package: with_flags,
            target_kind: TargetKind::Source,
        };
        // Windows direct objects may constrain payload selection, but must not
        // replace a user-selected GCC-style driver with cl.exe.
        use moonutil::compiler_flags::{ARKind, CC, CCKind, Toolchain};
        for (kind, triple, permits_direct_object) in [
            (CCKind::Msvc, None, true),
            (CCKind::ClangCl, None, true),
            (
                CCKind::Clang,
                Some("x86_64-pc-windows-msvc"),
                cfg!(all(windows, target_arch = "x86_64")),
            ),
            (CCKind::Clang, Some("x86_64-w64-windows-gnu"), false),
            (CCKind::Clang, None, false),
            (CCKind::Gcc, None, false),
            (CCKind::ClangCl, Some("wasm32-unknown-none"), false),
        ] {
            let selected = Toolchain::from_env_override(CC {
                cc_kind: kind,
                cc_path: "selected-compiler".into(),
                ar_kind: ARKind::GnuAr,
                ar_path: "selected-archiver".into(),
                target_triple: triple.map(str::to_owned),
                is_env_override: true,
            });
            let mode = resolve_native_backend_mode(
                &resolved,
                std::slice::from_ref(&plain_exe),
                OptLevel::Debug,
                Some(DirectObjectTarget::X86_64PcWindowsMsvc),
                [&selected],
            );
            assert_eq!(mode.direct_target().is_some(), permits_direct_object);
        }
        for (requested, permits_direct_object) in [
            (vec![], true),
            (vec![plain_exe.clone()], true),
            (
                vec![
                    plain_exe.clone(),
                    ArtifactKey::CoreIr {
                        package: with_flags,
                        target_kind: TargetKind::Source,
                    },
                ],
                true,
            ),
            (vec![flagged_exe.clone()], false),
            (vec![plain_exe, flagged_exe], false),
        ] {
            for candidate in [
                None,
                Some(DirectObjectTarget::Aarch64AppleDarwin),
                Some(DirectObjectTarget::X86_64UnknownLinuxGnu),
                Some(DirectObjectTarget::X86_64PcWindowsMsvc),
            ] {
                let mode = resolve_native_backend_mode(
                    &resolved,
                    &requested,
                    OptLevel::Debug,
                    candidate,
                    std::iter::empty(),
                );
                assert_eq!(
                    mode.direct_target(),
                    if permits_direct_object {
                        candidate
                    } else {
                        None
                    },
                    "requested={requested:?}, candidate={candidate:?}"
                );
                let release_mode = resolve_native_backend_mode(
                    &resolved,
                    &requested,
                    OptLevel::Release,
                    candidate,
                    std::iter::empty(),
                );
                assert!(release_mode.direct_target().is_none());
            }
        }
    }

    #[test]
    fn project_packages_are_not_marked_as_dependency_artifacts() {
        assert_compiled_artifact_roles(false);
    }

    fn assert_compiled_artifact_roles(separate_module: bool) {
        let module_source = ModuleSource::local_path(
            "test/single"
                .parse::<ModuleName>()
                .expect("test module should parse"),
            PathBuf::from("."),
            DEFAULT_VERSION.clone(),
        )
        .expect("test module should have a valid version");
        let (mut modules, module) =
            ModuleDependencyGraph::only_one_module(module_source.clone(), moon_mod());
        let dependency_source = if separate_module {
            ModuleSource::local_path(
                "test/dependency"
                    .parse()
                    .expect("dependency module should parse"),
                PathBuf::from("../dependency"),
                DEFAULT_VERSION.clone(),
            )
            .expect("dependency module should have a valid version")
        } else {
            module_source.clone()
        };
        let mut dependency_info = moon_mod();
        dependency_info.name = dependency_source.name().to_string();
        let dependency_module =
            modules.add_module(dependency_source.clone(), dependency_info.clone().into());
        let mut packages = DiscoverResult::default();
        packages.test_register_module(module, moon_mod());
        packages.test_register_module(dependency_module, dependency_info);
        let script = packages.test_add_package(
            module,
            PackagePath::new("script").expect("script path should parse"),
            package(module, &module_source, "script", true, true),
        );
        let dependency = packages.test_add_package(
            dependency_module,
            PackagePath::new("dependency").expect("dependency path should parse"),
            package(
                dependency_module,
                &dependency_source,
                "dependency",
                false,
                false,
            ),
        );
        let script_target = script.build_target(TargetKind::Source);
        let dependency_target = dependency.build_target(TargetKind::Source);
        let mut relationship = PackageRelations::default();
        relationship.dep_graph.add_edge(
            script_target,
            dependency_target,
            DepEdge {
                short_alias: "dependency".into(),
                import_all: false,
                kind: TargetKind::Source,
            },
        );
        let mut module_dirs = DirSyncResult::default();
        module_dirs.insert(dependency_module, PathBuf::from("../dependency"));
        module_dirs.insert(module, PathBuf::from("."));
        let resolved = ResolvedProject {
            discovered: crate::resolve::DiscoveredProject {
                module_graph: modules,
                module_dirs,
                pkg_dirs: packages,
                enable_coverage: false,
            },
            package_relations: moonutil::target::TargetBackend::all()
                .iter()
                .map(|&b| (b, relationship.clone()))
                .collect(),
        };
        let artifact_paths = ArtifactPathResolver::new(
            TargetLayout::new(
                PathBuf::from("_build"),
                TargetLayoutMode::Mono {
                    main_module: module_source,
                },
                crate::BuildConfiguration::new(TargetBackend::WasmGC, OptLevel::Debug),
                RunMode::Run,
            ),
            None,
        );
        let config = {
            let backend = BackendConfig::WasmGc { use_wat: false };
            let configuration =
                crate::BuildConfiguration::new(backend.target_backend(), OptLevel::Debug);
            let mut config =
                CompileConfig::new(configuration, backend, RunMode::Run, artifact_paths);
            config.debug_export_build_plan = true;
            config
        };

        let requested_artifacts = [ArtifactKey::Executable {
            package: script_target.package,
            target_kind: script_target.kind,
        }];
        let input_directive = InputDirective::default();
        let user_log = UserLog::new(log::LevelFilter::Error);
        let plan = build_plan(
            &resolved,
            &config,
            requested_artifacts.into_iter(),
            &input_directive,
            None,
            &user_log,
        )
        .expect("ordinary compile should plan one graph");
        let execution_plan = lower_build_plan(&resolved, &plan, &config, &[])
            .expect("ordinary compile should lower one graph");
        assert_eq!(execution_plan.action_ids().count(), 3);
        // The marker is already present before any scheduling policy reads it.
        for id in execution_plan.action_ids() {
            for path in execution_plan.action(id).outputs() {
                let declared = execution_plan
                    .declared_output(path)
                    .expect("output should be declared");
                let belongs_to_dependency =
                    declared.artifact().and_then(ArtifactKey::package) == Some(dependency);
                assert_eq!(
                    declared.is_dependency_artifact(),
                    separate_module && belongs_to_dependency
                );
            }
        }
        assert_eq!(plan.action_count(), 3);
        assert!(
            !plan
                .all_actions()
                .any(|action| action == BuildPlanNode::MakeExecutable(script_target).into())
        );
        assert_eq!(
            plan.artifact_provider(&ArtifactKey::Executable {
                package: script_target.package,
                target_kind: script_target.kind,
            }),
            BuildPlanNode::LinkCore(script_target).into()
        );
        assert!(
            plan.dependency_actions(&BuildPlanNode::BuildCore(script_target).into())
                .any(|action| action == BuildPlanNode::BuildCore(dependency_target).into())
        );

        assert_eq!(execution_plan.action_ids().count(), 3);
    }

    #[test]
    fn compile_prepares_proof_without_running_solver() {
        let module_source = ModuleSource::local_path(
            "test/single"
                .parse::<ModuleName>()
                .expect("test module should parse"),
            PathBuf::from("."),
            DEFAULT_VERSION.clone(),
        )
        .expect("test module should have a valid version");
        let (modules, module) =
            ModuleDependencyGraph::only_one_module(module_source.clone(), moon_mod());
        let mut packages = DiscoverResult::default();
        packages.test_register_module(module, moon_mod());
        let package = packages.test_add_package(
            module,
            PackagePath::new("proof").expect("proof path should parse"),
            package(module, &module_source, "proof", false, false),
        );
        let target = package.build_target(TargetKind::Source);
        let mut module_dirs = DirSyncResult::default();
        module_dirs.insert(module, PathBuf::from("."));
        let resolved = ResolvedProject {
            discovered: crate::resolve::DiscoveredProject {
                module_graph: modules,
                module_dirs,
                pkg_dirs: packages,
                enable_coverage: false,
            },
            package_relations: moonutil::target::TargetBackend::all()
                .iter()
                .map(|&b| (b, PackageRelations::default()))
                .collect(),
        };
        let artifact_paths = ArtifactPathResolver::new(
            TargetLayout::new(
                PathBuf::from("_build"),
                TargetLayoutMode::Mono {
                    main_module: module_source,
                },
                crate::BuildConfiguration::new(TargetBackend::WasmGC, OptLevel::Debug),
                RunMode::Prove,
            ),
            None,
        );
        let config = {
            let backend = BackendConfig::WasmGc { use_wat: false };
            let configuration =
                crate::BuildConfiguration::new(backend.target_backend(), OptLevel::Debug);
            CompileConfig::new(configuration, backend, RunMode::Prove, artifact_paths)
        };

        let plan = build_plan(
            &resolved,
            &config,
            [ArtifactKey::ProofWhyml {
                package: target.package,
                target_kind: target.kind,
            }]
            .into_iter(),
            &InputDirective::default(),
            None,
            &UserLog::new(log::LevelFilter::Error),
        )
        .expect("proof preparation should plan");
        let execution_plan = lower_build_plan(&resolved, &plan, &config, &[])
            .expect("proof preparation should lower");

        assert!(execution_plan.action_ids().any(|id| {
            let args = execution_plan.action(id).command().args();
            args.iter().any(|arg| arg == "-emit-only")
                && !args
                    .iter()
                    .any(|arg| arg.starts_with("-why3") || arg == "-proof-report-output-path")
        }));
    }

    fn dep_edge(alias: &str) -> DepEdge {
        DepEdge {
            short_alias: alias.into(),
            import_all: false,
            kind: TargetKind::Source,
        }
    }

    fn native_link_config(
        cc_flags: Option<&str>,
        cc_link_flags: Option<&str>,
    ) -> moonutil::package::Link {
        moonutil::package::Link {
            extra: Default::default(),
            wasm: None,
            wasm_gc: None,
            js: None,
            native: Some(moonutil::package::NativeLinkConfig {
                extra: Default::default(),
                exports: None,
                cc: None,
                cc_flags: cc_flags.map(str::to_string),
                cc_link_flags: cc_link_flags.map(str::to_string),
                stub_cc: None,
                stub_cc_flags: None,
            }),
        }
    }

    fn assert_flags_after_objects_and_archives(args: &[String], expected_flags: &[&str]) {
        let flag_pos = args
            .windows(expected_flags.len())
            .position(|window| {
                window
                    .iter()
                    .map(String::as_str)
                    .eq(expected_flags.iter().copied())
            })
            .unwrap_or_else(|| {
                panic!("expected contiguous link flags {expected_flags:?} in {args:?}")
            });
        let last_input_pos = args
            .iter()
            .enumerate()
            .filter(|(_, arg)| {
                let path = Path::new(arg);
                matches!(
                    path.extension().and_then(|ext| ext.to_str()),
                    Some("o" | "obj" | "a" | "lib")
                ) && !arg.ends_with("libbacktrace.a")
            })
            .map(|(index, _)| index)
            .max()
            .unwrap_or_else(|| panic!("expected object/archive inputs in {args:?}"));
        assert!(
            flag_pos > last_input_pos,
            "transitive native-link-flags at index {flag_pos} must follow objects/archives (last at {last_input_pos}) in {args:?}"
        );
    }

    #[test]
    fn transitive_native_link_flags_preserve_order_multiplicity_and_locality() {
        use crate::{
            build_plan::BuildAction,
            intent::UserIntent,
            model::{NativeBackendMode, NativeLinkArg},
        };

        let module_source = ModuleSource::local_path(
            "test/native_flags"
                .parse::<ModuleName>()
                .expect("test module should parse"),
            PathBuf::from("."),
            DEFAULT_VERSION.clone(),
        )
        .expect("test module should have a valid version");
        let (modules, module) =
            ModuleDependencyGraph::only_one_module(module_source.clone(), moon_mod());
        let mut packages = DiscoverResult::default();
        packages.test_register_module(module, moon_mod());

        let mut lib_sqlite_pkg = package(module, &module_source, "lib_sqlite", false, false);
        lib_sqlite_pkg.c_stub_files = vec![PathBuf::from("lib_sqlite/sqlite_stub.c")];
        lib_sqlite_pkg.raw.native_link_flags =
            Some(vec!["-lsqlite3".to_string(), "-pthread".to_string()]);
        let lib_sqlite = packages.test_add_package(
            module,
            PackagePath::new("lib_sqlite").expect("package path should parse"),
            lib_sqlite_pkg,
        );

        let mut mid_lib_pkg = package(module, &module_source, "mid_lib", false, false);
        mid_lib_pkg.c_stub_files = vec![PathBuf::from("mid_lib/mid_stub.c")];
        mid_lib_pkg.raw.native_link_flags = Some(vec![
            "-Wl,--start-group".to_string(),
            "-la".to_string(),
            "-lb".to_string(),
            "-Wl,--end-group".to_string(),
            "-la".to_string(),
        ]);
        mid_lib_pkg.raw.link = Some(native_link_config(Some("-DMID_CC_LOCAL"), None));
        let mid_lib = packages.test_add_package(
            module,
            PackagePath::new("mid_lib").expect("package path should parse"),
            mid_lib_pkg,
        );

        let mut app_exe_pkg = package(module, &module_source, "app_exe", false, true);
        app_exe_pkg.raw.link = Some(native_link_config(Some("-DAPP_CC_LOCAL"), None));
        let app_exe = packages.test_add_package(
            module,
            PackagePath::new("app_exe").expect("package path should parse"),
            app_exe_pkg,
        );

        let test_harness_pkg = package(module, &module_source, "test_harness", false, false);
        let test_harness = packages.test_add_package(
            module,
            PackagePath::new("test_harness").expect("package path should parse"),
            test_harness_pkg,
        );

        let mut unrelated_pkg = package(module, &module_source, "unrelated_lib", false, false);
        unrelated_pkg.raw.native_link_flags = Some(vec!["-lunrelated".to_string()]);
        let unrelated_lib = packages.test_add_package(
            module,
            PackagePath::new("unrelated_lib").expect("package path should parse"),
            unrelated_pkg,
        );

        let mut relationship = PackageRelations::default();
        let lib_sqlite_src = lib_sqlite.build_target(TargetKind::Source);
        let lib_sqlite_bb = lib_sqlite.build_target(TargetKind::BlackboxTest);
        let mid_lib_src = mid_lib.build_target(TargetKind::Source);
        let app_exe_src = app_exe.build_target(TargetKind::Source);
        let harness_src = test_harness.build_target(TargetKind::Source);
        let harness_inline = test_harness.build_target(TargetKind::InlineTest);
        let harness_bb = test_harness.build_target(TargetKind::BlackboxTest);
        let unrelated_src = unrelated_lib.build_target(TargetKind::Source);

        relationship
            .dep_graph
            .add_edge(mid_lib_src, lib_sqlite_src, dep_edge("lib_sqlite"));
        relationship
            .dep_graph
            .add_edge(app_exe_src, mid_lib_src, dep_edge("mid_lib"));
        relationship
            .dep_graph
            .add_edge(harness_src, mid_lib_src, dep_edge("mid_lib"));
        relationship
            .dep_graph
            .add_edge(harness_inline, mid_lib_src, dep_edge("mid_lib"));
        relationship
            .dep_graph
            .add_edge(harness_bb, harness_src, dep_edge("test_harness"));
        relationship
            .dep_graph
            .add_edge(harness_bb, mid_lib_src, dep_edge("mid_lib"));
        relationship
            .dep_graph
            .add_edge(lib_sqlite_bb, lib_sqlite_src, dep_edge("lib_sqlite"));
        relationship.dep_graph.add_node(unrelated_src);

        let mut module_dirs = DirSyncResult::default();
        module_dirs.insert(module, PathBuf::from("."));
        let resolved = ResolvedProject {
            discovered: crate::resolve::DiscoveredProject {
                module_graph: modules,
                module_dirs,
                pkg_dirs: packages,
                enable_coverage: false,
            },
            package_relations: moonutil::target::TargetBackend::all()
                .iter()
                .map(|&b| (b, relationship.clone()))
                .collect(),
        };

        let expected_flags = [
            "-Wl,--start-group",
            "-la",
            "-lb",
            "-Wl,--end-group",
            "-la",
            "-lsqlite3",
            "-pthread",
        ];
        let expected_link_args: Vec<NativeLinkArg> = expected_flags
            .iter()
            .map(|flag| NativeLinkArg::Opaque((*flag).to_string()))
            .collect();

        // Building library packages with `native-link-flags` must never schedule
        // executable link actions.
        for lib_pkg in [lib_sqlite, unrelated_lib] {
            let mut artifacts = Vec::new();
            UserIntent::Build(lib_pkg).append_artifacts(
                &resolved,
                &mut artifacts,
                &UserLog::new(log::LevelFilter::Off),
                &InputDirective::default(),
                TargetBackend::Native,
            );
            assert_eq!(
                artifacts,
                vec![ArtifactKey::CoreIr {
                    package: lib_pkg,
                    target_kind: TargetKind::Source,
                }]
            );
            let backend = BackendConfig::Native {
                direct_object_candidate: None,
                collect_ref_cycle: false,
                allocator: moonutil::compiler_flags::NativeAllocator::System,
                compiler_paths: moonutil::compiler_flags::CompilerPaths::from_moon_dirs(),
            };
            let configuration =
                crate::BuildConfiguration::new(backend.target_backend(), OptLevel::Debug);
            let config = CompileConfig::new(
                configuration,
                backend,
                RunMode::Build,
                ArtifactPathResolver::new(
                    TargetLayout::new(
                        PathBuf::from("_build"),
                        TargetLayoutMode::Mono {
                            main_module: module_source.clone(),
                        },
                        configuration,
                        RunMode::Build,
                    ),
                    None,
                ),
            );
            let plan = build_plan(
                &resolved,
                &config,
                artifacts.into_iter(),
                &InputDirective::default(),
                None,
                &UserLog::new(log::LevelFilter::Off),
            )
            .expect("library build should plan");
            assert!(
                !plan.all_actions().any(|action| matches!(
                    action,
                    crate::build_plan::BuildPlanActionKey::Backend(BuildPlanNode::MakeExecutable(
                        _
                    ))
                )),
                "library package must not produce a MakeExecutable action"
            );
        }

        // Verify propagation on Generated-C Native, Direct-Object Native, and LLVM.
        let modes = [
            (
                BackendConfig::Native {
                    direct_object_candidate: None,
                    collect_ref_cycle: false,
                    allocator: moonutil::compiler_flags::NativeAllocator::System,
                    compiler_paths: moonutil::compiler_flags::CompilerPaths::from_moon_dirs(),
                },
                false,
            ),
            (
                BackendConfig::Native {
                    direct_object_candidate: Some(DirectObjectTarget::X86_64UnknownLinuxGnu),
                    collect_ref_cycle: false,
                    allocator: moonutil::compiler_flags::NativeAllocator::System,
                    compiler_paths: moonutil::compiler_flags::CompilerPaths::from_moon_dirs(),
                },
                true,
            ),
            (
                BackendConfig::Llvm {
                    allocator: moonutil::compiler_flags::NativeAllocator::System,
                    compiler_paths: moonutil::compiler_flags::CompilerPaths::from_moon_dirs(),
                },
                false,
            ),
        ];

        for (backend, direct_object_candidate) in modes {
            let configuration =
                crate::BuildConfiguration::new(backend.target_backend(), OptLevel::Debug);
            let config = CompileConfig::new(
                configuration,
                backend,
                RunMode::Build,
                ArtifactPathResolver::new(
                    TargetLayout::new(
                        PathBuf::from("_build"),
                        TargetLayoutMode::Mono {
                            main_module: module_source.clone(),
                        },
                        configuration,
                        RunMode::Build,
                    ),
                    None,
                ),
            );

            for (target, expected_own_cc_flags, expect_direct_object) in [
                (app_exe_src, vec!["-DAPP_CC_LOCAL".to_string()], false),
                (harness_inline, Vec::new(), direct_object_candidate),
                (harness_bb, Vec::new(), direct_object_candidate),
            ] {
                let artifact = ArtifactKey::Executable {
                    package: target.package,
                    target_kind: target.kind,
                };
                let plan = build_plan(
                    &resolved,
                    &config,
                    std::iter::once(artifact.clone()),
                    &InputDirective::default(),
                    None,
                    &UserLog::new(log::LevelFilter::Off),
                )
                .expect("native target should plan");

                if expect_direct_object {
                    assert!(
                        matches!(
                            plan.backend_plan().native_mode(),
                            NativeBackendMode::DirectObject(_)
                        ),
                        "transitive native-link-flags alone must not disable direct-object output"
                    );
                }

                let BuildAction::MakeExecutable { info, .. } = plan
                    .backend_plan()
                    .action(BuildPlanNode::MakeExecutable(target))
                else {
                    panic!("expected MakeExecutable action for {target:?}");
                };
                assert_eq!(info.link_args, expected_link_args);
                assert_eq!(info.native.cc_flags, expected_own_cc_flags);

                let execution_plan = lower_build_plan(&resolved, &plan, &config, &[])
                    .expect("native target should lower");
                let exe_action_id = execution_plan
                    .action_ids()
                    .find(|&id| {
                        execution_plan.action(id).outputs().iter().any(|out| {
                            execution_plan
                                .declared_output(out)
                                .and_then(|decl| decl.artifact())
                                == Some(&artifact)
                        })
                    })
                    .expect("execution plan should include MakeExecutable action");
                let exe_action = execution_plan.action(exe_action_id);
                assert!(
                    !exe_action.is_cache_eligible(),
                    "opaque transitive native-link-flags must opt out of global caching"
                );
                let args = exe_action.command().args();
                assert_flags_after_objects_and_archives(args, &expected_flags);
                assert!(!args.iter().any(|arg| arg == "-lunrelated"), "{args:?}");
                assert!(!args.iter().any(|arg| arg == "-DMID_CC_LOCAL"), "{args:?}");
                if target != app_exe_src {
                    assert!(!args.iter().any(|arg| arg == "-DAPP_CC_LOCAL"), "{args:?}");
                }
            }

            // A library's own blackbox test depends on its Source target, so it
            // must receive its `native-link-flags` exactly once (never duplicated).
            let bb_plan = build_plan(
                &resolved,
                &config,
                std::iter::once(ArtifactKey::Executable {
                    package: lib_sqlite,
                    target_kind: TargetKind::BlackboxTest,
                }),
                &InputDirective::default(),
                None,
                &UserLog::new(log::LevelFilter::Off),
            )
            .expect("lib_sqlite blackbox test should plan");
            let BuildAction::MakeExecutable { info, .. } = bb_plan
                .backend_plan()
                .action(BuildPlanNode::MakeExecutable(lib_sqlite_bb))
            else {
                panic!("expected MakeExecutable for lib_sqlite blackbox test");
            };
            assert_eq!(
                info.link_args,
                vec![
                    NativeLinkArg::Opaque("-lsqlite3".to_string()),
                    NativeLinkArg::Opaque("-pthread".to_string()),
                ]
            );
        }
    }

    #[test]
    fn transitive_native_link_flags_expand_build_vars_and_respect_diamond_order() {
        use std::collections::HashMap;

        use crate::{
            build_plan::BuildAction,
            model::NativeLinkArg,
            prebuild::{LinkConfig, ModulePrebuildOutput, PrebuildOutput},
        };

        let root_source = ModuleSource::local_path(
            "test/root"
                .parse::<ModuleName>()
                .expect("root module should parse"),
            PathBuf::from("."),
            DEFAULT_VERSION.clone(),
        )
        .expect("root module should have a valid version");
        let dep_source = ModuleSource::local_path(
            "vendor/sqlite"
                .parse::<ModuleName>()
                .expect("dep module should parse"),
            PathBuf::from("vendor/sqlite"),
            DEFAULT_VERSION.clone(),
        )
        .expect("dep module should have a valid version");
        let (mut modules, root_module) =
            ModuleDependencyGraph::only_one_module(root_source.clone(), moon_mod());
        let mut dep_mod = moon_mod();
        dep_mod.name = "vendor/sqlite".to_string();
        let dep_module = modules.add_module(dep_source.clone(), std::sync::Arc::new(dep_mod));

        let mut packages = DiscoverResult::default();
        packages.test_register_module(root_module, moon_mod());
        packages.test_register_module(dep_module, moon_mod());

        let mut base_pkg = package(dep_module, &dep_source, "base", false, false);
        base_pkg.raw.native_link_flags = Some(vec![
            "-L${build.SQLITE_LIB_DIR}".to_string(),
            "-lsqlite3".to_string(),
        ]);
        let lib_base = packages.test_add_package(
            dep_module,
            PackagePath::new("base").expect("package path should parse"),
            base_pkg,
        );

        let mut b_pkg = package(root_module, &root_source, "lib_b", false, false);
        b_pkg.raw.native_link_flags = Some(vec!["-lb".to_string()]);
        let lib_b = packages.test_add_package(
            root_module,
            PackagePath::new("lib_b").expect("package path should parse"),
            b_pkg,
        );

        let mut c_pkg = package(root_module, &root_source, "lib_c", false, false);
        c_pkg.raw.native_link_flags = Some(vec!["-lc".to_string()]);
        let lib_c = packages.test_add_package(
            root_module,
            PackagePath::new("lib_c").expect("package path should parse"),
            c_pkg,
        );

        let mut app_pkg = package(root_module, &root_source, "app", false, true);
        app_pkg.raw.link = Some(native_link_config(None, Some("-lapp_cc")));
        app_pkg.raw.native_link_flags = Some(vec!["-lapp_native".to_string()]);
        let app = packages.test_add_package(
            root_module,
            PackagePath::new("app").expect("package path should parse"),
            app_pkg,
        );

        let mut empty_app_pkg = package(root_module, &root_source, "empty_app", false, true);
        empty_app_pkg.raw.native_link_flags = Some(Vec::new());
        let empty_app = packages.test_add_package(
            root_module,
            PackagePath::new("empty_app").expect("package path should parse"),
            empty_app_pkg,
        );

        let mut relationship = PackageRelations::default();
        let base_src = lib_base.build_target(TargetKind::Source);
        let b_src = lib_b.build_target(TargetKind::Source);
        let c_src = lib_c.build_target(TargetKind::Source);
        let app_src = app.build_target(TargetKind::Source);
        let empty_src = empty_app.build_target(TargetKind::Source);
        relationship
            .dep_graph
            .add_edge(b_src, base_src, dep_edge("base"));
        relationship
            .dep_graph
            .add_edge(c_src, base_src, dep_edge("base"));
        relationship
            .dep_graph
            .add_edge(app_src, b_src, dep_edge("lib_b"));
        relationship
            .dep_graph
            .add_edge(app_src, c_src, dep_edge("lib_c"));
        relationship.dep_graph.add_node(empty_src);

        let mut module_dirs = DirSyncResult::default();
        module_dirs.insert(root_module, PathBuf::from("."));
        module_dirs.insert(dep_module, PathBuf::from("vendor/sqlite"));
        let resolved = ResolvedProject {
            discovered: crate::resolve::DiscoveredProject {
                module_graph: modules,
                module_dirs,
                pkg_dirs: packages,
                enable_coverage: false,
            },
            package_relations: moonutil::target::TargetBackend::all()
                .iter()
                .map(|&b| (b, relationship.clone()))
                .collect(),
        };

        let prebuild = PrebuildOutput {
            module_outputs: HashMap::from([(
                dep_module,
                ModulePrebuildOutput {
                    rerun_if: Vec::new(),
                    vars: HashMap::from([(
                        "SQLITE_LIB_DIR".to_string(),
                        "/opt/my sqlite/lib".to_string(),
                    )]),
                },
            )]),
            package_configs: HashMap::from([(
                app,
                LinkConfig {
                    package: "test/root/app".to_string(),
                    link_flags: None,
                    link_libs: vec!["prebuild_tail".to_string()],
                    link_search_paths: Vec::new(),
                },
            )]),
        };

        let backend = BackendConfig::Native {
            direct_object_candidate: None,
            collect_ref_cycle: false,
            allocator: moonutil::compiler_flags::NativeAllocator::System,
            compiler_paths: moonutil::compiler_flags::CompilerPaths::from_moon_dirs(),
        };
        let configuration =
            crate::BuildConfiguration::new(backend.target_backend(), OptLevel::Debug);
        let config = CompileConfig::new(
            configuration,
            backend,
            RunMode::Build,
            ArtifactPathResolver::new(
                TargetLayout::new(
                    PathBuf::from("_build"),
                    TargetLayoutMode::Mono {
                        main_module: root_source,
                    },
                    configuration,
                    RunMode::Build,
                ),
                None,
            ),
        );

        let plan = build_plan(
            &resolved,
            &config,
            std::iter::once(ArtifactKey::Executable {
                package: app,
                target_kind: TargetKind::Source,
            }),
            &InputDirective::default(),
            Some(&prebuild),
            &UserLog::new(log::LevelFilter::Off),
        )
        .expect("diamond native app should plan");
        let BuildAction::MakeExecutable { info, .. } = plan
            .backend_plan()
            .action(BuildPlanNode::MakeExecutable(app_src))
        else {
            panic!("expected MakeExecutable for app");
        };
        assert_eq!(
            info.link_args,
            vec![
                NativeLinkArg::Opaque("-lapp_cc".to_string()),
                NativeLinkArg::Opaque("-lapp_native".to_string()),
                NativeLinkArg::Opaque("-lc".to_string()),
                NativeLinkArg::Opaque("-lb".to_string()),
                NativeLinkArg::Opaque("-L/opt/my sqlite/lib".to_string()),
                NativeLinkArg::Opaque("-lsqlite3".to_string()),
                NativeLinkArg::Library("prebuild_tail".to_string()),
            ]
        );

        let empty_artifact = ArtifactKey::Executable {
            package: empty_app,
            target_kind: TargetKind::Source,
        };
        let empty_plan = build_plan(
            &resolved,
            &config,
            std::iter::once(empty_artifact.clone()),
            &InputDirective::default(),
            None,
            &UserLog::new(log::LevelFilter::Off),
        )
        .expect("empty native-link-flags app should plan");
        let empty_exec = lower_build_plan(&resolved, &empty_plan, &config, &[])
            .expect("empty native-link-flags app should lower");
        let empty_exe_id = empty_exec
            .action_ids()
            .find(|&id| {
                empty_exec.action(id).outputs().iter().any(|out| {
                    empty_exec
                        .declared_output(out)
                        .and_then(|decl| decl.artifact())
                        == Some(&empty_artifact)
                })
            })
            .expect("execution plan should include empty_app MakeExecutable action");
        assert!(
            empty_exec.action(empty_exe_id).is_cache_eligible(),
            "empty native-link-flags list must keep MakeExecutable cache-eligible"
        );
    }
}
