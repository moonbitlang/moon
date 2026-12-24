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

//! Package discovery for builds and formatting.
//!
//! [`discover_for_build`] scans resolved modules and prepares build inputs.
//! [`discover_for_fmt`] scans project roots without resolving dependencies.
//! Both entry points use the same package scanner.

// Filesystem APIs are allowed here; later build phases consume the results.
#![allow(clippy::disallowed_types, clippy::disallowed_methods)]

mod model;
mod prepare;
mod scan;
pub(crate) mod synth;

pub use model::{
    DiscoverError, DiscoverResult, DiscoveredPackage, DiscoveryWarning, FmtProject,
    SingleFileSourceKind,
};
pub(crate) use model::{FmtModule, resolve_prebuild_path};
pub(crate) use scan::PackageInput;

use crate::pkg_name::PackageFQN;
use moonutil::{
    manifest::{read_dependency_module_manifest_with_warnings, read_module_manifest_with_warnings},
    project::ProjectManifest,
    resolution::{
        DirSyncResult, ModuleDependencyGraph, ModuleSource, ModuleSourceKind, ResolvedModule,
    },
    supported_targets::resolve_supported_targets,
};
use slotmap::SlotMap;
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::Arc,
};
use tracing::{info, instrument};

/// Discover packages and prepare their build inputs across resolved modules.
/// Formatting uses [`discover_for_fmt`] instead.
/// Warnings remain in the caller's collection on failure. This performs no
/// user-facing output.
#[instrument(skip_all)]
pub fn discover_for_build(
    module_graph: &ModuleDependencyGraph,
    dirs: &DirSyncResult,
    jobs: Option<usize>,
    warnings: &mut Vec<DiscoveryWarning>,
) -> Result<DiscoverResult, DiscoverError> {
    info!("Starting package discovery across all modules");
    let workers = jobs
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from))
        .max(1);
    let mut res = DiscoverResult::default();
    let mut modules = Vec::new();
    for (id, source) in module_graph.all_modules_and_id() {
        if matches!(source.source(), ModuleSourceKind::SingleFile(_)) {
            continue;
        }
        let dir = dirs
            .get(id)
            .ok_or_else(|| DiscoverError::MissingModuleDirectory {
                module: source.clone(),
            })?;
        // Author-facing diagnostics depend on the module's role, not its storage
        // directory. Dependencies still receive ordinary parse/validation errors,
        // but obsolete packaging filters only prevent loading project manifests.
        let is_project_owned = module_graph.is_project_owned(id);
        let mut notices = Vec::new();
        let manifest = if is_project_owned {
            read_module_manifest_with_warnings(dir, false, &mut notices)
                .map(|(_, manifest)| manifest)
        } else {
            read_dependency_module_manifest_with_warnings(dir, &mut notices)
        };
        warnings.extend(
            notices
                .into_iter()
                .map(|warning| DiscoveryWarning::ModuleManifest {
                    is_project_owned,
                    warning,
                }),
        );
        let manifest = manifest.map_err(|inner| DiscoverError::CantReadModuleFile {
            module: source.clone(),
            path: dir.clone(),
            inner,
        })?;
        if manifest.name != module_graph.module_info(id).name {
            return Err(DiscoverError::ModuleNameMismatch {
                registry: module_graph.module_info(id).name.clone(),
                read: manifest.name,
            });
        }
        let (targets, _) =
            resolve_supported_targets(manifest.supported_targets.as_ref()).map_err(|inner| {
                DiscoverError::CantReadModuleFile {
                    module: source.clone(),
                    path: dir.clone(),
                    inner,
                }
            })?;
        let manifest = Arc::new(manifest);
        res.set_module_info(id, Arc::clone(&manifest));
        modules.push((id, source, dir, manifest, targets, is_project_owned));
    }
    let scans = scan::scan_packages(
        &modules
            .iter()
            .map(|(_, source, dir, manifest, _, is_project_owned)| {
                (*source, dir.as_path(), manifest.as_ref(), *is_project_owned)
            })
            .collect::<Vec<_>>(),
        false,
        workers,
        warnings,
    )?;
    // Preserve module/lexical package order for IDs and build preparation,
    // independently of the order in which scanning completes.
    for ((id, _, _, _, targets, is_project_owned), packages) in modules.into_iter().zip(scans) {
        for input in packages {
            let package = prepare::prepare_package(id, input, &targets)?;
            if scan::package_name_is_ambiguous(&package.fqn) {
                warnings.push(DiscoveryWarning::AmbiguousPackageName {
                    is_project_owned,
                    package: package.fqn.clone(),
                });
            }
            res.add_package(id, package.fqn.package().clone(), package)?;
        }
    }
    info!(
        packages = res.package_count(),
        modules = module_graph.module_count(),
        "Package discovery completed"
    );
    Ok(res)
}

