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

//! Core build plan construction logic.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

use crate::{
    CompileConfig, ResolvedProject,
    build_plan::InputDirective,
    model::{BackendConfig, BuildPlanNode, BuildTarget, PackageId, WasmObject},
    prebuild::PrebuildOutput,
};
use moonutil::{compiler_flags::Toolchain, cond_expr::OptLevel};
use tracing::{Level, instrument};

use super::{
    BuildPlan, BuildPlanConstructError, BuildPlanWarning, PackageNativeConfig,
    artifact::{ArtifactKey, package_file_key, runtime_source_key},
};

/// The native action family whose compiler is selected before payload planning.
/// Package test targets share their package's compiler and C stubs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum NativeToolchainRole {
    /// Compile and archive the shared native runtime.
    Runtime,
    /// Compile the package's generated C and link its executable, or archive
    /// its foreign library. Direct-object/LLVM payloads skip C compilation.
    Program(PackageId),
    /// Compile and archive the package's C stubs.
    CStubs(PackageId),
}

/// The struct responsible for holding the states and dependencies used during
/// the construction of a build plan.
pub(super) struct BuildPlanConstructor<'a> {
    // Input environment
    pub(super) input: &'a ResolvedProject,
    pub(super) rel: &'a crate::pkg_solve::PackageRelations,
    pub(super) config: &'a CompileConfig,
    pub(super) input_directive: &'a InputDirective,
    pub(super) prebuild_config: Option<&'a PrebuildOutput>,
    pub(super) warnings: &'a mut Vec<BuildPlanWarning>,

    /// The resulting build plan
    pub(super) res: BuildPlan,

    /// Currently pending nodes that need to be processed.
    pub(super) pending: Vec<BuildPlanNode>,
    pub(super) resolved: HashSet<BuildPlanNode>,
    pub(super) warned_missing_supported_targets: HashSet<PackageId>,
    pub(super) package_file_sets: HashMap<PackageId, PackageFileSet>,
    pub(super) package_native_config: HashMap<PackageId, PackageNativeConfig>,

    /// Complete role bindings selected before payload planning. Action builders
    /// only read these bindings; compiler-request caching is local to resolution.
    pub(super) native_toolchains: HashMap<NativeToolchainRole, Toolchain>,

    /// Debug-only: record call-sites that requested each node via `need_node`.
    /// Used to improve diagnostics when dependency construction panics.
    /// Only compiled in debug builds (cfg(debug_assertions)).
    #[cfg(debug_assertions)]
    pub(super) need_node_sources: HashMap<BuildPlanNode, Vec<(&'static str, u32, u32)>>,
}

#[derive(Debug, Default)]
pub(super) struct PackageFileSet {
    pub(super) no_test_files: Vec<PathBuf>,
    pub(super) whitebox_files: Vec<PathBuf>,
    pub(super) blackbox_files: Vec<PathBuf>,
    pub(super) mbtp_files: Vec<PathBuf>,
}

impl<'a> BuildPlanConstructor<'a> {
    pub(super) fn new(
        resolved: &'a ResolvedProject,
        config: &'a CompileConfig,
        input_directive: &'a InputDirective,
        prebuild_config: Option<&'a PrebuildOutput>,
        warnings: &'a mut Vec<BuildPlanWarning>,
    ) -> Result<Self, BuildPlanConstructError> {
        Ok(Self {
            input: resolved,
            rel: resolved.relations_for(config.configuration().backend)?,
            config,
            input_directive,
            prebuild_config,
            warnings,

            res: BuildPlan::default(),
            pending: Vec::new(),
            resolved: HashSet::new(),
            warned_missing_supported_targets: HashSet::new(),
            package_file_sets: HashMap::new(),
            package_native_config: HashMap::new(),
            native_toolchains: HashMap::new(),
            #[cfg(debug_assertions)]
            need_node_sources: HashMap::new(),
        })
    }

