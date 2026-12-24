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

//! On-demand HTTP release metadata and the cache policy for exact/latest queries.

use super::{
    RegistryUnavailable, RegistryVersionInfo, authentication,
    credentials::{RegistryCredentials, registry_api_url},
    encode_path_segment,
};

mod cache;
use anyhow::{Context, bail};
use cache::MetadataCache;
use indexmap::IndexMap;
use moonutil::{
    MoonHomeLayout, dependency::SourceDependencyInfo, module_name::ModuleName,
    resolution::ModuleSource,
};
use once_cell::unsync::OnceCell;
use reqwest::StatusCode;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Module visibility within one registry; it does not select a registry.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
enum ModuleVisibility {
    #[serde(rename = "PUBLIC")]
    Public,
    #[serde(rename = "PRIVATE")]
    Private,
}

/// HTTP responses and persisted releases require an exact version and checksum.
#[derive(Debug, Clone, Deserialize, Serialize)]
struct ModuleMetadata {
    module: String,
    visibility: ModuleVisibility,
    version: Version,
    #[serde(default, deserialize_with = "deserialize_dependencies")]
    deps: IndexMap<String, SourceDependencyInfo>,
    checksum: String,
    #[serde(default)]
    yanked: bool,
    yanked_reason: Option<String>,
}

// Normalize optional dependency maps at the HTTP wire boundary. Internally,
// every release has one dependency map, including an empty one.
fn deserialize_dependencies<'de, D>(
    deserializer: D,
) -> Result<IndexMap<String, SourceDependencyInfo>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(
        Option::<IndexMap<String, SourceDependencyInfo>>::deserialize(deserializer)?
            .unwrap_or_default(),
    )
}

pub(super) struct HttpMetadata {
    state: Arc<HttpMetadataState>,
    // Synchronous registry callers reuse one reader and its connection pool.
    // Neither the runtime nor the client is needed on cache hits.
    session: OnceCell<(HttpVersionReader, tokio::runtime::Runtime)>,
}

/// Shared metadata and credentials, independent of the reader's lifetime.
struct HttpMetadataState {
    api: String,
    credentials: Option<Arc<RegistryCredentials>>,
    cache: MetadataCache,
}

/// The asynchronous connection pool belongs to the caller's operation runtime.
/// It shares metadata with synchronous registry and source-acquisition callers.
pub struct HttpVersionReader {
    state: Arc<HttpMetadataState>,
    client: OnceCell<reqwest::Client>,
    frozen: bool,
}

impl HttpMetadata {
    pub(super) fn new(
        api: String,
        home: MoonHomeLayout,
        credentials: Option<Arc<RegistryCredentials>>,
    ) -> Self {
        Self {
            state: Arc::new(HttpMetadataState {
                credentials,
                cache: MetadataCache::new(home, api.clone()),
                api,
            }),
            session: OnceCell::new(),
        }
    }

    pub(super) fn version_info(
        &self,
        name: &ModuleName,
        version: &Version,
        frozen: bool,
    ) -> anyhow::Result<RegistryVersionInfo> {
        let metadata = self.exact_release(name, version, frozen)?;
        Ok(metadata.into())
    }

    pub(super) fn cached_version_info(
        &self,
        name: &ModuleName,
        version: &Version,
    ) -> anyhow::Result<Option<RegistryVersionInfo>> {
        Ok(self.state.cached_release(name, version)?.map(Into::into))
    }

    pub(super) fn refresh_version_info(
        &self,
        name: &ModuleName,
        version: &Version,
    ) -> anyhow::Result<RegistryVersionInfo> {
        super::path::parse_module_path(&name.to_string())?;
        Ok(self.fetch_release(name, Some(version))?.into())
    }

    pub(super) fn source_archive_checksum(
        &self,
        name: &ModuleName,
        version: &Version,
        frozen: bool,
    ) -> anyhow::Result<String> {
        Ok(self
            .exact_release(name, version, frozen)?
            .checksum
            .to_ascii_lowercase())
    }

    fn exact_release(
        &self,
        name: &ModuleName,
        version: &Version,
        frozen: bool,
    ) -> anyhow::Result<ModuleMetadata> {
        super::path::parse_module_path(&name.to_string())?;
        if let Some(metadata) = self.state.cached_release(name, version)? {
            return Ok(metadata);
        }
        if frozen {
            bail!("missing cached registry metadata for {name}; frozen mode cannot fetch it");
        }
        self.fetch_release(name, Some(version))
    }