/// Read only the current project's root modules and scan their packages.
/// Legacy manifests remain readable here because formatting migrates them.
/// Warnings remain available even when reading or preparing a later file fails.
#[tracing::instrument(skip_all)]
pub fn discover_for_fmt(
    source_dir: &Path,
    project_manifest: &ProjectManifest,
    warnings: &mut Vec<DiscoveryWarning>,
) -> Result<FmtProject, DiscoverError> {
    let single_module = [source_dir.to_owned()];
    let module_dirs = match project_manifest {
        ProjectManifest::Workspace(workspace) => workspace.members(),
        ProjectManifest::None | ProjectManifest::Module(_) => &single_module,
    };
    let mut project = FmtProject {
        modules: Vec::new(),
        packages: SlotMap::with_key(),
    };
    let mut names = HashMap::<String, PackageFQN>::new();
    for module_dir in module_dirs {
        let mut notices = Vec::new();
        let (manifest_format, manifest) =
            read_module_manifest_with_warnings(module_dir, true, &mut notices).map_err(
                |inner| DiscoverError::CantReadLocalModuleFile {
                    path: module_dir.to_path_buf(),
                    inner,
                },
            )?;
        warnings.extend(
            notices
                .into_iter()
                .map(|warning| DiscoveryWarning::ModuleManifest {
                    is_project_owned: true,
                    warning,
                }),
        );
        let source = ModuleSource::from_local_module(&manifest, module_dir).map_err(|inner| {
            DiscoverError::CantReadLocalModuleFile {
                path: module_dir.to_path_buf(),
                inner: inner.into(),
            }
        })?;
        let mut packages = BTreeMap::new();
        for input in scan::scan_packages(
            &[(&source, module_dir.as_path(), &manifest, true)],
            true,
            1,
            warnings,
        )?
        .into_iter()
        .flatten()
        {
            if scan::package_name_is_ambiguous(&input.fqn) {
                warnings.push(DiscoveryWarning::AmbiguousPackageName {
                    is_project_owned: true,
                    package: input.fqn.clone(),
                });
            }
            if let Some(first) = names.insert(input.fqn.to_string(), input.fqn.clone()) {
                return Err(DiscoverError::ConflictingPackageNameString {
                    first: first.into(),
                    second: input.fqn.into(),
                });
            }
            let path = input.fqn.package().clone();
            let id = project.packages.insert(input);
            packages.insert(path, id);
        }
        project.modules.push(FmtModule {
            module: ResolvedModule::new(source, Arc::new(manifest)),
            manifest_format,
            packages,
        });
    }
    Ok(project)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use moonutil::{
        manifest::{
            ManifestFormat, MoonMod, read_package_desc_file_from_path_with_supported_targets_decl,
        },
        resolution::{DirSyncResult, ModuleDependencyGraph, ModuleId, ModuleSource},
        target::TargetBackend,
    };

    use super::prepare::prepare_package;
    use super::scan::{PackageInput, scan_packages};
    use super::{DiscoverError, discover_for_build, discover_for_fmt};
    use crate::pkg_name::{PackageFQN, PackagePath};
    use moonutil::project::ProjectManifest;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "moonbuild-rupes-recta-discover-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("failed to create temporary module directory");
        dir
    }

    #[test]
    fn failed_scan_keeps_package_warnings_in_path_order() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root_dir = std::fs::canonicalize(dir.path())?;
        std::fs::write(
            root_dir.join("moon.mod"),
            "name = \"test/warnings\"\nwarnings = \"+27\"\n",
        )?;
        let module = moonutil::manifest::read_module_desc_file_in_dir(&root_dir)?;
        let source = ModuleSource::from_local_module(&module, &root_dir)?;
        let (graph, root) = ModuleDependencyGraph::only_one_module(source, module);
        let mut dirs = DirSyncResult::default();
        dirs.insert(root, root_dir.clone());
        let mut paths = Vec::new();
        for index in 0..16 {
            let package = root_dir.join(format!("pkg{index:02}"));
            std::fs::create_dir(&package)?;
            let path = package.join("moon.pkg");
            let mut text = String::from("options(is_main: true, future: true)\n");
            if index == 8 {
                text.push_str("rule(name: \"duplicate\", command: \"first\")\nrule(name: \"duplicate\", command: \"second\")\n");
            }
            std::fs::write(&path, text)?;
            paths.push(path);
        }
        for workers in [1, 4] {
            let mut warnings = Vec::new();
            let result = discover_for_build(&graph, &dirs, Some(workers), &mut warnings);
            assert!(
                matches!(result, Err(DiscoverError::CantReadPackageFile { .. })),
                "{result:?}"
            );
            let mut warning_paths = Vec::new();
            for warning in &warnings {
                let super::DiscoveryWarning::PackageManifest {
                    is_project_owned: true,
                    path,
                    module_warn_list,
                    ..
                } = warning
                else {
                    panic!("unexpected warning: {warning:?}")
                };
                assert_eq!(module_warn_list.as_deref(), Some("+27"));
                warning_paths.push(path);
            }
            // A scan may stop after the invalid file. Each reached parser emits
            // both notices, including the failing parser, before its result escapes.
            assert!(warning_paths.contains(&&paths[8]));
            assert!(warning_paths.is_sorted(), "workers={workers}");
            for group in warning_paths.chunk_by(|a, b| a == b) {
                assert_eq!(group.len(), 2, "path={:?}, workers={workers}", group[0]);
            }
        }
        Ok(())
    }

    #[test]
    fn formatting_does_not_prepare_native_build_inputs() -> anyhow::Result<()> {
        // The fixture has a C-stub path that builds must reject, while its
        // MoonBit files and manifests remain valid formatter inputs.
        let dir =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fmt_invalid_native_stub");
        let project = discover_for_fmt(&dir, &ProjectManifest::None, &mut Vec::new())?;
        assert_eq!(project.packages.len(), 1);

        let module = &project.modules[0].module;
        let (graph, id) = moonutil::resolution::ModuleDependencyGraph::only_one_module(
            module.source().clone(),
            module.module_info().as_ref().clone(),
        );
        let mut dirs = moonutil::resolution::DirSyncResult::default();
        dirs.insert(id, dir);
        assert!(matches!(
            crate::discover::discover_for_build(&graph, &dirs, Some(2), &mut Vec::new()),
            Err(DiscoverError::InvalidStubPath { .. })
        ));
        Ok(())
    }

    #[test]
    #[cfg(windows)]
    fn native_stub_paths_use_windows_separators_and_stay_in_the_package() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(
            dir.path().join("moon.mod"),
            "name = \"test/native-paths\"\n",
        )?;
        std::fs::write(dir.path().join("stub.c"), "int stub(void) { return 42; }\n")?;
        let root = std::fs::canonicalize(dir.path())?;
        let module = moonutil::manifest::read_module_desc_file_in_dir(&root)?;
        let source = ModuleSource::from_local_module(&module, &root)?;
        let (module_graph, id) = ModuleDependencyGraph::only_one_module(source, module);
        let mut dirs = DirSyncResult::default();
        dirs.insert(id, root.clone());

        for (stub, valid) in [
            ("native/../stub.c", true),
            (r"native\..\stub.c", true),
            (r"native\nested/../../stub.c", true),
            ("../outside.c", false),
            (r"..\outside.c", false),
            (r"native\../../outside.c", false),
        ] {
            std::fs::write(
                root.join("moon.pkg"),
                format!("options(\"native-stub\": [{stub:?}])\n"),
            )?;
            let result = discover_for_build(&module_graph, &dirs, Some(2), &mut Vec::new());
            if valid {
                let discovered = result?;
                let package = discovered
                    .get_package_id_by_name("test/native-paths")
                    .expect("fixture package was discovered");
                let files = &discovered.get_package(package).c_stub_files;
                assert_eq!(files, &[root.join("stub.c")], "{stub:?}");
                assert!(files[0].is_file(), "{stub:?}");
            } else {
                assert!(
                    matches!(result, Err(super::DiscoverError::InvalidStubPath { .. })),
                    "{stub:?}: {result:?}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn discovery_temporarily_allows_core_v128() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(
            dir.path().join("moon.mod"),
            "name = \"moonbitlang/core\"\nversion = \"0.1.0\"\n",
        )?;
        for package in ["v128", "v129"] {
            let path = dir.path().join(package);
            std::fs::create_dir_all(&path)?;
            std::fs::write(path.join("moon.pkg"), "")?;
        }
        let module = moonutil::manifest::read_module_desc_file_in_dir(dir.path())?;
        let source = ModuleSource::from_local_module(&module, dir.path())?;
        let (module_graph, id) = ModuleDependencyGraph::only_one_module(source, module);
        let mut dirs = DirSyncResult::default();
        dirs.insert(id, dir.path().to_owned());
        let mut warnings = Vec::new();
        discover_for_build(&module_graph, &dirs, Some(2), &mut warnings)?;
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        let super::DiscoveryWarning::AmbiguousPackageName {
            package,
            is_project_owned: true,
        } = &warnings[0]
        else {
            panic!("expected a project package name warning: {warnings:?}")
        };
        assert_eq!(package.to_string(), "moonbitlang/core/v129");
        Ok(())
    }

    #[test]
    fn discover_for_build_keeps_installed_module_manifest() {
        let dir = temp_dir("module-info");
        std::fs::write(
            dir.join("moon.mod"),
            r#"name = "example/pkg"

version = "0.2.1"

warnings = "+a"

rule(name: "gen", command: "tool $input -o $output")

options(
  "compile-flags": ["-DREGISTRY"],
  "link-flags": ["-lregistry"],
  "--moonbit-unstable-prebuild": "prebuild.py",
)"#,
        )
        .expect("failed to write test moon.mod");

        let source: ModuleSource = "example/pkg@0.2.1"
            .parse()
            .expect("failed to parse test module source");
        let stub = MoonMod {
            name: "example/pkg".to_string(),
            version: Some(source.version().clone()),
            ..Default::default()
        };
        let (module_graph, id) = ModuleDependencyGraph::only_one_module(source, stub);
        let mut dirs = DirSyncResult::default();
        dirs.insert(id, dir.clone());

        let discovered = discover_for_build(&module_graph, &dirs, Some(2), &mut Vec::new())
            .expect("failed to discover test packages");

        let module = discovered.module_info(id);
        assert_eq!(
            module.compile_flags.as_deref(),
            Some(&["-DREGISTRY".into()][..])
        );
        assert_eq!(
            module.link_flags.as_deref(),
            Some(&["-lregistry".into()][..])
        );
        assert_eq!(module.warn_list.as_deref(), Some("+a"));
        assert_eq!(
            module.__moonbit_unstable_prebuild.as_deref(),
            Some("prebuild.py")
        );
        let rule = module.rule.as_ref().expect("expected test rule to be kept");
        assert_eq!(rule.len(), 1);
        assert_eq!(rule[0].name, "gen");
        assert_eq!(rule[0].command, "tool $input -o $output");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn package_discovery_keeps_explicit_dot_source_root_but_skips_dot_descendants() {
        let dir = temp_dir("dot-directories");
        std::fs::write(
            dir.join("moon.mod"),
            r#"name = "example/pkg"

version = "0.2.1"

source = ".src""#,
        )
        .expect("failed to write test moon.mod");
        std::fs::create_dir_all(dir.join(".src/.hidden"))
            .expect("failed to create test package directories");
        std::fs::write(dir.join(".src/moon.pkg"), "")
            .expect("failed to write root package manifest");
        std::fs::write(dir.join(".src/.hidden/moon.pkg"), "")
            .expect("failed to write hidden package manifest");

        let source: ModuleSource = "example/pkg@0.2.1"
            .parse()
            .expect("failed to parse test module source");
        let stub = MoonMod {
            name: "example/pkg".to_string(),
            version: Some(source.version().clone()),
            ..Default::default()
        };
        let (module_graph, id) = ModuleDependencyGraph::only_one_module(source, stub);
        let mut dirs = DirSyncResult::default();
        dirs.insert(id, dir.clone());

        for workers in [1, 2] {
            let discovered =
                discover_for_build(&module_graph, &dirs, Some(workers), &mut Vec::new())
                    .expect("failed to discover test packages");

            assert!(discovered.get_package_id_by_name("example/pkg").is_some());
            assert!(
                discovered
                    .get_package_id_by_name("example/pkg/.hidden")
                    .is_none()
            );
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn discovery_records_only_existing_virtual_contracts() {
        let dir = temp_dir("dependency-virtual-contract");
        let manifest_path = dir.join("moon.pkg");
        std::fs::write(
            &manifest_path,
            r#"
options(
  "virtual": { "has-default": false },
)

rule(
  name: "generate",
  command: "generate",
)
dev_build(
  rule: "generate",
  input: "contract.txt",
  output: "./pkg.mbti",
)
"#,
        )
        .expect("failed to write package manifest");
        std::fs::write(dir.join("virtual.mbti"), "legacy contract")
            .expect("failed to write legacy contract");

        let (pkg, supported_targets_decl) =
            read_package_desc_file_from_path_with_supported_targets_decl(
                &manifest_path,
                false,
                None,
                &mut Vec::new(),
            )
            .expect("failed to read package manifest");

        let source = ModuleSource::from_local_module(
            &MoonMod {
                name: "test/virtual".into(),
                ..Default::default()
            },
            &dir,
        )
        .expect("local module source should build");
        let fqn = PackageFQN::new(source, PackagePath::empty());
        let supported = TargetBackend::all().iter().copied().collect();

        let prepared = prepare_package(
            ModuleId::default(),
            PackageInput {
                root_path: dir.clone(),
                fqn: fqn.clone(),
                manifest_format: ManifestFormat::New,
                manifest: pkg.clone(),
                supported_targets_decl,
                files: vec![dir.join("virtual.mbti")],
                c_stub_header_files: Vec::new(),
                virtual_mbti_files: Vec::new(),
            },
            &supported,
        )
        .expect("package without canonical contract should prepare");
        assert!(prepared.virtual_mbti_files.is_empty());

        let prepared = prepare_package(
            ModuleId::default(),
            PackageInput {
                root_path: dir.clone(),
                fqn,
                manifest_format: ManifestFormat::New,
                manifest: pkg,
                supported_targets_decl,
                files: vec![dir.join("virtual.mbti"), dir.join("pkg.mbti")],
                c_stub_header_files: Vec::new(),
                virtual_mbti_files: vec![dir.join("pkg.mbti")],
            },
            &supported,
        )
        .expect("package with canonical contract should prepare");
        assert_eq!(prepared.virtual_mbti_files, [dir.join("pkg.mbti")]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn scan_ignores_dangling_virtual_contract_symlink() -> anyhow::Result<()> {
        let dir = temp_dir("dangling-virtual-contract");
        std::fs::write(
            dir.join("moon.pkg"),
            "options(\"virtual\": { \"has-default\": false })\n",
        )?;
        std::os::unix::fs::symlink(dir.join("missing.mbti"), dir.join("pkg.mbti"))?;

        let module = MoonMod {
            name: "test/dangling-virtual".into(),
            ..Default::default()
        };
        let source = ModuleSource::from_local_module(&module, &dir)?;
        let scanned = scan_packages(&[(&source, &dir, &module, true)], false, 1, &mut Vec::new())?;
        let canonical = std::fs::canonicalize(&dir)?;
        let root_pkg = scanned[0]
            .iter()
            .find(|pkg| pkg.root_path == canonical)
            .expect("root package should be discovered");

        assert!(root_pkg.virtual_mbti_files.is_empty());
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn c_stub_headers_follow_package_file_set_boundaries() -> anyhow::Result<()> {
        let dir = temp_dir("c-stub-headers");
        std::fs::write(
            dir.join("moon.pkg"),
            "options(\"native-stub\": [\"native/stub.c\"])\n",
        )?;
        std::fs::create_dir_all(dir.join("native/include"))?;
        std::fs::write(dir.join("native/stub.h"), "stub")?;
        std::fs::write(dir.join("native/include/detail.hpp"), "detail")?;
        std::fs::write(dir.join("native/ignored.txt"), "ignored")?;

        std::fs::create_dir_all(dir.join("_build/generated"))?;
        std::fs::write(dir.join("_build/generated/stale.h"), "stale")?;

        std::fs::create_dir_all(dir.join(".generated"))?;
        std::fs::write(dir.join(".generated/stale.hpp"), "stale")?;

        std::fs::create_dir_all(dir.join("nested-module"))?;
        std::fs::write(
            dir.join("nested-module/moon.mod"),
            r#"
name = "nested/module"
"#,
        )?;
        std::fs::write(dir.join("nested-module/foreign.h"), "foreign")?;

        std::fs::create_dir_all(dir.join("nested-package"))?;
        std::fs::write(dir.join("nested-package/moon.pkg"), "")?;
        std::fs::write(dir.join("nested-package/foreign.hpp"), "foreign")?;

        let module = MoonMod {
            name: "test/headers".into(),
            ..Default::default()
        };
        let source = ModuleSource::from_local_module(&module, &dir)?;
        let scanned = scan_packages(&[(&source, &dir, &module, true)], false, 1, &mut Vec::new())?;
        let canonical = std::fs::canonicalize(&dir)?;
        let root_pkg = scanned[0]
            .iter()
            .find(|pkg| pkg.root_path == canonical)
            .expect("root package should be discovered");

        let headers = root_pkg
            .c_stub_header_files
            .iter()
            .map(|path| {
                path.strip_prefix(&canonical)
                    .map(Path::to_path_buf)
                    .map_err(anyhow::Error::from)
            })
            .collect::<anyhow::Result<Vec<_>>>()?;

        assert_eq!(
            headers,
            [
                PathBuf::from("native/include/detail.hpp"),
                PathBuf::from("native/stub.h"),
            ]
        );
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn prepare_package_consumes_supplied_inputs_without_backing_directory() {
        let missing_dir = PathBuf::from("/nonexistent-moon-rr-prepare-test");
        let module = MoonMod {
            name: "test/virtual-in-memory".into(),
            ..Default::default()
        };
        let source = ModuleSource::from_local_module(&module, &missing_dir)
            .expect("local module source should build");
        let (manifest, supported_targets_decl) = moonutil::manifest::parse_package(
            "options(\"virtual\": {\"has-default\": false}, \"native-stub\": [\"stub.c\"])\n",
            &missing_dir.join("moon.pkg"),
            &mut Vec::new(),
        )
        .expect("in-memory manifest should parse");
        let supported = TargetBackend::all().iter().copied().collect();
        let prepared = prepare_package(
            ModuleId::default(),
            PackageInput {
                root_path: missing_dir.clone(),
                fqn: PackageFQN::new(source, PackagePath::empty()),
                manifest_format: ManifestFormat::New,
                manifest,
                supported_targets_decl,
                files: vec![missing_dir.join("lib.mbt"), missing_dir.join("pkg.mbti")],
                c_stub_header_files: vec![missing_dir.join("include/helper.h")],
                virtual_mbti_files: vec![missing_dir.join("pkg.mbti")],
            },
            &supported,
        )
        .expect("in-memory package should prepare");
        assert_eq!(prepared.virtual_mbti_files, [missing_dir.join("pkg.mbti")]);
        assert_eq!(
            prepared.c_stub_header_files,
            [missing_dir.join("include/helper.h")]
        );
        assert_eq!(prepared.source_files, [missing_dir.join("lib.mbt")]);
    }
}
