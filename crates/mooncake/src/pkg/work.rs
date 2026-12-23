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

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, bail};
use moonutil::{
    constants::{MOON_MOD, MOON_MOD_JSON, MOON_WORK},
    dependency::SourceDependencyInfo,
    manifest::{
        MoonMod, convert_module_to_mod_json, module_manifest_warnings, read_module_manifest,
        write_module_json_to_file,
    },
    module_name::ModuleName,
    project::{
        MoonWork, WorkspaceEditTarget, WorkspaceLayout, workspace_manifest_path, write_workspace,
    },
    resolution::{
        DependencyEdge, ModuleDependencyGraph, ModuleId, ModuleSource, ModuleSourceKind,
        ResolvedRootModules,
    },
    user_log::UserLog,
};

use super::{
    manifest_edit::{MoonModPatch, patch_module_dsl_to_file},
    prepare::prepare_build_modules,
};

use crate::{
    registry,
    resolver::{ModuleResolutionConfig, resolve_modules},
};

pub fn init_workspace(
    workspace_root: &Path,
    paths: &[PathBuf],
    quiet: bool,
    user_log: &UserLog,
) -> anyhow::Result<i32> {
    if let Some(workspace_path) = workspace_manifest_path(workspace_root) {
        bail!(
            "workspace file `{}` already exists",
            workspace_path.display()
        );
    }

    let use_paths = if paths.is_empty() {
        Vec::new()
    } else {
        let mut use_paths = BTreeSet::new();
        for path in paths {
            let member_dir = resolve_workspace_member(path, user_log)?;
            use_paths.insert(workspace_use_path(workspace_root, &member_dir));
        }
        use_paths.into_iter().collect()
    };
    let workspace = MoonWork { use_paths };
    write_workspace(workspace_root, &workspace).context(format!(
        "failed to write `{}`",
        workspace_root.join(MOON_WORK).display()
    ))?;

    if !quiet {
        println!("Created {}", MOON_WORK);
    }

    Ok(0)
}

pub fn use_workspace(
    target: WorkspaceEditTarget,
    paths: &[PathBuf],
    quiet: bool,
    user_log: &UserLog,
) -> anyhow::Result<i32> {
    let (workspace_root, mut use_paths, mut member_dirs, existed) = match target {
        WorkspaceEditTarget::CreateAt(root) => (root, Vec::new(), BTreeSet::new(), false),
        WorkspaceEditTarget::Existing(workspace) => (
            workspace.root().to_path_buf(),
            workspace.manifest().use_paths.clone(),
            workspace.members().iter().cloned().collect(),
            true,
        ),
    };

    let previous_len = use_paths.len();
    for path in paths {
        let member_dir = resolve_workspace_member(path, user_log)?;
        if member_dirs.insert(member_dir.clone()) {
            use_paths.push(workspace_use_path(&workspace_root, &member_dir));
        }
    }

    let workspace = MoonWork { use_paths };
    write_workspace(&workspace_root, &workspace).context(format!(
        "failed to write `{}`",
        workspace_root.join(MOON_WORK).display()
    ))?;

    if !quiet {
        if !existed {
            println!("Created {}", MOON_WORK);
        } else if workspace.use_paths.len() == previous_len {
            println!("{} is already up to date", MOON_WORK);
        } else {
            println!("Updated {}", MOON_WORK);
        }
    }

    Ok(0)
}

pub fn sync_workspace(
    workspace: &WorkspaceLayout,
    quiet: bool,
    user_log: &UserLog,
) -> anyhow::Result<i32> {
    let roots = workspace_roots(workspace, user_log)?;
    let module_graph = resolve_workspace(roots, user_log)?;
    let updated = sync_workspace_manifests(&module_graph)?;

    if !quiet {
        if updated.is_empty() {
            println!("Workspace manifests are already in sync");
        } else {
            println!("Synced workspace manifests:");
            for path in updated {
                let display = path.strip_prefix(workspace.root()).unwrap_or(&path);
                println!("{}", display.display());
            }
        }
    }

    Ok(0)
}

fn resolve_workspace_member(path: &Path, user_log: &UserLog) -> anyhow::Result<PathBuf> {
    let member_dir = dunce::canonicalize(path)
        .with_context(|| format!("failed to resolve workspace member `{}`", path.display()))?;
    if !member_dir.is_dir() {
        bail!("workspace member `{}` is not a directory", path.display());
    }
    let (format, module) = read_module_manifest(&member_dir, false).with_context(|| {
        format!(
            "workspace member `{}` does not contain `{}` or `{}`",
            path.display(),
            MOON_MOD,
            MOON_MOD_JSON
        )
    })?;
    for warning in module_manifest_warnings(&member_dir, format, &module) {
        user_log.warn(warning.to_string());
    }
    Ok(member_dir)
}

fn workspace_use_path(workspace_root: &Path, member_dir: &Path) -> PathBuf {
    let Ok(relative) = member_dir.strip_prefix(workspace_root) else {
        return member_dir.to_path_buf();
    };

    if relative.as_os_str().is_empty() {
        return PathBuf::from(".");
    }

    PathBuf::from(".").join(relative)
}

fn resolve_workspace(
    roots: ResolvedRootModules,
    user_log: &UserLog,
) -> anyhow::Result<ModuleDependencyGraph> {
    let module_graph = prepare_build_modules(roots)?;

    let registry = registry::default_registry(user_log);
    let module_resolution_config = ModuleResolutionConfig {
        registry: &registry,
        warn_deprecated: true,
    };
    resolve_modules(&module_resolution_config, module_graph, user_log).map_err(Into::into)
}

