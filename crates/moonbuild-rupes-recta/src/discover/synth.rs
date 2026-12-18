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

//! Synthetic single-file project discovery
//!
//! Synthesizes a package with the imports declared by its source.
//! Prelude is supplied by ordinary package resolution, just as for project packages.

use std::{path::Path, sync::Arc};

use moonutil::package::{Import, MoonPkg, MoonPkgFormatter, SupportedTargetsDeclKind};
use moonutil::resolution::{ModuleId, ModuleSourceKind};
use moonutil::supported_targets::resolve_supported_targets;
use relative_path::RelativePath;

use crate::DiscoveredProject;
use crate::discover::{DiscoverError, DiscoveredPackage, SingleFileSourceKind};
use crate::model::PackageId;
use crate::pkg_name::{PackageFQN, PackagePath};

/// Build and insert a synthetic single-file package into the discovery result,
/// returning the newly created package ID.
///
/// Scripts are executable packages. Other single-file formats are marked as
/// main packages only in `run_mode`.
pub fn build_synth_single_file_package(
    file: &Path,
    source_kind: SingleFileSourceKind,
    project: &mut DiscoveredProject,
    mid: ModuleId,
    run_mode: bool,
    imports: Vec<Import>,
    warn_list: Option<String>,
) -> Result<PackageId, DiscoverError> {
    let env = &project.module_graph;
    let discovered = &mut project.pkg_dirs;
    let module_src = env.module_source(mid).clone();
    let pkg_path = if matches!(module_src.source(), ModuleSourceKind::SingleFile(_)) {
        discovered.set_module_info(mid, Arc::clone(env.module_info(mid)));
        // Only standalone files use the legacy missing-dependency diagnostic.
        for import in &imports {
            let path = import.get_path();
            if discovered.get_package_id_by_name(path).is_none() {
                return Err(DiscoverError::SingleFileImportNotFound {
                    import: path.to_string(),
                });
            }
        }
        PackagePath::new("single").expect("valid standalone package path")
    } else {
        let source = env.module_info(mid).source.as_deref().unwrap_or_default();
        project_script_path(file, &project.module_dirs[mid].join(source)).map_err(|inner| {
            DiscoverError::InvalidPackageDirectory {
                module: module_src.clone(),
                path: file.to_owned(),
                inner,
            }
        })?
    };

    let (supported, _) = resolve_supported_targets(env.module_info(mid).supported_targets.as_ref())
        .expect("module targets were validated during discovery");
    let moon_pkg = MoonPkg {
        experimental: false,
        allow_experimental_packages: None,
        is_main: run_mode || source_kind == SingleFileSourceKind::Mbtx,
        force_link: false,
        sub_package: None,
        imports,
        wbtest_imports: Vec::new(),
        test_imports: Vec::new(),
        formatter: MoonPkgFormatter {
            ignore: Default::default(),
        },
        link: None,
        warn_list,
        proof_enabled: false,
        targets: None,
        pre_build: None,
        supported_targets: supported.clone(),
        native_stub: None,
        virtual_pkg: None,
        implement: None,
        overrides: None,
        max_concurrent_tests: None,
        regex_backend: None,
        local_rules: None,
    };

    // Assign file to appropriate list
    // Keep the invoked filename through compiler and test-file classification.
    // Following a renamed symlink here would change the source interpretation.
    let file_path = file.to_path_buf();
    let files = vec![file_path.clone()];
    let (source_files, mbt_md_files) = match source_kind {
        SingleFileSourceKind::Mbt | SingleFileSourceKind::Mbtx => (files, Vec::new()),
        SingleFileSourceKind::MbtMd => (Vec::new(), files),
    };

    // Build DiscoveredPackage for synthetic package
    let synth_pkg = DiscoveredPackage {
        root_path: file_path
            .parent()
            .expect("single file must have a parent directory")
            .to_path_buf(),
        module: mid,
        fqn: PackageFQN::new(module_src, pkg_path.clone()),
        single_file_source_kind: Some(source_kind),
        manifest_path: None,
        raw: Box::new(moon_pkg),
        supported_targets_decl: SupportedTargetsDeclKind::Omitted,
        effective_supported_targets: supported,
        source_files,
        mbt_md_files,
        mbtp_files: Vec::new(),
        c_stub_files: Vec::new(),
        c_stub_header_files: Vec::new(),
        virtual_mbti_files: Vec::new(),
        is_stdlib: false,
    };

    // Insert and return the new package ID
    discovered.add_package(mid, pkg_path, synth_pkg)
}

/// Keep nested `internal` visibility tied to the script's directory. A script
/// outside the source tree has module-root visibility. Discovery excludes dot
/// directories, so the synthetic name cannot collide with an ordinary package.
fn project_script_path(file: &Path, source: &Path) -> anyhow::Result<PackagePath> {
    let root = std::fs::canonicalize(source)?;
    let file = std::fs::canonicalize(file)?;
    let dir = file.parent().expect("a script has a parent directory");
    let prefix = dir.strip_prefix(root).unwrap_or(Path::new(""));
    let path = RelativePath::from_path(prefix)?.join(".mbtx/single");
    Ok(PackagePath::new_from_rel_path(&path)?)
}