    pub(super) fn finish(self) -> BuildPlan {
        self.res
    }

    pub(super) fn build(
        &mut self,
        input: impl Iterator<Item = ArtifactKey>,
    ) -> Result<(), BuildPlanConstructError> {
        assert!(
            self.pending.is_empty(),
            "Pending nodes should be empty before starting the build"
        );

        let input = input.collect::<Vec<_>>();
        self.res.requested_artifacts.extend(input.iter().cloned());

        for artifact in &input {
            self.need_artifact_provider(artifact);
        }

        while let Some(node) = self.pending.pop() {
            // check if the node is already resolved
            if self.resolved.contains(&node) {
                // Already resolved, skip
                continue;
            }

            // Debug builds: wrap dependency computation in a panic-reporting shim.
            // If a panic occurs, we log the need_node call-sites for this node and
            // then resume unwinding to preserve the original backtrace.
            #[cfg(debug_assertions)]
            {
                self.build_action_dependencies_with_panic_report(node)?;
            }

            // Release builds: keep the hot path clean — no catch_unwind, no extra logging.
            #[cfg(not(debug_assertions))]
            {
                self.build_action_dependencies(node)?;
            }
        }

        for artifact in &self.res.requested_artifacts {
            assert!(
                self.res.artifacts.provider(artifact).is_some(),
                "requested artifact {artifact:?} has no provider in the build plan"
            );
        }
        self.res.artifacts.validate();
        self.warn_moon_cc_overrides();

        Ok(())
    }

    /// Schedule a new action for dependency expansion.
    ///
    /// Calling this repeatedly is harmless: pending and planned actions are
    /// deduplicated independently of their artifact requirements.
    // #[track_caller] lets us capture the call-site (file:line:column) of need_node
    // so we can report where a node was requested if a later dependency build panics.
    #[cfg_attr(debug_assertions, track_caller)]
    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn need_node(&mut self, node: BuildPlanNode) -> BuildPlanNode {
        #[cfg(debug_assertions)]
        {
            // Record the call-site that scheduled this node for later diagnostics.
            let loc = std::panic::Location::caller();
            self.need_node_sources.entry(node).or_default().push((
                loc.file(),
                loc.line(),
                loc.column(),
            ));
            // Emit a debug log so we can correlate scheduling with later panics in logs.
            tracing::debug!(
                target: "build_plan",
                ?node,

                "need_node called"
            );
        }

        if !self.resolved.contains(&node) {
            self.pending.push(node);
            self.res.backend.insert(node);
        }
        node
    }

    /// Mark a planned action as resolved into a concrete action specification.
    #[instrument(level = Level::DEBUG, skip(self))]
    pub(super) fn resolved_node(&mut self, node: BuildPlanNode) {
        debug_assert!(
            !self.resolved.contains(&node),
            "Node {:?} should not be resolved twice",
            node
        );
        debug_assert!(
            self.res.backend.contains(&node),
            "Node {:?} should be in the plan before resolving",
            node
        );
        self.resolved.insert(node);

        // Ensure the resolved data is present in the build plan.
        // Panics if the node is not present in the resolved data.
        self.ensure_resolved(node);
        self.register_artifact_outputs(node);
    }

    fn optimizes_wasm(&self, target: BuildTarget) -> bool {
        if !matches!(self.config.backend(), BackendConfig::Wasm { .. })
            || self.config.configuration().profile != OptLevel::Release
        {
            return false;
        }
        // Binaryen 125 cannot decode the wide arithmetic opcodes that moonc
        // emits on request. Remove this exception when the shipped tool can.
        let package = self.input.pkg_dirs.get_package(target.package);
        let module = self.input.pkg_dirs.module_info(package.module);
        let wasm_flags = package
            .raw
            .link
            .as_ref()
            .and_then(|link| link.wasm.as_ref())
            .and_then(|config| config.flags.as_deref())
            .unwrap_or_default();
        !wasm_flags
            .iter()
            .chain(module.link_flags.iter().flatten())
            .any(|flag| flag == "-wide-arithmetic")
    }

