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

use std::{collections::HashMap, path::Path, sync::Arc};

use moonutil::{
    manifest::{MissingModuleManifest, MoonMod, read_module_desc_file_in_dir},
    project::{ProjectManifest, WorkspaceLayout},
    resolution::{ModuleSource, ResolvedModule, ResolvedRootModules},
};

pub mod add;
pub mod legacy_postadd;
mod manifest_edit;
mod prepare;
pub mod remove;
pub mod sync;
pub mod tree;
pub mod update;
mod work;

pub use work::{init_workspace, sync_workspace, use_workspace};

fn workspace_roots(
    workspace: &WorkspaceLayout,
    load: impl Fn(&Path) -> anyhow::Result<Arc<MoonMod>>,
) -> anyhow::Result<ResolvedRootModules> {
    let mut roots = ResolvedRootModules::with_key();
    let mut names = HashMap::new();
    for dir in workspace.members() {
        let module = match load(dir) {
            Err(err) if err.is::<MissingModuleManifest>() => {
                return Err(workspace
                    .member_error("workspace member is missing `moon.mod`".into(), &[dir])
                    .into());
            }
            result => result?,
        };
        let source = ModuleSource::from_local_module(&module, dir)?;
        if let Some(first) = names.insert(source.name().clone(), dir) {
            return Err(workspace
                .member_error(
                    format!(
                        "multiple workspace members declare module `{}`",
                        source.name()
                    ),
                    &[first, dir],
                )
                .into());
        }
        roots.insert(ResolvedModule::new(source, module));
    }
    Ok(roots)
}

pub(crate) fn roots_for_selected_module(
    module_dir: &Path,
    module: Arc<MoonMod>,
    project_manifest: &ProjectManifest,
) -> anyhow::Result<ResolvedRootModules> {
    if let ProjectManifest::Workspace(workspace) = project_manifest {
        return workspace_roots(workspace, |dir| {
            if dir == module_dir {
                Ok(Arc::clone(&module))
            } else {
                read_module_desc_file_in_dir(dir).map(Arc::new)
            }
        });
    }

    let source = ModuleSource::from_local_module(&module, module_dir)?;
    let (roots, _) = ResolvedModule::only_one_module(source, module);
    Ok(roots)
}
