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

//! Transport-independent registry metadata traits, records, and lookup errors.

use indexmap::IndexMap;
use moonutil::{dependency::SourceDependencyInfo, module_name::ModuleName, user_log::UserLog};
use semver::Version;

use super::path;

#[derive(Debug, Clone, Default)]
pub struct RegistryVersionInfo {
    pub deps: IndexMap<String, SourceDependencyInfo>,
    /// Advisory only: deprecated releases remain eligible for version selection.
    pub yanked: bool,
    pub yanked_reason: Option<String>,
}

/// A registry has no entry for the requested module.
#[derive(Debug, thiserror::Error)]
#[error("module `{0}` was not found in the registry")]
pub struct RegistryModuleNotFound(pub ModuleName);

/// A known registry module has no entry for the requested version.
#[derive(Debug, thiserror::Error)]
#[error("version `{version}` of module `{name}` was not found in the registry")]
pub struct RegistryVersionNotFound {
    pub name: ModuleName,
    pub version: Version,
}

/// A metadata refresh could not complete. Callers may explicitly use cached data.
/// Git synchronization failures, including local Git and filesystem failures,
/// belong here, as do HTTP transport errors, 5xx responses, and request throttling.
/// Authoritative absence and failures to read or validate module
/// metadata records do not: a cached answer cannot override those results.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct RegistryUnavailable(pub anyhow::Error);

/// Exact-version reads within one resolution. Readers own their backend handles
/// and transport state; the resolver owns their lifetime and task scheduling.
/// Futures may stay on the calling thread, so no `Send` bound is required.
#[allow(async_fn_in_trait)]
pub trait VersionReader {
    /// Read only the requested version, with the same absence and failure
    /// semantics as [`Registry::version_info`].
    async fn read_version(
        &self,
        name: &ModuleName,
        version: &Version,
    ) -> anyhow::Result<RegistryVersionInfo>;
}

pub trait Registry {
    /// Start a resolution's read session, sharing this registry's metadata cache.
    /// Drop the reader and its tasks before dropping the resolution runtime.
    fn version_reader(&self) -> impl VersionReader + 'static;

    /// Read one exact published version synchronously. Never substitute another version.
    /// Module resolution uses [`Self::version_reader`] instead.
    ///
    /// Return [`RegistryVersionNotFound`] if the version is absent from a known module,
    /// [`RegistryModuleNotFound`] if the module has no registry entry, and
    /// preserve read errors so callers can distinguish failures from absence.
    /// Backends that cannot distinguish absence from denied access return an
    /// error rather than guessing which part of the coordinate is missing.
    fn version_info(
        &self,
        name: &ModuleName,
        version: &Version,
    ) -> anyhow::Result<RegistryVersionInfo>;

    /// Read the locally known latest version without contacting the registry.
    /// `None` means there is no cached latest answer, not that the remote module
    /// does not exist. Preserve local read errors instead of treating them as misses.
    /// A partial cache of exact releases cannot be used to infer latest.
    fn cached_latest_version(&self, name: &ModuleName) -> anyhow::Result<Option<Version>>;

    /// Query the registry for its current latest version and retain the answer.
    /// Every call must contact or revalidate against the registry, even when a
    /// cached answer exists. Failure must not silently return a stale version.
    /// Git synchronizes its index; an HTTP backend queries its latest endpoint.
    /// Return [`RegistryUnavailable`] when acquiring or refreshing metadata fails,
    /// distinguishing that failure from reading or validating a module's answer.
    fn query_latest_version(
        &self,
        name: &ModuleName,
        user_log: &UserLog,
    ) -> anyhow::Result<Version>;

    /// Resolve an unversioned import-style path into:
    /// - module path
    /// - the cached latest version of the resolved module
    /// - full package path
    ///
    /// Resolution rules:
    /// - `moonbitlang/core[/package]` is resolved directly and uses
    ///   [`DEFAULT_VERSION`] as its version.
    /// - Otherwise, resolve `user/module[/vN]` as the module name.
    ///
    /// Does not refresh registry metadata. Returns an error if the path is
    /// malformed, contains an explicit version, or has no cached latest answer.
    fn resolve_cached_unversioned_path(
        &self,
        path: &str,
    ) -> anyhow::Result<(ModuleName, String, String)> {
        path::resolve_unversioned_registry_path(path, |module| {
            Ok(self
                .cached_latest_version(module)?
                .map(|version| version.to_string()))
        })
    }
}

impl<R> Registry for &mut R
where
    R: Registry,
{
    fn version_reader(&self) -> impl VersionReader + 'static {
        (**self).version_reader()
    }

    fn version_info(
        &self,
        name: &ModuleName,
        version: &Version,
    ) -> anyhow::Result<RegistryVersionInfo> {
        (**self).version_info(name, version)
    }

    fn cached_latest_version(&self, name: &ModuleName) -> anyhow::Result<Option<Version>> {
        (**self).cached_latest_version(name)
    }

    fn query_latest_version(
        &self,
        name: &ModuleName,
        user_log: &UserLog,
    ) -> anyhow::Result<Version> {
        (**self).query_latest_version(name, user_log)
    }

    fn resolve_cached_unversioned_path(
        &self,
        path: &str,
    ) -> anyhow::Result<(ModuleName, String, String)> {
        (**self).resolve_cached_unversioned_path(path)
    }
}

impl<R> Registry for Box<R>
where
    R: Registry + ?Sized,
{
    fn version_reader(&self) -> impl VersionReader + 'static {
        (**self).version_reader()
    }

    fn version_info(
        &self,
        name: &ModuleName,
        version: &Version,
    ) -> anyhow::Result<RegistryVersionInfo> {
        (**self).version_info(name, version)
    }

    fn cached_latest_version(&self, name: &ModuleName) -> anyhow::Result<Option<Version>> {
        (**self).cached_latest_version(name)
    }

    fn query_latest_version(
        &self,
        name: &ModuleName,
        user_log: &UserLog,
    ) -> anyhow::Result<Version> {
        (**self).query_latest_version(name, user_log)
    }

    fn resolve_cached_unversioned_path(
        &self,
        path: &str,
    ) -> anyhow::Result<(ModuleName, String, String)> {
        (**self).resolve_cached_unversioned_path(path)
    }
}
