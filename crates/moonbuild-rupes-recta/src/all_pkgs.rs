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

//! Generation of `all_pkgs.json` metadata file.
//!
//! This module provides functionality to generate the `all_pkgs.json` file,
//! which is a metadata file used by `moonc` to resolve indirect dependencies.
//! The file contains information about all packages in the build, including
//! their root modules, relative paths, and artifact locations (`.mi` files).
//!
//! The `all_pkgs.json` file is generated in the target directory during the
//! build process and is consumed by the MoonBit compiler for dependency
//! analysis.

use moonutil::target::TargetBackend;
use serde::Serialize;

use crate::{
    ResolvedProject, metadata::metadata_source_mi_path, resolve::UnresolvedBackend,
    target_layout::ArtifactPathResolver,
};

pub const ALL_PKGS_JSON: &str = "all_pkgs.json";

#[derive(Debug, Serialize)]
struct PackageArtifactJSON {
    root: String,
    rel: String,
    artifact: String,
}

/// The build system generates a `all_pkgs.json` file in the target directory
/// which contains all the packages with their `mi`` files (the artifact). This
/// is used by `moonc` to analyze the indirect dependency.
#[derive(Debug, Serialize)]
pub struct AllPkgsJSON {
    packages: Vec<PackageArtifactJSON>,
}

/// Generate `all_pkgs.json`, which is a metadata file for resolving indirect
/// dependencies.
pub fn gen_all_pkgs_json(
    resolved_project: &ResolvedProject,
    artifact_paths: &ArtifactPathResolver,
    backend: TargetBackend,
) -> Result<AllPkgsJSON, UnresolvedBackend> {
    let relations = resolved_project.relations_for(backend)?;
    let mut packages: Vec<PackageArtifactJSON> = resolved_project
        .pkg_dirs
        .all_packages(false)
        .map(|(id, _)| {
            let pkg = resolved_project.pkg_dirs.get_package(id);
            let root = pkg.fqn.module().name().to_string();
            let rel = pkg.fqn.package().to_string();
            let artifact = metadata_source_mi_path(resolved_project, artifact_paths, id, relations);
            let artifact = dunce::simplified(&artifact).to_string_lossy().into_owned();
            PackageArtifactJSON {
                root,
                rel,
                artifact,
            }
        })
        .collect();
    packages.sort_by(|x, y| (x.root.cmp(&y.root)).then_with(|| x.rel.cmp(&y.rel)));

    Ok(AllPkgsJSON { packages })
}