    pub(super) fn query_latest_version(&self, name: &ModuleName) -> anyhow::Result<Version> {
        super::path::parse_module_path(&name.to_string())?;
        let metadata = self.fetch_release(name, None)?;
        self.state.cache.store_latest(name, &metadata.version)?;
        Ok(metadata.version)
    }

    pub(super) fn cached_latest_version(
        &self,
        name: &ModuleName,
    ) -> anyhow::Result<Option<Version>> {
        let version = self.state.cache.latest(name)?;
        if let Some(version) = &version {
            self.state.cached_release(name, version)?;
        }
        Ok(version)
    }

    pub(super) fn is_restricted(
        &self,
        name: &ModuleName,
        version: &Version,
        frozen: bool,
    ) -> anyhow::Result<bool> {
        Ok(self.exact_release(name, version, frozen)?.visibility == ModuleVisibility::Private)
    }

    fn fetch_release(
        &self,
        name: &ModuleName,
        version: Option<&Version>,
    ) -> anyhow::Result<ModuleMetadata> {
        let (reader, runtime) = self.session.get_or_try_init(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_io()
                .enable_time()
                .build()
                .context("failed to start registry metadata runtime")?;
            Ok::<_, anyhow::Error>((self.version_reader(false), runtime))
        })?;
        runtime.block_on(reader.fetch_release(name, version))
    }

    pub(super) fn version_reader(&self, frozen: bool) -> HttpVersionReader {
        HttpVersionReader {
            state: Arc::clone(&self.state),
            client: OnceCell::new(),
            frozen,
        }
    }
}

impl HttpMetadataState {
    fn cached_release(
        &self,
        name: &ModuleName,
        version: &Version,
    ) -> anyhow::Result<Option<ModuleMetadata>> {
        let metadata = self.cache.release(name, version)?;
        if let Some(metadata) = &metadata {
            self.check_access(name, metadata)?;
        }
        Ok(metadata)
    }

    fn check_access(&self, name: &ModuleName, metadata: &ModuleMetadata) -> anyhow::Result<()> {
        if metadata.visibility == ModuleVisibility::Private {
            let credentials = self
                .credentials
                .as_deref()
                .context("Registry login is required for restricted modules")?;
            if credentials.confirmed_username(&self.api)? != name.username {
                bail!("Module `{name}` not found or access denied");
            }
        }
        Ok(())
    }

    fn release_url(&self, name: &ModuleName, version: Option<&Version>) -> anyhow::Result<String> {
        let module_path = name
            .segments()
            .map(encode_path_segment)
            .collect::<Vec<_>>()
            .join("/");
        let api = registry_api_url(&self.api)?;
        let mut url = format!(
            "{}/api/v0/registry/modules/{module_path}",
            api.as_str().trim_end_matches('/')
        );
        if let Some(version) = version {
            let query = form_urlencoded::Serializer::new(String::new())
                .append_pair("version", &version.to_string())
                .finish();
            url.push('?');
            url.push_str(&query);
        }
        Ok(url)
    }

    fn decode_release(
        &self,
        name: &ModuleName,
        version: Option<&Version>,
        bytes: &[u8],
    ) -> anyhow::Result<ModuleMetadata> {
        let metadata = parse_and_validate_release(name, version, bytes)?;
        self.check_access(name, &metadata)?;
        Ok(metadata)
    }
}

/// Decode and validate a release metadata payload against the requested
/// module coordinate without touching credentials, cache, or transport.
fn parse_and_validate_release(
    name: &ModuleName,
    expected: Option<&Version>,
    bytes: &[u8],
) -> anyhow::Result<ModuleMetadata> {
    let metadata: ModuleMetadata = serde_json::from_slice(bytes)
        .with_context(|| format!("invalid registry metadata response for {name}"))?;
    metadata.validate(name, expected)?;
    Ok(metadata)
}

