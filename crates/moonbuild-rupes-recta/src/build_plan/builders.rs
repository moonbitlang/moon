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

//! Individual build methods for different node types.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet, hash_map::Entry},
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use crate::RunMode;
use indexmap::{IndexSet, set::MutableValues};
use moonutil::{
    compiler_flags::{self, Toolchain, ToolchainSource},
    cond_expr::OptLevel,
    constants::{
        MBTI_USER_WRITTEN, MOD_DIR, PKG_DIR, PackageSourceFileKind, is_moon_mod, is_moon_pkg,
        package_source_file_kind,
    },
    manifest::{ManifestString, MoonMod, MoonModRule},
    package::{MoonPkgGenerate, SupportedTargetsDeclKind},
    resolution::ModuleId,
    scripts::{IgnoredMoonScript, is_moon_script_ignored},
    target::TargetBackend,
    toolchain,
};
use regex::Regex;
use relative_path::PathExt;
use tracing::{Level, debug, instrument, trace, warn};

use crate::{
    build_plan::PrebuildInfo,
    cond_comp,
    discover::{DiscoveredPackage, resolve_prebuild_path},
    model::{
        BackendConfig, BuildPlanNode, BuildTarget, CCOptLevel, DebugSymbols, DirectObjectTarget,
        NativeBackendMode, NativeLinkArg, OperatingSystem, PackageId, TargetKind, WasmObject,
    },
    pkg_name::PackageFQNWithSource,
    special_cases::WASM_ERROR_TABLE_PACKAGES,
};

use super::{
    BuildCStubsInfo, BuildPlanConstructError, BuildPlanWarning, BuildRuntimeInfo, BuildTargetInfo,
    ForeignLibraryInfo, LinkCoreInfo, MakeExecutableInfo, PackageNativeConfig, PackagePrebuildKey,
    WasmLibraryInput, WasmLinkInfo, WasmMemory,
    artifact::{ArtifactKey, package_file_key, runtime_source_key},
    constructor::{BuildPlanConstructor, NativeToolchainRole, PackageFileSet},
};

static BUILD_VAR_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$\{build\.([a-zA-Z0-9_]+)\}").expect("invalid build var regex"));
const PROOF_ENABLED_WARN_SUPPRESSIONS: &str = "-1-2-3-29";

impl WasmMemory {
    fn validate<'a>(
        &self,
        backend: TargetBackend,
        mut raw_flags: impl Iterator<Item = &'a str>,
    ) -> Result<(), String> {
        let Some(limits) = &self.limits else {
            // moonc silently emits unshared memory without a maximum. A
            // whole-program link can supply it through raw linker options.
            if self.shared
                && !raw_flags.any(|flag| {
                    flag == "-memory-limits-max" || flag.starts_with("-memory-limits-max=")
                })
            {
                return Err(
                    "shared-memory requires a maximum page count in memory-limits.max".into(),
                );
            }
            return Ok(());
        };
        if limits.min > limits.max {
            return Err(format!(
                "memory-limits.min ({}) exceeds memory-limits.max ({})",
                limits.min, limits.max
            ));
        }
        // Both backends use wasm32 addresses and 64 KiB pages.
        const PAGE_SIZE: u32 = 65536;
        const MAX_PAGES: u32 = u32::MAX / PAGE_SIZE + 1;
        if limits.max > MAX_PAGES {
            return Err(format!(
                "memory-limits.max ({}) exceeds the wasm32 limit of {MAX_PAGES} pages",
                limits.max
            ));
        }
        // wasm1 needs room for runtime data after the reserved prefix.
        // Only the linker knows the exact size of the program's data.
        if backend == TargetBackend::Wasm {
            let start = self.heap_start_address.unwrap_or(0);
            if start / PAGE_SIZE >= limits.max {
                return Err(format!(
                    "memory-limits.max ({} pages) leaves no room for data at heap-start-address {start}",
                    limits.max
                ));
            }
        }
        Ok(())
    }
}

fn should_generate_llvm_dsym(debug_symbols: bool, os: OperatingSystem) -> bool {
    debug_symbols && os == OperatingSystem::MacOS
}

fn should_generate_direct_native_dsym(
    target: DirectObjectTarget,
    source_info: bool,
    toolchain: &Toolchain,
) -> bool {
    source_info
        && target == DirectObjectTarget::Aarch64AppleDarwin
        && toolchain.cc().targets_apple_darwin()
}

