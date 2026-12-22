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

//! Selection of dependency sources used by one resolution.

mod global;
mod project;

use std::path::PathBuf;

use moonutil::{
    cache::CacheRoot,
    resolution::{DirSyncResult, ModuleDependencyGraph, ModuleSourceKind},
    user_log::UserLog,
};

use crate::registry::RegistrySource;

use self::{global::ImmutableDependencySource, project::ProjectDependencySource};

pub(crate) enum DependencySource<'a> {
    Project(ProjectDependencySource),
    Global(ImmutableDependencySource<'a>),
}

impl DependencySource<'_> {
    /// Ensure that every resolved dependency has a source directory and return
    /// those directories indexed by module ID.
    pub(crate) fn ensure(
        &self,
        runtime: &tokio::runtime::Runtime,
        registry: &impl RegistrySource,
        resolved: &ModuleDependencyGraph,
        frozen: bool,
        user_log: &UserLog,
    ) -> anyhow::Result<DirSyncResult> {
        match self {
            Self::Project(source) => source.ensure(runtime, registry, resolved, frozen, user_log),
            Self::Global(source) => source.ensure(runtime, registry, resolved, frozen, user_log),
        }
    }
}

/// Select the dependency source adapter for one resolution.
///
/// The project-local `.mooncakes` directory and the shared immutable cache are
/// hidden behind the same [`DependencySource`] seam. Neither executes scripts.
pub(crate) fn select<'a>(
    project_dir: impl Into<PathBuf>,
    cache: &'a CacheRoot,
    resolved: &ModuleDependencyGraph,
    jobs: Option<usize>,
) -> anyhow::Result<DependencySource<'a>> {
    let has_registry_sources = resolved
        .all_modules()
        .any(|module| matches!(module.source(), ModuleSourceKind::Registry) && !module.is_core());
    if has_registry_sources && let Some(root) = cache.initialize()? {
        return Ok(DependencySource::Global(ImmutableDependencySource::new(
            root, jobs,
        )));
    }

    Ok(DependencySource::Project(ProjectDependencySource::new(
        project_dir,
        jobs,
    )))
}

#[cfg(test)]
mod tests {
    use std::{
        path::Path,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };

    use moonutil::{
        cache::{CacheKind, CacheRoot},
        manifest::MoonMod,
        resolution::{ModuleDependencyGraph, ModuleSource, ModuleSourceKind},
        user_log::UserLog,
    };
    use semver::Version;

    use super::{
        global::{ImmutableDependencySource, SOURCE_ARCHIVE_CHECKSUM_FILE},
        select,
    };
    use crate::{registry::RegistrySource, resolver::resolution_runtime};

