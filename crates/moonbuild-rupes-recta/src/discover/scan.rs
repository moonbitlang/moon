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

//! Shared filesystem scanning for formatting and build preparation.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

use ignore::{WalkBuilder, WalkState};
use moonutil::{
    constants::{
        MBTI_USER_WRITTEN, MOON_MOD, MOON_MOD_JSON, MOON_PKG, MOON_PKG_JSON,
        is_ignored_directory_name,
    },
    manifest::{
        ManifestFormat, ManifestSources, MoonMod, PackageManifestWarning,
        preferred_manifest_in_dir, read_package_desc_file_from_path_with_supported_targets_decl,
    },
    module_name::ModuleName,
    package::{MoonPkg, SupportedTargetsDeclKind},
    resolution::ModuleSource,
};
use relative_path::PathExt;

use super::{DiscoverError, DiscoveryWarning};
use crate::pkg_name::{PackageFQN, PackagePath};

/// A package declaration and the files observed in its directory. It contains
/// no injected imports or derived build settings. Formatting consumes this
/// directly; build preparation consumes it to construct a DiscoveredPackage.
#[derive(Debug)]
pub(crate) struct PackageInput {
    pub root_path: PathBuf,
    pub fqn: PackageFQN,
    pub manifest_format: ManifestFormat,
    pub manifest: MoonPkg,
    pub supported_targets_decl: SupportedTargetsDeclKind,
    /// Immediate regular files and symlinks, sorted by path. Subdirectories are
    /// traversed separately. Source classification reuses this enumeration.
    pub files: Vec<PathBuf>,
    /// C/C++ headers owned by this package when its manifest declares C stubs,
    /// sorted by path and excluding ignored directories and nested packages.
    pub c_stub_header_files: Vec<PathBuf>,
    /// Existing canonical virtual contract (`pkg.mbti`) when declared as a
    /// virtual package. Follows symlinks via `Path::exists`, excluding dangling links.
    pub virtual_mbti_files: Vec<PathBuf>,
}

fn is_c_header(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| matches!(extension.to_str(), Some("h" | "hh" | "hpp" | "hxx")))
}

pub(super) fn package_name_is_ambiguous(package: &PackageFQN) -> bool {
    // TODO: Remove this exception once core/v128 follows the major-version
    // package naming convention. It remains valid when building core itself.
    let core_v128 =
        *package.module().name() == ("moonbitlang", "core") && package.package().as_str() == "v128";
    !core_v128
        && !package.module().name().username.is_empty()
        && !package.package().is_empty()
        && matches!(
            ModuleName::from(package.to_string().as_str()).major_version_suffix(),
            Ok(Some(_))
        )
}

#[derive(Default)]
struct Entries {
    packages: Vec<(usize, PackageInput)>,
    files: Vec<(usize, PathBuf)>,
    error: Option<DiscoverError>,
    warnings: Vec<(usize, PathBuf, PackageManifestWarning)>,
}

/// Publish one batch per worker, rather than synchronizing each visited entry.
struct WorkerEntries<'a> {
    entries: Entries,
    completed: &'a Mutex<Vec<Entries>>,
}

impl Drop for WorkerEntries<'_> {
    fn drop(&mut self) {
        self.completed
            .lock()
            .expect("worker result collection is not poisoned")
            .push(std::mem::take(&mut self.entries));
    }
}

