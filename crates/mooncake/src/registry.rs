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

mod authentication;
mod client;
mod config;
mod contracts;
mod credentials;
pub(crate) mod download;
mod executable;
mod external;
mod git;
mod http;
#[cfg(test)]
pub(crate) mod mock;
pub mod path;
mod symbols;

use std::path::Path;

use anyhow::Context;

pub use client::{
    RegistryClient, RegistryModuleManifest, RegistryPackageMatch, RegistryPublishedModule,
    RegistryRelease, RegistrySearchResult, RegistrySummaryFragment, RegistryUserModules,
};
pub use config::RegistryConfig;
pub use contracts::{
    Registry, RegistryModuleNotFound, RegistryUnavailable, RegistryVersionInfo,
    RegistryVersionNotFound, VersionReader,
};
pub use credentials::Credentials;
pub use executable::ResolvedExecutablePackage;
pub use http::HttpVersionReader;
use moonutil::resolution::ModuleSource;
use moonutil::user_log::UserLog;

/// Validate syntax needed to interpolate a username into a module manifest.
/// Registry-specific account rules, including length limits, belong to the
/// registry service.
pub fn validate_username(username: &str) -> anyhow::Result<(), String> {
    if username.is_empty() {
        return Err("Username must not be empty".to_string());
    }

    if !username
        .chars()
        .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    {
        return Err(
            "Usernames can only contain alphanumeric characters, dashes (-), and underscores (_)."
                .to_string(),
        );
    }

    Ok(())
}

/// One selected source archive and its expected checksum.
pub(crate) struct SourceRequest {
    pub module: ModuleSource,
    pub checksum: String,
}

pub(crate) trait RegistrySource {
    /// Return one verified ZIP handle per request, in request order. Downloads
    /// may overlap; the caller owns extraction, publication and package hooks.
    /// Keep these handles open through extraction to avoid reopening cache paths.
    fn download_archives(
        &self,
        sources: &[SourceRequest],
        user_log: &UserLog,
    ) -> anyhow::Result<Vec<std::fs::File>>;

    /// Return the registry's SHA-256 checksum for the published source
    /// ZIP archive.
    fn source_archive_checksum(&self, module: &ModuleSource) -> anyhow::Result<String>;
}