    const FIRST_CHECKSUM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const SECOND_CHECKSUM: &str =
        "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    struct TestRegistry {
        checksum: String,
        checksum_after_first_read: Option<String>,
        checksum_reads: AtomicUsize,
        postadd: bool,
        installations: AtomicUsize,
    }

    impl TestRegistry {
        fn new(postadd: bool) -> Self {
            Self {
                checksum: FIRST_CHECKSUM.to_string(),
                checksum_after_first_read: None,
                checksum_reads: AtomicUsize::new(0),
                postadd,
                installations: AtomicUsize::new(0),
            }
        }

        fn with_checksum(mut self, checksum: &str) -> Self {
            self.checksum = checksum.to_string();
            self
        }

        fn with_checksum_after_first_read(mut self, checksum: &str) -> Self {
            self.checksum_after_first_read = Some(checksum.to_string());
            self
        }
    }

    impl RegistrySource for TestRegistry {
        async fn download_archives(
            &self,
            sources: &[crate::registry::SourceRequest],
            _user_log: &UserLog,
        ) -> anyhow::Result<Vec<std::fs::File>> {
            use std::io::{Seek, Write};

            tokio::task::yield_now().await;

            sources
                .iter()
                .map(|source| {
                    self.installations.fetch_add(1, Ordering::SeqCst);
                    let mut archive = zip::ZipWriter::new(tempfile::tempfile()?);
                    archive.start_file("moon.mod", zip::write::FileOptions::default())?;
                    writeln!(
                        archive,
                        "name = {:?}\nversion = {:?}",
                        source.module.name().to_string(),
                        source.module.version().to_string()
                    )?;
                    if self.postadd {
                        writeln!(
                            archive,
                            "options(scripts: {{ \"postadd\": \"must-not-run\" }})"
                        )?;
                    }
                    archive.start_file(
                        "acquired-archive-checksum",
                        zip::write::FileOptions::default(),
                    )?;
                    archive.write_all(source.checksum.as_bytes())?;
                    let mut archive = archive.finish()?;
                    archive.rewind()?;
                    Ok(archive)
                })
                .collect()
        }

        async fn source_archive_checksum(&self, _module: &ModuleSource) -> anyhow::Result<String> {
            let read = self.checksum_reads.fetch_add(1, Ordering::SeqCst);
            Ok(if read == 0 {
                &self.checksum
            } else {
                self.checksum_after_first_read
                    .as_ref()
                    .unwrap_or(&self.checksum)
            }
            .clone())
        }
    }

    fn test_env() -> (ModuleDependencyGraph, moonutil::resolution::ModuleId) {
        let version = Version::new(1, 2, 3);
        let source = ModuleSource::new_full(
            "test/module".into(),
            version.clone(),
            ModuleSourceKind::Registry,
        )
        .unwrap();
        ModuleDependencyGraph::only_one_module(
            source,
            MoonMod {
                name: "test/module".to_string(),
                version: Some(version),
                ..Default::default()
            },
        )
    }

    fn user_log() -> UserLog {
        UserLog::new(log::LevelFilter::Error)
    }

    fn global_cache(path: &Path) -> CacheRoot {
        CacheRoot::Path {
            kind: CacheKind::DependencySources,
            path: path.to_path_buf(),
        }
    }

    #[test]
    fn source_layout_is_canonical() {
        let cache = tempfile::TempDir::new().unwrap();
        let store = ImmutableDependencySource::new(cache.path(), None);
        let (resolved, module) = test_env();

        assert_eq!(
            store.source_dir(resolved.module_source(module)),
            cache.path().join("v1/sources/test/module/1.2.3")
        );
    }

    #[test]
    fn source_is_published_once_and_reused() {
        let runtime = resolution_runtime().unwrap();
        let sandbox = tempfile::TempDir::new().unwrap();
        let cache = global_cache(&sandbox.path().join("cache"));
        let registry = TestRegistry::new(false);
        let (resolved, module) = test_env();
        let source = select(sandbox.path().join(".mooncakes"), &cache, &resolved, None).unwrap();

        let first = source
            .ensure(&runtime, &registry, &resolved, false, &user_log())
            .unwrap();
        let sentinel = first[module].join("reuse-sentinel");
        std::fs::write(&sentinel, "keep").unwrap();
        let second = source
            .ensure(&runtime, &registry, &resolved, false, &user_log())
            .unwrap();

        assert_eq!(first[module], second[module]);
        assert_eq!(registry.installations.load(Ordering::SeqCst), 1);
        assert_eq!(std::fs::read_to_string(sentinel).unwrap(), "keep");
        assert_eq!(
            std::fs::read_to_string(first[module].join(SOURCE_ARCHIVE_CHECKSUM_FILE)).unwrap(),
            FIRST_CHECKSUM
        );
    }

    #[test]
    fn serial_and_parallel_extraction_publish_the_matching_sources() {
        let runtime = resolution_runtime().unwrap();
        let registry = TestRegistry::new(false);
        let (mut resolved, first) = test_env();
        let version = Version::new(1, 0, 0);
        let second = resolved.add_module(
            ModuleSource::from_version("test/other".into(), version.clone()).unwrap(),
            Arc::new(MoonMod {
                name: "test/other".into(),
                version: Some(version),
                ..Default::default()
            }),
        );

        for jobs in [1, 2] {
            let sandbox = tempfile::TempDir::new().unwrap();
            for cache in [
                CacheRoot::Disabled,
                global_cache(&sandbox.path().join("cache")),
            ] {
                let source = select(
                    sandbox.path().join(".mooncakes"),
                    &cache,
                    &resolved,
                    Some(jobs),
                )
                .unwrap();
                let paths = source
                    .ensure(&runtime, &registry, &resolved, false, &user_log())
                    .unwrap();
                for id in [first, second] {
                    let manifest =
                        moonutil::manifest::read_dependency_module_manifest(&paths[id]).unwrap();
                    let module = resolved.module_source(id);
                    assert_eq!(manifest.name, module.name().to_string());
                    assert_eq!(manifest.version.as_ref(), Some(module.version()));
                }
            }
        }
    }

    #[test]
    fn postadd_sources_are_cached_without_executing_hooks() {
        let runtime = resolution_runtime().unwrap();
        let sandbox = tempfile::TempDir::new().unwrap();
        let cache_dir = sandbox.path().join("cache");
        let cache = global_cache(&cache_dir);
        let registry = TestRegistry::new(true);
        let (resolved, module) = test_env();
        let source = select(sandbox.path().join(".mooncakes"), &cache, &resolved, None).unwrap();
        let directory = ImmutableDependencySource::new(&cache_dir, None)
            .source_dir(resolved.module_source(module));

        let (user_log, capture) = UserLog::captured(log::LevelFilter::Warn);
        source
            .ensure(&runtime, &registry, &resolved, false, &user_log)
            .unwrap();
        assert!(
            capture
                .take()
                .iter()
                .any(|entry| entry.message.contains("Skipped postadd"))
        );
        assert_eq!(registry.installations.load(Ordering::SeqCst), 1);
        assert!(directory.join("moon.mod").is_file());
        source
            .ensure(&runtime, &registry, &resolved, true, &user_log)
            .unwrap();
        assert_eq!(registry.installations.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn frozen_mode_rejects_a_missing_source() {
        let runtime = resolution_runtime().unwrap();
        let sandbox = tempfile::TempDir::new().unwrap();
        let cache = global_cache(&sandbox.path().join("cache"));
        let registry = TestRegistry::new(false);
        let (resolved, _) = test_env();
        let source = select(sandbox.path().join(".mooncakes"), &cache, &resolved, None).unwrap();

        let error = source
            .ensure(&runtime, &registry, &resolved, true, &user_log())
            .unwrap_err();

        assert!(
            format!("{error:#}").contains("`frozen` is set"),
            "{error:#}"
        );
        assert_eq!(registry.installations.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn concurrent_publication_installs_once() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let project_dir = sandbox.path().join(".mooncakes");
        let cache = global_cache(&sandbox.path().join("cache"));
        let registry = Arc::new(TestRegistry::new(false));
        let (resolved, _) = test_env();

        std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                let runtime = resolution_runtime().unwrap();
                let source = select(&project_dir, &cache, &resolved, None).unwrap();
                source
                    .ensure(&runtime, registry.as_ref(), &resolved, false, &user_log())
                    .unwrap();
            });
            let second = scope.spawn(|| {
                let runtime = resolution_runtime().unwrap();
                let source = select(&project_dir, &cache, &resolved, None).unwrap();
                source
                    .ensure(&runtime, registry.as_ref(), &resolved, false, &user_log())
                    .unwrap();
            });
            first.join().unwrap();
            second.join().unwrap();
        });

        assert_eq!(registry.installations.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn changed_checksum_is_rejected_without_replacing_the_source() {
        let runtime = resolution_runtime().unwrap();
        // `lijunchen/hello18@0.1.30` was historically replaced after
        // publication. Registry versions are nevertheless immutable from the
        // dependency source cache's perspective: accepting the replacement
        // requires an explicit cache clean.
        let sandbox = tempfile::TempDir::new().unwrap();
        let cache = global_cache(&sandbox.path().join("cache"));
        let first_registry = TestRegistry::new(false);
        let second_registry = TestRegistry::new(false).with_checksum(SECOND_CHECKSUM);
        let (resolved, module) = test_env();
        let source = select(sandbox.path().join(".mooncakes"), &cache, &resolved, None).unwrap();

        let first = source
            .ensure(&runtime, &first_registry, &resolved, false, &user_log())
            .unwrap();
        let sentinel = first[module].join("must-survive");
        std::fs::write(&sentinel, "original source").unwrap();

        let error = source
            .ensure(&runtime, &second_registry, &resolved, false, &user_log())
            .unwrap_err();

        assert!(
            format!("{error:#}").contains("registry archive checksum changed"),
            "{error:#}"
        );
        assert!(format!("{error:#}").contains("moon clean --dep-cache"));
        assert_eq!(
            std::fs::read_to_string(sentinel).unwrap(),
            "original source"
        );
        assert_eq!(second_registry.installations.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn extraction_and_metadata_use_one_archive_checksum_read() {
        let runtime = resolution_runtime().unwrap();
        let sandbox = tempfile::TempDir::new().unwrap();
        let cache_dir = sandbox.path().join("cache");
        let cache = global_cache(&cache_dir);
        let registry = TestRegistry::new(false).with_checksum_after_first_read(SECOND_CHECKSUM);
        let (resolved, module) = test_env();
        let source = select(sandbox.path().join(".mooncakes"), &cache, &resolved, None).unwrap();

        let paths = source
            .ensure(&runtime, &registry, &resolved, false, &user_log())
            .unwrap();

        assert_eq!(
            paths[module],
            ImmutableDependencySource::new(&cache_dir, None)
                .source_dir(resolved.module_source(module))
        );
        assert_eq!(
            std::fs::read_to_string(paths[module].join("acquired-archive-checksum")).unwrap(),
            FIRST_CHECKSUM
        );
        assert_eq!(
            std::fs::read_to_string(paths[module].join(SOURCE_ARCHIVE_CHECKSUM_FILE)).unwrap(),
            FIRST_CHECKSUM
        );
        assert_eq!(registry.checksum_reads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn source_with_missing_or_invalid_checksum_metadata_is_rejected() {
        let runtime = resolution_runtime().unwrap();
        let sandbox = tempfile::TempDir::new().unwrap();
        let cache_dir = sandbox.path().join("cache");
        let cache = global_cache(&cache_dir);
        let registry = TestRegistry::new(false);
        let (resolved, module) = test_env();
        let source = select(sandbox.path().join(".mooncakes"), &cache, &resolved, None).unwrap();
        let directory = ImmutableDependencySource::new(&cache_dir, None)
            .source_dir(resolved.module_source(module));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(
            directory.join("moon.mod"),
            "name = \"test/module\"\nversion = \"1.2.3\"\n",
        )
        .unwrap();

        let missing_error = source
            .ensure(&runtime, &registry, &resolved, false, &user_log())
            .unwrap_err();

        assert!(
            format!("{missing_error:#}").contains("missing archive checksum metadata"),
            "{missing_error:#}"
        );
        assert!(format!("{missing_error:#}").contains("moon clean --dep-cache"));

        std::fs::write(directory.join(SOURCE_ARCHIVE_CHECKSUM_FILE), "not-a-sha256").unwrap();
        let invalid_error = source
            .ensure(&runtime, &registry, &resolved, false, &user_log())
            .unwrap_err();

        assert!(
            format!("{invalid_error:#}").contains("invalid archive checksum metadata"),
            "{invalid_error:#}"
        );
        assert!(format!("{invalid_error:#}").contains("moon clean --dep-cache"));
        assert_eq!(registry.installations.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn disabled_cache_uses_project_sources() {
        let runtime = resolution_runtime().unwrap();
        let sandbox = tempfile::TempDir::new().unwrap();
        let project_dir = sandbox.path().join(".mooncakes");
        let cache = CacheRoot::Disabled;
        let registry = TestRegistry::new(false);
        let (resolved, module) = test_env();
        let user_log = user_log();
        let source = select(&project_dir, &cache, &resolved, None).unwrap();

        let paths = source
            .ensure(&runtime, &registry, &resolved, false, &user_log)
            .unwrap();

        assert_eq!(paths[module], project_dir.join("test/module"));
        assert!(paths[module].join("moon.mod").is_file());
        assert_eq!(registry.installations.load(Ordering::SeqCst), 1);
    }
}