impl HttpVersionReader {
    pub(crate) async fn refresh_version_info(
        &self,
        name: &ModuleName,
        version: &Version,
    ) -> anyhow::Result<RegistryVersionInfo> {
        if self.frozen {
            bail!("frozen mode cannot refresh registry metadata for {name}@{version}");
        }
        super::path::parse_module_path(&name.to_string())?;
        Ok(self.fetch_release(name, Some(version)).await?.into())
    }

    pub(super) async fn is_restricted(
        &self,
        name: &ModuleName,
        version: &Version,
    ) -> anyhow::Result<bool> {
        Ok(self.exact_release(name, version).await?.visibility == ModuleVisibility::Private)
    }

    pub(crate) async fn query_latest_version(&self, name: &ModuleName) -> anyhow::Result<Version> {
        if self.frozen {
            bail!("frozen mode cannot query the latest registry version for {name}");
        }
        super::path::parse_module_path(&name.to_string())?;
        let metadata = self.fetch_release(name, None).await?;
        self.state.cache.store_latest(name, &metadata.version)?;
        Ok(metadata.version)
    }

    async fn exact_release(
        &self,
        name: &ModuleName,
        version: &Version,
    ) -> anyhow::Result<ModuleMetadata> {
        super::path::parse_module_path(&name.to_string())?;
        let state = Arc::clone(&self.state);
        let owned_name = name.clone();
        let owned_version = version.clone();
        // Cache reads and publications use the same complete operations as
        // synchronous callers. Only network I/O is driven directly by Tokio.
        let cached =
            tokio::task::spawn_blocking(move || state.cached_release(&owned_name, &owned_version))
                .await??;
        if let Some(metadata) = cached {
            return Ok(metadata);
        }
        if self.frozen {
            bail!("missing cached registry metadata for {name}; frozen mode cannot fetch it");
        }
        self.fetch_release(name, Some(version)).await
    }

    /// Omitting the version asks the registry for latest.
    async fn fetch_release(
        &self,
        name: &ModuleName,
        version: Option<&Version>,
    ) -> anyhow::Result<ModuleMetadata> {
        let client = self.client.get_or_try_init(|| {
            authentication::client(&self.state.api, self.state.credentials.as_deref())
        })?;
        let url = self.state.release_url(name, version)?;
        let response = client
            .get(url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| metadata_request_error(name, error))?;
        let bytes = response
            .bytes()
            .await
            .map_err(|error| RegistryUnavailable(error.into()))
            .with_context(|| format!("failed to read registry metadata response for {name}"))?;
        let metadata = self.state.decode_release(name, version, &bytes)?;
        let state = Arc::clone(&self.state);
        let name = name.clone();
        tokio::task::spawn_blocking(move || state.cache.store_release(&name, metadata)).await?
    }
}

impl super::VersionReader for HttpVersionReader {
    async fn read_version(
        &self,
        name: &ModuleName,
        version: &Version,
    ) -> anyhow::Result<RegistryVersionInfo> {
        Ok(self.exact_release(name, version).await?.into())
    }
}

fn metadata_request_error(name: &ModuleName, error: reqwest::Error) -> anyhow::Error {
    if let Some(status) = error.status() {
        if matches!(
            status,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
        ) {
            // The endpoint deliberately does not distinguish absence from denial.
            return anyhow::anyhow!("Module `{name}` not found or access denied");
        }
        let error: anyhow::Error = if status.is_server_error()
            || status == StatusCode::REQUEST_TIMEOUT
            || status == StatusCode::TOO_MANY_REQUESTS
        {
            RegistryUnavailable(error.into()).into()
        } else {
            error.into()
        };
        error.context(format!("registry metadata request failed for {name}"))
    } else {
        let error: anyhow::Error = if error.is_connect() || error.is_timeout() || error.is_request()
        {
            RegistryUnavailable(error.into()).into()
        } else {
            error.into()
        };
        error.context(format!("failed to fetch registry metadata for {name}"))
    }
}