    fn link_provider(&self, target: BuildTarget) -> BuildPlanNode {
        if self.links_wasm_objects(target) {
            BuildPlanNode::LinkWasmObjects(target)
        } else {
            BuildPlanNode::LinkCore(target)
        }
    }

    fn register_artifact_outputs(&mut self, node: BuildPlanNode) {
        match node {
            BuildPlanNode::Check(target) => {
                self.res.artifacts.provide(
                    node,
                    ArtifactKey::CheckMi {
                        package: target.package,
                        target_kind: target.kind,
                    },
                );
            }
            BuildPlanNode::BuildCore(target) => {
                let emits_mi = self
                    .res
                    .backend
                    .build_target_infos
                    .get(&target)
                    .is_some_and(|info| {
                        info.check_mi_against.is_none() && !info.no_mi() && !target.kind.is_test()
                    });
                if emits_mi {
                    self.res.artifacts.provide(
                        node,
                        ArtifactKey::BuildMi {
                            package: target.package,
                            target_kind: target.kind,
                        },
                    );
                }
                self.res.artifacts.provide(
                    node,
                    ArtifactKey::CoreIr {
                        package: target.package,
                        target_kind: target.kind,
                    },
                );
            }
            BuildPlanNode::BuildVirtual(package) => {
                self.res
                    .artifacts
                    .provide(node, ArtifactKey::VirtualContractMi { package });
            }
            BuildPlanNode::EmitProof(target) => {
                self.res.artifacts.provide(
                    node,
                    ArtifactKey::ProofMi {
                        package: target.package,
                        target_kind: target.kind,
                    },
                );
                self.res.artifacts.provide(
                    node,
                    ArtifactKey::ProofWhyml {
                        package: target.package,
                        target_kind: target.kind,
                    },
                );
            }
            BuildPlanNode::BuildCStub(package, index) => {
                let pkg = self.input.pkg_dirs.get_package(package);
                let source = &pkg.c_stub_files[index as usize];
                self.res.artifacts.provide(
                    node,
                    ArtifactKey::CStubObject {
                        package,
                        source: package_file_key(&pkg.root_path, source),
                    },
                );
            }
            BuildPlanNode::ArchiveOrLinkCStubs(package) => {
                self.res
                    .artifacts
                    .provide(node, ArtifactKey::CStubLibrary { package });
            }
            BuildPlanNode::LinkCore(target) | BuildPlanNode::LinkWasmObjects(target) => {
                let artifact = if self.config.configuration().backend.is_native() {
                    ArtifactKey::LinkedCore {
                        package: target.package,
                        target_kind: target.kind,
                    }
                } else if self.optimizes_wasm(target) {
                    ArtifactKey::LinkedWasm {
                        package: target.package,
                        target_kind: target.kind,
                    }
                } else {
                    ArtifactKey::Executable {
                        package: target.package,
                        target_kind: target.kind,
                    }
                };
                self.res.artifacts.provide(node, artifact);
            }
            BuildPlanNode::BuildWasmObject(object) => {
                let artifact = match object {
                    WasmObject::Main(target) => ArtifactKey::WasmMainObject {
                        package: target.package,
                        target_kind: target.kind,
                    },
                    WasmObject::Library(package) => ArtifactKey::WasmLibraryObject { package },
                };
                self.res.artifacts.provide(node, artifact);
            }
            BuildPlanNode::PrintWat(target) => {
                self.res.artifacts.provide(
                    node,
                    ArtifactKey::WasmText {
                        package: target.package,
                        target_kind: target.kind,
                    },
                );
            }
            BuildPlanNode::OptimizeWasm(target) | BuildPlanNode::MakeExecutable(target) => {
                self.res.artifacts.provide(
                    node,
                    ArtifactKey::Executable {
                        package: target.package,
                        target_kind: target.kind,
                    },
                );
            }
            BuildPlanNode::CompileGeneratedC(target) => {
                self.res.artifacts.provide(
                    node,
                    ArtifactKey::GeneratedCObject {
                        package: target.package,
                        target_kind: target.kind,
                    },
                );
            }
            BuildPlanNode::ArchiveForeignLibrary(package) => {
                self.res
                    .artifacts
                    .provide(node, ArtifactKey::ForeignLibrary { package });
            }
            BuildPlanNode::GenerateDsym(_) => {}
            BuildPlanNode::GenerateTestDriver(target) => {
                self.res.artifacts.provide(
                    node,
                    ArtifactKey::GeneratedTestDriver {
                        package: target.package,
                        target_kind: target.kind,
                    },
                );
            }
            BuildPlanNode::GenerateTestInfo(target) => {
                self.res.artifacts.provide(
                    node,
                    ArtifactKey::GeneratedTestMetadata {
                        package: target.package,
                        target_kind: target.kind,
                    },
                );
            }
            BuildPlanNode::GenerateNodeTestPackageConfig(package) => {
                self.res
                    .artifacts
                    .provide(node, ArtifactKey::NodeTestPackageConfig { package });
            }
            BuildPlanNode::BuildRuntimeObject(index) => {
                let info = self
                    .res
                    .backend
                    .runtime_info
                    .as_ref()
                    .expect("runtime info should be present for runtime object nodes");
                self.res.artifacts.provide(
                    node,
                    ArtifactKey::RuntimeObject {
                        source: runtime_source_key(&info.source_files[index as usize]),
                    },
                );
            }
            BuildPlanNode::BuildRuntimeLib => {
                self.res
                    .artifacts
                    .provide(node, ArtifactKey::RuntimeLibrary);
            }
            BuildPlanNode::GenerateMbti(target) => {
                self.res.artifacts.provide(
                    node,
                    ArtifactKey::GeneratedMbti {
                        package: target.package,
                        target_kind: target.kind,
                    },
                );
            }
            BuildPlanNode::BuildDocs(module) => {
                self.res
                    .artifacts
                    .provide(node, ArtifactKey::DocsDir { module });
            }
        }
    }

