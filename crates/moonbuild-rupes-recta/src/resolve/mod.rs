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

//! Package discovery and resolution from already synchronized modules.
//!
//! Discovery produces [`DiscoveredProject`]; package resolution adds validated
//! package relationships to produce [`ResolvedProject`]. Dependency acquisition
//! and script declaration preparation belong to `moonbuild::prepare`.

use crate::{
    discover::{
        DiscoverError, DiscoverResult, DiscoveryWarning, SingleFileSourceKind, discover_for_build,
    },
    pkg_solve::{self, PackageRelations, PackageResolutionError, PackageWarning},
    special_cases::self_coverage,
};
use log::{debug, info};
use moonutil::{
    diagnostic::ManifestSources,
    manifest::MoonMod,
    package::Import,
    resolution::{DirSyncResult, ModuleDependencyGraph, ModuleId},
    target::TargetBackend,
};
use std::{
    collections::{BTreeMap, HashSet},
    ops::Deref,
    path::Path,
};
use tracing::instrument;

/// A project's modules and packages before solving package dependencies.
#[derive(Debug, Clone)]
pub struct DiscoveredProject {
    /// Selected modules and their dependency edges.
    pub module_graph: ModuleDependencyGraph,
    /// Module directories
    pub module_dirs: DirSyncResult,
    /// Package declarations and file sets.
    pub pkg_dirs: DiscoverResult,
    /// Keep graph injection consistent with coverage sources added during discovery.
    pub(crate) enable_coverage: bool,
}

/// A project with both module dependencies and package relationships resolved.
///
/// Keeps package relationships paired with the declarations used to resolve them.
#[derive(Debug, Clone)]
pub struct ResolvedProject {
    pub discovered: DiscoveredProject,
    /// Each backend owns its imports, virtual-package associations, and support.
    pub package_relations: BTreeMap<TargetBackend, PackageRelations>,
}

/// A caller requested a backend that was not included in package resolution.
#[derive(Debug, thiserror::Error)]
#[error("Package relationships for backend '{backend}' have not been resolved")]
pub struct UnresolvedBackend {
    pub backend: TargetBackend,
}

impl ResolvedProject {
    /// Select already resolved relationships without resolving additional backends.
    pub fn relations_for(
        &self,
        backend: TargetBackend,
    ) -> Result<&PackageRelations, UnresolvedBackend> {
        self.package_relations
            .get(&backend)
            .ok_or(UnresolvedBackend { backend })
    }
}

/// A resolved project provides read-only access to its modules and packages.
impl Deref for ResolvedProject {
    type Target = DiscoveredProject;

    fn deref(&self) -> &Self::Target {
        &self.discovered
    }
}

/// The outcome of one package-resolution attempt, including nonfatal problems.
/// Owns the declarations referenced by warning package IDs even when resolution
/// fails. Only a successful attempt can become a `ResolvedProject`.
#[derive(Debug)]
#[must_use]
pub struct PackageResolution {
    discovered: DiscoveredProject,
    warnings: Vec<PackageWarning>,
    relations: Result<BTreeMap<TargetBackend, PackageRelations>, PackageResolutionError>,
}

impl PackageResolution {
    pub fn discovered(&self) -> &DiscoveredProject {
        &self.discovered
    }

    pub fn warnings(&self) -> &[PackageWarning] {
        &self.warnings
    }

    /// Consume the attempt after inspecting its warnings. This performs no output.
    pub fn into_result(self) -> Result<ResolvedProject, PackageResolutionError> {
        Ok(ResolvedProject {
            discovered: self.discovered,
            package_relations: self.relations?,
        })
    }
}