impl<'a> BuildPlanConstructor<'a> {
    /// Resolve compiler bindings for the requested Native/LLVM actions before
    /// choosing payloads. The result records each consumer's role independently
    /// of the compiler request; later action builders do not resolve compilers.
    pub(super) fn resolve_native_toolchains(
        &self,
        requested: &[ArtifactKey],
    ) -> Result<HashMap<NativeToolchainRole, Toolchain>, BuildPlanConstructError> {
        use NativeToolchainRole::{CStubs, Program, Runtime};

        debug_assert!(self.config.configuration().backend.is_native());
        let mut roles = IndexSet::new();
        for artifact in requested {
            let target = match *artifact {
                ArtifactKey::Executable {
                    package,
                    target_kind,
                } => package.build_target(target_kind),
                ArtifactKey::ForeignLibrary { package } => package.build_target(TargetKind::Source),
                ArtifactKey::CStubObject { package, .. }
                | ArtifactKey::CStubLibrary { package } => {
                    roles.insert(CStubs(package));
                    continue;
                }
                ArtifactKey::GeneratedCObject { package, .. } => {
                    roles.insert(Program(package));
                    continue;
                }
                ArtifactKey::RuntimeObject { .. } | ArtifactKey::RuntimeLibrary => {
                    roles.insert(Runtime);
                    continue;
                }
                _ => continue,
            };
            roles.insert(Runtime);
            roles.insert(Program(target.package));
            let (_, stubs) = self.dfs_link_core_sources(target)?;
            roles.extend(stubs.into_iter().map(CStubs));
        }

        // Metadata-only requests such as test --outline need no native toolchain.
        if roles.is_empty() {
            return Ok(HashMap::new());
        }
        // TODO: Receive captured toolchain candidates and environment inputs
        // once native toolchain discovery moves to command orchestration.
        let global_compiler = compiler_flags::global_compiler()
            .map_err(BuildPlanConstructError::InvalidNativeCompiler)?;
        if self.config.action() == RunMode::Test
            && matches!(self.config.backend(), BackendConfig::Native { .. })
            && let Some(target_os) = global_compiler.and_then(|compiler| compiler.target_os())
            && target_os != std::env::consts::OS
        {
            return Err(BuildPlanConstructError::NativeTestOsMismatch {
                target_os: target_os.to_owned(),
                host_os: std::env::consts::OS,
            });
        }
        let env_cc = global_compiler.map(|compiler| compiler.cc());

        // Deduplicate probes within this resolution only. The returned bindings
        // retain roles even when several consumers select the same compiler.
        let mut cache = HashMap::<Option<String>, Toolchain>::new();
        roles
            .into_iter()
            .map(|role| {
                let request = match (env_cc, role) {
                    (Some(_), _) | (_, Runtime) => None,
                    (None, Program(package) | CStubs(package)) => {
                        let pkg = self.input.pkg_dirs.get_package(package);
                        pkg.raw
                            .link
                            .as_ref()
                            .and_then(|link| link.native.as_ref())
                            .and_then(|native| {
                                if matches!(role, Program(_)) {
                                    native.cc.as_ref()
                                } else {
                                    native.stub_cc.as_ref()
                                }
                            })
                            .map(|cc| {
                                self.replace_build_vars(package, pkg.module, cc)
                                    .into_owned()
                            })
                    }
                };
                let toolchain = match cache.entry(request) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => {
                        let toolchain = compiler_flags::effective_native_toolchain(
                            env_cc,
                            entry.key().as_deref(),
                        )
                        .map_err(|error| match role {
                            Runtime => BuildPlanConstructError::FailedToSetRuntimeCC(error),
                            Program(package) => BuildPlanConstructError::FailedToSetCC(
                                error,
                                self.input.pkg_dirs.fqn(package).clone().into(),
                            ),
                            CStubs(package) => BuildPlanConstructError::FailedToSetStubCC(
                                error,
                                self.input.pkg_dirs.fqn(package).clone().into(),
                            ),
                        })?;
                        entry.insert(toolchain)
                    }
                };
                Ok((role, toolchain.clone()))
            })
            .collect()
    }

    pub(super) fn warn_moon_cc_overrides(&mut self) {
        if !self.config.configuration().backend.is_native() {
            return;
        }

        for (package, pkg) in self.input.pkg_dirs.all_packages(true) {
            let Some(native) = pkg.raw.link.as_ref().and_then(|link| link.native.as_ref()) else {
                continue;
            };
            let cc_overridden = native.cc.is_some()
                && self
                    .res
                    .backend
                    .make_executable_info
                    .iter()
                    .any(|(target, info)| {
                        target.package == package
                            && info.native.effective_native_toolchain.source()
                                == ToolchainSource::EnvOverride
                    });
            let stub_cc_overridden = native.stub_cc.is_some()
                && self
                    .res
                    .backend
                    .c_stubs_info
                    .get(&package)
                    .is_some_and(|info| {
                        info.effective_native_toolchain.source() == ToolchainSource::EnvOverride
                    });
            if cc_overridden || stub_cc_overridden {
                self.warnings
                    .push(BuildPlanWarning::NativeCompilerOverride {
                        package,
                        cc: cc_overridden,
                        stub_cc: stub_cc_overridden,
                    });
            }
        }
    }

    fn module_prebuild_vars(&self, module: ModuleId) -> Option<&HashMap<String, String>> {
        self.prebuild_config
            .and_then(|cfg| cfg.module_outputs.get(&module))
            .map(|output| &output.vars)
    }

    fn replace_build_vars<'s>(
        &self,
        package: PackageId,
        module: ModuleId,
        value: &'s str,
    ) -> Cow<'s, str> {
        let Some(vars) = self.module_prebuild_vars(module) else {
            return Cow::Borrowed(value);
        };
        if vars.is_empty() {
            return Cow::Borrowed(value);
        }
        BUILD_VAR_REGEX.replace_all(value, |caps: &regex::Captures| {
            vars.get(caps.get(1).expect("build var regex has capture").as_str())
                .map(|s| s.as_str())
                .unwrap_or_else(|| {
                    let m_name = self.input.module_graph.module_source(module);
                    let pkg_name = &self.input.pkg_dirs.get_package(package).fqn;
                    warn!(
                        "Build variable {} required in {} but not found in \
                        prebuild config output of module {}, \
                         replacing with empty string",
                        &caps[1], pkg_name, m_name
                    );

                    ""
                })
        })
    }

    /// Plan all package-level file generation needed by this backend plan.
    ///
    /// According to the semantics, only local packages require package-level
    /// prebuild to run. Remote packages should already contain their outputs.
    fn plan_package_prebuild(&mut self, pkg_id: PackageId) -> Result<(), BuildPlanConstructError> {
        let pkg = self.input.pkg_dirs.get_package(pkg_id);
        if !self.input.local_modules().contains(&pkg.module) {
            return Ok(());
        }

        let custom_rules = pkg.raw.pre_build.as_deref().unwrap_or_default();

        if !is_moon_script_ignored(IgnoredMoonScript::Prebuild) {
            let custom_actions = custom_rules
                .iter()
                .enumerate()
                .filter_map(|(index, command)| {
                    let key = PackagePrebuildKey {
                        package: pkg_id,
                        declaration_index: index as u32,
                    };
                    if self.res.package_prebuild.contains_key(&key) {
                        None
                    } else {
                        Some(
                            self.resolve_custom_prebuild(pkg_id, command)
                                .map(|info| (index as u32, info)),
                        )
                    }
                })
                .collect::<Result<Vec<_>, _>>()?;
            for (index, info) in custom_actions {
                self.res.package_prebuild.insert_custom(pkg_id, index, info);
            }
        }

        Ok(())
    }

    fn check_backend_compatibility_for_dep(
        &mut self,
        importer_target: BuildTarget,
        dep: BuildTarget,
    ) -> Result<(), BuildPlanConstructError> {
        let selected_backend = self.config.configuration().backend;
        let importer_pkg = self.input.pkg_dirs.get_package(importer_target.package);
        let dependency_pkg = self.input.pkg_dirs.get_package(dep.package);

        if importer_pkg.single_file_source_kind.is_none()
            && importer_pkg.supported_targets_decl == SupportedTargetsDeclKind::Omitted
            && importer_target.package != dep.package
            && dependency_pkg.supported_targets_decl != SupportedTargetsDeclKind::Omitted
            && self
                .input
                .module_graph
                .is_project_owned(importer_pkg.module)
            && self
                .warned_missing_supported_targets
                .insert(importer_target.package)
        {
            self.warnings
                .push(BuildPlanWarning::MissingSupportedTargets {
                    package: importer_target.package,
                    dependency: dep.package,
                });
        }

        if !self.rel.unsupported_targets.contains(&dep) {
            return Ok(());
        }

        Err(BuildPlanConstructError::BackendIncompatibleDependency {
            backend: selected_backend,
            importer: importer_pkg.fqn.to_string(),
            dependency: dependency_pkg.fqn.to_string(),
            path: format!("{} -> {}", importer_pkg.fqn, dependency_pkg.fqn),
        })
    }

    /// Validate backend compatibility for a dependency edge that needs `.mi`.
    ///
    /// Callers choose policy (hard error vs warning+skip) before mutating the graph.
    ///
    /// Note: This mirrors the stdlib short-circuit used by the artifact helpers.
    /// When prebuilt stdlib is selected, its deps are not planned and should
    /// not be backend-checked here either.
    fn check_backend_compatibility_for_mi_dep(
        &mut self,
        node: BuildPlanNode,
        dep: BuildTarget,
    ) -> Result<(), BuildPlanConstructError> {
        if self
            .config
            .artifact_paths()
            .uses_prebuilt_stdlib(self.input.pkg_dirs.get_package(dep.package))
        {
            return Ok(());
        }

        let importer_target = match node {
            BuildPlanNode::BuildVirtual(pkg) => Some(pkg.build_target(TargetKind::Source)),
            _ => node.extract_target(),
        };

        if let Some(importer_target) = importer_target {
            self.check_backend_compatibility_for_dep(importer_target, dep)?;
        }

        Ok(())
    }

    /// Provide the interface surface the compiler expects from a bundled core.
    /// Outside core, `moonc` preloads builtin-type extension packages through
    /// `all_pkgs.json`, independently of declared imports. Build the supported
    /// interface set instead of duplicating that compiler-owned package list.
    /// These are artifact requirements, not imports or additional link roots.
    fn require_unbundled_stdlib_interfaces(&mut self, node: BuildPlanNode, package: PackageId) {
        if self.input.pkg_dirs.is_stdlib_package(package)
            || self.config.artifact_paths().stdlib_dir().is_some()
        {
            return;
        }
        let Some(stdlib) = self.input.module_graph.stdlib() else {
            return;
        };
        let backend = self.config.configuration().backend;
        for &id in self
            .input
            .pkg_dirs
            .packages_for_module(stdlib)
            .expect("injected stdlib must have discovered packages")
            .values()
        {
            let pkg = self.input.pkg_dirs.get_package(id);
            if pkg.is_virtual_impl() || !pkg.effective_supported_targets.contains(&backend) {
                continue;
            }
            let dep = id.build_target(TargetKind::Source);
            match node {
                BuildPlanNode::Check(_) | BuildPlanNode::EmitProof(_) => {
                    self.require_check_mi_of_dep(node, dep);
                }
                BuildPlanNode::BuildCore(_) => self.require_build_mi_of_dep(node, dep),
                BuildPlanNode::BuildVirtual(_) => match self.config.action() {
                    RunMode::Check | RunMode::Prove => self.require_check_mi_of_dep(node, dep),
                    _ => self.require_build_mi_of_dep(node, dep),
                },
                _ => unreachable!("only compiler actions consume the stdlib interface set"),
            }
        }
    }

    fn require_check_mi_of_dep(&mut self, node: BuildPlanNode, dep: BuildTarget) {
        if self
            .config
            .artifact_paths()
            .uses_prebuilt_stdlib(self.input.pkg_dirs.get_package(dep.package))
        {
            return;
        }

        let pkg_info = self.input.pkg_dirs.get_package(dep.package);
        let artifact = if pkg_info.is_virtual() {
            ArtifactKey::VirtualContractMi {
                package: dep.package,
            }
        } else {
            ArtifactKey::CheckMi {
                package: dep.package,
                target_kind: dep.kind,
            }
        };
        self.require_artifact(node, artifact);
    }

    fn require_build_mi_of_dep(&mut self, node: BuildPlanNode, dep: BuildTarget) {
        if self
            .config
            .artifact_paths()
            .uses_prebuilt_stdlib(self.input.pkg_dirs.get_package(dep.package))
        {
            return;
        }

        let pkg_info = self.input.pkg_dirs.get_package(dep.package);
        let artifact = if pkg_info.is_virtual() {
            ArtifactKey::VirtualContractMi {
                package: dep.package,
            }
        } else {
            ArtifactKey::BuildMi {
                package: dep.package,
                target_kind: dep.kind,
            }
        };
        self.require_artifact(node, artifact);
    }

    fn require_build_outputs_of_dep(&mut self, node: BuildPlanNode, dep: BuildTarget) {
        if self
            .config
            .artifact_paths()
            .uses_prebuilt_stdlib(self.input.pkg_dirs.get_package(dep.package))
        {
            return;
        }

        let pkg_info = self.input.pkg_dirs.get_package(dep.package);
        if pkg_info.is_virtual() {
            self.require_artifact(
                node,
                ArtifactKey::VirtualContractMi {
                    package: dep.package,
                },
            );
            return;
        }

        self.require_artifact(
            node,
            ArtifactKey::BuildMi {
                package: dep.package,
                target_kind: dep.kind,
            },
        );
        self.require_artifact(
            node,
            ArtifactKey::CoreIr {
                package: dep.package,
                target_kind: dep.kind,
            },
        );
    }

    /// Specify a need on the proof artifacts of a dependency.
    ///
    /// Dependency proofs stay modular: dependents only require the dependency's
    /// proof surface (`.mi` + `.mlw`), prepared by `EmitProof`.
    fn need_proof_of_dep(&mut self, node: BuildPlanNode, dep: BuildTarget) {
        // Keep injected core outside the per-package proof graph. An unbundled
        // core needs ordinary interfaces, not separate WhyML modules.
        if self.input.pkg_dirs.is_stdlib_package(dep.package) {
            self.require_check_mi_of_dep(node, dep);
            return;
        }

        self.require_artifact(
            node,
            ArtifactKey::ProofMi {
                package: dep.package,
                target_kind: dep.kind,
            },
        );
        self.require_artifact(
            node,
            ArtifactKey::ProofWhyml {
                package: dep.package,
                target_kind: dep.kind,
            },
        );
    }

    fn need_virtual_if_necessary(
        &mut self,
        pkg: &DiscoveredPackage,
        node: BuildPlanNode,
        target: BuildTarget,
    ) {
        // If the given target is a virtual package with default implementation,
        // we need to build its interface first. Prebuilt stdlib contracts
        // remain external to this plan.
        if pkg.is_virtual() && !self.config.artifact_paths().uses_prebuilt_stdlib(pkg) {
            self.require_artifact(
                node,
                ArtifactKey::VirtualContractMi {
                    package: target.package,
                },
            );
        }

        // If the given target implements a virtual package, we need to build
        // the virtual package's interface first, unless that contract comes
        // from the prebuilt stdlib.
        if let Some(vpkg_id) = self.rel.virt_impl.get(target.package)
            && !self
                .config
                .artifact_paths()
                .uses_prebuilt_stdlib(self.input.pkg_dirs.get_package(*vpkg_id))
        {
            self.require_artifact(node, ArtifactKey::VirtualContractMi { package: *vpkg_id });
        }
    }

    /// Transitive dependencies reachable in `dep_graph` beyond `direct_deps`
    /// (excluding `target` itself and prebuilt stdlib packages).
    ///
    /// `moonc` reads indirect `.mi` interfaces via `all_pkgs.json` even when an
    /// intermediate package's own `.mi` is unchanged (for example, `c -> b -> a`
    /// where `a` renames a field of a type exposed by `b`). Tracking the
    /// reachable `.mi` closure ensures incremental build actions re-run whenever
    /// any transitive interface changes.
    fn transitive_mi_deps(
        &self,
        target: BuildTarget,
        direct_deps: &[BuildTarget],
    ) -> Vec<BuildTarget> {
        let mut visited: HashSet<BuildTarget> = HashSet::with_capacity(direct_deps.len() + 1);
        visited.insert(target);
        let mut stack = Vec::new();
        for &dep in direct_deps {
            visited.insert(dep);
            if !self
                .config
                .artifact_paths()
                .uses_prebuilt_stdlib(self.input.pkg_dirs.get_package(dep.package))
            {
                stack.extend(
                    self.rel
                        .dep_graph
                        .neighbors_directed(dep, petgraph::Direction::Outgoing),
                );
            }
        }
        let mut transitive = Vec::new();
        while let Some(dep) = stack.pop() {
            if !visited.insert(dep) {
                continue;
            }
            if self
                .config
                .artifact_paths()
                .uses_prebuilt_stdlib(self.input.pkg_dirs.get_package(dep.package))
            {
                continue;
            }
            transitive.push(dep);
            stack.extend(
                self.rel
                    .dep_graph
                    .neighbors_directed(dep, petgraph::Direction::Outgoing),
            );
        }
        transitive
    }

    fn require_proof_mi_of_dep(&mut self, node: BuildPlanNode, dep: BuildTarget) {
        let pkg_info = self.input.pkg_dirs.get_package(dep.package);
        if self.config.artifact_paths().uses_prebuilt_stdlib(pkg_info) {
            return;
        }
        if self.input.pkg_dirs.is_stdlib_package(dep.package) {
            self.require_check_mi_of_dep(node, dep);
            return;
        }
        let artifact = if pkg_info.is_virtual() {
            ArtifactKey::VirtualContractMi {
                package: dep.package,
            }
        } else {
            ArtifactKey::ProofMi {
                package: dep.package,
                target_kind: dep.kind,
            }
        };
        self.require_artifact(node, artifact);
    }

    pub(crate) fn build_proof_node(
        &mut self,
        node: BuildPlanNode,
        target: BuildTarget,
    ) -> Result<(), BuildPlanConstructError> {
        let pkg = self.input.pkg_dirs.get_package(target.package);

        assert!(
            pkg.has_implementation(),
            "Building proof for a virtual package without implementation should use the \
            `BuildVirtual` action instead"
        );

        self.need_node(node);
        self.require_unbundled_stdlib_interfaces(node, target.package);
        let direct_deps: Vec<BuildTarget> = self
            .rel
            .dep_graph
            .neighbors_directed(target, petgraph::Direction::Outgoing)
            .collect();
        for &dep in &direct_deps {
            self.check_backend_compatibility_for_mi_dep(node, dep)?;
            self.need_proof_of_dep(node, dep);
        }
        for dep in self.transitive_mi_deps(target, &direct_deps) {
            if !self.rel.unsupported_targets.contains(&dep) {
                self.require_proof_mi_of_dep(node, dep);
            }
        }

        self.plan_package_prebuild(target.package)?;
        self.need_virtual_if_necessary(pkg, node, target);
        self.populate_target_info(target);
        self.resolved_node(node);

        Ok(())
    }

    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_check(
        &mut self,
        node: BuildPlanNode,
        target: BuildTarget,
    ) -> Result<(), BuildPlanConstructError> {
        let pkg = self.input.pkg_dirs.get_package(target.package);

        assert!(
            pkg.has_implementation(),
            "Checking a virtual package without implementation should use the \
            `BuildVirtual` action instead"
        );

        self.need_node(node);
        self.require_unbundled_stdlib_interfaces(node, target.package);
        // Check depends on `.mi` of all direct and transitive dependencies,
        // because `moonc` reads indirect interfaces via `all_pkgs.json` even
        // when an intermediate package's `.mi` does not change.
        let direct_deps: Vec<BuildTarget> = self
            .rel
            .dep_graph
            .neighbors_directed(target, petgraph::Direction::Outgoing)
            .collect();
        for &dep in &direct_deps {
            self.check_backend_compatibility_for_mi_dep(node, dep)?;
            self.require_check_mi_of_dep(node, dep);
        }
        for dep in self.transitive_mi_deps(target, &direct_deps) {
            if !self.rel.unsupported_targets.contains(&dep) {
                self.require_check_mi_of_dep(node, dep);
            }
        }

        self.plan_package_prebuild(target.package)?;

        self.need_virtual_if_necessary(pkg, node, target);
        self.populate_target_info(target);

        self.resolved_node(node);

        Ok(())
    }

    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_build(
        &mut self,
        node: BuildPlanNode,
        target: BuildTarget,
    ) -> Result<(), BuildPlanConstructError> {
        let pkg = self.input.pkg_dirs.get_package(target.package);

        assert!(
            pkg.has_implementation(),
            "Building a virtual package without implementation should use the \
            `BuildVirtual` action instead"
        );

        // Build consumes `.mi` compiler inputs from all direct and transitive
        // dependencies. It also tracks direct dependency `.core` artifacts in
        // n2 so implementation changes in dependencies dirty downstream
        // build-package actions.
        self.need_node(node);
        self.require_unbundled_stdlib_interfaces(node, target.package);
        let direct_deps: Vec<BuildTarget> = self
            .rel
            .dep_graph
            .neighbors_directed(target, petgraph::Direction::Outgoing)
            .collect();
        for &dep in &direct_deps {
            self.check_backend_compatibility_for_mi_dep(node, dep)?;
            self.require_build_outputs_of_dep(node, dep);
        }
        for dep in self.transitive_mi_deps(target, &direct_deps) {
            if !self.rel.unsupported_targets.contains(&dep) {
                self.require_build_mi_of_dep(node, dep);
            }
        }

        // If the given target is a test, we will also need to generate the test driver.
        if target.kind.is_test() {
            self.require_artifact(
                node,
                ArtifactKey::GeneratedTestDriver {
                    package: target.package,
                    target_kind: target.kind,
                },
            );
        }

        self.need_virtual_if_necessary(pkg, node, target);

        self.plan_package_prebuild(target.package)?;

        self.populate_target_info(target);
        self.resolved_node(node);

        Ok(())
    }

    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_gen_test_info(
        &mut self,
        node: BuildPlanNode,
        target: BuildTarget,
    ) -> Result<(), BuildPlanConstructError> {
        self.need_node(node);

        self.plan_package_prebuild(target.package)?;
        self.populate_target_info(target);
        self.resolved_node(node);
        Ok(())
    }

    fn package_file_set(&mut self, package: PackageId) -> &PackageFileSet {
        if !self.package_file_sets.contains_key(&package) {
            let file_set = self.collect_package_file_set(package);
            self.package_file_sets.insert(package, file_set);
        }
        self.package_file_sets
            .get(&package)
            .expect("package file set should be cached after collection")
    }

    #[instrument(level = Level::DEBUG, skip(self))]
    fn collect_package_file_set(&self, package: PackageId) -> PackageFileSet {
        use crate::cond_comp::FileTestKind::*;

        let pkg = self.input.pkg_dirs.get_package(package);

        // `.mbtx` is interpreted as a standalone source during resolution. It
        // is not a package source filename, so it does not participate in
        // package conditional-compilation or test-file classification.
        let is_mbtx_single_file = pkg.is_mbtx_single_file();
        let source_files_for_classification = if is_mbtx_single_file {
            &[][..]
        } else {
            pkg.source_files.as_slice()
        };
        let mut planned_prebuild_outputs = self
            .res
            .package_prebuild
            .output_paths(package)
            .cloned()
            .collect::<IndexSet<_>>();

        let mut generated_sources = Vec::new();
        let mut mbt_md_files = pkg.mbt_md_files.iter().cloned().collect::<IndexSet<_>>();
        let mut mbtp_files = pkg.mbtp_files.iter().cloned().collect::<IndexSet<_>>();
        for output in planned_prebuild_outputs.drain(..) {
            let Some(kind) = output
                .file_name()
                .and_then(OsStr::to_str)
                .and_then(package_source_file_kind)
            else {
                continue;
            };
            match kind {
                PackageSourceFileKind::Mbt => {
                    generated_sources.push(output);
                }
                PackageSourceFileKind::MbtMd => {
                    mbt_md_files.insert(output);
                }
                PackageSourceFileKind::Mbtp => {
                    mbtp_files.insert(output);
                }
            }
        }

        let source_iter = source_files_for_classification
            .iter()
            .map(|x| Cow::Borrowed(x.as_path()))
            .chain(generated_sources.into_iter().map(Cow::Owned));

        let mut no_test_files = IndexSet::new();
        let mut whitebox_files = IndexSet::new();
        let mut blackbox_files = IndexSet::new();

        if is_mbtx_single_file {
            no_test_files.extend(pkg.source_files.iter().cloned());
        }

        let _classify_span = tracing::debug_span!("classifying_package_files").entered();
        for (file, file_kind) in cond_comp::classify_files(
            &pkg.raw,
            source_iter,
            self.config.configuration().profile,
            self.config.configuration().backend,
        ) {
            match file_kind {
                NoTest => no_test_files.insert(file.into_owned()),
                Whitebox => whitebox_files.insert(file.into_owned()),
                Blackbox => blackbox_files.insert(file.into_owned()),
            };
        }
        drop(_classify_span);

        // Discovery sorts authored paths, but generated outputs are appended in
        // declaration order during File Interpretation. Sort the final Build
        // Target Projection so compiler arguments and n2 inputs are stable.
        let _sort_span = tracing::debug_span!("sorting_package_files").entered();
        // `.mbt.md` is always a blackbox regular input. At this point authored
        // and generated paths have the same Build Target Projection semantics.
        blackbox_files.extend(mbt_md_files);
        no_test_files.sort();
        whitebox_files.sort();
        blackbox_files.sort();
        mbtp_files.sort();
        drop(_sort_span);

        PackageFileSet {
            no_test_files: no_test_files.into_iter().collect(),
            whitebox_files: whitebox_files.into_iter().collect(),
            blackbox_files: blackbox_files.into_iter().collect(),
            mbtp_files: mbtp_files.into_iter().collect(),
        }
    }

    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn resolve_mbt_files_for_node(&mut self, target: BuildTarget) -> BuildTargetInfo {
        use TargetKind::*;

        // FIXME: Should we resolve test drivers' paths, or should we leave it
        // in the lowering phase? The path to the test driver depends on the
        // artifact layout, so we might not be able to do that here, unless we
        // add some kind of `SpecialFile::TestDriver` or something.
        let (regular_files, mbtp_files, whitebox_files, doctest_files) = {
            // Discovery keeps `.mbtp` files for metadata, but only verification
            // commands project them into compiler inputs.
            let uses_mbtp = matches!(
                self.config.action(),
                crate::RunMode::Check | crate::RunMode::Prove
            );
            let file_set = self.package_file_set(target.package);
            let mbtp_files = if uses_mbtp {
                file_set.mbtp_files.clone()
            } else {
                Vec::new()
            };
            match target.kind {
                Source | SubPackage | InlineTest => (
                    file_set.no_test_files.clone(),
                    mbtp_files,
                    Vec::new(),
                    Vec::new(),
                ),
                WhiteboxTest => (
                    file_set.no_test_files.clone(),
                    mbtp_files,
                    file_set.whitebox_files.clone(),
                    Vec::new(),
                ),
                BlackboxTest => (
                    file_set.blackbox_files.clone(),
                    Vec::new(),
                    Vec::new(),
                    file_set.no_test_files.clone(),
                ),
            }
        };

        let pkg = self.input.pkg_dirs.get_package(target.package);
        let module = self.input.module_info(pkg.module);

        // Populate `warn_list` by concatenating module-level, package-level,
        // and command-line settings.
        let proof_warn_list = (pkg.raw.proof_enabled
            && !matches!(
                self.config.action(),
                crate::RunMode::Check | crate::RunMode::Prove
            ))
        .then_some(PROOF_ENABLED_WARN_SUPPRESSIONS);
        let package_warn_list = cat_opt(pkg.raw.warn_list.clone(), proof_warn_list);
        let warn_list = cat_opt(
            cat_opt(module.warn_list.clone(), package_warn_list.as_deref()),
            self.config.warn_list.as_deref(),
        );

        let specified_no_mi = self.input_directive.specify_no_mi_for == Some(target.package);
        let patch_file = self
            .input_directive
            .specify_patch_file
            .as_ref()
            .filter(|(specify_target, _)| specify_target == &target)
            .map(|(_, path)| path.clone());

        let mi_check_target = self.mi_check_target(target, pkg);

        BuildTargetInfo {
            regular_files,
            mbtp_files,
            whitebox_files,
            doctest_files,
            warn_list,
            specified_no_mi,
            patch_file,
            check_mi_against: mi_check_target,
            value_tracing: self
                .input_directive
                .value_tracing
                .is_some_and(|pkg| pkg == target.package),
        }
    }

    pub(super) fn warn_if_main_package_uses_blackbox_inputs(
        &mut self,
        package: PackageId,
        regular_files: &[PathBuf],
    ) {
        let pkg = self.input.pkg_dirs.get_package(package);
        if !pkg.raw.is_main {
            return;
        }

        let test_files = regular_files.iter().any(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    package_source_file_kind(name) == Some(PackageSourceFileKind::Mbt)
                        && matches!(
                            cond_comp::get_file_test_kind_full(name),
                            cond_comp::FileTestKind::Blackbox
                        )
                })
        });
        let markdown_files = regular_files.iter().any(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    package_source_file_kind(name) == Some(PackageSourceFileKind::MbtMd)
                })
        });
        if test_files || markdown_files {
            self.warnings
                .push(BuildPlanWarning::ExecutableBlackboxInputs {
                    package,
                    test_files,
                    markdown_files,
                });
        }
    }

    /// Check if a given target needs to check `.mi` against another target.
    #[allow(clippy::manual_map)]
    fn mi_check_target(&self, target: BuildTarget, pkg: &DiscoveredPackage) -> Option<BuildTarget> {
        // Mi checks.
        // - A virtual package with a default implementation checks .mi with its
        //   own virtual interface declaration.
        // - A package implementing a virtual package checks .mi with the
        //   virtual package it implements.
        if target.kind == TargetKind::Source {
            if let Some(vpkg) = &pkg.raw.virtual_pkg {
                if vpkg.has_default {
                    Some(target.package.build_target(TargetKind::Source))
                } else {
                    unreachable!(
                        "A virtual package without default implementation should not have a build target info, thus should not reach here"
                    );
                }
            } else if let Some(implement) = self.rel.virt_impl.get(target.package) {
                Some(implement.build_target(TargetKind::Source))
            } else {
                None
            }
        } else {
            None
        }
    }

    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_build_c_stub(
        &mut self,
        node: BuildPlanNode,
        target: PackageId,
        _index: u32,
    ) -> Result<(), BuildPlanConstructError> {
        self.populate_c_stubs_info(target)?;
        self.resolved_node(node);
        Ok(())
    }

    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_archive_or_link_c_stubs(
        &mut self,
        node: BuildPlanNode,
        target: PackageId,
    ) -> Result<(), BuildPlanConstructError> {
        self.require_c_stub_objects(node, target);
        self.populate_c_stubs_info(target)?;
        self.resolved_node(node);
        Ok(())
    }

    /// Require every C stub object declared by `package`, in declaration order.
    fn require_c_stub_objects(&mut self, consumer: BuildPlanNode, package: PackageId) {
        let pkg = self.input.pkg_dirs.get_package(package);
        for source in &pkg.c_stub_files {
            self.require_artifact(
                consumer,
                ArtifactKey::CStubObject {
                    package,
                    source: package_file_key(&pkg.root_path, source),
                },
            );
        }
    }

    /// Resolve the compile and archive settings shared by a package's C stub
    /// actions. Every C stub action populates it, so no action depends on
    /// another having been planned first.
    fn populate_c_stubs_info(&mut self, target: PackageId) -> Result<(), BuildPlanConstructError> {
        if self.res.backend.c_stubs_info.contains_key(&target) {
            return Ok(());
        }

        let pkg = self.input.pkg_dirs.get_package(target);
        let native_config = pkg.raw.link.as_ref().and_then(|x| x.native.as_ref());

        let cc_flags = native_config
            .and_then(|native| native.stub_cc_flags.as_ref())
            .map(|s| self.replace_build_vars(target, pkg.module, s))
            .map(|replaced| {
                shlex::split(replaced.as_ref()).ok_or_else(|| {
                    BuildPlanConstructError::MalformedStubCCFlags(pkg.fqn.clone().into())
                })
            })
            .transpose()?
            .unwrap_or_default();

        let effective_native_toolchain = self
            .native_toolchains
            .get(&NativeToolchainRole::CStubs(target))
            .expect("C-stub toolchain should be selected before action planning")
            .clone();

        // Backtrace-only requests concern MoonBit source locations. They must
        // not change the debug or optimization settings of user-written C stubs.
        let debug_info = self.config.debug_info.symbols == DebugSymbols::Full;
        // Preserve the existing C-stub profile policy: explicit debug info uses
        // debugging-friendly optimization, including with --release --no-strip.
        let opt_level = match (self.config.configuration().profile, debug_info) {
            (_, true) => CCOptLevel::Debug,
            (OptLevel::Release, false) => CCOptLevel::Speed,
            (OptLevel::Debug, false) => CCOptLevel::None,
        };
        let c_info = BuildCStubsInfo {
            effective_native_toolchain,
            debug_info,
            opt_level,
            cc_flags,
        };
        self.res.backend.c_stubs_info.insert(target, c_info);
        Ok(())
    }

    /// Plan a `LinkCore` action and its transitive Core IR inputs.
    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_link_core(
        &mut self,
        node: BuildPlanNode,
        target: BuildTarget,
    ) -> Result<(), BuildPlanConstructError> {
        /*
            Link-core requires traversing all output of the current package's
            all transitive dependencies, and emitting them in DFS post-order.

            There are a couple of replacements needed to be done when the
            traversal completes:
            - Whitebox tests need to replace the normal package in the
                dependency graph (at the same position as the normal package).
                This is technically a circular dependency but anyway :)
            - Virtual package overrides need to replace their overridden
                packages in the dependency graph. This is done by not adding
                virtual packages at all when collecting the targets.
        */

        debug!("Linking Core IR for target: {:?}", target);
        debug!("Performing DFS post-order traversal to collect dependencies");

        let wasm_memory = self.wasm_memory(target)?;
        let (linked_order, _) = self.dfs_link_core_sources(target)?;
        let link_core_info = LinkCoreInfo {
            linked_order: self.require_core_ir_closure(node, linked_order),
            wasm_memory,
        };
        self.res
            .backend
            .link_core_info
            .insert(target, link_core_info);
        self.resolved_node(node);

        Ok(())
    }

    /// Require the Core IR closure of a compilation, given in initialization
    /// order, and record it.
    fn require_core_ir_closure(
        &mut self,
        node: BuildPlanNode,
        linked_order: IndexSet<BuildTarget>,
    ) -> Vec<BuildTarget> {
        // The traversal has already replaced unnecessary dependencies.
        // Prebuilt stdlib packages are linked from their installed `.core`
        // files, which this plan does not produce.
        for target in &linked_order {
            if self
                .config
                .artifact_paths()
                .uses_prebuilt_stdlib(self.input.pkg_dirs.get_package(target.package))
            {
                continue;
            }
            self.require_artifact(
                node,
                ArtifactKey::CoreIr {
                    package: target.package,
                    target_kind: target.kind,
                },
            );
        }

        // Use DFS-built order directly (dependencies first, then dependents).
        linked_order.into_iter().collect()
    }

    /// Raw options are passed after structured settings, package first.
    pub(super) fn wasm_link_flags(&self, target: BuildTarget) -> impl Iterator<Item = &str> {
        let pkg = self.input.pkg_dirs.get_package(target.package);
        let module = self.input.pkg_dirs.module_info(pkg.module);
        let flags = pkg
            .raw
            .link
            .as_ref()
            .and_then(|link| match self.config.backend() {
                BackendConfig::Wasm { .. } => link.wasm.as_ref()?.flags.as_deref(),
                BackendConfig::WasmGc { .. } => link.wasm_gc.as_ref()?.flags.as_deref(),
                _ => None,
            });
        flags
            .unwrap_or_default()
            .iter()
            .chain(module.link_flags.iter().flatten())
            .map(String::as_str)
    }

    /// Select memory only for the package being linked. A dependency's own
    /// executable can have different limits even when its object is shared.
    fn wasm_memory(
        &self,
        target: BuildTarget,
    ) -> Result<Option<Box<WasmMemory>>, BuildPlanConstructError> {
        let backend = self.config.configuration().backend;
        let pkg = self.input.pkg_dirs.get_package(target.package);
        let Some(link) = &pkg.raw.link else {
            return Ok(None);
        };
        let memory = match backend {
            TargetBackend::Wasm if let Some(cfg) = &link.wasm => WasmMemory {
                export_name: cfg.export_memory_name.clone(),
                import: cfg.import_memory.clone(),
                limits: cfg.memory_limits.clone(),
                shared: cfg.shared_memory.unwrap_or(false),
                heap_start_address: cfg.heap_start_address,
            },
            TargetBackend::WasmGC if let Some(cfg) = &link.wasm_gc => WasmMemory {
                export_name: cfg.export_memory_name.clone(),
                import: cfg.import_memory.clone(),
                limits: cfg.memory_limits.clone(),
                shared: cfg.shared_memory.unwrap_or(false),
                heap_start_address: None,
            },
            _ => return Ok(None),
        };
        memory
            .validate(backend, self.wasm_link_flags(target))
            .map_err(|message| BuildPlanConstructError::InvalidWasmMemory {
                package: pkg.fqn.clone().into(),
                backend,
                message,
            })?;
        Ok(Some(Box::new(memory)))
    }

    /// Whether `target`'s executable is linked from per-package wasm1 objects
    /// (Wasm separate compilation) rather than by one whole-program
    /// `link-core`.
    ///
    /// This is the single rule for choosing the Wasm linker.
    /// Executables that need what only a whole-program link supports keep it:
    /// - arbitrary package or module flags can require whole-program code
    ///   generation. Structured exports go on the main object and memory
    ///   settings on the final link;
    /// - a library object is compiled once per package and shared by every
    ///   executable using it, while virtual packages resolve per executable,
    ///   from its own overrides; an executable reaching a virtual package is
    ///   linked whole;
    /// - a main package cannot be compiled into a library object, which a
    ///   blackbox test of it would link;
    /// - a library object cannot refer to the package its main object
    ///   compiles, so a test whose linked libraries depend on the package
    ///   under test is linked whole (see
    ///   [`Self::links_dependent_of_main_package`]).
    pub(super) fn links_wasm_objects(&self, target: BuildTarget) -> bool {
        let BackendConfig::Wasm {
            separate_compilation: true,
            ..
        } = self.config.backend()
        else {
            return false;
        };
        let pkg = self.input.pkg_dirs.get_package(target.package);
        let links_as_main = if pkg.raw.is_main {
            target.kind != TargetKind::BlackboxTest
        } else {
            target.kind.is_test()
        };
        if !links_as_main || self.wasm_link_flags(target).next().is_some() {
            return false;
        }
        let reachable = self.wasm_reachable_targets(target);
        !reachable.iter().any(|reached| {
            self.input
                .pkg_dirs
                .get_package(reached.package)
                .is_virtual()
        }) && !self.links_dependent_of_main_package(target, &reachable)
    }

    /// The targets reachable from `target` and the error table packages in
    /// the raw dependency graph, before virtual packages are resolved.
    ///
    /// `links_wasm_objects` inspects this set before deciding whether objects
    /// are linked at all. It is not the link input: `wasm_object_inputs`
    /// produces the resolved Core IR inputs, in dependency order, of an
    /// object that is planned.
    fn wasm_reachable_targets(&self, target: BuildTarget) -> HashSet<BuildTarget> {
        let graph = &self.rel.dep_graph;
        let mut visited = HashSet::new();
        let mut stack = std::iter::once(target)
            .chain(
                self.wasm_error_table_packages()
                    .map(|package| package.build_target(TargetKind::Source)),
            )
            .collect::<Vec<_>>();
        while let Some(node) = stack.pop() {
            if visited.insert(node) {
                stack.extend(graph.neighbors_directed(node, petgraph::Direction::Outgoing));
            }
        }
        visited
    }

    /// Whether a library object that `target`'s executable would link, among
    /// the `reachable` targets (see [`Self::wasm_reachable_targets`]), depends
    /// on the package whose code `target`'s main object compiles.
    ///
    /// The main object of a source, inline-test or whitebox-test target
    /// compiles its package, and keeps that package's definitions local. A
    /// library object referring to them cannot be linked, and would also be
    /// initialized before the main object initializes the package. This
    /// happens when a whitebox test imports a package depending on the package
    /// under test, or when an error table package depends on it, as every
    /// standard library package below `json` does. Every library object loads
    /// the error table packages (see [`Self::wasm_object_inputs`]), so it also
    /// happens when the package under test is one of them.
    fn links_dependent_of_main_package(
        &self,
        target: BuildTarget,
        reachable: &HashSet<BuildTarget>,
    ) -> bool {
        // A blackbox test's main object compiles only the test code, which no
        // package depends on.
        if target.kind == TargetKind::BlackboxTest {
            return false;
        }

        // Every library object, `builtin.o` included, may refer to an error
        // table package, whether or not it depends on it.
        if self
            .wasm_error_table_packages()
            .any(|package| package == target.package)
        {
            return true;
        }

        // The packages whose source depends on the main package.
        let main_source = target.package.build_target(TargetKind::Source);
        let mut dependents = HashSet::new();
        let mut stack = vec![main_source];
        while let Some(node) = stack.pop() {
            for dependent in self
                .rel
                .dep_graph
                .neighbors_directed(node, petgraph::Direction::Incoming)
            {
                if dependent.kind == TargetKind::Source && dependents.insert(dependent.package) {
                    stack.push(dependent);
                }
            }
        }
        dependents.remove(&target.package);

        reachable
            .iter()
            .any(|node| node.kind == TargetKind::Source && dependents.contains(&node.package))
    }

    /// The [`WASM_ERROR_TABLE_PACKAGES`] present in this build.
    fn wasm_error_table_packages(&self) -> impl Iterator<Item = PackageId> + '_ {
        WASM_ERROR_TABLE_PACKAGES
            .iter()
            .filter_map(|name| self.input.pkg_dirs.get_package_id_by_name(name))
    }

    /// The `.core` inputs of the wasm1 object compiling `target`, in
    /// dependency order: `target`'s own dependencies, then those of the
    /// [`WASM_ERROR_TABLE_PACKAGES`], which `moonc` needs for error types.
    ///
    /// An object only refers to the packages it loads: `moonc` keeps a
    /// definition local to an object when the package owning it is not
    /// loaded. An executable links the objects of its main object's inputs,
    /// which therefore cover the inputs of every object it links.
    fn wasm_object_inputs(
        &self,
        target: BuildTarget,
    ) -> Result<IndexSet<BuildTarget>, BuildPlanConstructError> {
        let (mut order, _) = self.dfs_link_core_sources(target)?;
        // A package already loaded as a test target is not loaded again.
        let mut packages = order
            .iter()
            .map(|target| target.package)
            .collect::<HashSet<_>>();
        for package in self.wasm_error_table_packages() {
            // Each traversal emits dependencies first, so appending them keeps
            // a dependency order.
            let (deps, _) = self.dfs_link_core_sources(package.build_target(TargetKind::Source))?;
            for dep in deps {
                if packages.insert(dep.package) {
                    order.insert(dep);
                }
            }
        }
        Ok(order)
    }

    /// Plan a wasm1 object (Wasm separate compilation).
    ///
    /// Every object is compiled from the `.core` files of its target's
    /// dependencies and the error table packages. A library object compiles a
    /// package's source target alone, so every executable using it shares it.
    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_wasm_object(
        &mut self,
        node: BuildPlanNode,
        object: WasmObject,
    ) -> Result<(), BuildPlanConstructError> {
        let target = match object {
            WasmObject::Main(target) => target,
            WasmObject::Library(package) => package.build_target(TargetKind::Source),
        };
        let inputs = self.wasm_object_inputs(target)?;
        let info = LinkCoreInfo {
            linked_order: self.require_core_ir_closure(node, inputs),
            wasm_memory: None,
        };
        self.res.backend.wasm_object_info.insert(object, info);
        self.resolved_node(node);
        Ok(())
    }

    /// Plan the `moonc wasm-ld` action that links an executable from the
    /// object of its main package and the library objects of the other
    /// packages its main object loads, in link order.
    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_link_wasm_objects(
        &mut self,
        node: BuildPlanNode,
        target: BuildTarget,
    ) -> Result<(), BuildPlanConstructError> {
        let wasm_memory = self.wasm_memory(target)?;
        self.require_artifact(
            node,
            ArtifactKey::WasmMainObject {
                package: target.package,
                target_kind: target.kind,
            },
        );

        // The main package's own target, which may replace its source target
        // (whitebox tests), is compiled into its main object.
        let library_objects = self
            .wasm_object_inputs(target)?
            .into_iter()
            .filter(|&dep| dep != target)
            .map(|dep| {
                debug_assert_eq!(dep.kind, TargetKind::Source);
                let package = dep.package;
                let pkg = self.input.pkg_dirs.get_package(package);
                if let Some(path) = self.config.artifact_paths().stdlib_wasm_object(pkg) {
                    WasmLibraryInput::Prebuilt(path)
                } else {
                    self.require_artifact(node, ArtifactKey::WasmLibraryObject { package });
                    WasmLibraryInput::Built(package)
                }
            })
            .collect();
        self.res.backend.wasm_link_info.insert(
            target,
            WasmLinkInfo {
                library_objects,
                wasm_memory,
            },
        );
        self.resolved_node(node);
        Ok(())
    }

    /// Plan the native toolchain action that turns linked Core output into an executable.
    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_native_executable(
        &mut self,
        node: BuildPlanNode,
        target: BuildTarget,
    ) -> Result<(), BuildPlanConstructError> {
        debug_assert!(self.config.configuration().backend.is_native());

        let (link_core_deps, c_stub_deps) = self.dfs_link_core_sources(target)?;
        let targets = link_core_deps.into_iter().collect::<Vec<_>>();

        // TODO: Validate the program's ABI against its runtime and C-stub
        // toolchain bindings before planning their link.

        let payload = if matches!(self.config.backend(), BackendConfig::Native { .. })
            && matches!(
                self.res.backend.native_mode(),
                NativeBackendMode::GeneratedC
            ) {
            ArtifactKey::GeneratedCObject {
                package: target.package,
                target_kind: target.kind,
            }
        } else {
            ArtifactKey::LinkedCore {
                package: target.package,
                target_kind: target.kind,
            }
        };
        self.require_artifact(node, payload);

        // Add dependencies of make exec
        for target in &c_stub_deps {
            self.require_artifact(node, ArtifactKey::CStubLibrary { package: *target });
        }
        let c_stub_deps = c_stub_deps.into_iter().collect::<Vec<_>>();

        let native = self.resolve_package_native_config(target.package)?;

        let pkg = self.input.pkg_dirs.get_package(target.package);
        let native_config = pkg.raw.link.as_ref().and_then(|x| x.native.as_ref());
        let mut link_args = native_config
            .and_then(|native| native.cc_link_flags.as_ref())
            .map(|s| self.replace_build_vars(target.package, pkg.module, s))
            .map(|replaced| {
                shlex::split(replaced.as_ref()).ok_or_else(|| {
                    BuildPlanConstructError::MalformedCCLinkFlags(pkg.fqn.clone().into())
                })
            })
            .transpose()?
            .unwrap_or_default()
            .into_iter()
            .map(NativeLinkArg::Opaque)
            .collect();

        let mut link_pkgs: Vec<PackageId> = targets.iter().map(|x| x.package).collect();
        if !link_pkgs.contains(&target.package) {
            link_pkgs.push(target.package);
        }

        if let Some(prebuild) = self.prebuild_config {
            prebuild.append_link_args(link_pkgs.into_iter(), &mut link_args);
        }

        let moonc_debug_info = self.res.backend.moonc_debug_info();
        let generate_dsym = match self.config.backend() {
            BackendConfig::Llvm { .. } => {
                should_generate_llvm_dsym(moonc_debug_info, self.config.configuration().target_os)
            }
            BackendConfig::Native { .. } => match self.res.backend.native_mode() {
                NativeBackendMode::DirectObject(target) => should_generate_direct_native_dsym(
                    *target,
                    moonc_debug_info || self.config.debug_info.runtime_backtrace,
                    &native.effective_native_toolchain,
                ),
                // On macOS hosts, keep the dsymutil step that clang used to
                // run implicitly when compiling and linking in one invocation.
                NativeBackendMode::GeneratedC => {
                    native.driver_debug_info
                        && cfg!(target_os = "macos")
                        && native
                            .effective_native_toolchain
                            .cc()
                            .targets_apple_darwin()
                }
            },
            BackendConfig::Wasm { .. } | BackendConfig::WasmGc { .. } | BackendConfig::Js => {
                unreachable!("non-native executable planning returns before toolchain planning")
            }
        };
        if generate_dsym && self.res.backend.dsymutil.is_none() {
            self.res.backend.dsymutil = Some(
                moonutil::toolchain::resolve_executable("dsymutil").map_err(|error| {
                    BuildPlanConstructError::FailedToResolveDsymutil(error, pkg.fqn.clone().into())
                })?,
            );
        }

        let v = MakeExecutableInfo {
            link_c_stubs: c_stub_deps.clone(),
            native,
            link_args,
        };
        self.res.backend.make_executable_info.insert(target, v);

        self.require_artifact(node, ArtifactKey::RuntimeLibrary);

        if generate_dsym {
            let dsym_node = self.need_node(BuildPlanNode::GenerateDsym(target));
            self.require_artifact(
                dsym_node,
                ArtifactKey::Executable {
                    package: target.package,
                    target_kind: target.kind,
                },
            );
            self.resolved_node(dsym_node);
        }

        self.resolved_node(node);

        Ok(())
    }

    /// Resolve package flags and driver settings, and validate the allocator
    /// against the selected program toolchain once for all consuming actions.
    fn resolve_package_native_config(
        &mut self,
        package: PackageId,
    ) -> Result<PackageNativeConfig, BuildPlanConstructError> {
        if let Some(info) = self.package_native_config.get(&package) {
            return Ok(info.clone());
        }
        let pkg = self.input.pkg_dirs.get_package(package);
        let native_config = pkg.raw.link.as_ref().and_then(|x| x.native.as_ref());
        let c_flags = native_config
            .and_then(|native| native.cc_flags.as_ref())
            .map(|s| self.replace_build_vars(package, pkg.module, s))
            .map(|replaced| {
                shlex::split(replaced.as_ref()).ok_or_else(|| {
                    BuildPlanConstructError::MalformedCCFlags(pkg.fqn.clone().into())
                })
            })
            .transpose()?
            .unwrap_or_default();

        let effective_native_toolchain = self
            .native_toolchains
            .get(&NativeToolchainRole::Program(package))
            .expect("program toolchain should be selected before action planning")
            .clone();

        let native_allocator = self
            .config
            .backend()
            .native_allocator()
            .expect("native payload planning requires an allocator");
        native_allocator
            .validate_for_cc(effective_native_toolchain.cc())
            .map_err(BuildPlanConstructError::InvalidNativeAllocator)?;

        let info = PackageNativeConfig {
            effective_native_toolchain,
            cc_flags: c_flags,
            driver_debug_info: self.res.backend.direct_object_target().is_none()
                && self.config.debug_info.symbols != DebugSymbols::None,
            driver_opt_level: match self.config.configuration().profile {
                OptLevel::Debug => CCOptLevel::Debug,
                OptLevel::Release => CCOptLevel::Speed,
            },
            native_allocator,
        };
        self.package_native_config.insert(package, info.clone());
        Ok(info)
    }

    /// Plan the native compiler action that turns generated-C linked Core
    /// output into an object.
    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_compile_generated_c(
        &mut self,
        node: BuildPlanNode,
        target: BuildTarget,
    ) -> Result<(), BuildPlanConstructError> {
        debug_assert!(matches!(
            self.res.backend.native_mode(),
            NativeBackendMode::GeneratedC
        ));

        self.require_artifact(
            node,
            ArtifactKey::LinkedCore {
                package: target.package,
                target_kind: target.kind,
            },
        );

        let info = self.resolve_package_native_config(target.package)?;
        self.res
            .backend
            .compile_generated_c_info
            .insert(target, info);

        self.resolved_node(node);
        Ok(())
    }

    /// Plan the static archive a foreign host links to use a foreign-library
    /// package on Native or LLVM.
    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_foreign_library(
        &mut self,
        node: BuildPlanNode,
        package: PackageId,
    ) -> Result<(), BuildPlanConstructError> {
        debug_assert!(self.config.configuration().backend.is_native());

        // A foreign library exports its source target; tests link executables.
        let target = package.build_target(TargetKind::Source);
        let (_, c_stub_packages) = self.dfs_link_core_sources(target)?;

        // Archive members are objects. Generated C needs its own compile step,
        // while direct-object and LLVM linking already produce an object.
        let generated_c = matches!(self.config.backend(), BackendConfig::Native { .. })
            && matches!(
                self.res.backend.native_mode(),
                NativeBackendMode::GeneratedC
            );
        let payload = if generated_c {
            ArtifactKey::GeneratedCObject {
                package,
                target_kind: target.kind,
            }
        } else {
            ArtifactKey::LinkedCore {
                package,
                target_kind: target.kind,
            }
        };
        self.require_artifact(node, payload);

        // Static archives cannot nest, so C stubs and the runtime contribute
        // their objects directly instead of their intermediate archives.
        for c_stub_package in &c_stub_packages {
            self.require_c_stub_objects(node, *c_stub_package);
        }
        self.require_runtime_objects(node)?;
        // TODO: Report `link.native.cc-link-flags`, prebuild link arguments,
        // system libraries, and the backtrace library to the foreign host. A
        // static archive cannot carry them.

        let PackageNativeConfig {
            effective_native_toolchain,
            native_allocator,
            ..
        } = self.resolve_package_native_config(package)?;
        self.res.backend.foreign_library_info.insert(
            package,
            ForeignLibraryInfo {
                effective_native_toolchain,
                c_stub_packages: c_stub_packages.into_iter().collect(),
                native_allocator,
            },
        );

        self.resolved_node(node);
        Ok(())
    }

    /// Whether linking a package also links the C stubs it declares. Injected
    /// prebuilt stdlib packages do not build local stubs either.
    fn links_c_stubs_of(&self, package: PackageId) -> bool {
        self.config.configuration().backend.is_native()
            && !self
                .config
                .artifact_paths()
                .uses_prebuilt_stdlib(self.input.pkg_dirs.get_package(package))
            && !self
                .input
                .pkg_dirs
                .get_package(package)
                .c_stub_files
                .is_empty()
    }

    fn dfs_link_core_sources(
        &self,
        target: BuildTarget,
    ) -> Result<(IndexSet<BuildTarget>, IndexSet<PackageId>), BuildPlanConstructError> {
        // This DFS is shared by both LinkCore and MakeExecutable actions.
        let vp_info = self.rel.virtual_users.get(target.package);

        // This is the link core sources
        let mut link_core_deps: IndexSet<BuildTarget> = IndexSet::new();
        // This is the C stub sources
        //
        // Since a package don't have separate C stub for different test targets,
        // we only need to record the package IDs here.
        //
        // Additionally, if we don't dedup it here, we will see C stub for the
        // package itself and its blackbox test target both being added, which
        // is redundant.
        let mut c_stub_deps: IndexSet<PackageId> = IndexSet::new();

        let graph = &self.rel.dep_graph;

        // Topo sort via DFS postorder
        let mut visited: HashSet<BuildTarget> = HashSet::new(); // pre-order visited
        let mut emitted: HashSet<BuildTarget> = HashSet::new(); // post-order emitted
        let mut stack: Vec<(BuildTarget, bool)> = Vec::new(); // bool = expanded marker

        // Seed with the root target
        stack.push((target, false));

        while let Some((curr, expanded)) = stack.pop() {
            if !expanded {
                // Pre-order processing
                // Check if already visited (before override resolution)
                if visited.contains(&curr) {
                    continue;
                }
                visited.insert(curr);

                // Resolve virtual overrides at pre-order for this node
                let mut node = curr;
                if let Some(vp_info) = vp_info
                    && let Some(&override_pkg) = vp_info.overrides.get(node.package)
                {
                    trace!(
                        from = ?node.package,
                        to = ?override_pkg,
                        "Overriding virtual package"
                    );
                    node = BuildTarget {
                        package: override_pkg,
                        kind: TargetKind::Source,
                    };
                }

                trace!(?node, "Pre-order: push marker, then schedule children");
                // Push post-order marker
                stack.push((node, true));

                // Gather dependencies (outgoing neighbors) and sort deterministically
                //
                // Injected stdlib packages are traversed as well, so only the
                // stdlib packages reachable through imports are linked.
                let mut deps: Vec<BuildTarget> = graph
                    .neighbors_directed(node, petgraph::Direction::Outgoing)
                    .collect();

                deps.sort_by(|a, b| {
                    let pa = self.input.pkg_dirs.get_package(a.package);
                    let pb = self.input.pkg_dirs.get_package(b.package);
                    pa.fqn.cmp(&pb.fqn).then_with(|| a.kind.cmp(&b.kind))
                });

                // Push dependencies in reverse order so lexicographically smallest is processed first.
                // Skip already-visited nodes as an optimization (they would be filtered by the guard above anyway).
                for dep in deps.into_iter().rev() {
                    if !visited.contains(&dep) {
                        stack.push((dep, false));
                    }
                }
            } else {
                // Post-order: emit after all dependencies
                let cur = curr;

                // Whitebox replacement: if a whitebox test exists, replace the source entry in-place.
                if cur.kind == TargetKind::WhiteboxTest {
                    let source_target = cur.package.build_target(TargetKind::Source);
                    if let Some(source_idx) = link_core_deps.get_index_of(&source_target) {
                        let source_mut = link_core_deps
                            .get_index_mut2(source_idx)
                            .expect("Source index is valid");
                        *source_mut = cur;

                        // Record emitted and collect c-stub if necessary
                        emitted.insert(cur);
                        if self.links_c_stubs_of(cur.package) {
                            c_stub_deps.insert(cur.package);
                        }
                        continue;
                    }
                    // If source not found yet, fall through to regular insertion.
                }

                if emitted.contains(&cur) {
                    continue;
                }

                let pkg = self.input.pkg_dirs.get_package(cur.package);
                if !pkg.has_implementation() {
                    return Err(BuildPlanConstructError::NoImplementationForVirtualPackage {
                        package: self.input.pkg_dirs.fqn(target.package).clone().into(),
                        dep: self.input.pkg_dirs.fqn(cur.package).clone().into(),
                    });
                }

                link_core_deps.insert(cur);
                emitted.insert(cur);
                trace!(?cur, "Post-order: emitted");

                if self.links_c_stubs_of(cur.package) {
                    c_stub_deps.insert(cur.package);
                }
            }
        }

        Ok((link_core_deps, c_stub_deps))
    }

    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_runtime_object(
        &mut self,
        node: BuildPlanNode,
        _index: u32,
    ) -> Result<(), BuildPlanConstructError> {
        self.need_node(node);
        self.resolved_node(node);
        Ok(())
    }

    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_runtime_lib(
        &mut self,
        node: BuildPlanNode,
    ) -> Result<(), BuildPlanConstructError> {
        self.require_runtime_objects(node)?;
        self.resolved_node(node);
        Ok(())
    }

    /// Require every runtime translation unit, resolving the runtime settings
    /// that their providers are lowered from.
    fn require_runtime_objects(
        &mut self,
        consumer: BuildPlanNode,
    ) -> Result<(), BuildPlanConstructError> {
        self.populate_runtime_info()?;
        let sources = self
            .res
            .backend
            .runtime_info
            .as_ref()
            .expect("runtime info was just populated")
            .source_files
            .iter()
            .map(|source| runtime_source_key(source))
            .collect::<Vec<_>>();
        for source in sources {
            self.require_artifact(consumer, ArtifactKey::RuntimeObject { source });
        }
        Ok(())
    }

    fn populate_runtime_info(&mut self) -> Result<(), BuildPlanConstructError> {
        if self.res.backend.runtime_info.is_some() {
            return Ok(());
        }

        let effective_native_toolchain = self
            .native_toolchains
            .get(&NativeToolchainRole::Runtime)
            .expect("runtime toolchain should be selected before action planning")
            .clone();
        // TODO: Consume supplied runtime sources and optional SIMDUTF objects
        // once command orchestration captures the runtime file inventory.
        let source_files = toolchain::runtime_source_paths()
            .map_err(BuildPlanConstructError::FailedToFindRuntimeSources)?;
        let simdutf_objects = if self.config.configuration().profile == OptLevel::Release
            && effective_native_toolchain.cc().can_use_simdutf()
        {
            self.config
                .backend()
                .compiler_paths()
                .expect("native runtime planning requires compiler paths")
                .simdutf_object_paths()
                .map(|objects| objects.into_iter().collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let native_allocator = self
            .config
            .backend()
            .native_allocator()
            .expect("native runtime planning requires an allocator");
        native_allocator
            .validate_for_cc(effective_native_toolchain.cc())
            .map_err(BuildPlanConstructError::InvalidNativeAllocator)?;

        // Runtime backtraces need the prebuilt host `libbacktrace.a`.
        let enable_backtrace = self.config.debug_info.runtime_backtrace
            && !cfg!(windows)
            && effective_native_toolchain.cc().targets_host();
        self.res.backend.runtime_info = Some(BuildRuntimeInfo {
            effective_native_toolchain,
            enable_backtrace,
            source_files,
            simdutf_objects,
            native_allocator,
        });
        Ok(())
    }

    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_generate_mbti(
        &mut self,
        _node: BuildPlanNode,
        target: BuildTarget,
    ) -> Result<(), BuildPlanConstructError> {
        // Generate mbti relies on the `.mi` files spitted out by `moonc`, which
        // usually means `moonc check` instead of `moonc build`.
        self.check_backend_compatibility_for_mi_dep(_node, target)?;
        self.require_check_mi_of_dep(_node, target);
        self.resolved_node(_node);
        Ok(())
    }

    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_parse_mbti(
        &mut self,
        node: BuildPlanNode,
        target: PackageId,
    ) -> Result<(), BuildPlanConstructError> {
        // Parse MBTI depends on the .mi of its dependencies
        let pkg = self.input.pkg_dirs.get_package(target);

        assert!(
            pkg.is_virtual(),
            "Only virtual packages can have their .mi parsed from .mbti files"
        );
        self.require_unbundled_stdlib_interfaces(node, target);

        // The virtual contract may itself be a declared package prebuild
        // output. Lowering records the selected `.mbti` path as an ordinary
        // file input, so n2 connects it to the matching prebuild provider.
        self.plan_package_prebuild(target)?;

        let contract = pkg.root_path.join(MBTI_USER_WRITTEN);
        if !pkg.virtual_mbti_files.contains(&contract)
            && !self
                .res
                .package_prebuild
                .output_paths(target)
                .any(|output| output == &contract)
        {
            return Err(BuildPlanConstructError::MissingVirtualMbtiFile(
                pkg.fqn.clone().into(),
            ));
        }
        self.res
            .backend
            .virtual_contract_inputs
            .insert(target, contract);

        let source_target = target.build_target(TargetKind::Source);
        let direct_deps: Vec<BuildTarget> = self
            .rel
            .dep_graph
            .neighbors_directed(source_target, petgraph::Direction::Outgoing)
            .collect();
        for &dep in &direct_deps {
            self.check_backend_compatibility_for_mi_dep(node, dep)?;
            match self.config.action() {
                RunMode::Check | RunMode::Prove => self.require_check_mi_of_dep(node, dep),
                RunMode::Build
                | RunMode::Run
                | RunMode::Test
                | RunMode::Bench
                | RunMode::Bundle => self.require_build_mi_of_dep(node, dep),
                RunMode::Format => {
                    unreachable!("format plans do not compile virtual package contracts")
                }
            }
        }
        for dep in self.transitive_mi_deps(source_target, &direct_deps) {
            if self.rel.unsupported_targets.contains(&dep) {
                continue;
            }
            match self.config.action() {
                RunMode::Check | RunMode::Prove => self.require_check_mi_of_dep(node, dep),
                RunMode::Build
                | RunMode::Run
                | RunMode::Test
                | RunMode::Bench
                | RunMode::Bundle => self.require_build_mi_of_dep(node, dep),
                RunMode::Format => {
                    unreachable!("format plans do not compile virtual package contracts")
                }
            }
        }

        self.resolved_node(node);

        Ok(())
    }

    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn build_build_docs(
        &mut self,
        node: BuildPlanNode,
        module_id: ModuleId,
    ) -> Result<(), BuildPlanConstructError> {
        // Documentation starts from backend-compatible packages in the
        // selected module. Their Check MI requirements expand the same
        // dependency closure used by ordinary package checks.
        let target_backend = self.config.configuration().backend;
        let packages = self
            .input
            .pkg_dirs
            .packages_for_module(module_id)
            .expect("documentation module must exist in the resolved package set");
        let supported_packages = packages
            .values()
            .copied()
            .filter(|&pkg_id| {
                self.input
                    .pkg_dirs
                    .get_package(pkg_id)
                    .effective_supported_targets
                    .contains(&target_backend)
            })
            .collect::<Vec<_>>();

        for pkg_id in supported_packages {
            self.require_artifact(
                node,
                ArtifactKey::CheckMi {
                    package: pkg_id,
                    target_kind: TargetKind::Source,
                },
            );
        }
        self.resolved_node(node);
        Ok(())
    }

    fn resolve_custom_prebuild(
        &mut self,
        package: PackageId,
        prebuild_cmd: &MoonPkgGenerate,
    ) -> Result<PrebuildInfo, BuildPlanConstructError> {
        let pkg = self.input.pkg_dirs.get_package(package);
        let module = &self.input.module_dirs[pkg.module];

        // Resolve declared paths once; both graph tracking and file
        // interpretation must use the same spelling as source discovery.
        let input_paths = prebuild_cmd
            .input()
            .iter()
            .map(|path| resolve_prebuild_path(&pkg.root_path, path))
            .collect::<Vec<_>>();
        let output_paths = prebuild_cmd
            .output()
            .iter()
            .map(|path| resolve_prebuild_path(&pkg.root_path, path))
            .collect::<Vec<_>>();

        // Warn about suspicious outputs
        for (declared, output) in prebuild_cmd.output().iter().zip(&output_paths) {
            let Some(filename) = output.file_name().and_then(OsStr::to_str) else {
                continue;
            };

            // If the output is a moonbit source and it does not live in the current dir
            if (filename.ends_with(".mbt") || filename.ends_with(".mbt.md"))
                && output.parent() != Some(pkg.root_path.as_path())
            {
                self.warnings
                    .push(BuildPlanWarning::PrebuildOutputOutsidePackage {
                        package,
                        output: declared.clone(),
                    });
            }
            // If the file looks like a package manifest
            if is_moon_mod(filename) || is_moon_pkg(filename) {
                self.warnings
                    .push(BuildPlanWarning::PrebuildOutputManifest {
                        package,
                        output: declared.clone(),
                    });
            }
        }

        let command_cwd = module.as_path();
        let command_input_paths = prebuild_command_paths(command_cwd, &input_paths);
        let command_output_paths = prebuild_command_paths(command_cwd, &output_paths);

        let command = match prebuild_cmd {
            MoonPkgGenerate::Direct { command, .. } => Cow::Borrowed(command.as_str()),
            MoonPkgGenerate::Rule { rule, .. } => {
                let module_info = self.input.module_info(pkg.module);
                Cow::Owned(resolve_prebuild_rule_command(
                    pkg.local_rules(),
                    module_info,
                    rule,
                    pkg.fqn.clone().into(),
                )?)
            }
        };

        let command = resolve_prebuild_command(
            &command,
            module,
            &pkg.root_path,
            &command_input_paths,
            &command_output_paths,
        );

        Ok(PrebuildInfo {
            resolved_inputs: input_paths,
            resolved_outputs: output_paths,
            cwd: command_cwd.to_path_buf(),
            command,
        })
    }
}

fn resolve_prebuild_rule_command(
    local_rules: Option<&[MoonModRule]>,
    module: &MoonMod,
    rule_name: &ManifestString,
    package: PackageFQNWithSource,
) -> Result<String, BuildPlanConstructError> {
    local_rules
        .into_iter()
        .flatten()
        .chain(module.rule.iter().flatten())
        .find(|rule| rule.name == rule_name.text)
        .map(|rule| rule.command.clone())
        .ok_or_else(|| BuildPlanConstructError::InvalidPrebuildRule {
            package,
            message: format!("Unknown dev_build rule `{}` in moon.pkg.", rule_name.text),
            location: rule_name.location.clone(),
        })
}

/// Concatenate two optional strings
fn cat_opt(x: Option<String>, y: Option<&str>) -> Option<String> {
    match (x, y) {
        (Some(mut a), Some(b)) => {
            a.push_str(b);
            Some(a)
        }
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b.to_string()),
        (None, None) => None,
    }
}

