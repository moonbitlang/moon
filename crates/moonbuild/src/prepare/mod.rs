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

//! Dependency preparation, package discovery, and package-resolution diagnostics.

mod single_file;
#[cfg(test)]
mod tests;
pub use single_file::discover_single_file_project;

use anyhow::Context;
use moonbuild_rupes_recta::{
    DiscoveredProject, DiscoveryConfig, ResolvedProject,
    discover::{DiscoverError, DiscoveryWarning},
    model::TargetKind,
    pkg_solve::PackageWarning,
    resolve::PackageResolution,
};
use mooncake::pkg::sync::{SyncOptions, auto_sync};
use moonutil::{
    cache::CacheRoot,
    diagnostic::{DEPRECATED_SYNTAX, DiagnosticReporter, ManifestWarning, UNUSED_PACKAGE},
    manifest::{ModuleManifestWarning, PackageManifestWarning},
    project::PackageDirs,
    resolution::{DirSyncResult, ModuleDependencyGraph},
    user_log::UserLog,
};
use tracing::{debug, info, instrument};

/// Settings for dependency preparation and subsequent package discovery.
#[derive(Debug)]
pub struct ProjectPreparationConfig {
    sync: SyncOptions,
    dependency_source_cache: CacheRoot,
    enable_coverage: bool,
}

impl ProjectPreparationConfig {
    /// Create project preparation settings with the requested module sync policy
    /// and defaults for the remaining options.
    pub fn new(frozen: bool, enable_coverage: bool) -> Self {
        Self {
            sync: SyncOptions {
                frozen,
                ..Default::default()
            },
            dependency_source_cache: CacheRoot::Disabled,
            enable_coverage,
        }
    }

    /// Use the same parallelism limit for dependency preparation and package discovery.
    pub fn with_jobs(mut self, jobs: Option<usize>) -> Self {
        self.sync.jobs = jobs;
        self
    }

    /// Suppress dependency acquisition progress, retaining module resolution warnings.
    pub fn with_quiet_sync(mut self, quiet: bool) -> Self {
        self.sync.quiet = quiet;
        self
    }

    /// Use a shared source cache for single-file dependencies.
    /// Normal project dependencies remain in the project's `.mooncakes` directory.
    pub fn with_dependency_source_cache(mut self, cache: CacheRoot) -> Self {
        self.dependency_source_cache = cache;
        self
    }
}