/// Enumerate each directory once, then associate files with package declarations.
/// Serial and parallel walks share filtering, parsing, and result ordering.
#[tracing::instrument(level = "debug", skip_all, fields(workers))]
pub(super) fn scan_packages(
    modules: &[(&ModuleSource, &Path, &MoonMod, bool)],
    allow_legacy: bool,
    workers: usize,
    warnings: &mut Vec<DiscoveryWarning>,
) -> Result<Vec<Vec<PackageInput>>, DiscoverError> {
    let sources = ManifestSources::default();
    let mut roots = HashMap::<PathBuf, Vec<usize>>::new();
    for (index, (source, dir, module, _)) in modules.iter().enumerate() {
        let root = std::fs::canonicalize(dir.join(module.source.as_deref().unwrap_or_default()))
            .map_err(|inner| DiscoverError::CantReadModulePackages {
                module: (*source).clone(),
                directory: module.source.clone(),
                inner,
            })?;
        // Two module sources may point at the same directory. Walk it once,
        // but retain each source's identity and warning policy when parsing.
        roots.entry(root).or_default().push(index);
    }
    let mut paths = roots.keys();
    let Some(first) = paths.next() else {
        return Ok(Vec::new());
    };
    let mut walker = WalkBuilder::new(first);
    for path in paths {
        walker.add(path);
    }
    // Moon owns the exclusion rules; .ignore/.gitignore must not hide build
    // inputs. An explicit source root is visited even if its name is excluded.
    walker
        .threads(workers)
        .standard_filters(false)
        .follow_links(false)
        .filter_entry(|entry| {
            if entry.depth() == 0 || !entry.file_type().is_some_and(|kind| kind.is_dir()) {
                return true;
            }
            !is_ignored_directory_name(entry.file_name())
                && !entry.path().join(MOON_MOD).exists()
                && !entry.path().join(MOON_MOD_JSON).exists()
        });

    let span = tracing::Span::current();
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    let read_entry = |entry: ignore::DirEntry, collected: &mut Entries| {
        let path = entry.path();
        let root = path
            .ancestors()
            .nth(entry.depth())
            .expect("entry is under a scan root");
        let indexes = &roots[root];
        let kind = entry.file_type().expect("filesystem entry has a file type");
        if kind.is_dir() {
            tracing::dispatcher::with_default(&dispatch, || {
                let _entered = tracing::debug_span!(parent: &span, "scan_package_directory", path = %path.display()).entered();
                for &index in indexes {
                    let (source, _, _, _) = modules[index];
                    let mut package_warnings = Vec::new();
                    let result = read_package_manifest(
                        source,
                        path,
                        root,
                        allow_legacy,
                        &sources,
                        &mut package_warnings,
                    );
                    collected.warnings.extend(
                        package_warnings
                            .into_iter()
                            .map(|(path, warning)| (index, path, warning)),
                    );
                    if let Some(input) = result? {
                        collected.packages.push((index, input));
                    }
                }
                Ok::<_, DiscoverError>(())
            })?;
        } else if entry.depth() == 0 {
            let (source, _, module, _) = modules[indexes[0]];
            return Err(DiscoverError::CantReadModulePackages {
                module: source.clone(),
                directory: module.source.clone(),
                inner: std::io::Error::new(
                    std::io::ErrorKind::NotADirectory,
                    format!(
                        "package source root `{}` is not a directory",
                        path.display()
                    ),
                ),
            });
        } else if kind.is_file() || kind.is_symlink() {
            for &index in indexes {
                collected.files.push((index, path.to_owned()));
            }
        }
        Ok(())
    };

    let mut batches = if workers == 1 {
        // Formatting and -j1 stay on the calling thread.
        let mut collected = Entries::default();
        for entry in walker.build() {
            if let Err(error) = entry
                .map_err(DiscoverError::from)
                .and_then(|entry| read_entry(entry, &mut collected))
            {
                collected.error = Some(error);
                break;
            }
        }
        vec![collected]
    } else {
        let completed = Mutex::new(Vec::new());
        walker.build_parallel().run(|| {
            let mut collected = WorkerEntries {
                entries: Entries::default(),
                completed: &completed,
            };
            let read_entry = &read_entry;
            Box::new(move |entry| {
                let result = entry
                    .map_err(DiscoverError::from)
                    .and_then(|entry| read_entry(entry, &mut collected.entries));
                match result {
                    Ok(()) => WalkState::Continue,
                    Err(error) => {
                        collected.entries.error = Some(error);
                        WalkState::Quit
                    }
                }
            })
        });
        completed
            .into_inner()
            .expect("worker result collection is not poisoned")
    };
    // Join every worker before selecting an error. A failing file and other
    // completed workers may already have warnings that must still be delivered.
    let mut notices: Vec<_> = batches
        .iter_mut()
        .flat_map(|batch| std::mem::take(&mut batch.warnings))
        .collect();
    notices.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    for (index, path, warning) in notices {
        let (_, _, module, is_project_owned) = modules[index];
        warnings.push(DiscoveryWarning::PackageManifest {
            is_project_owned,
            path,
            module_warn_list: module.warn_list.clone(),
            warning,
        });
    }
    let mut packages = (0..modules.len())
        .map(|_| HashMap::new())
        .collect::<Vec<_>>();
    for batch in &mut batches {
        if let Some(error) = batch.error.take() {
            return Err(error);
        }
        for (index, package) in batch.packages.drain(..) {
            packages[index].insert(package.root_path.clone(), package);
        }
    }
    // A directory's entries can be visited by different workers. Associate
    // files after joining, and discard files outside a declared package.
    for (index, path) in batches.into_iter().flat_map(|batch| batch.files) {
        let mut dir = path.parent();
        let header = is_c_header(&path);
        if let Some(parent) = dir
            && let Some(package) = packages[index].get_mut(parent)
        {
            if header
                && package
                    .manifest
                    .native_stub
                    .as_ref()
                    .is_some_and(|stubs| !stubs.is_empty())
            {
                package.c_stub_header_files.push(path.clone());
            }
            package.files.push(path);
            continue;
        }
        if !header {
            continue;
        }
        // Associate nested C headers with the nearest enclosing package whose
        // manifest declares native stubs; nested modules and ignored directories
        // were already skipped by WalkBuilder.
        while let Some(parent) = dir {
            if let Some(package) = packages[index].get_mut(parent) {
                if package
                    .manifest
                    .native_stub
                    .as_ref()
                    .is_some_and(|stubs| !stubs.is_empty())
                {
                    package.c_stub_header_files.push(path);
                }
                break;
            }
            dir = parent.parent();
        }
    }
    Ok(packages
        .into_iter()
        .map(|packages| {
            let mut packages = packages.into_values().collect::<Vec<_>>();
            packages.sort_unstable_by(|a, b| a.root_path.cmp(&b.root_path));
            for package in &mut packages {
                package.files.sort();
                package.c_stub_header_files.sort();
            }
            packages
        })
        .collect())
}

