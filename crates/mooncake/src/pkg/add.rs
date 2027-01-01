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

use anyhow::bail;
use indexmap::IndexMap;
use moonutil::constants::MOON_MOD;
use moonutil::dependency::SourceDependencyInfo;
use moonutil::manifest::{
    convert_module_to_mod_json, read_module_desc_file_in_dir, write_module_json_to_file,
};
use moonutil::project::PackageDirs;
use moonutil::resolution::ModuleSource;
use moonutil::user_log::UserLog;
use std::path::Path;
use std::sync::Arc;

use crate::pkg::{
    manifest_edit::{MoonModPatch, patch_module_dsl_to_file},
    roots_for_selected_module,
    sync::{SyncOptions, sync_roots},
};

/// Add a dependency
#[derive(Debug, clap::Parser)]
pub struct AddSubcommand {
    /// The registry module name to add
    #[clap(value_name = "MODULE")]
    pub package_path: String,

    /// Allow changing the version of an existing dependency
    #[clap(short = 'u', long)]
    pub upgrade: bool,

    /// Do not refresh registry metadata before adding the dependency
    #[clap(long)]
    pub no_update: bool,

    /// Bypass the local registry cache and fetch directly from the registry
    #[clap(long, conflicts_with = "no_update")]
    pub no_cache: bool,
}

pub fn add(
    module_dir: &Path,
    dirs: &PackageDirs,
    module: &ModuleSource,
    upgrade: bool,
    no_cache: bool,
    user_log: &UserLog,
) -> anyhow::Result<i32> {
    let pkg_name = module.name();
    let version = module.version();
    let mut m = read_module_desc_file_in_dir(module_dir)?;

    let pkg_name_str = pkg_name.to_string();
    let patch = if let Some(dep) = m.deps.get_mut(&pkg_name_str) {
        if !upgrade {
            user_log.warn(format!(
                "dependency `{pkg_name_str}` already exists, `moon add` will not update it. \
                 To update the dependency, run `moon add --upgrade {pkg_name_str}@<version>` or \
                 `moon add --upgrade {pkg_name_str}` for the latest version."
            ));
            return Ok(0);
        }

        if dep.path().is_some() {
            bail!("dependency `{pkg_name_str}` is not a registry dependency");
        }

        if dep.version() == Some(version) {
            user_log.warn(format!(
                "dependency `{pkg_name_str}` is already at version {version}"
            ));
            return Ok(0);
        }

        dep.set_version(Some(version.clone()));
        MoonModPatch::UpdateImportItems(IndexMap::from([(pkg_name_str, version.clone())]))
    } else {
        m.deps.insert(
            pkg_name_str.clone(),
            SourceDependencyInfo::Simple(version.clone()),
        );
        MoonModPatch::InsertImportItem {
            name: pkg_name_str,
            version: version.clone(),
        }
    };

    // Resolve and acquire dependencies before persisting either an addition or
    // a version change, so failed resolution leaves the declaration untouched.
    let m = Arc::new(m);
    let roots = roots_for_selected_module(module_dir, Arc::clone(&m), &dirs.project_manifest)?;
    sync_roots(
        roots,
        &dirs.mooncakes_dir,
        &moonutil::cache::CacheRoot::Disabled,
        &SyncOptions {
            no_cache,
            ..SyncOptions::default()
        },
        user_log,
    )?;

    if module_dir.join(MOON_MOD).exists() {
        patch_module_dsl_to_file(module_dir, patch)?;
    } else {
        let new_j = convert_module_to_mod_json(Arc::unwrap_or_clone(m));
        write_module_json_to_file(&new_j, module_dir)?;
    }

    Ok(0)
}
