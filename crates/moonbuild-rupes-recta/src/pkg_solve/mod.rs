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

//! This module solves the dependency relationship between packages.

mod model;
mod solve;
mod verify;

use crate::{discover::DiscoverResult, pkg_solve::verify::verify_and_compute_support};
use log::info;
use moonutil::{resolution::ModuleDependencyGraph, target::TargetBackend};
use tracing::{Level, instrument};

pub use model::{
    DepEdge, ImportDeclaration, PackageRelations, PackageResolutionError, PackageWarning,
};
use solve::solve_only;

/// Resolve package imports and virtual-package references, validate their
/// relationships, and check dependency support for the selected backend.
/// Warnings remain available even if a later resolution or validation step fails.
#[instrument(level = Level::DEBUG, skip_all)]
pub(crate) fn resolve_packages(
    modules: &ModuleDependencyGraph,
    packages: &DiscoverResult,
    enable_coverage: bool,
    backend: TargetBackend,
    warnings: &mut Vec<PackageWarning>,
) -> Result<PackageRelations, PackageResolutionError> {
    info!("Starting dependency resolution");

    let mut res = solve_only(modules, packages, enable_coverage, backend, warnings)?;
    res.unsupported_targets = verify_and_compute_support(
        &res,
        packages,
        modules.input_module_ids(),
        backend,
        warnings,
    )?;

    info!("Dependency resolution completed successfully");
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DiscoveryConfig, discover_synced_project, model::TargetKind};
    use moonutil::{
        manifest::read_module_desc_file_in_dir,
        resolution::{DirSyncResult, ModuleSource},
    };

    #[test]
    #[allow(clippy::disallowed_methods)] // Discovery supplies the solver's declarations.
    fn warnings_remain_available_on_success_and_validation_failure() -> anyhow::Result<()> {
        for invalid in [false, true] {
            let dir = tempfile::tempdir()?;
            std::fs::write(dir.path().join("moon.mod"), "name = \"test/warnings\"\n")?;
            let mut app = String::from(
                "import { \"test/warnings/entry\" }\n\
                 import { \"test/warnings/other/app\" @app } for \"test\"\n",
            );
            if invalid {
                app.push_str("import { \"test/warnings/other/app\" @entry }\n");
            }
            for (path, manifest) in [
                ("app", app.as_str()),
                (
                    "entry",
                    "pkgtype(kind: \"executable\")\nexperimental = true\n",
                ),
                ("other/app", ""),
            ] {
                let root = dir.path().join(path);
                std::fs::create_dir_all(&root)?;
                std::fs::write(root.join("moon.pkg"), manifest)?;
            }
            let module = read_module_desc_file_in_dir(dir.path())?;
            let source = ModuleSource::from_local_module(&module, dir.path())?;
            let (module_graph, mid) = ModuleDependencyGraph::only_one_module(source, module);
            let mut module_dirs = DirSyncResult::new();
            module_dirs.insert(mid, dir.path().to_owned());
            let project = discover_synced_project(
                &DiscoveryConfig::default(),
                (module_graph, module_dirs),
                None,
                &mut Vec::new(),
            )?;
            // Resolution only needs declarations, even when producing located warnings.
            dir.close()?;

            let mut warnings = Vec::new();
            let result = resolve_packages(
                &project.module_graph,
                &project.pkg_dirs,
                false,
                TargetBackend::Js,
                &mut warnings,
            );
            if invalid {
                assert!(matches!(result, Err(PackageResolutionError::Multiple(_))));
            } else {
                result?;
            }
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
            ] = warnings.as_slice()
            else {
                panic!("unexpected warnings: {warnings:?}");
            };
            assert_eq!(
                project.pkg_dirs.fqn(*importer).to_string(),
                "test/warnings/app"
            );
            assert_eq!(
                project.pkg_dirs.fqn(*dependency).to_string(),
                "test/warnings/other/app"
            );
            assert_eq!(
                &app[declaration
                    .alias
                    .as_ref()
                    .expect("written alias has a source span")
                    .bytes
                    .clone()],
                "@app"
            );
            assert_eq!(executable_importer, importer);
            assert_eq!(experimental_importer, importer);
            assert_eq!(
                project.pkg_dirs.fqn(*executable_dependency).to_string(),
                "test/warnings/entry"
            );
            assert_eq!(experimental_dependency, executable_dependency);
        }
        Ok(())
    }
}