impl ModuleMetadata {
    fn validate(&self, name: &ModuleName, expected: Option<&Version>) -> anyhow::Result<()> {
        if self.module != name.to_string() {
            bail!("invalid registry metadata identity for {name}");
        }
        ModuleSource::from_version(name.clone(), self.version.clone())?;
        if expected.is_some_and(|version| version != &self.version) {
            bail!("registry returned a different version than requested for {name}");
        }
        let checksum = &self.checksum;
        if checksum.len() != 64 || !checksum.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            bail!("registry metadata has an invalid SHA-256 checksum for {name}");
        }
        for (dependency, requirement) in &self.deps {
            if super::path::parse_module_path(dependency)?
                .version
                .is_some()
            {
                bail!("registry dependency names must not include a version for {name}");
            }
            if requirement.path().is_some() || requirement.version().is_none() {
                bail!("registry metadata contains a non-registry dependency for {name}");
            }
        }
        Ok(())
    }
}

impl From<ModuleMetadata> for RegistryVersionInfo {
    fn from(metadata: ModuleMetadata) -> Self {
        Self {
            deps: metadata.deps,
            yanked: metadata.yanked,
            yanked_reason: metadata.yanked_reason,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use moonutil::{MoonHomeLayout, module_name::ModuleName};
    use semver::Version;

    use super::{HttpMetadataState, ModuleVisibility, parse_and_validate_release};
    use crate::registry::http::cache::MetadataCache;

    const VALID_CHECKSUM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn module(name: &str) -> ModuleName {
        ModuleName::from_str(name).unwrap()
    }

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn release_json(module: &str, version: &str, checksum: &str, deps: &str) -> Vec<u8> {
        format!(
            r#"{{
                "module": "{module}",
                "visibility": "PUBLIC",
                "version": "{version}",
                "deps": {deps},
                "checksum": "{checksum}"
            }}"#
        )
        .into_bytes()
    }

    #[test]
    fn exact_release_decode_validates_identity_and_version() {
        let name = module("owner/pkg");
        let requested = version("1.2.3");
        let bytes = release_json("owner/pkg", "1.2.3", VALID_CHECKSUM, "null");
        let decoded = parse_and_validate_release(&name, Some(&requested), &bytes).unwrap();
        assert_eq!(decoded.module, "owner/pkg");
        assert_eq!(decoded.version, requested);
        assert_eq!(decoded.visibility, ModuleVisibility::Public);
        assert!(decoded.deps.is_empty());

        let wrong_version = release_json("owner/pkg", "1.2.4", VALID_CHECKSUM, "{}");
        assert!(
            parse_and_validate_release(&name, Some(&requested), &wrong_version)
                .unwrap_err()
                .to_string()
                .contains("different version")
        );

        let wrong_module = release_json("other/pkg", "1.2.3", VALID_CHECKSUM, "{}");
        assert!(
            parse_and_validate_release(&name, Some(&requested), &wrong_module)
                .unwrap_err()
                .to_string()
                .contains("invalid registry metadata identity")
        );
    }

    #[test]
    fn latest_release_decode_accepts_any_valid_version_and_rejects_bad_metadata() {
        let name = module("owner/pkg");
        let bytes = release_json("owner/pkg", "1.2.0-rc.1", VALID_CHECKSUM, "{}");
        let decoded = parse_and_validate_release(&name, None, &bytes).unwrap();
        assert_eq!(decoded.version, version("1.2.0-rc.1"));

        let bad_checksum = release_json("owner/pkg", "1.2.0", "not-hex", "{}");
        assert!(
            parse_and_validate_release(&name, None, &bad_checksum)
                .unwrap_err()
                .to_string()
                .contains("invalid SHA-256 checksum")
        );

        let versioned_dep = release_json(
            "owner/pkg",
            "1.2.0",
            VALID_CHECKSUM,
            r#"{"owner/dep@1.0.0": "1.0.0"}"#,
        );
        assert!(
            parse_and_validate_release(&name, None, &versioned_dep)
                .unwrap_err()
                .to_string()
                .contains("must not include a version")
        );
    }

    #[test]
    fn cache_miss_returns_none_distinct_from_missing_release() {
        let temp = tempfile::tempdir().unwrap();
        let home = MoonHomeLayout::new(temp.path().to_path_buf());
        let state = HttpMetadataState {
            api: "https://registry.example.test".into(),
            credentials: None,
            cache: MetadataCache::new(home, "https://registry.example.test".into()),
        };
        let name = module("owner/pkg");
        let ver = version("1.0.0");

        assert!(state.cached_release(&name, &ver).unwrap().is_none());
        assert!(state.cache.latest(&name).unwrap().is_none());
    }
}