/// Percent-encode one RFC 3986 path segment without treating `/` as data.
fn encode_path_segment(segment: &str) -> String {
    segment.bytes().fold(String::new(), |mut encoded, byte| {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                encoded.push(byte as char);
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
        encoded
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};

    format!("{:x}", Sha256::digest(bytes))
}

fn stage_registry_cache_file(
    path: &Path,
) -> anyhow::Result<(tempfile::NamedTempFile, std::path::PathBuf)> {
    let parent = path.parent().context("registry cache file has no parent")?;
    // Keep Windows' extended-length prefix for tempfile's direct Win32 calls.
    // Canonicalize the existing parent because the destination may not exist yet.
    let parent =
        std::fs::canonicalize(parent).context("failed to canonicalize registry cache directory")?;
    let path = parent.join(
        path.file_name()
            .context("registry cache file has no name")?,
    );
    let staged =
        tempfile::NamedTempFile::new_in(&parent).context("failed to stage registry cache file")?;
    Ok((staged, path))
}

/// Publish a prepared directory on the same filesystem, retaining the old data
/// until publication succeeds. The caller holds the registry update lock.
fn replace_registry_directory(
    staged: tempfile::TempDir,
    target: &Path,
    user_log: &UserLog,
) -> anyhow::Result<()> {
    if !target.try_exists()? {
        std::fs::rename(staged.path(), target).context("failed to publish registry directory")?;
        return Ok(());
    }

    let parent = target
        .parent()
        .context("registry directory has no parent")?;
    let parent = std::fs::canonicalize(parent)?;
    let backup = tempfile::Builder::new()
        .prefix(".registry-backup-")
        .tempdir_in(parent)?;
    let previous = backup.path().join("previous");
    std::fs::rename(target, &previous).context("failed to back up registry directory")?;

    if let Err(error) = std::fs::rename(staged.path(), target) {
        if let Err(restore_error) = std::fs::rename(&previous, target) {
            // This is now the only copy of the old data. Keep it beyond this
            // call so TempDir's cleanup cannot destroy a failed rollback.
            let preserved = backup.into_path().join("previous");
            return Err(error).with_context(|| {
                format!(
                    "failed to publish registry directory; rollback also failed: {restore_error}; previous data preserved at `{}`",
                    preserved.display()
                )
            });
        }
        return Err(error).context("failed to publish registry directory; previous data restored");
    }

    if let Err(error) = backup.close() {
        user_log.warn(format!("failed to remove old registry directory: {error}"));
    }
    Ok(())
}

pub(crate) fn default_registry(user_log: &UserLog) -> RegistryClient {
    RegistryClient::configured(user_log)
}

#[allow(clippy::items_after_test_module)]
#[cfg(test)]
mod tests {
    use super::{Registry, replace_registry_directory, validate_username};
    use crate::registry::mock::MockRegistry;
    use moonutil::{constants::MOONBITLANG_CORE, resolution::DEFAULT_VERSION};

    #[test]
    fn accepts_usernames_of_any_nonzero_length() {
        assert!(validate_username("a").is_ok());
        assert!(validate_username(&"a".repeat(40)).is_ok());
    }

    #[test]
    fn rejects_empty_and_manifest_unsafe_usernames() {
        assert!(validate_username("").is_err());
        assert!(validate_username("foo\nbar").is_err());
        assert!(validate_username("foo\"bar").is_err());
    }

    #[test]
    fn directory_publication_cleans_staging_and_backup() {
        for has_previous in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let target = root.path().join("target");
            if has_previous {
                std::fs::create_dir(&target).unwrap();
                std::fs::write(target.join("old"), "old contents").unwrap();
            }
            let staged = tempfile::tempdir_in(root.path()).unwrap();
            std::fs::write(staged.path().join("new"), "new contents").unwrap();
            let user_log = moonutil::user_log::UserLog::new(log::LevelFilter::Off);

            replace_registry_directory(staged, &target, &user_log).unwrap();

            assert_eq!(
                std::fs::read_to_string(target.join("new")).unwrap(),
                "new contents"
            );
            assert!(!target.join("old").exists());
            assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn failed_directory_publication_restores_previous_contents() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("target");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("old"), "old contents").unwrap();
        let staged = tempfile::tempdir_in(root.path()).unwrap();
        // Removing the prepared directory makes publication fail after the old
        // directory has been moved to the backup.
        std::fs::remove_dir(staged.path()).unwrap();
        let user_log = moonutil::user_log::UserLog::new(log::LevelFilter::Off);

        let error = replace_registry_directory(staged, &target, &user_log).unwrap_err();

        assert_eq!(
            error.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(
            std::fs::read_to_string(target.join("old")).unwrap(),
            "old contents"
        );
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn resolve_cached_unversioned_path_uses_latest_version() {
        let mut registry = MockRegistry::new();
        registry
            .add_module_full("path/to", "0.2.0", [])
            .add_module_full("path/to", "0.1.0", []);

        let (name, version, full_path) = registry
            .resolve_cached_unversioned_path("path/to/module/a/b")
            .expect("module path should resolve");
        assert_eq!(name.to_string(), "path/to");
        assert_eq!(version, "0.2.0");
        assert_eq!(full_path, "path/to/module/a/b");
    }

    #[test]
    fn resolve_cached_unversioned_path_latest_prefers_release_over_same_base_prerelease() {
        let mut registry = MockRegistry::new();
        registry
            .add_module_full("path/to", "1.2.0-rc.1", [])
            .add_module_full("path/to", "1.2.0", []);

        let (name, version, full_path) = registry
            .resolve_cached_unversioned_path("path/to/module/a/b")
            .expect("module path should resolve");
        assert_eq!(name.to_string(), "path/to");
        assert_eq!(version, "1.2.0");
        assert_eq!(full_path, "path/to/module/a/b");
    }

    #[test]
    fn resolve_cached_unversioned_path_latest_uses_prerelease_when_it_is_semver_max() {
        let mut registry = MockRegistry::new();
        registry
            .add_module_full("path/to", "1.2.9", [])
            .add_module_full("path/to", "1.3.0-rc.1", []);

        let (name, version, full_path) = registry
            .resolve_cached_unversioned_path("path/to/module/a/b")
            .expect("module path should resolve");
        assert_eq!(name.to_string(), "path/to");
        assert_eq!(version, "1.3.0-rc.1");
        assert_eq!(full_path, "path/to/module/a/b");
    }

    #[test]
    fn resolve_cached_unversioned_path_uses_first_two_segments_as_module() {
        let mut registry = MockRegistry::new();
        registry
            .add_module_full("a/b", "0.2.0", [])
            .add_module_full("a/b", "0.1.0", []);

        let (name, version, full_path) = registry
            .resolve_cached_unversioned_path("a/b/c/d/e/f/g")
            .expect("module path should resolve");
        assert_eq!(name.to_string(), "a/b");
        assert_eq!(version, "0.2.0");
        assert_eq!(full_path, "a/b/c/d/e/f/g");
    }

    #[test]
    fn resolve_cached_unversioned_path_returns_default_version_for_core() {
        let registry = MockRegistry::new();
        let (root_name, root_version, root_full_path) = registry
            .resolve_cached_unversioned_path("moonbitlang/core")
            .expect("core root path should resolve");
        assert_eq!(root_name.to_string(), MOONBITLANG_CORE);
        assert_eq!(root_version, DEFAULT_VERSION.to_string());
        assert_eq!(root_full_path, "moonbitlang/core");

        let (name, version, full_path) = registry
            .resolve_cached_unversioned_path("moonbitlang/core/list")
            .expect("core path should resolve");
        assert_eq!(name.to_string(), MOONBITLANG_CORE);
        assert_eq!(version, DEFAULT_VERSION.to_string());
        assert_eq!(full_path, "moonbitlang/core/list");
    }

    #[test]
    fn resolve_cached_unversioned_path_does_not_treat_corexx_as_core() {
        let mut registry = MockRegistry::new();
        registry.add_module_full("moonbitlang/corexx", "0.1.0", []);
        let (name, version, full_path) = registry
            .resolve_cached_unversioned_path("moonbitlang/corexx/list")
            .expect("corexx path should resolve as a normal module");
        assert_eq!(name.to_string(), "moonbitlang/corexx");
        assert_eq!(version, "0.1.0");
        assert_eq!(full_path, "moonbitlang/corexx/list");
    }

    #[test]
    fn resolve_cached_unversioned_path_rejects_explicit_version() {
        let registry = MockRegistry::new();
        assert!(
            registry
                .resolve_cached_unversioned_path("moonbitlang/x@0.4.39/fs")
                .is_err()
        );
    }
}