/// Substitute prebuild command placeholders and resolve a relative shell argv0.
///
/// The `:embed ` discriminator remains intact so lowering can emit that built-in
/// invocation as structured argv instead of treating it as a shell program.
///
/// Relative program paths are resolved against the module root. On Windows,
/// a matching PowerShell launcher is invoked through PowerShell explicitly.
fn resolve_prebuild_command(
    command: &str,
    mod_source: &Path,
    pkg_source: &Path,
    input_files: &[String],
    output_files: &[String],
) -> String {
    // Command templates are arbitrary text. Simplify short Windows roots before
    // users append their own path syntax, but do not interpret that syntax here.
    let mod_dir = dunce::simplified(mod_source).to_string_lossy();
    let pkg_dir = dunce::simplified(pkg_source).to_string_lossy();
    let inputs = input_files.join(" ");
    let outputs = output_files.join(" ");
    let replacements = [
        (MOD_DIR, mod_dir.as_ref()),
        (PKG_DIR, pkg_dir.as_ref()),
        ("$input", inputs.as_str()),
        ("$output", outputs.as_str()),
    ];
    let mut resolved = String::new();
    let mut last_end = 0;
    // Expand only the original template: directory names may contain literal
    // placeholder text, which must not be expanded a second time.
    while let Some(next_dollar) = command[last_end..].find('$') {
        let start = last_end + next_dollar;
        let Some((pattern, replacement)) = replacements
            .iter()
            .find(|(pattern, _)| command[start..].starts_with(pattern))
        else {
            resolved.push_str(&command[last_end..=start]);
            last_end = start + 1;
            continue;
        };
        resolved.push_str(&command[last_end..start]);
        resolved.push_str(replacement);
        last_end = start + pattern.len();
    }
    resolved.push_str(&command[last_end..]);

    // Resolve argv[0]
    let argv0 = moonutil::shlex::get_argv0_native(&resolved);
    // Check if argv[0] looks like a relative path.
    let looks_like_path = argv0.contains(std::path::is_separator);
    let is_relative = looks_like_path && !Path::new(&argv0).is_absolute();
    // For relative paths, we need to resolve it against the module source
    // directory. Since we cannot easily splice the resolved path back into the
    // command string, we just prepend the source directory to the front of the
    // command.
    #[cfg(not(windows))]
    if is_relative {
        resolved = format!(
            "{}{}{}",
            mod_source.display(),
            std::path::MAIN_SEPARATOR,
            resolved
        );
    }
    // For windows, we also need to check if the resolved path with `.ps1` exists.
    #[cfg(windows)]
    if is_relative {
        let resolved_path_ps1 = dunce::canonicalize(mod_source.join(format!("{}.ps1", argv0)));
        if let Ok(new_argv0) = resolved_path_ps1
            && new_argv0.is_file()
        {
            use moonutil::shlex::split_argv0_windows;

            let (_argv0, rest) = split_argv0_windows(&resolved);
            // This is safe because '"' is not a valid path character on Windows,
            // and the original argv[0] must be a path-like string.
            resolved = format!("powershell \"{}\" {}", new_argv0.display(), rest);
        }
    }

    resolved
}