    /// Record an artifact requirement and schedule the artifact rule's unique
    /// provider. The caller names only the artifact it consumes.
    pub(super) fn require_artifact(&mut self, consumer: BuildPlanNode, artifact: ArtifactKey) {
        self.need_artifact_provider(&artifact);
        self.res.artifacts.require(consumer, artifact);
    }

    /// Schedule the action that provides one requested or required artifact.
    fn need_artifact_provider(&mut self, artifact: &ArtifactKey) {
        let provider = match artifact {
            ArtifactKey::CheckMi {
                package,
                target_kind,
            } => BuildPlanNode::Check(package.build_target(*target_kind)),
            ArtifactKey::BuildMi {
                package,
                target_kind,
            }
            | ArtifactKey::CoreIr {
                package,
                target_kind,
            } => BuildPlanNode::BuildCore(package.build_target(*target_kind)),
            ArtifactKey::VirtualContractMi { package } => BuildPlanNode::BuildVirtual(*package),
            ArtifactKey::ProofMi {
                package,
                target_kind,
            }
            | ArtifactKey::ProofWhyml {
                package,
                target_kind,
            } => BuildPlanNode::EmitProof(package.build_target(*target_kind)),
            ArtifactKey::CStubObject { package, source } => {
                let pkg = self.input.pkg_dirs.get_package(*package);
                let index = pkg
                    .c_stub_files
                    .iter()
                    .position(|path| package_file_key(&pkg.root_path, path) == *source)
                    .expect("C stub artifact should name a declared C source");
                BuildPlanNode::BuildCStub(*package, index as u32)
            }
            ArtifactKey::CStubLibrary { package } => BuildPlanNode::ArchiveOrLinkCStubs(*package),
            ArtifactKey::LinkedCore {
                package,
                target_kind,
            } => BuildPlanNode::LinkCore(package.build_target(*target_kind)),
            ArtifactKey::LinkedWasm {
                package,
                target_kind,
            } => self.link_provider(package.build_target(*target_kind)),
            ArtifactKey::WasmMainObject {
                package,
                target_kind,
            } => {
                BuildPlanNode::BuildWasmObject(WasmObject::Main(package.build_target(*target_kind)))
            }
            ArtifactKey::WasmLibraryObject { package } => {
                BuildPlanNode::BuildWasmObject(WasmObject::Library(*package))
            }
            ArtifactKey::GeneratedCObject {
                package,
                target_kind,
            } => BuildPlanNode::CompileGeneratedC(package.build_target(*target_kind)),
            ArtifactKey::ForeignLibrary { package } => {
                assert!(
                    self.config.configuration().backend.is_native(),
                    "foreign-library archives are only planned for Native and LLVM"
                );
                BuildPlanNode::ArchiveForeignLibrary(*package)
            }
            ArtifactKey::WasmText {
                package,
                target_kind,
            } => BuildPlanNode::PrintWat(package.build_target(*target_kind)),
            ArtifactKey::Executable {
                package,
                target_kind,
            } => {
                let target = package.build_target(*target_kind);
                if self.config.configuration().backend.is_native() {
                    BuildPlanNode::MakeExecutable(target)
                } else if self.optimizes_wasm(target) {
                    BuildPlanNode::OptimizeWasm(target)
                } else {
                    self.link_provider(target)
                }
            }
            ArtifactKey::GeneratedTestDriver {
                package,
                target_kind,
            } => BuildPlanNode::GenerateTestDriver(package.build_target(*target_kind)),
            ArtifactKey::GeneratedTestMetadata {
                package,
                target_kind,
            } => BuildPlanNode::GenerateTestInfo(package.build_target(*target_kind)),
            ArtifactKey::NodeTestPackageConfig { package } => {
                BuildPlanNode::GenerateNodeTestPackageConfig(*package)
            }
            ArtifactKey::RuntimeObject { source } => {
                let info = self
                    .res
                    .backend
                    .runtime_info
                    .as_ref()
                    .expect("runtime info should be planned before its object requirements");
                let index = info
                    .source_files
                    .iter()
                    .position(|path| runtime_source_key(path) == *source)
                    .expect("runtime artifact should name a runtime source");
                BuildPlanNode::BuildRuntimeObject(index as u32)
            }
            ArtifactKey::RuntimeLibrary => BuildPlanNode::BuildRuntimeLib,
            ArtifactKey::GeneratedMbti {
                package,
                target_kind,
            } => BuildPlanNode::GenerateMbti(package.build_target(*target_kind)),
            ArtifactKey::DocsDir { module } => BuildPlanNode::BuildDocs(*module),
        };

        self.need_node(provider);
    }