fn read_package_manifest(
    source: &ModuleSource,
    dir: &Path,
    root: &Path,
    allow_legacy: bool,
    sources: &ManifestSources,
    warnings: &mut Vec<(PathBuf, PackageManifestWarning)>,
) -> Result<Option<PackageInput>, DiscoverError> {
    let Some((path, manifest_format)) = preferred_manifest_in_dir(dir, MOON_PKG, MOON_PKG_JSON)
    else {
        return Ok(None);
    };
    // Only directories with declarations need package names. OS paths can
    // contain non-UTF-8 components even when they are under the source root.
    let relative =
        dir.relative_to(root)
            .map_err(|inner| DiscoverError::InvalidPackageDirectory {
                module: source.clone(),
                path: dir.to_owned(),
                inner: inner.into(),
            })?;
    let package = PackagePath::new_from_rel_path(&relative).map_err(|inner| {
        DiscoverError::InvalidPackageDirectory {
            module: source.clone(),
            path: dir.to_owned(),
            inner: inner.into(),
        }
    })?;
    let mut manifest_warnings = Vec::new();
    if matches!(manifest_format, ManifestFormat::New) && dir.join(MOON_PKG_JSON).exists() {
        manifest_warnings.push(PackageManifestWarning::ShadowedLegacyManifest {
            root: dir.to_owned(),
        });
    }
    let result = {
        let _span = tracing::debug_span!("read_package_manifest", path = %path.display()).entered();
        read_package_desc_file_from_path_with_supported_targets_decl(
            &path,
            allow_legacy,
            Some(sources),
            &mut manifest_warnings,
        )
        .map_err(|inner| DiscoverError::CantReadPackageFile {
            module: source.clone(),
            package: package.clone(),
            path: dir.to_owned(),
            inner,
        })
    };
    warnings.extend(
        manifest_warnings
            .into_iter()
            .map(|warning| (path.clone(), warning)),
    );
    let (manifest, supported_targets_decl) = result?;
    let virtual_mbti_files = if manifest.virtual_pkg.is_some() {
        [dir.join(MBTI_USER_WRITTEN)]
            .into_iter()
            .filter(|path| path.exists())
            .collect()
    } else {
        Vec::new()
    };
    Ok(Some(PackageInput {
        root_path: dir.to_owned(),
        fqn: PackageFQN::new(source.clone(), package),
        manifest_format,
        manifest,
        supported_targets_decl,
        files: Vec::new(),
        c_stub_header_files: Vec::new(),
        virtual_mbti_files,
    }))
}

#[test]
fn aliased_roots_share_text_only_within_one_scan() -> anyhow::Result<()> {
    use std::sync::Arc;

    let dir = tempfile::tempdir()?;
    let path = dir.path().join(MOON_PKG);
    let modules = ["test/first", "test/second"].map(|name| MoonMod {
        name: name.into(),
        ..Default::default()
    });
    let sources = modules
        .iter()
        .map(|module| ModuleSource::from_local_module(module, dir.path()))
        .collect::<Result<Vec<_>, _>>()?;
    let inputs = sources
        .iter()
        .zip(&modules)
        .map(|(source, module)| (source, dir.path(), module, true))
        .collect::<Vec<_>>();
    let first_text = "import { \"test/dependency/first\" }";
    let second_text = "import { \"test/dependency/second\" }";
    let mut retained = Vec::new();
    for text in [first_text, second_text] {
        std::fs::write(&path, text)?;
        let packages = scan_packages(&inputs, false, 4, &mut Vec::new())?;
        let text_of = |index: usize| {
            packages[index][0].manifest.imports[0]
                .path()
                .source
                .as_ref()
                .expect("written import has a source")
                .location
                .source_text
                .as_ref()
                .expect("parser retained its original text")
                .clone()
        };
        let first = text_of(0);
        assert!(Arc::ptr_eq(&first, &text_of(1)));
        retained.push(first);
    }
    // Both scans and their caches have ended. Their declarations still refer to
    // different inputs even after the original file is gone.
    std::fs::remove_file(path)?;
    assert_eq!(retained[0].as_str(), first_text);
    assert_eq!(retained[1].as_str(), second_text);
    Ok(())
}