fn prebuild_command_path(cwd: &Path, path: &Path) -> String {
    // Preserve matching canonical roots: a long child may keep its prefix when
    // its short cwd can be simplified. Only reconcile spellings on mismatch.
    match path
        .relative_to(cwd)
        .or_else(|_| dunce::simplified(path).relative_to(dunce::simplified(cwd)))
    {
        Ok(relative_path) => {
            let normalized = relative_path.normalize();
            if normalized.as_str().is_empty() {
                ".".to_string()
            } else {
                format!("./{normalized}")
            }
        }
        Err(_) => dunce::simplified(path).display().to_string(),
    }
}

fn prebuild_command_paths(cwd: &Path, paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|path| prebuild_command_path(cwd, path))
        .collect()
}

#[cfg(test)]
mod tests {
    use moonutil::compiler_flags::{ARKind, CC, CCKind};
    use moonutil::package::MemoryLimits;

    use super::*;

    #[test]
    fn wasm_memory_limits_are_in_pages_and_heap_addresses_in_bytes() {
        for backend in [TargetBackend::Wasm, TargetBackend::WasmGC] {
            for (min, max, valid) in [
                (0, 65536, true),
                (3, 3, true),
                (4, 3, false),
                (1, 65537, false),
            ] {
                let memory = WasmMemory {
                    limits: Some(MemoryLimits {
                        min,
                        max,
                        extra: Default::default(),
                    }),
                    ..Default::default()
                };
                assert_eq!(
                    memory.validate(backend, std::iter::empty()).is_ok(),
                    valid,
                    "{backend} {min}..{max}"
                );
            }
        }

        // A wasm1 heap may start beyond the requested minimum, but the
        // linker cannot grow it past the maximum to fit the program data.
        let mut memory = WasmMemory {
            limits: Some(MemoryLimits {
                min: 1,
                max: 2,
                extra: Default::default(),
            }),
            heap_start_address: Some(65536),
            ..Default::default()
        };
        memory
            .validate(TargetBackend::Wasm, std::iter::empty())
            .expect("the second page can hold the program data");
        memory.heap_start_address = Some(131072);
        assert!(
            memory
                .validate(TargetBackend::Wasm, std::iter::empty())
                .is_err()
        );
    }