    fn ensure_resolved(&self, node: BuildPlanNode) {
        match node {
            BuildPlanNode::Check(build_target)
            | BuildPlanNode::EmitProof(build_target)
            | BuildPlanNode::BuildCore(build_target)
            | BuildPlanNode::GenerateTestInfo(build_target) => {
                let pkg = self.input.pkg_dirs.get_package(build_target.package);
                if pkg.has_implementation() {
                    assert!(
                        self.res
                            .backend
                            .build_target_infos
                            .contains_key(&build_target),
                        "Build target info for {:?} should be present when resolving node {:?}",
                        build_target,
                        node
                    );
                }
            }
            BuildPlanNode::BuildCStub(build_target, _)
            | BuildPlanNode::ArchiveOrLinkCStubs(build_target) => {
                assert!(
                    self.res.backend.c_stubs_info.contains_key(&build_target),
                    "C stubs info for {:?} should be present when resolving node {:?}",
                    build_target,
                    node
                );
            }
            BuildPlanNode::LinkCore(build_target) => {
                assert!(
                    self.res.backend.link_core_info.contains_key(&build_target),
                    "Link core info for {:?} should be present when resolving node {:?}",
                    build_target,
                    node
                );
            }
            BuildPlanNode::BuildWasmObject(object) => {
                assert!(
                    self.res.backend.wasm_object_info.contains_key(&object),
                    "Wasm object info for {:?} should be present when resolving node {:?}",
                    object,
                    node
                );
            }
            BuildPlanNode::LinkWasmObjects(build_target) => {
                assert!(
                    self.res.backend.wasm_link_info.contains_key(&build_target),
                    "Wasm link info for {:?} should be present when resolving node {:?}",
                    build_target,
                    node
                );
            }
            BuildPlanNode::MakeExecutable(build_target)
            | BuildPlanNode::GenerateDsym(build_target) => {
                assert!(
                    self.res
                        .backend
                        .make_executable_info
                        .contains_key(&build_target),
                    "Make executable info for {:?} should be present when resolving node {:?}",
                    build_target,
                    node
                );
                if matches!(node, BuildPlanNode::GenerateDsym(_)) {
                    assert!(
                        self.res.backend.dsymutil.is_some(),
                        "dSYM info for {:?} should be present when resolving node {:?}",
                        build_target,
                        node
                    );
                }
            }
            BuildPlanNode::CompileGeneratedC(build_target) => {
                assert!(
                    self.res
                        .backend
                        .compile_generated_c_info
                        .contains_key(&build_target),
                    "Compile generated C info for {:?} should be present when resolving node {:?}",
                    build_target,
                    node
                );
            }
            BuildPlanNode::ArchiveForeignLibrary(package) => {
                assert!(
                    self.res.backend.foreign_library_info.contains_key(&package)
                        && self.res.backend.runtime_info.is_some(),
                    "Foreign library and runtime info for {:?} should be present when resolving node {:?}",
                    package,
                    node
                );
            }
            BuildPlanNode::OptimizeWasm(_)
            | BuildPlanNode::PrintWat(_)
            | BuildPlanNode::GenerateTestDriver(_)
            | BuildPlanNode::GenerateNodeTestPackageConfig(_)
            | BuildPlanNode::GenerateMbti(_) => (),
            BuildPlanNode::BuildRuntimeObject(index) => {
                let info = self
                    .res
                    .backend
                    .runtime_info
                    .as_ref()
                    .expect("Runtime info should be present for runtime object nodes");
                assert!(
                    (index as usize) < info.source_files.len(),
                    "Runtime source index {} should be present when resolving node {:?}",
                    index,
                    node
                );
            }
            BuildPlanNode::BuildRuntimeLib => {
                assert!(
                    self.res.backend.runtime_info.is_some(),
                    "Runtime info should be present when resolving node {:?}",
                    node
                );
            }
            BuildPlanNode::BuildDocs(_) => (),
            BuildPlanNode::BuildVirtual(_build_target) => (),
        }
    }

