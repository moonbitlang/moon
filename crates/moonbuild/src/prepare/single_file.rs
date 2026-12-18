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

//! Interpret script declarations and synchronize their module dependencies.

mod mbtx;

use super::{ProjectPreparationConfig, ProjectPreparationError};
use anyhow::Context;
use indexmap::IndexMap;
use mbtx::read_mbtx_config;
use moonbuild_rupes_recta::{
    DiscoveredProject,
    discover::{SingleFileSourceKind, build_synth_single_file_package},
    model::PackageId,
};
use mooncake::{pkg::sync::sync_roots, registry::path as registry_path};
use moonutil::{
    cache::{CacheKind, CacheRoot, resolve_cache_root},
    constants::{MOONBITLANG_CORE, SINGLE_FILE_TEST_MODULE},
    dependency::SourceDependencyInfo,
    diagnostic::{DEPRECATED_SYNTAX, DiagnosticReporter, ManifestWarning},
    front_matter::{MbtMdHeader, parse_front_matter_config},
    manifest::MoonMod,
    package::{Import, PkgJSONImport, pkg_json_imports_to_imports},
    project::{PackageDirs, WorkspaceEnv},
    resolution::{ModuleId, ModuleSource, ResolvedModule},
    target::TargetBackend,
    user_log::UserLog,
};
use semver::Version;
use std::{path::Path, str::FromStr, sync::Arc};
use tracing::instrument;

/// Discover the script, returning its project, exact entry package and preferred backend.
/// The caller chooses explicit/header/default backends before package resolution.
/// `source_file` must be the absolute invoked path from
/// `SingleFilePackageDirs::input_path`, preserving a file symlink's own filename.
/// Callers without a preloaded workspace environment can pass `None`. Only
/// scripts with relative imports need to load it.
#[instrument(skip_all, fields(run_mode = run_mode))]
pub fn discover_single_file_project(
    cfg: &ProjectPreparationConfig,
    dirs: &PackageDirs,
    source_file: &Path,
    workspace_env: Option<&WorkspaceEnv>,
    run_mode: bool,
    user_log: &UserLog,
    reporter: &dyn DiagnosticReporter,
) -> Result<(DiscoveredProject, PackageId, Option<TargetBackend>), ProjectPreparationError> {
    let source_kind = if source_file.extension().is_some_and(|ext| ext == "mbtx") {
        SingleFileSourceKind::Mbtx
    } else if source_file.extension().is_some_and(|ext| ext == "md") {
        SingleFileSourceKind::MbtMd
    } else {
        SingleFileSourceKind::Mbt
    };
    if source_kind == SingleFileSourceKind::Mbt {
        user_log.warn(
            "Standalone `.mbt` files are deprecated. Use `.mbtx` for scripts and declare imports in front matter.",
        );
    }
    let (header, mut front_matter_config) = if source_kind == SingleFileSourceKind::Mbtx {
        let config = read_mbtx_config(source_file, user_log)
            .map_err(ProjectPreparationError::SingleFileParseError)?;
        (None, config)
    } else {
        let header = parse_front_matter_config(source_file)
            .map_err(ProjectPreparationError::SingleFileParseError)?;
        let mut config = extract_front_matter_config(header.as_ref())
            .map_err(ProjectPreparationError::SingleFileParseError)?;
        // YAML decoding has no token spans, but these are still written imports
        // with a known source file. Bind it where the declaration is read.
        for import in &mut config.imports {
            let (Import::Simple(path) | Import::Alias { path, .. }) = import;
            path.source = Some(Arc::new(moonutil::package::ImportSource {
                location: moonutil::source::SourceLocation {
                    file: source_file.to_owned(),
                    source_text: None,
                    span: None,
                },
                alias: None,
                import_all: None,
            }));
        }
        (header, config)
    };

    for import in &front_matter_config.imports {
        if let Some((message, span)) = import.deprecated_import_all_warning() {
            let source = import
                .path()
                .source
                .as_ref()
                .expect("script imports have a source");
            reporter
                .report(ManifestWarning {
                    code: DEPRECATED_SYNTAX,
                    path: source.location.file.clone(),
                    span,
                    source_text: source.location.source_text.clone(),
                    message,
                    warn_list: front_matter_config.warn_list.clone().unwrap_or_default(),
                    fix: None,
                })
                .map_err(ProjectPreparationError::DiagnosticOutput)?;
        }
    }

    let backend = header
        .as_ref()
        .and_then(|h| h.moonbit.as_ref())
        .and_then(|mb| mb.backend.as_ref())
        .map(|b| TargetBackend::str_to_backend(b))
        // Error handling
        .transpose()
        .context("Unable to parse target backend from front matter")
        .map_err(ProjectPreparationError::SingleFileParseError)?;

    let (mut project, mid, backend) = if front_matter_config.relative_imports.is_empty() {
        let (project, mid) =
            discover_standalone(cfg, dirs, front_matter_config.deps, user_log, reporter)?;
        (project, mid, backend)
    } else {
        let (project_dirs, root) = mbtx::select_project(dirs, workspace_env, user_log)
            .map_err(ProjectPreparationError::SyncModulesError)?;
        let synced = super::sync_module_dependencies(cfg, &project_dirs, user_log)?;
        let project = super::discover_project(cfg, synced, user_log, reporter)?;
        let mid = project
            .local_modules()
            .iter()
            .copied()
            .find(|&id| project.module_dirs[id] == root)
            .context("script module was not discovered")
            .map_err(ProjectPreparationError::SyncModulesError)?;
        front_matter_config
            .bind_relative_imports(&project, mid, &dirs.source_dir)
            .map_err(ProjectPreparationError::SingleFileParseError)?;
        // Other workspace members must not choose the script's default target.
        let target = project
            .module_info(mid)
            .preferred_target
            .unwrap_or_default();
        (project, mid, Some(target))
    };
    let package = build_synth_single_file_package(
        source_file,
        source_kind,
        &mut project,
        mid,
        run_mode,
        front_matter_config.imports,
        front_matter_config.warn_list,
    )?;
    Ok((project, package, backend))
}