fn workspace_roots(
    workspace: &WorkspaceLayout,
    user_log: &UserLog,
) -> anyhow::Result<ResolvedRootModules> {
    super::workspace_roots(workspace, |dir| {
        let (format, module) = read_module_manifest(dir, false)?;
        for warning in module_manifest_warnings(dir, format, &module) {
            user_log.warn(warning.to_string());
        }
        Ok(Arc::new(module))
    })
}

fn sync_workspace_manifests(module_graph: &ModuleDependencyGraph) -> anyhow::Result<Vec<PathBuf>> {
    let mut updated = Vec::new();

    for &id in module_graph.input_module_ids() {
        let module_dir = local_module_dir(module_graph.module_source(id)).context(format!(
            "workspace root `{}` is not backed by a local path",
            module_graph.module_source(id)
        ))?;

        let mut module = Arc::unwrap_or_clone(Arc::clone(module_graph.module_info(id)));
        if !sync_manifest_versions(module_graph, id, &mut module)? {
            continue;
        }

        let manifest_path = if module_dir.join(MOON_MOD).exists() {
            let manifest_path = module_dir.join(MOON_MOD);
            let versions = module
                .deps
                .iter()
                .filter_map(|(name, dep)| {
                    dep.version()
                        .cloned()
                        .map(|version| (name.clone(), version))
                })
                .collect::<indexmap::IndexMap<_, _>>();
            patch_module_dsl_to_file(module_dir, MoonModPatch::UpdateImportItems(versions))
                .context(format!("failed to write `{}`", manifest_path.display()))?;
            manifest_path
        } else {
            let manifest_path = module_dir.join(MOON_MOD_JSON);
            let new_json = convert_module_to_mod_json(module);
            write_module_json_to_file(&new_json, module_dir)
                .context(format!("failed to write `{}`", manifest_path.display()))?;
            manifest_path
        };
        updated.push(manifest_path);
    }

    updated.sort();
    Ok(updated)
}

fn local_module_dir(source: &ModuleSource) -> Option<&Path> {
    match source.source() {
        ModuleSourceKind::Local(path) => Some(path.as_path()),
        _ => None,
    }
}

fn sync_manifest_versions(
    module_graph: &ModuleDependencyGraph,
    id: ModuleId,
    module: &mut MoonMod,
) -> anyhow::Result<bool> {
    let mut regular_deps_changed = false;

    for (dep_name, dep) in &mut module.deps {
        regular_deps_changed |= sync_source_dependency(module_graph, id, dep_name, dep)?;
    }

    Ok(regular_deps_changed)
}

fn sync_source_dependency(
    module_graph: &ModuleDependencyGraph,
    id: ModuleId,
    dep_name: &str,
    dep: &mut SourceDependencyInfo,
) -> anyhow::Result<bool> {
    let dep_name: ModuleName = dep_name.into();
    let dep_key = DependencyEdge {
        name: dep_name.clone(),
    };
    let dep_id = module_graph.dep_with_key(id, &dep_key).context(format!(
        "resolved workspace graph is missing direct dependency `{}` for `{}`",
        dep_name,
        module_graph.module_source(id)
    ))?;
    let version = Some(module_graph.module_source(dep_id).version().clone());

    if dep.version() == version.as_ref() {
        return Ok(false);
    }

    dep.set_version(version);
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_readers_report_notices_before_a_later_member_fails() {
        let root = tempfile::tempdir().unwrap();
        let member = root.path().join("member");
        std::fs::create_dir(&member).unwrap();
        std::fs::write(
            member.join(MOON_MOD),
            "name = \"test/member\"\noptions(future: true)\n",
        )
        .unwrap();
        let members = [member, root.path().join("missing")];
        std::fs::create_dir(&members[1]).unwrap();
        std::fs::write(
            root.path().join(MOON_WORK),
            r#"members = ["member", "missing"]"#,
        )
        .unwrap();
        let dirs = moonutil::project::SourceTargetDirs {
            cwd: None,
            target_dir: None,
        }
        .query_from(root.path(), moonutil::project::WorkspaceEnv::Auto)
        .unwrap()
        .select(&UserLog::captured(log::LevelFilter::Off).0)
        .unwrap()
        .package_dirs()
        .unwrap();
        let moonutil::project::ProjectManifest::Workspace(workspace) = dirs.project_manifest else {
            panic!("expected a workspace");
        };
        let new_root = root.path().join("new");
        std::fs::create_dir(&new_root).unwrap();

        for level in [log::LevelFilter::Warn, log::LevelFilter::Error] {
            let (user_log, capture) = UserLog::captured(level);
            // Init/use and sync have separate loading paths. Both report the
            // first member's notice even though the next member cannot be read.
            for error in [
                init_workspace(&new_root, &members, true, &user_log).unwrap_err(),
                workspace_roots(&workspace, &user_log).unwrap_err(),
            ] {
                assert!(format!("{error:#}").contains("missing"), "{error:#}");
            }
            let entries = capture.take();
            let expected = if level == log::LevelFilter::Warn {
                2
            } else {
                0
            };
            assert_eq!(entries.len(), expected);
            for entry in entries {
                assert!(matches!(
                    entry.level,
                    moonutil::user_log::UserLogEntryLevel::Warning
                ));
                assert_eq!(
                    entry.message,
                    format!(
                        "Unknown configuration key `future` in `{}`.",
                        dunce::canonicalize(&members[0])
                            .unwrap()
                            .join(MOON_MOD)
                            .display()
                    )
                );
            }
            assert!(!new_root.join(MOON_WORK).exists());
        }
    }
}