    /// Debug-only helper that runs build_action_dependencies with panic capture and reporting.
    /// - On panic, logs all call-sites that scheduled the node via need_node, then resumes unwind
    ///   to keep the original panic and backtrace intact.
    /// - Keeps release path and performance unchanged.
    #[cfg(debug_assertions)]
    fn build_action_dependencies_with_panic_report(
        &mut self,
        node: BuildPlanNode,
    ) -> Result<(), BuildPlanConstructError> {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        match catch_unwind(AssertUnwindSafe(|| self.build_action_dependencies(node))) {
            Ok(r) => r,
            Err(payload) => {
                // Report source call-sites for this node to aid debugging
                if let Some(sources) = self.need_node_sources.get(&node) {
                    tracing::error!(target: "build_plan", ?node, "build_action_dependencies panicked for node; below are need_node call-sites:");
                    for (file, line, column) in sources {
                        tracing::error!(
                            target: "build_plan",
                            file = *file,
                            line = *line,
                            column = *column,
                            "need_node at {file}:{line}:{column}"
                        );
                    }
                } else {
                    tracing::error!(target: "build_plan", ?node, "build_action_dependencies panicked for node; no need_node sources recorded");
                }
                std::panic::resume_unwind(payload);
            }
        }
    }

    /// Resolve one action and register its artifact requirements.
    fn build_action_dependencies(
        &mut self,
        node: BuildPlanNode,
    ) -> Result<(), BuildPlanConstructError> {
        match node {
            BuildPlanNode::Check(target) => self.build_check(node, target),
            BuildPlanNode::EmitProof(target) => self.build_proof_node(node, target),
            BuildPlanNode::BuildCore(target) => self.build_build(node, target),
            BuildPlanNode::BuildCStub(target, index) => {
                self.build_build_c_stub(node, target, index)
            }
            BuildPlanNode::ArchiveOrLinkCStubs(target) => {
                self.build_archive_or_link_c_stubs(node, target)
            }
            BuildPlanNode::LinkCore(target) => self.build_link_core(node, target),
            BuildPlanNode::BuildWasmObject(object) => self.build_wasm_object(node, object),
            BuildPlanNode::LinkWasmObjects(target) => self.build_link_wasm_objects(node, target),
            BuildPlanNode::OptimizeWasm(target) => {
                self.require_artifact(
                    node,
                    ArtifactKey::LinkedWasm {
                        package: target.package,
                        target_kind: target.kind,
                    },
                );
                self.resolved_node(node);
                Ok(())
            }
            BuildPlanNode::PrintWat(target) => {
                self.require_artifact(
                    node,
                    ArtifactKey::Executable {
                        package: target.package,
                        target_kind: target.kind,
                    },
                );
                self.resolved_node(node);
                Ok(())
            }
            BuildPlanNode::MakeExecutable(target) => self.build_native_executable(node, target),
            BuildPlanNode::CompileGeneratedC(target) => {
                self.build_compile_generated_c(node, target)
            }
            BuildPlanNode::ArchiveForeignLibrary(package) => {
                self.build_foreign_library(node, package)
            }
            BuildPlanNode::GenerateDsym(_) => {
                unreachable!("GenerateDsym nodes are resolved with their MakeExecutable node")
            }
            BuildPlanNode::GenerateTestInfo(target) => self.build_gen_test_info(node, target),
            BuildPlanNode::GenerateTestDriver(target) => {
                self.require_artifact(
                    node,
                    ArtifactKey::GeneratedTestMetadata {
                        package: target.package,
                        target_kind: target.kind,
                    },
                );
                self.resolved_node(node);
                Ok(())
            }
            BuildPlanNode::GenerateNodeTestPackageConfig(_) => {
                self.resolved_node(node);
                Ok(())
            }
            BuildPlanNode::BuildRuntimeObject(index) => self.build_runtime_object(node, index),
            BuildPlanNode::BuildRuntimeLib => self.build_runtime_lib(node),
            BuildPlanNode::GenerateMbti(target) => self.build_generate_mbti(node, target),
            BuildPlanNode::BuildDocs(module_id) => self.build_build_docs(node, module_id),
            BuildPlanNode::BuildVirtual(target) => self.build_parse_mbti(node, target),
        }
    }

    /// Populate the target info for the given target, if not already present.
    pub(super) fn populate_target_info(&mut self, target: BuildTarget) {
        if self.res.backend.build_target_infos.contains_key(&target) {
            // Already populated
            return;
        }

        // Resolve the source files
        let info = self.resolve_mbt_files_for_node(target);
        if target.kind == crate::model::TargetKind::BlackboxTest {
            self.warn_if_main_package_uses_blackbox_inputs(target.package, &info.regular_files);
        }
        self.res.backend.build_target_infos.insert(target, info);
    }
}