    fn test_module(rules: Vec<moonutil::manifest::MoonModRule>) -> MoonMod {
        MoonMod {
            name: "test".to_string(),
            rule: Some(rules),
            ..Default::default()
        }
    }

    fn test_package(module: &MoonMod) -> PackageFQNWithSource {
        PackageFQNWithSource::new(
            moonutil::resolution::ModuleSource::from_local_module(
                module,
                std::path::Path::new("."),
            )
            .expect("test module should have a valid version"),
            crate::pkg_name::PackagePath::new("").expect("empty package path should parse"),
        )
    }

    fn toolchain(target_triple: &str) -> Toolchain {
        Toolchain::from_path_probe(CC {
            cc_kind: CCKind::Clang,
            cc_path: "/toolchain/bin/clang".to_string(),
            ar_kind: ARKind::AppleLibtool,
            ar_path: "/toolchain/bin/libtool".to_string(),
            target_triple: Some(target_triple.to_string()),
            is_env_override: false,
        })
    }

    #[test]
    fn dsym_generation_policy_is_backend_specific() {
        let apple_toolchain = toolchain("arm64-apple-darwin");
        let linux_toolchain = toolchain("x86_64-unknown-linux-gnu");
        let direct_apple = DirectObjectTarget::Aarch64AppleDarwin;

        assert!(should_generate_llvm_dsym(true, OperatingSystem::MacOS));
        assert!(!should_generate_llvm_dsym(true, OperatingSystem::Linux));
        assert!(!should_generate_llvm_dsym(false, OperatingSystem::MacOS));

        assert!(should_generate_direct_native_dsym(
            direct_apple,
            true,
            &apple_toolchain
        ));
        assert!(!should_generate_direct_native_dsym(
            direct_apple,
            false,
            &apple_toolchain
        ));
        assert!(!should_generate_direct_native_dsym(
            direct_apple,
            true,
            &linux_toolchain
        ));
    }