/// Failures while preparing dependencies and script declarations for discovery.
#[derive(Debug, thiserror::Error)]
pub enum ProjectPreparationError {
    #[error("Failed to resolve the module dependency graph")]
    SyncModulesError(#[source] anyhow::Error),

    #[error("Failed to parse single file front matter configuration")]
    SingleFileParseError(#[source] anyhow::Error),

    #[error("Failed when discovering packages")]
    DiscoverError(#[from] DiscoverError),

    #[error(transparent)]
    DiagnosticOutput(anyhow::Error),
}

/// Resolve module sources and versions and synchronize their directories for
/// package discovery. This does not resolve package imports.
#[instrument(skip_all)]
fn sync_module_dependencies(
    cfg: &ProjectPreparationConfig,
    dirs: &PackageDirs,
    user_log: &UserLog,
) -> Result<(ModuleDependencyGraph, DirSyncResult), ProjectPreparationError> {
    info!(
        "Starting dependency sync for source directory: {}",
        dirs.source_dir.display()
    );
    debug!("Resolve config: sync={:?}", cfg.sync);

    let (module_graph, dir_sync_result) =
        auto_sync(dirs, &cfg.sync, user_log).map_err(ProjectPreparationError::SyncModulesError)?;
    info!("Module dependency resolution completed successfully");
    debug!("Resolved {} modules", module_graph.module_count());

    Ok((module_graph, dir_sync_result))
}

/// Synchronize module dependencies and discover packages.
/// Callers can select packages and backends before resolving package imports.
/// This step does not acquire the target-directory lock.
pub fn sync_and_discover_project(
    preparation_config: &ProjectPreparationConfig,
    dirs: &PackageDirs,
    user_log: &UserLog,
    reporter: &dyn DiagnosticReporter,
) -> anyhow::Result<DiscoveredProject> {
    std::fs::create_dir_all(&dirs.target_dir).with_context(|| {
        format!(
            "Failed to create target directory: '{}'",
            dirs.target_dir.display()
        )
    })?;
    let synced_modules = sync_module_dependencies(preparation_config, dirs, user_log)?;
    let mut warnings = Vec::new();
    let result = moonbuild_rupes_recta::discover_synced_project(
        &DiscoveryConfig {
            enable_coverage: preparation_config.enable_coverage,
            jobs: preparation_config.sync.jobs,
        },
        synced_modules,
        &mut warnings,
    );
    report_discovery_warnings(warnings, user_log, reporter)?;
    result.context("Failed when discovering packages")
}

/// Deliver discovery notices before propagating the discovery result, including
/// on failure. Module roles select author-facing notices; diagnostic promotion
/// and the decision to stop remain with the command's reporter.
pub fn report_discovery_warnings(
    warnings: Vec<DiscoveryWarning>,
    user_log: &UserLog,
    reporter: &dyn DiagnosticReporter,
) -> anyhow::Result<()> {
    for warning in warnings {
        match warning {
            DiscoveryWarning::ModuleManifest {
                is_project_owned: true,
                warning,
            } => match warning {
                ModuleManifestWarning::DeprecatedSyntax {
                    path,
                    message,
                    span,
                    source_text,
                    warn_list,
                } => {
                    reporter.report(ManifestWarning {
                        code: DEPRECATED_SYNTAX,
                        path,
                        message,
                        span: Some(span),
                        source_text: Some(source_text),
                        warn_list,
                        fix: None,
                    })?;
                }
                warning => user_log.warn(warning.to_string()),
            },
            DiscoveryWarning::PackageManifest {
                is_project_owned: true,
                path,
                module_warn_list,
                warning,
            } => match warning {
                PackageManifestWarning::DeprecatedSyntax {
                    message,
                    span,
                    source_text,
                    warn_list,
                    fix,
                } => {
                    reporter.report(ManifestWarning {
                        code: DEPRECATED_SYNTAX,
                        path,
                        span,
                        source_text,
                        message,
                        warn_list: format!(
                            "{}{warn_list}",
                            module_warn_list.as_deref().unwrap_or_default()
                        ),
                        fix,
                    })?;
                }
                warning => user_log.warn(warning.to_string()),
            },
            DiscoveryWarning::AmbiguousPackageName {
                is_project_owned: true,
                package,
            } => {
                user_log.warn(format!(
                    "Package `{}` in module `{}` has the same import path as a major-version module. \
                     Consider renaming package `{}` to avoid ambiguity.",
                    package, package.module().name(), package.package(),
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Deliver package-resolution diagnostics using the caller's
/// output interfaces. Deliver warnings even when resolution failed; warning
/// promotion and whether to continue belong to the caller's command policy.
pub fn report_package_resolution(
    resolution: PackageResolution,
    user_log: &UserLog,
    reporter: &dyn DiagnosticReporter,
) -> anyhow::Result<ResolvedProject> {
    for warning in resolution.warnings() {
        report_package_warning(resolution.discovered(), warning, user_log, reporter)?;
    }
    resolution
        .into_result()
        .context("Failed to solve package relationship")
}

fn report_package_warning(
    project: &DiscoveredProject,
    warning: &PackageWarning,
    user_log: &UserLog,
    reporter: &dyn DiagnosticReporter,
) -> anyhow::Result<()> {
    match warning {
        PackageWarning::ImplicitBlackboxAlias {
            importer,
            dependency,
            declaration,
        } => {
            let package = project.pkg_dirs.get_package(*importer);
            let dependency = project.pkg_dirs.get_package(*dependency);
            let module = project.pkg_dirs.module_info(package.module);
            let message = format!(
                "Blackbox tests implicitly import `{}` as `@{}`. Give `{}` a different alias.",
                package.fqn,
                package.fqn.short_alias_owned(),
                dependency.fqn,
            );
            let Some(source) = declaration else {
                // Library callers may supply declarations without a source.
                // Preserve the notice without inventing a manifest filename.
                user_log.warn(message);
                return Ok(());
            };
            reporter.report(ManifestWarning {
                code: UNUSED_PACKAGE,
                path: source.location.file.clone(),
                source_text: source.location.source_text.clone(),
                span: source
                    .alias
                    .as_ref()
                    .or(source.location.span.as_ref())
                    .cloned(),
                message,
                warn_list: format!(
                    "{}{}",
                    module.warn_list.as_deref().unwrap_or_default(),
                    package.raw.warn_list.as_deref().unwrap_or_default()
                ),
                fix: None,
            })?;
        }
        // These warnings have no compiler diagnostic code or deny-warn policy.
        PackageWarning::ExecutableDependency {
            importer,
            dependency,
            import_kind,
        } => {
            let importer = project.pkg_dirs.get_package(*importer);
            let dependency = project.pkg_dirs.get_package(*dependency);
            let import_field = match import_kind {
                TargetKind::Source => "import",
                TargetKind::WhiteboxTest => "wbtest-import",
                TargetKind::BlackboxTest => "test-import",
                _ => unreachable!("only package import fields should reach this warning"),
            };
            user_log.warn(format!(
                "Package `{}` depends on executable package `{}` via `{}` in package directory \"{}\". \
This dependency will become an error in a future release. \
Move reusable APIs into a library package and keep executable packages as entrypoints.",
                importer.fqn, dependency.fqn, import_field, importer.root_path.display(),
            ));
        }
        PackageWarning::ExperimentalDependency {
            importer,
            dependency,
        } => {
            let importer = project.pkg_dirs.get_package(*importer);
            let dependency = &project.pkg_dirs.get_package(*dependency).fqn;
            user_log.warn(format!(
                "Package `{}` depends on experimental package `{dependency}`. \
Set `options(\"allow-experimental-packages\": [\"{dependency}\"])` in the importing package's moon.pkg to acknowledge this dependency.",
                importer.fqn,
            ));
        }
    }
    Ok(())
}