fn discover_standalone(
    cfg: &ProjectPreparationConfig,
    dirs: &PackageDirs,
    deps: IndexMap<String, SourceDependencyInfo>,
    user_log: &UserLog,
    reporter: &dyn DiagnosticReporter,
) -> Result<(DiscoveredProject, ModuleId), ProjectPreparationError> {
    let module = Arc::new(MoonMod {
        name: SINGLE_FILE_TEST_MODULE.to_string(),
        version: Some(Version::new(0, 0, 1)),
        deps,
        ..Default::default()
    });
    let source = ModuleSource::single_file(&module, &dirs.source_dir)
        .map_err(|err| ProjectPreparationError::SyncModulesError(err.into()))?;
    let (roots, mid) = ResolvedModule::only_one_module(source, module);
    let cache = if cfg.use_dependency_source_cache {
        resolve_cache_root(CacheKind::DependencySources)
            .map_err(ProjectPreparationError::SyncModulesError)?
    } else {
        CacheRoot::Disabled
    };
    let synced = sync_roots(roots, &dirs.mooncakes_dir, &cache, &cfg.sync, user_log)
        .map_err(ProjectPreparationError::SyncModulesError)?;
    Ok((
        super::discover_project(cfg, synced, user_log, reporter)?,
        mid,
    ))
}

#[derive(Default)]
struct FrontMatterConfig {
    deps: IndexMap<String, SourceDependencyInfo>,
    imports: Vec<Import>,
    relative_imports: Vec<usize>,
    warn_list: Option<String>,
}

impl FrontMatterConfig {
    fn bind_relative_imports(
        &mut self,
        project: &DiscoveredProject,
        mid: ModuleId,
        dir: &Path,
    ) -> anyhow::Result<()> {
        // Match only packages discovered under this module's source root.
        // Canonical paths follow symlinks without admitting other workspace members.
        let packages = project
            .pkg_dirs
            .packages_for_module(mid)
            .context("missing script module")?;
        for &i in &self.relative_imports {
            let (Import::Simple(path) | Import::Alias { path, .. }) = &mut self.imports[i];
            let target = std::fs::canonicalize(dir.join(&path.text))
                .with_context(|| format!("cannot resolve relative import '{}'", path.text))?;
            let package = packages
                .values()
                .map(|&id| project.pkg_dirs.get_package(id))
                .find(|pkg| pkg.root_path == target)
                .with_context(|| {
                    format!(
                        "relative import '{}' must name a package in the same module",
                        path.text
                    )
                })?;
            path.text = package.fqn.to_string();
        }
        Ok(())
    }
}