    #[test]
    #[cfg(windows)]
    fn prebuild_command_keeps_textual_windows_paths() {
        let module = Path::new(r"\\?\C:\Users\user'quote\project $input with spaces");
        let package = module.join("src/app");
        let mut snapshot = String::new();
        for command in [
            r#":embed --text -i "$pkg_dir/../assets 'quoted'/./input.txt" -o "$pkg_dir/../app/generated.mbt""#,
            r#"tool --assets="$mod_dir/src/app/../assets" "$pkg_dir_extra/keep" "$input" "$output" $unknown"#,
            r#""$mod_dir/bin/tool.exe" "$pkg_dir\..\assets/../input.txt" "$pkg_dir/""#,
            r#"tool "-I$pkg_dir/include" "/I$pkg_dir/include" --mapping="$pkg_dir/include,public" "$pkg_dir/$output""#,
        ] {
            let resolved = resolve_prebuild_command(
                command,
                module,
                &package,
                &["./first.txt".to_owned(), "./second.txt".to_owned()],
                &["./generated.mbt".to_owned()],
            );
            snapshot.push_str(&resolved);
            snapshot.push('\n');
        }
        expect_test::expect_file!["snapshots/windows_prebuild_paths.snap"].assert_eq(&snapshot);
    }

    #[test]
    fn prebuild_command_path_is_relative_to_command_cwd() {
        assert_eq!(
            prebuild_command_path(Path::new("module"), Path::new("module/src/lib/input.txt")),
            "./src/lib/input.txt"
        );
    }