impl DiscoveredProject {
    /// Resolve the requested backends in order, skipping duplicates and stopping
    /// at the first error. Performs no user-facing output. Warnings and their
    /// declaration context remain available even if validation fails.
    #[instrument(skip_all)]
    pub fn resolve_packages(self, backends: &[TargetBackend]) -> PackageResolution {
        // A written import can be active on several backends. Keep its warning once,
        // while preserving separate occurrences in different conditional imports.
        let mut implicit_aliases = HashSet::new();
        let mut executable_dependencies = HashSet::new();
        let mut experimental_dependencies = HashSet::new();
        let mut warnings = Vec::new();
        let relations = backends
            .iter()
            .try_fold(BTreeMap::new(), |mut relations, &backend| {
                if relations.contains_key(&backend) {
                    return Ok(relations);
                }
                let mut backend_warnings = Vec::new();
                let result = pkg_solve::resolve_packages(
                    &self.module_graph,
                    &self.pkg_dirs,
                    self.enable_coverage,
                    backend,
                    &mut backend_warnings,
                );
                // Preserve warnings from a failing backend before returning its error.
                warnings.extend(
                    backend_warnings
                        .into_iter()
                        .filter(|warning| match warning {
                            PackageWarning::ImplicitBlackboxAlias {
                                importer,
                                dependency,
                                declaration,
                            } => implicit_aliases.insert((
                                *importer,
                                *dependency,
                                declaration.as_ref().map(|source| source.location.clone()),
                            )),
                            PackageWarning::ExecutableDependency {
                                importer,
                                dependency,
                                import_kind,
                            } => executable_dependencies.insert((
                                *importer,
                                *dependency,
                                *import_kind,
                            )),
                            PackageWarning::ExperimentalDependency {
                                importer,
                                dependency,
                            } => experimental_dependencies.insert((*importer, *dependency)),
                        }),
                );
                let packages = result?;
                info!("Package dependency resolution completed successfully");
                debug!(
                    "Package dependency graph has {} nodes",
                    packages.dep_graph.node_count()
                );
                relations.insert(backend, packages);
                Ok(relations)
            });
        PackageResolution {
            discovered: self,
            warnings,
            relations,
        }
    }

    /// Returns the input/root modules of the project.
    ///
    /// This is a role in the current resolution graph, not a check of
    /// `ModuleSourceKind::Local`.
    pub fn local_modules(&self) -> &[ModuleId] {
        self.module_graph.input_module_ids()
    }

    pub fn module_info(&self, id: ModuleId) -> &MoonMod {
        self.pkg_dirs.module_info(id)
    }
}

/// Settings for package discovery after module dependencies are synchronized.
#[derive(Debug, Default)]
pub struct DiscoveryConfig {
    /// Keep discovery's coverage sources and package resolution's imports aligned.
    pub enable_coverage: bool,
    pub jobs: Option<usize>,
}

/// Discover packages from already synced dependencies without solving imports.
/// Warnings are appended independently of success; the caller owns reporting.
#[instrument(skip_all)]
pub fn discover_synced_project(
    cfg: &DiscoveryConfig,
    synced_dependencies: (ModuleDependencyGraph, DirSyncResult),
    sources: Option<&ManifestSources>,
    warnings: &mut Vec<DiscoveryWarning>,
) -> Result<DiscoveredProject, DiscoverError> {
    let (module_graph, dir_sync_result) = synced_dependencies;

    let mut discover_result =
        discover_for_build(&module_graph, &dir_sync_result, cfg.jobs, sources, warnings)?;
    if cfg.enable_coverage {
        self_coverage::augment_builtin_sources(&module_graph, &mut discover_result);
    }

    info!(
        "Package discovery completed, found {} packages",
        discover_result.package_count()
    );

    Ok(DiscoveredProject {
        module_graph,
        module_dirs: dir_sync_result,
        pkg_dirs: discover_result,
        enable_coverage: cfg.enable_coverage,
    })
}

/// Discover the supplied modules and synthesize a package from a prepared
/// single-file declaration. Dependencies must already be available on disk.
/// `source_file` preserves the invoked filename, including symlinks.
/// Warnings are appended independently of success; the caller owns reporting.
#[instrument(skip_all)]
#[allow(clippy::too_many_arguments)]
pub fn discover_single_file_project(
    cfg: &DiscoveryConfig,
    synced_dependencies: (ModuleDependencyGraph, DirSyncResult),
    source_file: &Path,
    source_kind: SingleFileSourceKind,
    run_mode: bool,
    imports: Vec<Import>,
    warn_list: Option<String>,
    sources: Option<&ManifestSources>,
    warnings: &mut Vec<DiscoveryWarning>,
) -> Result<DiscoveredProject, DiscoverError> {
    let (module_graph, dir_sync_result) = synced_dependencies;
    // Discover all packages in resolved modules
    let mut discover_result =
        discover_for_build(&module_graph, &dir_sync_result, cfg.jobs, sources, warnings)?;
    // Synthesize the single-file package with only its declared imports.
    crate::discover::synth::build_synth_single_file_package(
        source_file,
        source_kind,
        &module_graph,
        &mut discover_result,
        run_mode,
        imports,
        warn_list,
    )?;

    let discovered = DiscoveredProject {
        module_graph,
        module_dirs: dir_sync_result,
        pkg_dirs: discover_result,
        enable_coverage: cfg.enable_coverage,
    };
    Ok(discovered)
}