fn extract_front_matter_config(header: Option<&MbtMdHeader>) -> anyhow::Result<FrontMatterConfig> {
    let Some(moonbit) = header.and_then(|h| h.moonbit.as_ref()) else {
        return Ok(FrontMatterConfig::default());
    };

    match (moonbit.deps.as_ref(), moonbit.import.as_ref()) {
        (Some(_), Some(_)) => {
            anyhow::bail!("moonbit.deps and moonbit.import are mutually exclusive");
        }
        (Some(deps), None) => Ok(FrontMatterConfig {
            deps: deps.clone(),
            ..Default::default()
        }),
        (None, Some(_)) => parse_front_matter_imports(moonbit.import.clone()),
        (None, None) => Ok(FrontMatterConfig::default()),
    }
}

fn parse_front_matter_imports(imports: Option<PkgJSONImport>) -> anyhow::Result<FrontMatterConfig> {
    let imports = pkg_json_imports_to_imports(imports);
    let mut deps = IndexMap::new();
    let mut module_versions: IndexMap<String, Option<String>> = IndexMap::new();
    let mut normalized_imports = Vec::with_capacity(imports.len());

    for mut import in imports {
        let (module, version, package) = split_import_path(import.get_path())?;
        if module == MOONBITLANG_CORE && version.is_some() {
            anyhow::bail!("moonbitlang/core imports must not specify a version");
        }

        let entry = module_versions.entry(module.clone()).or_insert(None);
        if let Some(version) = version {
            match entry {
                Some(existing) if existing.as_str() != version => {
                    anyhow::bail!(
                        "multiple versions specified for module '{module}': '{existing}' and '{version}'"
                    );
                }
                None => {
                    *entry = Some(version.to_string());
                }
                _ => {}
            }
        }

        let normalized_path = match package {
            Some(package) => format!("{module}/{package}"),
            None => module.clone(),
        };
        let (Import::Simple(path) | Import::Alias { path, .. }) = &mut import;
        path.text = normalized_path;
        normalized_imports.push(import);
    }

    for (module, version) in module_versions {
        if module == MOONBITLANG_CORE {
            continue;
        }
        let Some(version) = version else {
            anyhow::bail!(
                "module '{module}' must include a version in moonbit.import (e.g. {module}@0.4.40[/package])"
            );
        };
        let version = SourceDependencyInfo::from_str(&version)?;
        deps.insert(module, version);
    }

    Ok(FrontMatterConfig {
        deps,
        imports: normalized_imports,
        ..Default::default()
    })
}

fn split_import_path(path: &str) -> anyhow::Result<(String, Option<String>, Option<String>)> {
    let parsed = registry_path::parse_front_matter_import_path(path)?;
    Ok((
        parsed.module.to_string(),
        parsed.version,
        (!parsed.package.is_empty()).then_some(parsed.package),
    ))
}

#[cfg(test)]
mod tests {
    use super::split_import_path;

    #[test]
    fn split_import_path_supports_module_root() {
        let (module, version, package) =
            split_import_path("moonbitlang/async@0.16.5").expect("module-root import should parse");
        assert_eq!(module, "moonbitlang/async");
        assert_eq!(version.as_deref(), Some("0.16.5"));
        assert_eq!(package, None);
    }

    #[test]
    fn split_import_path_supports_module_package() {
        let (module, version, package) =
            split_import_path("moonbitlang/x@0.4.38/stack").expect("module import should parse");
        assert_eq!(module, "moonbitlang/x");
        assert_eq!(version.as_deref(), Some("0.4.38"));
        assert_eq!(package.as_deref(), Some("stack"));
    }

    #[test]
    fn split_import_path_rejects_package_version_suffix() {
        assert!(split_import_path("moonbitlang/x/stack@0.4.38").is_err());
    }
}