    #[test]
    fn prebuild_command_path_can_include_module_from_workspace_cwd() {
        assert_eq!(
            prebuild_command_path(
                Path::new("workspace"),
                Path::new("workspace/member/src/lib/input.txt")
            ),
            "./member/src/lib/input.txt"
        );
    }

    #[test]
    fn prebuild_command_path_normalizes_dot_segments() {
        assert_eq!(
            prebuild_command_path(
                Path::new("module"),
                Path::new("module/src/lib/../assets/./input.txt")
            ),
            "./src/assets/input.txt"
        );
    }

    #[test]
    fn prebuild_command_path_handles_absolute_paths() {
        assert_eq!(
            prebuild_command_path(
                Path::new("/module"),
                Path::new("/module/src/lib/../assets/input.txt")
            ),
            "./src/assets/input.txt"
        );
    }

    #[cfg(windows)]
    #[test]
    fn prebuild_command_path_handles_windows_prefix_spellings() {
        for cwd in [r"C:\project", r"\\?\C:\project"] {
            for path in [r"C:\project\input.txt", r"\\?\C:\project\input.txt"] {
                assert_eq!(
                    prebuild_command_path(Path::new(cwd), Path::new(path)),
                    "./input.txt",
                    "cwd={cwd}, path={path}"
                );
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn prebuild_command_path_preserves_matching_roots_when_only_one_path_simplifies() {
        let cwd = Path::new(r"\\?\C:\project");
        let path = cwd.join("segment\\".repeat(40)).join("input.txt");
        assert_ne!(dunce::simplified(cwd), cwd);
        assert_eq!(dunce::simplified(&path), path);
        assert_eq!(
            prebuild_command_path(cwd, &path),
            format!("./{}input.txt", "segment/".repeat(40))
        );
        // Reverse the direction: the cwd is long, but the target is short.
        assert_eq!(
            prebuild_command_path(
                path.parent().expect("fixture file has a parent directory"),
                &cwd.join("output.txt"),
            ),
            format!("./{}output.txt", "../".repeat(40))
        );
    }

    #[cfg(windows)]
    #[test]
    fn prebuild_command_path_keeps_safe_absolute_fallbacks() {
        let path = Path::new(r"\\?\C:\project")
            .join("segment\\".repeat(40))
            .join("input.txt");
        // The short ordinary cwd cannot be reconciled by removing the long
        // path's required prefix. Fall back to the original usable spelling.
        assert_eq!(
            prebuild_command_path(Path::new(r"C:\project"), &path),
            path.display().to_string()
        );
        assert_eq!(
            prebuild_command_path(Path::new(r"C:\project"), Path::new(r"\\?\D:\input.txt")),
            r"D:\input.txt"
        );
        let unc = Path::new(r"\\?\UNC\server\share\project");
        assert_eq!(
            prebuild_command_path(unc, &unc.join("input.txt")),
            "./input.txt"
        );
    }

    #[test]
    fn resolve_prebuild_command_uses_relative_input_and_output_placeholders() {
        let command = resolve_prebuild_command(
            "generate --inputs $input --outputs $output",
            Path::new("module"),
            Path::new("module/src/lib"),
            &prebuild_command_paths(
                Path::new("module"),
                &[
                    PathBuf::from("module/src/lib/input.txt"),
                    PathBuf::from("module/src/lib/../assets/second.txt"),
                ],
            ),
            &prebuild_command_paths(
                Path::new("module"),
                &[
                    PathBuf::from("module/src/lib/generated.mbt"),
                    PathBuf::from("module/src/lib/./generated_2.mbt"),
                ],
            ),
        );

        assert_eq!(
            command,
            "generate --inputs ./src/lib/input.txt ./src/assets/second.txt --outputs ./src/lib/generated.mbt ./src/lib/generated_2.mbt"
        );
    }

    #[test]
    fn resolve_prebuild_command_preserves_attached_placeholders() {
        let command = resolve_prebuild_command(
            r#"tool "-I$pkg_dir/include" "/I$pkg_dir/include" --mapping="$pkg_dir/include,public" "$pkg_dir-suffix" $unknown"#,
            Path::new("module"),
            Path::new("module/pkg"),
            &[],
            &[],
        );
        expect_test::expect![[r#"tool "-Imodule/pkg/include" "/Imodule/pkg/include" --mapping="module/pkg/include,public" "module/pkg-suffix" $unknown"#]]
            .assert_eq(&command);
    }

    #[test]
    fn resolve_prebuild_command_replaces_all_placeholders_and_preserves_unknown_ones() {
        let command = resolve_prebuild_command(
            "tool $mod_dir $pkg_dir $input $output $unknown",
            Path::new("module"),
            Path::new("package"),
            &["input-a".to_owned(), "input-b".to_owned()],
            &["output".to_owned()],
        );

        assert_eq!(
            command,
            "tool module package input-a input-b output $unknown"
        );
    }

    #[test]
    fn resolve_prebuild_rule_command_uses_module_rule() {
        let module = test_module(vec![
            moonutil::manifest::MoonModRule {
                extra: Default::default(),
                name: "rule1".to_string(),
                command: "exe1".to_string(),
            },
            moonutil::manifest::MoonModRule {
                extra: Default::default(),
                name: "rule2".to_string(),
                command: "exe2".to_string(),
            },
        ]);

        assert_eq!(
            resolve_prebuild_rule_command(None, &module, &"rule2".into(), test_package(&module))
                .expect("rule2 should resolve"),
            "exe2"
        );
    }

    #[test]
    fn resolve_prebuild_rule_command_uses_package_local_rule() {
        let module = test_module(vec![moonutil::manifest::MoonModRule {
            extra: Default::default(),
            name: "module_rule".to_string(),
            command: "module_exe".to_string(),
        }]);
        let local_rules = vec![moonutil::manifest::MoonModRule {
            extra: Default::default(),
            name: "local_rule".to_string(),
            command: "local_exe".to_string(),
        }];

        assert_eq!(
            resolve_prebuild_rule_command(
                Some(&local_rules),
                &module,
                &"local_rule".into(),
                test_package(&module)
            )
            .expect("local rule should resolve"),
            "local_exe"
        );
    }

    #[test]
    fn resolve_prebuild_rule_command_prefers_package_local_rule() {
        let module = test_module(vec![moonutil::manifest::MoonModRule {
            extra: Default::default(),
            name: "rule1".to_string(),
            command: "module_exe".to_string(),
        }]);
        let local_rules = vec![moonutil::manifest::MoonModRule {
            extra: Default::default(),
            name: "rule1".to_string(),
            command: "local_exe".to_string(),
        }];

        assert_eq!(
            resolve_prebuild_rule_command(
                Some(&local_rules),
                &module,
                &"rule1".into(),
                test_package(&module)
            )
            .expect("local rule should shadow module rule"),
            "local_exe"
        );
    }

    #[test]
    fn resolve_prebuild_rule_command_rejects_unknown_rule() {
        let module = test_module(vec![moonutil::manifest::MoonModRule {
            extra: Default::default(),
            name: "rule1".to_string(),
            command: "exe1".to_string(),
        }]);

        let err =
            resolve_prebuild_rule_command(None, &module, &"missing".into(), test_package(&module))
                .expect_err("missing rule should fail");
        assert!(err.to_string().contains("Unknown dev_build rule"));
    }
}
