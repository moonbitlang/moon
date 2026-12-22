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
    fs::File,
    io::{Read, Seek, Write},
    path::Path,
    sync::Arc,
};

use anyhow::{Context, bail};
use moonutil::{
    MOON_HOME, MoonHomeLayout, locks::lock_directory, module_name::ModuleName,
    resolution::ModuleSource, user_log::UserLog,
};
use reqwest::StatusCode;
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::{
    registry::{RegistryVersionInfo, download},
    zip_util::extract_zip_to_dir,
};

use super::{
    RegistryConfig, SourceRequest, authentication, credentials::RegistryCredentials,
    encode_path_segment, external::RegistryDownloadRequest, git::GitIndex, http::HttpMetadata,
    sha256_hex, stage_registry_cache_file,
};

/// Select the metadata implementation once, when constructing the client.
enum MetadataBackend {
    Git(Arc<GitIndex>),
    Http(Arc<HttpMetadata>),
}

struct RegistryEndpoints {
    api: String,
    download: String,
    legacy_asset_urls: bool,
}

impl RegistryEndpoints {
    fn from_config(config: &RegistryConfig) -> Self {
        Self {
            api: config.api.trim_end_matches('/').to_owned(),
            download: config.download.trim_end_matches('/').to_owned(),
            legacy_asset_urls: config.legacy_asset_urls,
        }
    }

    fn search(&self, keyword: &str, limit: u32) -> String {
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("kw", keyword)
            .append_pair("limit", &limit.to_string())
            .finish();
        format!("{}/api/v0/search?{query}", self.api)
    }

    fn package_archive(&self, name: &ModuleName, version: &Version) -> String {
        if self.legacy_asset_urls {
            let path = form_urlencoded::Serializer::new(String::new())
                .append_key_only(&format!("{}/{}/{}", name.username, name.unqual, version))
                .finish();
            format!("{}/user/{path}.zip", self.download)
        } else {
            format!(
                "{}/user/{}/{}/{}.zip",
                self.download,
                encode_path_segment(&name.username),
                encode_path_segment(&name.unqual),
                encode_path_segment(&version.to_string())
            )
        }
    }

    fn wasm_asset(&self, name: &ModuleName, version: &Version, package_path: &str) -> String {
        let artifact_name = wasm_artifact_name(name, package_path);
        if self.legacy_asset_urls {
            if package_path.is_empty() {
                format!("{}/assets/{}@{version}/{artifact_name}", self.api, name)
            } else {
                format!(
                    "{}/assets/{}@{version}/{package_path}/{artifact_name}",
                    self.api, name
                )
            }
        } else if package_path.is_empty() {
            format!(
                "{}/prebuild/{}@{version}/{artifact_name}",
                self.download, name
            )
        } else {
            format!(
                "{}/prebuild/{}@{version}/{package_path}/{artifact_name}",
                self.download, name
            )
        }
    }

    fn wasm_checksum(&self, name: &ModuleName, version: &Version, package_path: &str) -> String {
        format!("{}.sha256", self.wasm_asset(name, version, package_path))
    }
}

/// One module returned by a Mooncakes registry search.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct RegistrySearchResult {
    pub name: String,
    pub version: Version,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloads: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_package_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matched_packages: Vec<RegistryPackageMatch>,
}

/// A matching package summary, which may come from an older module version.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct RegistryPackageMatch {
    pub package: String,
    pub name: String,
    pub summary: String,
    pub summary_version: String,
    pub is_summary_current: bool,
    #[serde(default)]
    pub summary_fragments: Vec<RegistrySummaryFragment>,
}

/// Plain text from the registry's search excerpt, never terminal or HTML markup.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct RegistrySummaryFragment {
    pub text: String,
    pub matched: bool,
}

/// A published release and its current registry deprecation state.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RegistryRelease {
    pub version: Version,
    #[serde(default)]
    pub yanked: bool,
    #[serde(default)]
    pub yanked_reason: Option<String>,
}

/// Live metadata for a selected module release, with its complete version list.
#[derive(Debug, Deserialize, Serialize)]
pub struct RegistryModuleManifest {
    pub module: String,
    #[serde(flatten)]
    pub release: RegistryRelease,
    pub latest_version: Version,
    // Uploaded metadata is extensible. Preserve it for machine consumers, but
    // use the outer registry fields for version and deprecation state.
    pub metadata: serde_json::Map<String, serde_json::Value>,
    pub versions: Vec<RegistryRelease>,
    pub downloads: Option<u64>,
}

/// A module listed on a registry user's public profile.
#[derive(Debug, Deserialize, Serialize)]
pub struct RegistryPublishedModule {
    pub name: String,
    #[serde(flatten)]
    pub release: RegistryRelease,
}

/// All published modules returned by a registry user's public profile.
#[derive(Debug, Deserialize, Serialize)]
pub struct RegistryUserModules {
    pub username: String,
    pub modules: Vec<RegistryPublishedModule>,
}

/// Access to a configured Mooncakes registry and its local state.
///
/// Metadata queries are delegated to either the Git index or the HTTP backend,
/// each of which owns its cache and latest-version policy. This client also
/// provides authenticated API commands and verified package/wasm downloads.
/// Resolution code depends on the narrower [`super::Registry`] interface.
pub struct RegistryClient {
    config: RegistryConfig,
    home: MoonHomeLayout,
    endpoints: RegistryEndpoints,
    metadata: MetadataBackend,
    /// Loaded at construction and shared unchanged with the HTTP backend.
    credentials: Option<Arc<RegistryCredentials>>,
    /// Restrict dependency metadata and source acquisition to existing caches.
    /// This is not a global network policy for search or other API commands.
    frozen_dependencies: bool,
}

impl RegistryClient {
    fn api_http_client(&self) -> anyhow::Result<reqwest::Client> {
        authentication::client(&self.endpoints.api, self.credentials.as_deref())
    }

    /// Load registry configuration and credentials, using the standard local
    /// index and cache. Missing credentials mean anonymous access; unreadable or
    /// malformed credentials produce a warning and also leave the client anonymous.
    pub fn configured(user_log: &UserLog) -> Self {
        Self::with_home(RegistryConfig::load(), MOON_HOME.clone(), user_log)
    }

    fn with_home(config: RegistryConfig, home: MoonHomeLayout, user_log: &UserLog) -> Self {
        let credentials = match RegistryCredentials::load(&home.credentials_path()) {
            Ok(credentials) => credentials.map(Arc::new),
            Err(error) => {
                user_log.warn(format!(
                    "failed to load registry credentials; continuing without login: {error:#}"
                ));
                None
            }
        };
        let endpoints = RegistryEndpoints::from_config(&config);
        let metadata = if std::env::var("MOON_REGISTRY_API").is_ok_and(|value| value == "1") {
            MetadataBackend::Http(Arc::new(HttpMetadata::new(
                endpoints.api.clone(),
                home.clone(),
                credentials.clone(),
            )))
        } else {
            MetadataBackend::Git(Arc::new(GitIndex::new(home.clone())))
        };
        Self {
            config,
            home,
            endpoints,
            metadata,
            credentials,
            frozen_dependencies: false,
        }
    }

    /// Whether metadata is acquired per release instead of synchronizing an index.
    pub fn uses_http_metadata(&self) -> bool {
        matches!(self.metadata, MetadataBackend::Http(_))
    }

    /// Use only cached metadata and sources for frozen dependency resolution.
    /// Other API operations, such as search, are unaffected.
    pub fn for_frozen_dependencies(mut self) -> Self {
        self.frozen_dependencies = true;
        self
    }

    /// Synchronize the complete Git index.
    /// HTTP metadata is refreshed per module through the query APIs instead.
    pub fn sync_index(&self, user_log: &UserLog) -> anyhow::Result<()> {
        if self.frozen_dependencies {
            bail!("frozen mode cannot synchronize registry metadata");
        }
        match &self.metadata {
            MetadataBackend::Git(index) => index.sync(&self.config, user_log),
            MetadataBackend::Http(_) => {
                bail!("HTTP registry metadata must be refreshed per module")
            }
        }
    }

    /// Synchronize the symbols archive independently of registry metadata.
    pub async fn sync_symbols(&self, user_log: &UserLog) -> anyhow::Result<()> {
        if self.frozen_dependencies {
            bail!("frozen mode cannot synchronize registry symbols");
        }
        super::symbols::sync(&self.home, &self.config, user_log).await
    }

    /// Read an exact release without network access. `None` means no local record.
    pub fn cached_version_info(
        &self,
        name: &ModuleName,
        version: &Version,
    ) -> anyhow::Result<Option<RegistryVersionInfo>> {
        match &self.metadata {
            MetadataBackend::Git(index) => match index.version_info(name, version) {
                Err(error) if error.is::<super::RegistryModuleNotFound>() => Ok(None),
                result => result,
            },
            MetadataBackend::Http(http) => http.cached_version_info(name, version),
        }
    }

    /// Refresh an exact release, including advisory status, without changing its
    /// version. Always contacts the registry; callers choose any cached fallback.
    /// Git refreshes its index; HTTP preserves cached dependencies and checksum.
    pub async fn refresh_version_info(
        &self,
        name: &ModuleName,
        version: &Version,
        user_log: &UserLog,
    ) -> anyhow::Result<Option<RegistryVersionInfo>> {
        if self.frozen_dependencies {
            bail!("frozen mode cannot refresh registry metadata for {name}@{version}");
        }
        match &self.metadata {
            MetadataBackend::Git(index) => {
                let index = Arc::clone(index);
                let config = self.config.clone();
                let user_log = user_log.clone();
                let (name, version) = (name.clone(), version.clone());
                tokio::task::spawn_blocking(move || {
                    index
                        .sync(&config, &user_log)
                        .map_err(super::RegistryUnavailable)?;
                    index.version_info(&name, &version)
                })
                .await?
            }
            MetadataBackend::Http(http) => http
                .version_reader(self.frozen_dependencies)
                .refresh_version_info(name, version)
                .await
                .map(Some),
        }
    }

    /// Start an HTTP metadata session, or return `None` for a Git registry.
    /// Callers can select per-module refresh or whole-index synchronization here.
    pub fn http_version_reader(&self) -> Option<super::http::HttpVersionReader> {
        match &self.metadata {
            MetadataBackend::Http(http) => Some(http.version_reader(self.frozen_dependencies)),
            MetadataBackend::Git(_) => None,
        }
    }

    /// Search the configured registry for published modules.
    #[tracing::instrument(skip(self), fields(api = %self.config.api))]
    pub async fn search(
        &self,
        keyword: &str,
        limit: u32,
    ) -> anyhow::Result<Vec<RegistrySearchResult>> {
        let url = self.endpoints.search(keyword, limit);
        let response = self
            .api_http_client()?
            .get(&url)
            .send()
            .await
            .with_context(|| format!("failed to search registry at {url}"))?
            .error_for_status()
            .with_context(|| format!("registry search request failed at {url}"))?;

        response
            .json()
            .await
            .with_context(|| format!("failed to parse registry search response from {url}"))
    }

    /// Inspect a module release using live registry metadata.
    #[tracing::instrument(skip(self), fields(api = %self.config.api))]
    pub async fn module_manifest(
        &self,
        name: &ModuleName,
        version: Option<&Version>,
    ) -> anyhow::Result<RegistryModuleManifest> {
        if name
            .segments()
            .any(|part| part.is_empty() || part == "." || part == "..")
        {
            bail!("module name must be in the form `username/module`");
        }
        let path = name
            .segments()
            .map(encode_path_segment)
            .collect::<Vec<_>>()
            .join("/");
        let suffix = version
            .map(|version| format!("@{version}"))
            .unwrap_or_default();
        let url = format!("{}/api/v0/manifest/{path}{suffix}", self.endpoints.api);
        let mut manifest: RegistryModuleManifest = self
            .api_http_client()?
            .get(&url)
            .send()
            .await
            .with_context(|| format!("failed to fetch module metadata from {url}"))?
            .error_for_status()
            .with_context(|| format!("registry module request failed at {url}"))?
            .json()
            .await
            .with_context(|| format!("failed to parse registry module response from {url}"))?;
        if manifest.module != name.to_string()
            || version.is_some_and(|version| manifest.release.version != *version)
        {
            bail!("registry returned metadata for a different module or version");
        }
        manifest.versions.sort_by(|a, b| b.version.cmp(&a.version));
        Ok(manifest)
    }

    /// List a user's published modules, including deprecated modules.
    #[tracing::instrument(skip(self), fields(api = %self.config.api))]
    pub async fn user_modules(&self, username: &str) -> anyhow::Result<RegistryUserModules> {
        super::validate_username(username).map_err(anyhow::Error::msg)?;
        let url = format!(
            "{}/api/v0/user/{}",
            self.endpoints.api,
            encode_path_segment(username)
        );
        // The public profile endpoint returns the complete collection without
        // search limits or pagination. Credentials do not change its visibility.
        let mut profile: RegistryUserModules = self
            .api_http_client()?
            .get(&url)
            .send()
            .await
            .with_context(|| format!("failed to fetch published modules from {url}"))?
            .error_for_status()
            .with_context(|| format!("registry user request failed at {url}"))?
            .json()
            .await
            .with_context(|| format!("failed to parse registry user response from {url}"))?;
        if profile.username != username
            || profile.modules.iter().any(|module| {
                module
                    .name
                    .split_once('/')
                    .is_none_or(|(owner, _)| owner != username)
            })
        {
            bail!("registry returned published modules for a different user");
        }
        profile.modules.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(profile)
    }

    /// Return a verified, locally cached prebuilt wasm asset.
    pub async fn acquire_wasm_asset(
        &self,
        module: &ModuleSource,
        package_path: &str,
        user_log: &UserLog,
    ) -> anyhow::Result<std::path::PathBuf> {
        let mut http = None;
        self.acquire_wasm_asset_with(module, package_path, user_log, async |url| {
            // Already materialized artifacts remain usable offline. Only a
            // cache miss needs to construct the download client.
            if http.is_none() {
                http = Some(download::client_with_retry()?);
            }
            download_registry_asset(
                http.as_ref().expect("download client initialized"),
                url,
                user_log,
            )
            .await
        })
        .await
    }

    async fn acquire_wasm_asset_with(
        &self,
        module: &ModuleSource,
        package_path: &str,
        user_log: &UserLog,
        mut download: impl AsyncFnMut(&str) -> anyhow::Result<Vec<u8>>,
    ) -> anyhow::Result<std::path::PathBuf> {
        let name = module.name();
        let version = module.version();
        validate_registry_module_name(name)?;
        validate_asset_package_path(name, package_path)?;
        let url = self.endpoints.wasm_asset(name, version, package_path);
        let checksum_url = self.endpoints.wasm_checksum(name, version, package_path);
        let artifact_name = wasm_artifact_name(name, package_path);
        let cache_path = self.home.registry_executable_artifact_path(
            name,
            version,
            package_path,
            &artifact_name,
        );

        ensure_cached_wasm(&cache_path, user_log, async |staged| {
            // Private prebuilt downloads are not implemented yet, so existing
            // artifacts came from public downloads. Check visibility on misses;
            // cache hits must survive disabled or cleared metadata persistence.
            if let MetadataBackend::Http(metadata) = &self.metadata
                && metadata
                    .version_reader(self.frozen_dependencies)
                    .is_restricted(name, version)
                    .await?
            {
                bail!("Prebuilt artifacts are not available for restricted modules");
            }
            let checksum_bytes = download(&checksum_url).await.with_context(|| {
                format!("failed to download `{artifact_name}.sha256` for `{module}`")
            })?;
            let expected_checksum = parse_sha256_checksum(&checksum_bytes)
                .with_context(|| format!("invalid SHA-256 checksum from {checksum_url}"))?;
            let bytes = download(&url)
                .await
                .with_context(|| format!("failed to download `{artifact_name}` for `{module}`"))?;
            let actual_checksum = sha256_hex(&bytes);
            if actual_checksum != expected_checksum {
                bail!(
                    "prebuilt wasm checksum mismatch for {url}: expected {expected_checksum}, got {actual_checksum}"
                );
            }
            std::fs::write(staged, bytes)
                .with_context(|| format!("failed to write cache file {}", staged.display()))?;
            Ok(())
        })
        .await
    }
}

fn wasm_artifact_name(name: &ModuleName, package_path: &str) -> String {
    let stem = if package_path.is_empty() {
        name.last_segment()
    } else {
        package_path
            .rsplit('/')
            .next()
            .expect("non-empty package path has a last segment")
    };
    format!("{stem}.wasm")
}

fn validate_asset_package_path(name: &ModuleName, package_path: &str) -> anyhow::Result<()> {
    // These boundaries are already known: a package named v2 may belong to
    // an unsuffixed module when the coordinate supplies an explicit version.
    let parsed = super::path::parse_install_style_path(&name.to_string())
        .context("invalid registry asset package path")?;
    if parsed.module != *name || !parsed.package.is_empty() {
        bail!("invalid registry asset package path");
    }
    if !package_path.is_empty() {
        super::path::parse_path_components(package_path)
            .context("invalid registry asset package path")?;
    }
    Ok(())
}

fn validate_registry_module_name(name: &ModuleName) -> anyhow::Result<()> {
    if name
        .segments()
        .any(|component| component.contains(['#', '?', '%']))
    {
        bail!("registry module name cannot contain `#`, `?`, or `%`");
    }
    Ok(())
}

async fn download_registry_asset(
    http: &reqwest::Client,
    url: &str,
    user_log: &UserLog,
) -> anyhow::Result<Vec<u8>> {
    use std::time::Duration;
    use tokio::time::timeout;

    user_log.info(format!("Downloading {url}"));
    // Preserve the blocking client's separate 30-second waits for response
    // headers and body, rather than imposing one deadline on the whole download.
    let response = timeout(Duration::from_secs(30), http.get(url).send())
        .await
        .with_context(|| format!("timed out downloading registry asset from {url}"))?
        .with_context(|| format!("failed to download registry asset from {url}"))?;
    if response.status() == StatusCode::NOT_FOUND {
        bail!("registry returned HTTP 404 (Not Found)");
    }
    let response = response
        .error_for_status()
        .with_context(|| format!("registry asset download returned error status for {url}"))?;
    let data = timeout(Duration::from_secs(30), response.bytes())
        .await
        .with_context(|| format!("timed out reading registry asset response from {url}"))?
        .with_context(|| format!("failed to read registry asset response from {url}"))?;
    Ok(data.to_vec())
}

async fn ensure_cached_wasm(
    cache_path: &Path,
    user_log: &UserLog,
    produce: impl AsyncFnOnce(&Path) -> anyhow::Result<()>,
) -> anyhow::Result<std::path::PathBuf> {
    if cache_path.exists() {
        user_log.info(format!("Using cached {}", cache_path.to_string_lossy()));
        return Ok(cache_path.to_path_buf());
    }

    let parent = cache_path
        .parent()
        .context("registry cache path has no parent")?;
    std::fs::create_dir_all(parent).with_context(|| {
        format!(
            "failed to create registry cache directory {}",
            parent.display()
        )
    })?;
    // FIXME: Make lock acquisition yield before allowing concurrent acquisitions
    // on one runtime. A blocking waiter can prevent the async holder from finishing.
    let _lock = lock_directory(parent, user_log)
        .with_context(|| format!("failed to lock cache directory {}", parent.display()))?;

    if cache_path.exists() {
        user_log.info(format!("Using cached {}", cache_path.to_string_lossy()));
        return Ok(cache_path.to_path_buf());
    }

    let staged = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("failed to create cache file in {}", parent.display()))?;
    produce(staged.path()).await?;
    staged
        .as_file()
        .sync_all()
        .with_context(|| format!("failed to sync cache file {}", staged.path().display()))?;
    staged
        .persist(cache_path)
        .with_context(|| format!("failed to publish cached file to {}", cache_path.display()))?;
    if let Ok(dir) = File::open(parent) {
        let _ = dir.sync_all();
    }
    Ok(cache_path.to_path_buf())
}

fn parse_sha256_checksum(bytes: &[u8]) -> anyhow::Result<String> {
    let text = std::str::from_utf8(bytes).context("SHA-256 checksum is not valid UTF-8")?;
    let checksum = text
        .split_whitespace()
        .next()
        .context("SHA-256 checksum is empty")?;
    if checksum.len() != 64 || !checksum.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("SHA-256 checksum must be a 64-character hex digest");
    }
    Ok(checksum.to_ascii_lowercase())
}

enum RegistryVersionReader {
    Git(Arc<GitIndex>),
    Http(super::http::HttpVersionReader),
}

impl super::VersionReader for RegistryVersionReader {
    async fn read_version(
        &self,
        name: &ModuleName,
        version: &Version,
    ) -> anyhow::Result<RegistryVersionInfo> {
        match self {
            Self::Git(index) => index.version_info_async(name, version).await,
            Self::Http(reader) => reader.read_version(name, version).await,
        }
    }
}

impl super::Registry for RegistryClient {
    fn version_reader(&self) -> impl super::VersionReader + 'static {
        match &self.metadata {
            MetadataBackend::Git(index) => RegistryVersionReader::Git(Arc::clone(index)),
            MetadataBackend::Http(http) => {
                RegistryVersionReader::Http(http.version_reader(self.frozen_dependencies))
            }
        }
    }

    fn cached_latest_version(&self, name: &ModuleName) -> anyhow::Result<Option<Version>> {
        match &self.metadata {
            MetadataBackend::Git(index) => index.cached_latest_version(name),
            MetadataBackend::Http(http) => http.cached_latest_version(name),
        }
    }

    async fn query_latest_version(
        &self,
        name: &ModuleName,
        user_log: &UserLog,
    ) -> anyhow::Result<Version> {
        if self.frozen_dependencies {
            bail!("frozen mode cannot query the latest registry version for {name}");
        }
        match &self.metadata {
            MetadataBackend::Git(index) => {
                let index = Arc::clone(index);
                let config = self.config.clone();
                let user_log = user_log.clone();
                let name = name.clone();
                tokio::task::spawn_blocking(move || {
                    index.query_latest_version(&config, &name, &user_log)
                })
                .await?
            }
            MetadataBackend::Http(http) => {
                http.version_reader(self.frozen_dependencies)
                    .query_latest_version(name)
                    .await
            }
        }
    }
}

impl super::RegistrySource for RegistryClient {
    async fn download_archives(
        &self,
        sources: &[SourceRequest],
        user_log: &UserLog,
    ) -> anyhow::Result<Vec<File>> {
        RegistryClient::download_archives(self, sources, user_log).await
    }

    async fn source_archive_checksum(&self, module: &ModuleSource) -> anyhow::Result<String> {
        RegistryClient::source_archive_checksum(self, module).await
    }
}

fn calc_sha2(reader: &mut impl Read) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    let mut buffer = [0; 1024];
    loop {
        let bytes_read = reader.read(&mut buffer)?;
        if bytes_read == 0 {
            break;
        }
        hasher.update(&buffer[..bytes_read]);
    }

    // read hash digest and consume hasher
    let result = hasher.finalize();
    Ok(format!("{result:x}"))
}

/// Keep the file that was hashed open so a concurrent cache-path replacement
/// cannot change the bytes later consumed by extraction.
fn open_verified_archive(path: &Path, expected_checksum: &str) -> std::io::Result<Option<File>> {
    let mut archive = File::open(path)?;
    if calc_sha2(&mut archive)? != expected_checksum {
        return Ok(None);
    }
    archive.rewind()?;
    Ok(Some(archive))
}

fn open_cached_archive(path: &Path, expected_checksum: &str) -> anyhow::Result<Option<File>> {
    match open_verified_archive(path, expected_checksum) {
        Ok(archive) => Ok(archive),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| {
            format!(
                "Unable to read cached registry archive `{}`",
                path.display()
            )
        }),
    }
}

async fn persist_verified_archive(
    mut response: reqwest::Response,
    cache_file: &Path,
    name: &ModuleName,
    version: &Version,
    expected_checksum: &str,
) -> anyhow::Result<File> {
    use sha2::Digest;

    let (mut archive, cache_file) = stage_registry_cache_file(cache_file)?;
    let mut hasher = sha2::Sha256::new();
    while let Some(chunk) = response.chunk().await? {
        hasher.update(&chunk);
        archive.write_all(&chunk)?;
    }
    let actual_checksum = format!("{:x}", hasher.finalize());
    if actual_checksum != expected_checksum {
        bail!(
            "Checksum mismatch for {name}@{version}: expected {expected_checksum}, got {actual_checksum}"
        );
    }
    archive.flush()?;
    archive.as_file_mut().sync_all()?;
    let mut archive = archive.persist(cache_file).map_err(|error| error.error)?;
    archive.rewind()?;
    Ok(archive)
}

impl RegistryClient {
    #[tracing::instrument(skip_all, fields(count = sources.len()))]
    async fn download_archives(
        &self,
        sources: &[SourceRequest],
        user_log: &UserLog,
    ) -> anyhow::Result<Vec<File>> {
        let reader = self.http_version_reader();
        let mut archives = Vec::with_capacity(sources.len());
        let mut pending = Vec::new();
        for (index, source) in sources.iter().enumerate() {
            let name = source.module.name();
            let version = source.module.version();
            validate_registry_module_name(name)?;
            // Check access even on cache hits, before opening the archive.
            let restricted = if let Some(reader) = &reader {
                reader.is_restricted(name, version).await?
            } else {
                if !self.home.registry_index_file(name).exists() {
                    bail!("Module {name}@{version} not found");
                }
                false
            };
            let cache_file = self.home.registry_source_archive_path(name, version);
            let archive = open_cached_archive(&cache_file, &source.checksum)?;
            if archive.is_some() {
                user_log.status(format!("Using cached {name}@{version}"));
            } else {
                if self.frozen_dependencies {
                    bail!("Source for {name}@{version} is not cached in frozen mode");
                }
                pending.push((index, cache_file, restricted));
            }
            archives.push(archive);
        }
        if !pending.is_empty() {
            let client = download::client_with_retry()?;
            let mut downloads = tokio::task::JoinSet::new();
            for (index, cache_file, restricted) in pending {
                let source = &sources[index];
                let module = source.module.clone();
                let checksum = source.checksum.clone();
                let url = self
                    .endpoints
                    .package_archive(module.name(), module.version());
                let api = self.endpoints.api.clone();
                let credentials = self.credentials.clone();
                let client = client.clone();
                let user_log = user_log.clone();
                downloads.spawn(async move {
                    let name = module.name();
                    let version = module.version();
                    std::fs::create_dir_all(cache_file.parent().expect("archive has a parent"))?;
                    let _lock = download::lock_archive(&cache_file, &user_log)
                        .await
                        .with_context(|| {
                            format!(
                                "Unable to lock registry archive cache file `{}`",
                                cache_file.display()
                            )
                        })?;
                    // Another process may have published it while we waited.
                    if let Some(archive) = open_cached_archive(&cache_file, &checksum)? {
                        user_log.status(format!("Using cached {name}@{version}"));
                        return Ok::<_, anyhow::Error>((index, archive));
                    }
                    user_log.status(format!("Downloading {name}@{version}"));
                    let archive = if restricted {
                        let (staged, cache_file) = stage_registry_cache_file(&cache_file)?;
                        let credentials = credentials
                            .as_deref()
                            .context("Registry login is required")?
                            .clone();
                        super::external::download_archive(&RegistryDownloadRequest {
                            api,
                            module: name.to_string(),
                            version: version.clone(),
                            checksum: checksum.clone(),
                            destination: staged.path().into(),
                            credentials,
                        })
                        .await?;
                        // Recheck bytes at the process boundary before publication.
                        let archive = open_verified_archive(staged.path(), &checksum)?.context(
                            "mooncake returned a source archive with an invalid checksum",
                        )?;
                        drop(archive);
                        staged.as_file().sync_all()?;
                        let mut archive =
                            staged.persist(cache_file).map_err(|error| error.error)?;
                        archive.rewind()?;
                        archive
                    } else {
                        let response = client.get(url).send().await?.error_for_status()?;
                        persist_verified_archive(response, &cache_file, name, version, &checksum)
                            .await?
                    };
                    Ok((index, archive))
                });
            }
            while let Some(completed) = downloads.join_next().await {
                let (index, archive) = completed??;
                archives[index] = Some(archive);
            }
        }
        Ok(archives
            .into_iter()
            .map(|archive| archive.expect("all downloads completed"))
            .collect())
    }

    #[cfg(test)]
    async fn download_or_use_cache(
        &self,
        name: &ModuleName,
        version: &Version,
        expected_checksum: &str,
        user_log: &UserLog,
    ) -> anyhow::Result<File> {
        Ok(self
            .download_archives(
                &[SourceRequest {
                    module: ModuleSource::from_version(name.clone(), version.clone())?,
                    checksum: expected_checksum.to_owned(),
                }],
                user_log,
            )
            .await?
            .pop()
            .expect("one requested archive"))
    }

    /// Return the registry's SHA-256 checksum for a published source archive.
    pub async fn source_archive_checksum(&self, module: &ModuleSource) -> anyhow::Result<String> {
        match &self.metadata {
            MetadataBackend::Git(index) => {
                index.source_archive_checksum(module.name(), module.version())
            }
            MetadataBackend::Http(http) => {
                http.version_reader(self.frozen_dependencies)
                    .source_archive_checksum(module.name(), module.version())
                    .await
            }
        }
    }

    /// Materialize verified published source without executing package hooks.
    pub async fn materialize_source_to(
        &self,
        module: &ModuleSource,
        to: &Path,
        user_log: &UserLog,
    ) -> anyhow::Result<()> {
        let checksum = self.source_archive_checksum(module).await?;
        self.acquire_source_to(module, &checksum, to, user_log)
            .await
    }

    /// Reuse or download, verify, and extract a registry package without
    /// running `scripts.postadd`.
    pub async fn acquire_source_to(
        &self,
        module: &ModuleSource,
        expected_checksum: &str,
        pkg_install_dir: &Path,
        user_log: &UserLog,
    ) -> anyhow::Result<()> {
        let archive = self
            .download_archives(
                &[SourceRequest {
                    module: module.clone(),
                    checksum: expected_checksum.to_owned(),
                }],
                user_log,
            )
            .await?
            .pop()
            .expect("one requested archive");
        if pkg_install_dir.exists() {
            std::fs::remove_dir_all(pkg_install_dir)?;
        }
        std::fs::create_dir_all(pkg_install_dir)?;
        extract_zip_to_dir(pkg_install_dir, archive)
    }
}

#[test]
fn test_urlencode() {
    let s = form_urlencoded::Serializer::new(String::new())
        .append_key_only("0.1.2+3")
        .finish();
    assert_eq!(s, "0.1.2%2B3");
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        io::{Cursor, Read, Write},
        net::TcpListener,
        sync::{
            Arc, Barrier,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        },
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use moonutil::{constants::MOON_LOCK, locks::lock_file};

    use super::*;
    use crate::registry::{
        Registry, VersionReader, authentication::registry_authorization,
        credentials::registry_api_url,
    };

    fn quiet_user_log() -> UserLog {
        UserLog::new(log::LevelFilter::Error)
    }

    fn api_test_registry(home: &Path, api: &str) -> RegistryClient {
        let mut registry = RegistryClient::with_home(
            RegistryConfig {
                api: api.to_owned(),
                index: String::new(),
                download: api.to_owned(),
                symbols: None,
                legacy_asset_urls: false,
            },
            MoonHomeLayout::new(home.to_owned()),
            &quiet_user_log(),
        );
        registry.metadata = MetadataBackend::Git(Arc::new(GitIndex::new(registry.home.clone())));
        registry
    }

    fn http_test_registry(home: &Path, api: &str) -> RegistryClient {
        let mut registry = api_test_registry(home, api);
        registry.metadata = MetadataBackend::Http(Arc::new(HttpMetadata::new(
            registry.endpoints.api.clone(),
            registry.home.clone(),
            registry.credentials.clone(),
        )));
        registry
    }

    fn api_test_server<T: AsRef<[u8]> + Send + 'static>(
        listener: TcpListener,
        responses: Vec<(u16, String, T)>,
    ) -> std::thread::JoinHandle<Vec<String>> {
        listener.set_nonblocking(true).unwrap();
        std::thread::spawn(move || {
            use std::io::BufRead;
            let mut requests = Vec::new();
            for (status, headers, body) in responses {
                let deadline = std::time::Instant::now() + Duration::from_secs(10);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(std::time::Instant::now() < deadline, "missing API request");
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(error) => panic!("API test server failed: {error}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = String::new();
                let mut reader = std::io::BufReader::new(&stream);
                loop {
                    let mut line = String::new();
                    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    request.push_str(&line);
                }
                requests.push(request);
                let body = body.as_ref();
                write!(stream, "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n", body.len()).unwrap();
                stream.write_all(body).unwrap();
            }
            requests
        })
    }

    fn resolver_response(name: &str, visibility: &str, version: &str) -> String {
        serde_json::json!({
            "module": name, "visibility": visibility,
            "version": version, "deps": {"alice/public": "0.1.0"},
            "checksum": "b".repeat(64), "yanked": false, "yanked_reason": null
        })
        .to_string()
    }

    fn save_test_login(home: &Path, api: &str, username: &str, token: &str) {
        RegistryCredentials::save(
            &home.join("credentials.json"),
            crate::registry::Credentials {
                username: Some(username.to_owned()),
                token: token.to_owned(),
            },
            api,
        )
        .unwrap();
    }

    #[tokio::test]
    async fn registry_archive_cache_supports_long_paths() {
        let sandbox = tempfile::tempdir().unwrap();
        let home = sandbox.path().join("archive-cache-home/".repeat(18));
        assert!(home.to_string_lossy().len() > 260);
        std::fs::create_dir_all(&home).unwrap();
        let name: ModuleName = "alice/secret".into();
        let version = Version::new(0, 1, 0);
        let archive_path = home.join("archives/0.1.0.zip");
        let bytes = test_archive();
        let checksum = sha256_hex(&bytes);
        std::fs::create_dir_all(archive_path.parent().unwrap()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = api_test_server(listener, vec![(200, String::new(), bytes.clone()); 2]);
        let client = download::client_with_retry().unwrap();
        for _ in 0..2 {
            let response = client.get(&url).send().await.unwrap();
            let mut archive =
                persist_verified_archive(response, &archive_path, &name, &version, &checksum)
                    .await
                    .unwrap();
            let mut contents = Vec::new();
            archive.read_to_end(&mut contents).unwrap();
            assert_eq!(contents, bytes);
            assert!(
                open_cached_archive(&archive_path, &checksum)
                    .unwrap()
                    .is_some()
            );
        }
        server.join().unwrap();
    }

    #[test]
    fn exact_metadata_is_shared_by_resolution_and_checksum_without_latest_queries() {
        let home = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        save_test_login(home.path(), &api, "alice", "secret-token");
        let server = api_test_server(
            listener,
            vec![
                (
                    200,
                    String::new(),
                    resolver_response("alice/secret", "PRIVATE", "0.1.0"),
                ),
                (
                    200,
                    String::new(),
                    serde_json::json!({
                        "module": "alice/public", "visibility": "PUBLIC", "version": "0.1.0",
                        "deps": {}, "checksum": "a".repeat(64), "yanked": false
                    })
                    .to_string(),
                ),
            ],
        );

        let registry = http_test_registry(home.path(), &api);
        let name: ModuleName = "alice/secret".into();
        let version = Version::new(0, 1, 0);
        // Each resolution owns a new runtime and reader. Later operations
        // on a different runtime share only the cached release records.
        for _ in 0..2 {
            let root = crate::registry::mock::create_mock_module(
                "test/root",
                "1.0.0",
                [("alice/secret", "0.1.0")],
            );
            let source = ModuleSource::local_path(
                "test/root".into(),
                dunce::canonicalize(home.path()).unwrap(),
                Version::new(1, 0, 0),
            )
            .unwrap();
            let roots =
                moonutil::resolution::ResolvedModule::only_one_module(source, Arc::new(root)).0;
            let graph = crate::resolver::resolve_modules(
                &crate::resolver::ModuleResolutionConfig {
                    registry: &registry,
                    warn_deprecated: false,
                },
                crate::resolver::prepare_roots(roots).unwrap(),
                &quiet_user_log(),
            )
            .unwrap();
            assert_eq!(graph.all_modules().count(), 3);
        }
        let source = ModuleSource::from_version(name.clone(), version.clone()).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        assert_eq!(
            runtime
                .block_on(registry.source_archive_checksum(&source))
                .unwrap(),
            "b".repeat(64)
        );
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|request| {
            request
                .to_ascii_lowercase()
                .contains("authorization: bearer secret-token")
        }));
        assert!(
            requests[0].starts_with("GET /api/v0/registry/modules/alice/secret?version=0.1.0 ")
        );
        let cached = http_test_registry(home.path(), &api).for_frozen_dependencies();
        let reader = cached.version_reader();
        assert!(
            runtime
                .block_on(reader.read_version(&name, &version))
                .is_ok()
        );
        assert!(
            runtime
                .block_on(reader.read_version(&name, &Version::new(0, 1, 1)))
                .is_err()
        );
        assert!(cached.cached_latest_version(&name).unwrap().is_none());
    }

    #[tokio::test]
    async fn resolver_exact_requests_encode_build_metadata_and_validate_the_version() {
        let home = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let server = api_test_server(
            listener,
            vec![
                (
                    200,
                    String::new(),
                    resolver_response("alice/secret", "PUBLIC", "0.1.0+01"),
                ),
                (
                    200,
                    String::new(),
                    resolver_response("alice/secret", "PUBLIC", "0.2.0"),
                ),
                (
                    200,
                    String::new(),
                    resolver_response("alice/secret", "PUBLIC", "1.0.0-alpha"),
                ),
            ],
        );
        let name: ModuleName = "alice/secret".into();
        let registry = http_test_registry(home.path(), &api);
        assert!(
            registry
                .version_reader()
                .read_version(&name, &"0.1.0+01".parse().unwrap())
                .await
                .is_ok()
        );
        assert!(
            registry
                .version_reader()
                .read_version(&name, &Version::new(0, 1, 0))
                .await
                .unwrap_err()
                .to_string()
                .contains("different version than requested")
        );
        assert!(
            registry
                .version_reader()
                .read_version(&name, &Version::new(0, 1, 0))
                .await
                .unwrap_err()
                .to_string()
                .contains("different version than requested")
        );
        let requests = server.join().unwrap();
        assert!(
            requests[0]
                .starts_with("GET /api/v0/registry/modules/alice/secret?version=0.1.0%2B01 ")
        );
        assert!(
            registry
                .for_frozen_dependencies()
                .version_reader()
                .read_version(&name, &Version::new(0, 1, 0))
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn git_index_queries_do_not_use_http_metadata() {
        let home = tempfile::tempdir().unwrap();
        let registry = api_test_registry(home.path(), "http://127.0.0.1:1");
        let name: ModuleName = "alice/public".into();
        let path = registry.home.registry_index_file(&name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "{\"version\":\"0.1.0\",\"checksum\":\"".to_owned() + &"a".repeat(64) + "\"}\n",
        )
        .unwrap();
        assert_eq!(
            registry.cached_latest_version(&name).unwrap(),
            Some(Version::new(0, 1, 0))
        );
        assert!(
            registry
                .version_reader()
                .read_version(&name, &Version::new(0, 1, 0))
                .await
                .is_ok()
        );
        assert!(
            registry
                .version_reader()
                .read_version(&name, &Version::new(0, 2, 0))
                .await
                .unwrap_err()
                .is::<crate::registry::RegistryVersionNotFound>()
        );
        assert_eq!(
            registry
                .source_archive_checksum(
                    &ModuleSource::from_version(name, Version::new(0, 1, 0)).unwrap()
                )
                .await
                .unwrap(),
            "a".repeat(64)
        );
    }

    #[tokio::test]
    async fn api_mode_authenticates_metadata_but_keeps_public_downloads_anonymous() {
        let home = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        save_test_login(home.path(), &api, "alice", "metadata-only-token");
        let registry = http_test_registry(home.path(), &api);
        let name: ModuleName = "alice/public".into();
        let version = Version::new(0, 1, 0);
        let index = registry.home.registry_index_file(&name);
        std::fs::create_dir_all(index.parent().unwrap()).unwrap();
        std::fs::write(&index, "not valid registry metadata").unwrap();
        let archive = test_archive();
        let checksum = sha256_hex(&archive);
        let metadata = serde_json::json!({
            "module": "alice/public", "visibility": "PUBLIC", "version": "0.1.0",
            "deps": {}, "checksum": checksum,
        });
        let server = api_test_server(
            listener,
            vec![
                (200, String::new(), metadata.to_string().into_bytes()),
                (200, String::new(), archive),
            ],
        );
        assert!(
            registry
                .version_reader()
                .read_version(&name, &version)
                .await
                .is_ok()
        );
        let module = ModuleSource::from_version(name.clone(), version.clone()).unwrap();
        assert_eq!(
            registry.source_archive_checksum(&module).await.unwrap(),
            checksum
        );
        registry
            .materialize_source_to(&module, &home.path().join("source"), &quiet_user_log())
            .await
            .unwrap();
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(
            requests[0].starts_with("GET /api/v0/registry/modules/alice/public?version=0.1.0 ")
        );
        assert!(requests[1].starts_with("GET /user/alice/public/0.1.0.zip "));
        assert!(
            requests[0]
                .to_ascii_lowercase()
                .contains("authorization: bearer metadata-only-token")
        );
        assert!(!requests[1].to_ascii_lowercase().contains("authorization:"));
        assert!(
            registry
                .home
                .registry_source_archive_path(&name, &version)
                .is_file()
        );
        assert_eq!(
            std::fs::read_to_string(index).unwrap(),
            "not valid registry metadata"
        );
        assert!(!registry.home.registry_dir().join("symbols").exists());
    }

    #[tokio::test]
    async fn private_cache_reuses_one_login_and_checks_new_clients_on_cache_hits() {
        let home = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        save_test_login(home.path(), &api, "alice", "first-token");
        let archive = b"cached source archive";
        let checksum = sha256_hex(archive);
        let body = serde_json::json!({
            "module":"alice/secret", "visibility":"PRIVATE", "version":"0.1.0",
            "deps":{}, "checksum":checksum,
        })
        .to_string();
        let server = api_test_server(
            listener,
            vec![
                (200, String::new(), body.clone()),
                (200, String::new(), body),
            ],
        );
        let registry = http_test_registry(home.path(), &api);
        // Capture the login at construction, before the first metadata request.
        save_test_login(home.path(), &api, "bob", "other-token");
        let name: ModuleName = "alice/secret".into();
        let version = registry
            .query_latest_version(&name, &quiet_user_log())
            .await
            .unwrap();
        assert!(
            registry
                .version_reader()
                .read_version(&name, &version)
                .await
                .is_ok()
        );
        registry
            .refresh_version_info(&name, &version, &quiet_user_log())
            .await
            .unwrap();
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|r| {
            r.to_ascii_lowercase()
                .contains("authorization: bearer first-token")
        }));

        // Public and private sources use the same archive cache. A hit still
        // requires the selected login and a matching checksum.
        let archive_path = registry.home.registry_source_archive_path(&name, &version);
        std::fs::create_dir_all(archive_path.parent().unwrap()).unwrap();
        std::fs::write(&archive_path, archive).unwrap();
        let registry = registry.for_frozen_dependencies();
        let cached = registry
            .download_or_use_cache(&name, &version, &checksum, &quiet_user_log())
            .await
            .unwrap();
        assert_eq!(std::io::read_to_string(cached).unwrap().as_bytes(), archive);

        let bob = http_test_registry(home.path(), &api).for_frozen_dependencies();
        assert!(
            bob.version_reader()
                .read_version(&name, &version)
                .await
                .is_err()
        );
        assert!(bob.cached_latest_version(&name).is_err());
        assert!(
            bob.download_or_use_cache(&name, &version, &checksum, &quiet_user_log())
                .await
                .is_err()
        );
        std::fs::remove_file(home.path().join("credentials.json")).unwrap();
        let anonymous = http_test_registry(home.path(), &api).for_frozen_dependencies();
        assert!(anonymous.cached_version_info(&name, &version).is_err());
        std::fs::write(home.path().join("credentials.json"), "invalid credentials").unwrap();
        let anonymous = http_test_registry(home.path(), &api).for_frozen_dependencies();
        assert_eq!(
            anonymous
                .cached_version_info(&name, &version)
                .unwrap_err()
                .to_string(),
            "Registry login is required for restricted modules"
        );
        save_test_login(home.path(), &api, "alice", "rotated-token");
        let alice = http_test_registry(home.path(), &api).for_frozen_dependencies();
        assert!(
            alice
                .version_reader()
                .read_version(&name, &version)
                .await
                .is_ok()
        );
        assert_eq!(
            alice.cached_latest_version(&name).unwrap(),
            Some(version.clone())
        );
        assert!(
            alice
                .download_or_use_cache(&name, &version, &checksum, &quiet_user_log())
                .await
                .is_ok()
        );
        std::fs::write(&archive_path, b"different content").unwrap();
        assert!(
            alice
                .download_or_use_cache(&name, &version, &checksum, &quiet_user_log())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn private_metadata_from_an_unbound_api_is_not_accepted_or_cached() {
        let home = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        save_test_login(
            home.path(),
            "https://origin.example",
            "alice",
            "origin-token",
        );
        let server = api_test_server(
            listener,
            vec![(
                200,
                String::new(),
                serde_json::json!({
                    "module":"alice/secret", "visibility":"PRIVATE", "version":"0.1.0",
                    "deps":{}, "checksum":"a".repeat(64),
                })
                .to_string(),
            )],
        );
        let registry = http_test_registry(home.path(), &api);
        let name = "alice/secret".into();
        let version = Version::new(0, 1, 0);
        assert!(
            registry
                .version_reader()
                .read_version(&name, &version)
                .await
                .is_err()
        );
        assert!(
            registry
                .cached_version_info(&name, &version)
                .unwrap()
                .is_none()
        );
        assert!(
            !server.join().unwrap()[0]
                .to_ascii_lowercase()
                .contains("authorization:")
        );
    }

    #[tokio::test]
    async fn latest_refresh_does_not_invalidate_exact_release_metadata() {
        let home = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let server = api_test_server(
            listener,
            vec![
                (
                    200,
                    String::new(),
                    resolver_response("alice/public", "PUBLIC", "0.1.0"),
                ),
                (
                    200,
                    String::new(),
                    resolver_response("alice/public", "PUBLIC", "0.1.1"),
                ),
            ],
        );
        let name: ModuleName = "alice/public".into();
        let registry = http_test_registry(home.path(), &api);
        assert_eq!(
            registry
                .query_latest_version(&name, &quiet_user_log())
                .await
                .unwrap(),
            Version::new(0, 1, 0)
        );
        assert_eq!(
            registry.cached_latest_version(&name).unwrap(),
            Some(Version::new(0, 1, 0))
        );
        assert_eq!(
            registry
                .query_latest_version(&name, &quiet_user_log())
                .await
                .unwrap(),
            Version::new(0, 1, 1)
        );
        assert!(
            registry
                .version_reader()
                .read_version(&name, &Version::new(0, 1, 0))
                .await
                .is_ok()
        );
        assert_eq!(server.join().unwrap().len(), 2);
        let cached = http_test_registry(home.path(), &api).for_frozen_dependencies();
        assert_eq!(
            cached.cached_latest_version(&name).unwrap(),
            Some(Version::new(0, 1, 1))
        );
        assert!(
            cached
                .version_reader()
                .read_version(&name, &Version::new(0, 1, 0))
                .await
                .is_ok()
        );
        assert!(
            cached
                .version_reader()
                .read_version(&name, &Version::new(0, 1, 2))
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn latest_queries_preserve_cached_immutable_release_content() {
        for field in ["deps", "checksum", "visibility"] {
            let home = tempfile::tempdir().unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let api = format!("http://{}", listener.local_addr().unwrap());
            save_test_login(home.path(), &api, "alice", "owner-token");
            let original = resolver_response("alice/public", "PUBLIC", "0.1.0");
            let mut changed: serde_json::Value = serde_json::from_str(&original).unwrap();
            changed[field] = match field {
                "deps" => serde_json::json!({"alice/public": "0.2.0"}),
                "checksum" => serde_json::json!("c".repeat(64)),
                "visibility" => serde_json::json!("PRIVATE"),
                _ => unreachable!(),
            };
            let server = api_test_server(
                listener,
                vec![
                    (200, String::new(), original),
                    (200, String::new(), changed.to_string()),
                ],
            );
            let name: ModuleName = "alice/public".into();
            let version = Version::new(0, 1, 0);
            let source = ModuleSource::from_version(name.clone(), version.clone()).unwrap();
            let registry = http_test_registry(home.path(), &api);
            let expected = registry
                .version_reader()
                .read_version(&name, &version)
                .await
                .unwrap();
            let error = registry
                .query_latest_version(&name, &quiet_user_log())
                .await
                .unwrap_err();
            assert!(error.to_string().contains("immutable"), "{error:#}");
            assert!(registry.cached_latest_version(&name).unwrap().is_none());
            std::fs::remove_file(home.path().join("credentials.json")).unwrap();
            // A rejected response must leave both memory and persisted metadata intact.
            for cached in [
                registry.for_frozen_dependencies(),
                http_test_registry(home.path(), &api).for_frozen_dependencies(),
            ] {
                assert_eq!(
                    serde_json::to_value(
                        cached
                            .version_reader()
                            .read_version(&name, &version)
                            .await
                            .unwrap()
                            .deps
                    )
                    .unwrap(),
                    serde_json::to_value(&expected.deps).unwrap()
                );
                assert_eq!(
                    cached.source_archive_checksum(&source).await.unwrap(),
                    "b".repeat(64)
                );
                assert!(cached.cached_latest_version(&name).unwrap().is_none());
            }
            assert_eq!(server.join().unwrap().len(), 2);
        }
    }

    #[tokio::test]
    async fn latest_queries_can_update_cached_release_deprecation_status() {
        let home = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let original = resolver_response("alice/public", "PUBLIC", "0.1.0");
        let mut changed: serde_json::Value = serde_json::from_str(&original).unwrap();
        changed["yanked"] = serde_json::json!(true);
        changed["yanked_reason"] = serde_json::json!("Use another release.");
        changed["deps"] = serde_json::json!({"alice/public": {"version": "0.1.0"}});
        // Hex casing does not change the checksum's value.
        changed["checksum"] = serde_json::json!("B".repeat(64));
        let server = api_test_server(
            listener,
            vec![
                (200, String::new(), original),
                (200, String::new(), changed.to_string()),
            ],
        );
        let name: ModuleName = "alice/public".into();
        let version = Version::new(0, 1, 0);
        let registry = http_test_registry(home.path(), &api);
        let expected = registry
            .version_reader()
            .read_version(&name, &version)
            .await
            .unwrap();
        assert_eq!(
            registry
                .query_latest_version(&name, &quiet_user_log())
                .await
                .unwrap(),
            version.clone()
        );
        for cached in [
            registry.for_frozen_dependencies(),
            http_test_registry(home.path(), &api).for_frozen_dependencies(),
        ] {
            let release = cached
                .version_reader()
                .read_version(&name, &version)
                .await
                .unwrap();
            assert_eq!(
                serde_json::to_value(release.deps).unwrap(),
                serde_json::to_value(&expected.deps).unwrap()
            );
            assert!(release.yanked);
            assert_eq!(
                release.yanked_reason.as_deref(),
                Some("Use another release.")
            );
        }
        assert_eq!(server.join().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn cached_latest_read_does_not_suppress_online_latest_query() {
        let home = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let server = api_test_server(
            listener,
            vec![
                (
                    200,
                    String::new(),
                    resolver_response("alice/public", "PUBLIC", "0.1.0"),
                ),
                (
                    200,
                    String::new(),
                    resolver_response("alice/public", "PUBLIC", "0.2.0"),
                ),
                (
                    200,
                    String::new(),
                    resolver_response("alice/public", "PUBLIC", "0.3.0"),
                ),
            ],
        );
        let name: ModuleName = "alice/public".into();
        let previous = http_test_registry(home.path(), &api);
        assert_eq!(
            previous
                .query_latest_version(&name, &quiet_user_log())
                .await
                .unwrap(),
            Version::new(0, 1, 0)
        );

        let current = http_test_registry(home.path(), &api);
        assert_eq!(
            current.cached_latest_version(&name).unwrap(),
            Some(Version::new(0, 1, 0))
        );
        assert_eq!(
            current
                .query_latest_version(&name, &quiet_user_log())
                .await
                .unwrap(),
            Version::new(0, 2, 0)
        );
        // Every current query asks the server, including repeated calls on one client.
        assert_eq!(
            current
                .query_latest_version(&name, &quiet_user_log())
                .await
                .unwrap(),
            Version::new(0, 3, 0)
        );
        assert_eq!(server.join().unwrap().len(), 3);

        assert!(
            current
                .for_frozen_dependencies()
                .query_latest_version(&name, &quiet_user_log())
                .await
                .is_err()
        );
        let frozen = http_test_registry(home.path(), &api).for_frozen_dependencies();
        assert_eq!(
            frozen.cached_latest_version(&name).unwrap(),
            Some(Version::new(0, 3, 0))
        );
    }

    #[tokio::test]
    async fn resolver_refresh_denial_does_not_reuse_a_previous_success() {
        let home = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let server = api_test_server(
            listener,
            vec![
                (
                    200,
                    String::new(),
                    resolver_response("alice/secret", "PUBLIC", "0.1.0"),
                ),
                (404, String::new(), "{}".to_owned()),
            ],
        );

        let name: ModuleName = "alice/secret".into();
        let registry = http_test_registry(home.path(), &api);
        registry
            .query_latest_version(&name, &quiet_user_log())
            .await
            .unwrap();
        let current = http_test_registry(home.path(), &api);
        let error = current
            .query_latest_version(&name, &quiet_user_log())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("not found or access denied"));
        assert!(!error.to_string().contains("PUBLIC"));
        assert_eq!(server.join().unwrap().len(), 2);
        let offline = http_test_registry(home.path(), &api).for_frozen_dependencies();
        assert!(offline.cached_latest_version(&name).is_ok());
    }

    #[tokio::test]
    async fn resolver_rejects_invalid_authoritative_metadata_without_caching_it() {
        let mut responses = vec![
            resolver_response("alice/wrong", "PUBLIC", "0.1.0"),
            resolver_response("alice/secret", "UNKNOWN", "0.1.0"),
            resolver_response("alice/secret", "PRIVATE", "0.1.0"),
            resolver_response("alice/secret", "PUBLIC", "invalid"),
            resolver_response("alice/secret", "PUBLIC", "0.1.0").replace(&"b".repeat(64), "bad"),
        ];
        let valid: serde_json::Value =
            serde_json::from_str(&resolver_response("alice/secret", "PUBLIC", "0.1.0")).unwrap();
        for field in ["version", "checksum"] {
            let mut missing = valid.clone();
            missing.as_object_mut().unwrap().remove(field);
            responses.push(missing.to_string());
            let mut null = valid.clone();
            null[field] = serde_json::Value::Null;
            responses.push(null.to_string());
        }
        for body in responses {
            let home = tempfile::tempdir().unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let api = format!("http://{}", listener.local_addr().unwrap());
            let server = api_test_server(listener, vec![(200, String::new(), body)]);
            let registry = http_test_registry(home.path(), &api);
            let name: ModuleName = "alice/secret".into();
            assert!(
                registry
                    .query_latest_version(&name, &quiet_user_log())
                    .await
                    .is_err()
            );
            assert!(registry.cached_latest_version(&name).unwrap().is_none());
            let frozen = registry.for_frozen_dependencies();
            assert!(
                frozen
                    .version_reader()
                    .read_version(&name, &Version::new(0, 1, 0))
                    .await
                    .is_err()
            );
            server.join().unwrap();
        }
    }

    #[tokio::test]
    async fn exact_refresh_bypasses_cache_and_updates_only_advisory_status() {
        let home = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let original = resolver_response("alice/public", "PUBLIC", "0.1.0");
        let mut changed: serde_json::Value = serde_json::from_str(&original).unwrap();
        changed["yanked"] = serde_json::json!(true);
        changed["yanked_reason"] = serde_json::json!("Use another release.");
        let server = api_test_server(
            listener,
            vec![
                (200, String::new(), original),
                (200, String::new(), changed.to_string()),
                (200, String::new(), changed.to_string()),
            ],
        );
        let name: ModuleName = "alice/public".into();
        let version = Version::new(0, 1, 0);
        let registry = http_test_registry(home.path(), &api);
        assert!(
            registry
                .cached_version_info(&name, &version)
                .unwrap()
                .is_none()
        );
        assert!(
            !registry
                .version_reader()
                .read_version(&name, &version)
                .await
                .unwrap()
                .yanked
        );
        assert!(
            !registry
                .cached_version_info(&name, &version)
                .unwrap()
                .unwrap()
                .yanked
        );
        for _ in 0..2 {
            assert!(
                registry
                    .refresh_version_info(&name, &version, &quiet_user_log())
                    .await
                    .unwrap()
                    .unwrap()
                    .yanked
            );
        }
        assert!(registry.cached_latest_version(&name).unwrap().is_none());
        let fresh = http_test_registry(home.path(), &api).for_frozen_dependencies();
        assert!(
            fresh
                .version_reader()
                .read_version(&name, &version)
                .await
                .unwrap()
                .yanked
        );
        assert!(
            fresh
                .refresh_version_info(&name, &version, &quiet_user_log())
                .await
                .is_err()
        );
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 3);
        assert!(requests.iter().all(|request| {
            request.starts_with("GET /api/v0/registry/modules/alice/public?version=0.1.0 ")
        }));
    }

    #[test]
    fn stalled_async_metadata_response_times_out() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let home = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let api = format!("http://{}", listener.local_addr().unwrap());
            let registry = http_test_registry(home.path(), &api);
            let reader = registry.version_reader();
            let name = "alice/public".into();
            let version = Version::new(0, 1, 0);
            let server = async {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                    assert_ne!(socket.read_buf(&mut request).await.unwrap(), 0);
                }
                socket
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n{")
                    .await
                    .unwrap();
                // Advance only after the real connection is established. Keep
                // it open with an incomplete response past the 30-second limit.
                tokio::time::pause();
                tokio::time::advance(Duration::from_secs(31)).await;
                socket
            };
            let read = tokio::time::timeout(
                Duration::from_secs(35),
                reader.read_version(&name, &version),
            );
            let (_connection, result) = tokio::join!(server, read);
            let error = result
                .expect("the registry request must time out before the test deadline")
                .unwrap_err();
            let unavailable = error
                .downcast_ref::<crate::registry::RegistryUnavailable>()
                .unwrap_or_else(|| panic!("expected RegistryUnavailable: {error:#}"));
            assert!(
                unavailable
                    .0
                    .downcast_ref::<reqwest::Error>()
                    .unwrap()
                    .is_timeout()
            );
        });
    }

    #[tokio::test]
    async fn only_unavailable_http_responses_allow_explicit_cached_fallback() {
        for (status, body, unavailable) in [
            (503, "{}", true),
            (429, "{}", true),
            (408, "{}", true),
            (400, "{}", false),
            (401, "{}", false),
            (403, "{}", false),
            (404, "{}", false),
            (200, "invalid json", false),
        ] {
            let home = tempfile::tempdir().unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let api = format!("http://{}", listener.local_addr().unwrap());
            let server = api_test_server(
                listener,
                vec![
                    (
                        200,
                        String::new(),
                        resolver_response("alice/public", "PUBLIC", "0.1.0"),
                    ),
                    (status, String::new(), body.to_owned()),
                    (status, String::new(), body.to_owned()),
                ],
            );
            let name: ModuleName = "alice/public".into();
            let version = Version::new(0, 1, 0);
            let registry = http_test_registry(home.path(), &api);
            registry
                .query_latest_version(&name, &quiet_user_log())
                .await
                .unwrap();
            let error = registry
                .query_latest_version(&name, &quiet_user_log())
                .await
                .unwrap_err();
            assert_eq!(
                error.is::<crate::registry::RegistryUnavailable>(),
                unavailable,
                "{status}: {error:#}"
            );
            let error = registry
                .refresh_version_info(&name, &version, &quiet_user_log())
                .await
                .unwrap_err();
            assert_eq!(
                error.is::<crate::registry::RegistryUnavailable>(),
                unavailable,
                "{status}: {error:#}"
            );
            assert_eq!(
                registry.cached_latest_version(&name).unwrap(),
                Some(version.clone())
            );
            assert!(
                registry
                    .cached_version_info(&name, &version)
                    .unwrap()
                    .is_some()
            );
            server.join().unwrap();
        }
    }

    #[test]
    fn legacy_credentials_only_authorize_the_official_api() {
        let saved: RegistryCredentials =
            serde_json::from_str(r#"{"token":"test-secret","username":"alice"}"#).unwrap();
        let official = registry_authorization(
            &saved,
            &registry_api_url("https://mooncakes.io:443/").unwrap(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(official, "Bearer test-secret");
        assert!(official.is_sensitive());
        assert!(
            registry_authorization(
                &saved,
                &registry_api_url("https://registry.example").unwrap()
            )
            .unwrap()
            .is_none()
        );
        assert!(
            registry_authorization(&saved, &registry_api_url("http://mooncakes.io").unwrap())
                .unwrap()
                .is_none()
        );
        assert!(
            registry_authorization(
                &saved,
                &registry_api_url("https://mooncakes.io/other").unwrap()
            )
            .unwrap()
            .is_none()
        );
    }

    #[test]
    fn bound_credentials_require_the_exact_api_base_and_secure_transport() {
        let saved: RegistryCredentials = serde_json::from_value(serde_json::json!({
            "token": "test-secret", "registry_api": "https://registry.example/base/"
        }))
        .unwrap();
        assert!(
            registry_authorization(
                &saved,
                &registry_api_url("https://registry.example/base").unwrap()
            )
            .unwrap()
            .is_some()
        );
        assert!(
            registry_authorization(
                &saved,
                &registry_api_url("https://registry.example/other").unwrap()
            )
            .unwrap()
            .is_none()
        );
        assert!(
            registry_authorization(
                &saved,
                &registry_api_url("https://registry.example:8443/base").unwrap()
            )
            .unwrap()
            .is_none()
        );
        let insecure: RegistryCredentials = serde_json::from_value(serde_json::json!({
            "token": "test-secret", "registry_api": "http://registry.example"
        }))
        .unwrap();
        assert!(
            registry_authorization(
                &insecure,
                &registry_api_url("http://registry.example").unwrap()
            )
            .is_err()
        );
        for api in [
            "http://localhost:8001",
            "http://127.0.0.1:8001",
            "http://[::1]:8001",
        ] {
            let local: RegistryCredentials = serde_json::from_value(serde_json::json!({
                "token": "test-secret", "registry_api": api
            }))
            .unwrap();
            assert!(
                registry_authorization(&local, &registry_api_url(api).unwrap())
                    .unwrap()
                    .is_some()
            );
        }
    }

    #[tokio::test]
    async fn api_reads_send_the_matching_saved_token_without_classifying_modules() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}/registry", listener.local_addr().unwrap());
        std::fs::write(
            sandbox.path().join("credentials.json"),
            serde_json::json!({
                "token": "test-secret", "username": "alice", "registry_api": api
            })
            .to_string(),
        )
        .unwrap();
        let registry = api_test_registry(sandbox.path(), &api);
        let server = api_test_server(
            listener,
            vec![
                (200, String::new(), "[]".to_owned()),
                (
                    200,
                    String::new(),
                    serde_json::json!({
                        "module":"alice/tools", "version":"0.1.0", "latest_version":"0.1.0",
                        "metadata":{}, "versions":[], "downloads":null
                    })
                    .to_string(),
                ),
                (
                    200,
                    String::new(),
                    r#"{"username":"alice","modules":[]}"#.to_owned(),
                ),
            ],
        );
        assert!(registry.search("tools", 5).await.unwrap().is_empty());
        registry
            .module_manifest(&"alice/tools".into(), None)
            .await
            .unwrap();
        assert!(
            registry
                .user_modules("alice")
                .await
                .unwrap()
                .modules
                .is_empty()
        );
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with("GET /registry/api/v0/search?"));
        assert!(requests[1].starts_with("GET /registry/api/v0/manifest/alice/tools "));
        assert!(requests[2].starts_with("GET /registry/api/v0/user/alice "));
        for request in requests {
            assert!(
                request
                    .to_ascii_lowercase()
                    .contains("authorization: bearer test-secret\r\n")
            );
        }
    }

    #[tokio::test]
    async fn missing_empty_and_unmatched_credentials_keep_api_reads_anonymous() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let registry = api_test_registry(sandbox.path(), &api);
        let server = api_test_server(listener, vec![(200, String::new(), "[]".to_owned()); 3]);
        registry.search("tools", 5).await.unwrap();
        std::fs::write(
            sandbox.path().join("credentials.json"),
            serde_json::json!({
                "token": "", "registry_api": api
            })
            .to_string(),
        )
        .unwrap();
        let registry = api_test_registry(sandbox.path(), &api);
        registry.search("tools", 5).await.unwrap();
        std::fs::write(
            sandbox.path().join("credentials.json"),
            r#"{"token":"official-secret"}"#,
        )
        .unwrap();
        let registry = api_test_registry(sandbox.path(), &api);
        registry.search("tools", 5).await.unwrap();
        for request in server.join().unwrap() {
            assert!(!request.to_ascii_lowercase().contains("authorization:"));
        }
    }

    #[tokio::test]
    async fn credentials_are_not_attached_to_archive_or_asset_download_clients() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        std::fs::write(
            sandbox.path().join("credentials.json"),
            serde_json::json!({
                "token":"test-secret", "registry_api":api
            })
            .to_string(),
        )
        .unwrap();
        let registry = api_test_registry(sandbox.path(), &api);
        let server = api_test_server(listener, vec![(200, String::new(), "artifact".to_owned())]);
        download_registry_asset(
            &download::client_with_retry().unwrap(),
            &format!(
                "{}/prebuild/alice/tools@0.1.0/main.wasm",
                registry.endpoints.download
            ),
            &quiet_user_log(),
        )
        .await
        .unwrap();
        assert!(
            !server.join().unwrap()[0]
                .to_ascii_lowercase()
                .contains("authorization:")
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        std::fs::write(
            sandbox.path().join("credentials.json"),
            serde_json::json!({
                "token": "test-secret", "registry_api": api
            })
            .to_string(),
        )
        .unwrap();
        let (mut registry, name, version) = test_registry(&sandbox);
        registry.endpoints.download = api.clone();
        let archive = test_archive();
        let checksum = sha256_hex(&archive);
        let server = api_test_server(listener, vec![(200, String::new(), archive)]);
        registry
            .acquire_source_to(
                &ModuleSource::from_version(name, version).unwrap(),
                &checksum,
                &sandbox.path().join("downloaded-source"),
                &quiet_user_log(),
            )
            .await
            .unwrap();
        assert!(
            !server.join().unwrap()[0]
                .to_ascii_lowercase()
                .contains("authorization:")
        );
    }

    #[tokio::test]
    async fn authenticated_api_redirects_stay_within_the_bound_api() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        std::fs::write(
            sandbox.path().join("credentials.json"),
            serde_json::json!({
                "token":"test-secret", "registry_api":api
            })
            .to_string(),
        )
        .unwrap();
        let registry = api_test_registry(sandbox.path(), &api);
        let server = api_test_server(
            listener,
            vec![
                (302, "Location: /api/v0/next\r\n".to_owned(), String::new()),
                (200, String::new(), "ok".to_owned()),
                (
                    302,
                    format!("Location: {api}/prebuild/file.wasm\r\n"),
                    String::new(),
                ),
                (
                    302,
                    "Location: http://127.0.0.1:1/api/v0/other\r\n".to_owned(),
                    String::new(),
                ),
            ],
        );
        let http = registry.api_http_client().unwrap();
        assert_eq!(
            http.get(format!("{api}/api/v0/start"))
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
        assert_eq!(
            http.get(format!("{api}/api/v0/start"))
                .send()
                .await
                .unwrap()
                .status(),
            302
        );
        assert_eq!(
            http.get(format!("{api}/api/v0/start"))
                .send()
                .await
                .unwrap()
                .status(),
            302
        );
        for request in server.join().unwrap() {
            assert!(
                request
                    .to_ascii_lowercase()
                    .contains("authorization: bearer test-secret\r\n")
            );
        }
    }

    #[test]
    fn invalid_authorization_errors_do_not_include_secrets() {
        let sandbox = tempfile::TempDir::new().unwrap();
        std::fs::write(
            sandbox.path().join("credentials.json"),
            r#"{"token":"test-secret","username":"alice","registry_api":"secret-invalid-address"}"#,
        )
        .unwrap();
        let registry = api_test_registry(sandbox.path(), "https://mooncakes.io");
        let error = format!("{:#}", registry.api_http_client().unwrap_err());
        assert!(!error.contains("test-secret"));
        std::fs::write(
            sandbox.path().join("credentials.json"),
            serde_json::json!({
                "token": "test-secret\r\nX-Injected: value", "registry_api": "https://mooncakes.io"
            })
            .to_string(),
        )
        .unwrap();
        let registry = api_test_registry(sandbox.path(), "https://mooncakes.io");
        let error = format!("{:#}", registry.api_http_client().unwrap_err());
        assert!(!error.contains("test-secret"));
        assert!(!error.contains("X-Injected"));
        assert!(!error.contains("secret-invalid-address"));
    }

    #[test]
    fn invalid_credential_files_warn_and_leave_the_registry_anonymous() {
        for is_directory in [false, true] {
            let home = tempfile::tempdir().unwrap();
            let path = home.path().join("credentials.json");
            if is_directory {
                std::fs::create_dir(path).unwrap();
            } else {
                std::fs::write(path, r#"{"token":"test-secret","unexpected":"#).unwrap();
            }
            let (user_log, capture) = UserLog::captured(log::LevelFilter::Warn);
            let registry = RegistryClient::with_home(
                RegistryConfig {
                    api: "https://mooncakes.io".into(),
                    index: String::new(),
                    download: String::new(),
                    symbols: None,
                    legacy_asset_urls: false,
                },
                MoonHomeLayout::new(home.path().to_owned()),
                &user_log,
            );
            assert!(registry.credentials.is_none());
            assert!(registry.api_http_client().is_ok());
            let warnings = capture.take();
            assert_eq!(warnings.len(), 1);
            assert!(
                warnings[0]
                    .message
                    .starts_with("failed to load registry credentials; continuing without login: ")
            );
            assert!(!warnings[0].message.contains("test-secret"));
        }
    }

    #[test]
    fn split_registry_uses_configured_download_service() {
        let endpoints = RegistryEndpoints::from_config(&RegistryConfig {
            api: "https://mooncakes.io/".to_owned(),
            index: String::new(),
            download: "https://download.mooncakes.io/".to_owned(),
            symbols: None,
            legacy_asset_urls: false,
        });
        assert_eq!(
            endpoints.package_archive(&"test/pkg".into(), &Version::new(1, 2, 3)),
            "https://download.mooncakes.io/user/test/pkg/1.2.3.zip"
        );
    }

    #[test]
    fn split_registry_keeps_api_and_download_urls_independent() {
        let endpoints = RegistryEndpoints::from_config(&RegistryConfig {
            api: "https://api.example.com/".to_owned(),
            index: String::new(),
            download: "https://download.example.com/".to_owned(),
            symbols: None,
            legacy_asset_urls: false,
        });
        assert_eq!(
            endpoints.package_archive(&"test/pkg".into(), &Version::new(1, 2, 3)),
            "https://download.example.com/user/test/pkg/1.2.3.zip"
        );
        assert_eq!(
            endpoints.search("json query", 7),
            "https://api.example.com/api/v0/search?kw=json+query&limit=7"
        );
    }

    #[test]
    fn split_registry_rejects_reserved_archive_path_components() {
        let endpoints = RegistryEndpoints::from_config(&RegistryConfig {
            api: "https://api.example.com".to_owned(),
            index: String::new(),
            download: "https://download.example.com".to_owned(),
            symbols: None,
            legacy_asset_urls: false,
        });
        let name: ModuleName = "test#/pkg?".into();
        assert!(validate_registry_module_name(&name).is_err());
        assert_eq!(
            endpoints.package_archive(&"test/pkg".into(), &Version::parse("1.2.3+build").unwrap()),
            "https://download.example.com/user/test/pkg/1.2.3%2Bbuild.zip"
        );
    }

    #[test]
    fn registry_search_url_uses_configured_registry_and_encodes_query() {
        let endpoints = RegistryEndpoints::from_config(&RegistryConfig {
            api: "https://registry.example.com/".to_owned(),
            index: String::new(),
            download: String::new(),
            symbols: None,
            legacy_asset_urls: false,
        });
        assert_eq!(
            endpoints.search("json query", 7),
            "https://registry.example.com/api/v0/search?kw=json+query&limit=7"
        );
    }

    #[test]
    fn legacy_registry_config_keeps_existing_download_urls() {
        let endpoints = RegistryEndpoints::from_config(&RegistryConfig {
            api: "https://registry.example.com".to_owned(),
            index: String::new(),
            download: "https://registry.example.com".to_owned(),
            symbols: None,
            legacy_asset_urls: true,
        });
        let name: ModuleName = "test/pkg".into();
        let version = Version::new(1, 2, 3);

        assert_eq!(
            endpoints.package_archive(&name, &version),
            "https://registry.example.com/user/test%2Fpkg%2F1.2.3.zip"
        );
        assert_eq!(
            endpoints.wasm_asset(&name, &version, "cmd/tool"),
            "https://registry.example.com/assets/test/pkg@1.2.3/cmd/tool/tool.wasm"
        );
        assert_eq!(
            endpoints.wasm_checksum(&name, &version, "cmd/tool"),
            "https://registry.example.com/assets/test/pkg@1.2.3/cmd/tool/tool.wasm.sha256"
        );
    }

    #[test]
    fn registry_search_preserves_package_matches() {
        let response = serde_json::json!({
            "name": "alice/tools",
            "version": "2.0.0",
            "description": "Tools",
            "repository": "https://github.com/alice/tools",
            "downloads": 12345678901_u64,
            "matched_package_count": 7,
            "matched_packages": [{
                "package": "fs",
                "name": "alice/tools/fs",
                "summary": "Read files",
                "summary_version": "1.0.0",
                "is_summary_current": false,
                "summary_fragments": [
                    {"text": "Read ", "matched": false},
                    {"text": "files", "matched": true}
                ]
            }]
        });
        let result: RegistrySearchResult = serde_json::from_value(response.clone()).unwrap();
        assert_eq!(serde_json::to_value(result).unwrap(), response);
    }

    #[test]
    fn registry_search_result_ignores_unneeded_response_fields() {
        let results: Vec<RegistrySearchResult> = serde_json::from_str(
            r#"[{"name":"mizchi/jq","version":"0.2.2","license":"Apache-2.0","description":"A jq clone","is_new":false}]"#,
        )
        .unwrap();

        assert_eq!(
            results,
            [RegistrySearchResult {
                name: "mizchi/jq".to_owned(),
                version: Version::new(0, 2, 2),
                description: Some("A jq clone".to_owned()),
                repository: None,
                downloads: None,
                matched_package_count: None,
                matched_packages: Vec::new(),
            }]
        );
    }

    fn asset_test_registry(sandbox: &tempfile::TempDir) -> RegistryClient {
        RegistryClient::with_home(
            RegistryConfig {
                api: "https://mooncakes.io".to_owned(),
                index: String::new(),
                download: "https://download.mooncakes.io".to_owned(),
                symbols: None,
                legacy_asset_urls: false,
            },
            MoonHomeLayout::new(sandbox.path().to_path_buf()),
            &quiet_user_log(),
        )
    }

    fn parser_module() -> ModuleName {
        "moonbitlang/parser".into()
    }

    #[test]
    fn wasm_asset_urls_are_internal_to_registry_client() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let registry = asset_test_registry(&sandbox);
        let version = Version::new(0, 3, 3);

        assert_eq!(
            registry
                .endpoints
                .wasm_asset(&parser_module(), &version, "cmd/moonfmt"),
            "https://download.mooncakes.io/prebuild/moonbitlang/parser@0.3.3/cmd/moonfmt/moonfmt.wasm"
        );
        assert_eq!(
            registry
                .endpoints
                .wasm_asset(&parser_module(), &version, ""),
            "https://download.mooncakes.io/prebuild/moonbitlang/parser@0.3.3/parser.wasm"
        );
    }

    #[tokio::test]
    async fn wasm_assets_preserve_major_version_module_boundaries() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let registry = asset_test_registry(&sandbox);
        let wasm = b"\0asmtest";
        let checksum = sha256_hex(wasm);

        for (name, version, package, url, cache_suffix) in [
            (
                "a/b/v2",
                "2.0.0",
                "",
                "https://download.mooncakes.io/prebuild/a/b/v2@2.0.0/v2.wasm",
                "a/b/v2/2.0.0/v2.wasm",
            ),
            (
                "a/b/v2",
                "2.0.0",
                "tool",
                "https://download.mooncakes.io/prebuild/a/b/v2@2.0.0/tool/tool.wasm",
                "a/b/v2/2.0.0/tool/tool.wasm",
            ),
            (
                "a/b",
                "1.0.0",
                "v2/tool",
                "https://download.mooncakes.io/prebuild/a/b@1.0.0/v2/tool/tool.wasm",
                "a/b/1.0.0/v2/tool/tool.wasm",
            ),
        ] {
            let mut urls = Vec::new();
            let path = registry
                .acquire_wasm_asset_with(
                    &ModuleSource::from_version(name.into(), version.parse().unwrap()).unwrap(),
                    package,
                    &quiet_user_log(),
                    async |url| {
                        urls.push(url.to_owned());
                        if url.ends_with(".sha256") {
                            Ok(checksum.as_bytes().to_vec())
                        } else {
                            Ok(wasm.to_vec())
                        }
                    },
                )
                .await
                .unwrap();
            assert_eq!(urls, [format!("{url}.sha256"), url.to_owned()]);
            assert_eq!(path, registry.home.registry_assets_dir().join(cache_suffix));
            assert_eq!(std::fs::read(path).unwrap(), wasm);
        }
    }

    #[test]
    fn parse_wasm_asset_sha256sum_output() {
        let checksum = "ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789";
        assert_eq!(
            parse_sha256_checksum(format!("{checksum}  moonfmt.wasm\n").as_bytes()).unwrap(),
            checksum.to_ascii_lowercase()
        );
        assert!(parse_sha256_checksum(b"not-a-checksum").is_err());
        assert!(parse_sha256_checksum(b"").is_err());
    }

    #[tokio::test]
    async fn wasm_asset_cache_miss_downloads_checksum_and_wasm() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let registry = asset_test_registry(&sandbox);
        let wasm = b"\0asmtest".to_vec();
        let checksum = sha256_hex(&wasm);
        let mut urls = Vec::new();
        let path = registry
            .acquire_wasm_asset_with(
                &ModuleSource::from_version(parser_module(), Version::new(0, 3, 3)).unwrap(),
                "cmd/moonfmt",
                &quiet_user_log(),
                async |url| {
                    urls.push(url.to_owned());
                    if url.ends_with(".wasm.sha256") {
                        Ok(format!("{checksum}  moonfmt.wasm\n").into_bytes())
                    } else {
                        Ok(wasm.clone())
                    }
                },
            )
            .await
            .unwrap();

        assert_eq!(std::fs::read(path).unwrap(), b"\0asmtest");
        assert_eq!(
            urls,
            [
                "https://download.mooncakes.io/prebuild/moonbitlang/parser@0.3.3/cmd/moonfmt/moonfmt.wasm.sha256",
                "https://download.mooncakes.io/prebuild/moonbitlang/parser@0.3.3/cmd/moonfmt/moonfmt.wasm",
            ]
        );
    }

    #[tokio::test]
    async fn missing_wasm_files_report_the_resolved_version_and_filename() {
        let sandbox = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let registry = api_test_registry(
            sandbox.path(),
            &format!("http://{}", listener.local_addr().unwrap()),
        );
        let index = registry.home.registry_index_file(&parser_module());
        std::fs::create_dir_all(index.parent().unwrap()).unwrap();
        std::fs::write(index, r#"{"version":"0.3.3","checksum":"unused"}"#).unwrap();
        let server = api_test_server(
            listener,
            vec![
                (404, String::new(), String::new()),
                (200, String::new(), sha256_hex(b"wasm")),
                (404, String::new(), String::new()),
            ],
        );

        // On the second run the checksum is available, so the missing file changes.
        for filename in ["moonfmt.wasm.sha256", "moonfmt.wasm"] {
            let error = registry
                .acquire_executable_wasm("moonbitlang/parser/cmd/moonfmt", &quiet_user_log())
                .await
                .unwrap_err();
            assert_eq!(
                format!("{error:#}"),
                format!(
                    "failed to download `{filename}` for `moonbitlang/parser@0.3.3`: registry returned HTTP 404 (Not Found)"
                )
            );
        }
        server.join().unwrap();
    }

    #[tokio::test]
    async fn wasm_asset_cache_hit_does_not_download() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let registry = asset_test_registry(&sandbox);
        let name = parser_module();
        let version = Version::new(0, 3, 3);
        let cache_path = registry.home.registry_executable_artifact_path(
            &name,
            &version,
            "cmd/moonfmt",
            "moonfmt.wasm",
        );
        std::fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
        std::fs::write(&cache_path, b"\0asmtest").unwrap();

        let path = registry
            .acquire_wasm_asset_with(
                &ModuleSource::from_version(name.clone(), version.clone()).unwrap(),
                "cmd/moonfmt",
                &quiet_user_log(),
                async |_| bail!("cache hit should not download"),
            )
            .await
            .unwrap();

        assert_eq!(path, cache_path);
        assert!(!cache_path.parent().unwrap().join(MOON_LOCK).exists());

        // Existing public artifacts remain usable with HTTP and broken credentials.
        std::fs::write(
            sandbox.path().join("credentials.json"),
            "invalid credentials",
        )
        .unwrap();
        let registry =
            http_test_registry(sandbox.path(), "https://mooncakes.io").for_frozen_dependencies();
        assert_eq!(
            registry
                .acquire_executable_wasm("moonbitlang/parser/cmd/moonfmt@0.3.3", &quiet_user_log())
                .await
                .unwrap(),
            cache_path
        );
    }

    #[tokio::test]
    async fn public_wasm_cache_survives_removing_http_metadata() {
        let home = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let wasm = b"\0asmtest";
        let server = api_test_server(
            listener,
            vec![
                (
                    200,
                    String::new(),
                    resolver_response("alice/tool", "PUBLIC", "0.1.0").into_bytes(),
                ),
                (200, String::new(), sha256_hex(wasm).into_bytes()),
                (200, String::new(), wasm.to_vec()),
            ],
        );
        let registry = http_test_registry(home.path(), &api);
        let path = registry
            .acquire_executable_wasm("alice/tool", &quiet_user_log())
            .await
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), wasm);
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 3);
        // The latest response also supplies visibility; no second metadata
        // request is needed before downloading the checksum and Wasm.
        assert!(requests[0].starts_with("GET /api/v0/registry/modules/alice/tool "));
        let metadata = registry.home.registry_metadata_cache_dir();
        if metadata.exists() {
            std::fs::remove_dir_all(metadata).unwrap();
        }
        // A new invocation must not query the now-unavailable registry, whether
        // metadata was cleared or persistence was disabled from the start.
        let fresh = http_test_registry(home.path(), &api);
        assert_eq!(
            fresh
                .acquire_executable_wasm("alice/tool@0.1.0", &quiet_user_log())
                .await
                .unwrap(),
            path
        );
    }

    #[tokio::test]
    async fn private_prebuilt_wasm_download_remains_unsupported() {
        let home = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        save_test_login(home.path(), &api, "alice", "owner-token");
        let server = api_test_server(
            listener,
            vec![(
                200,
                String::new(),
                resolver_response("alice/tool", "PRIVATE", "0.1.0"),
            )],
        );
        let registry = http_test_registry(home.path(), &api);
        let error = registry
            .acquire_executable_wasm("alice/tool@0.1.0", &quiet_user_log())
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Prebuilt artifacts are not available for restricted modules"
        );
        assert!(
            !registry
                .home
                .registry_executable_artifact_path(
                    &"alice/tool".into(),
                    &Version::new(0, 1, 0),
                    "",
                    "tool.wasm",
                )
                .exists()
        );
        assert_eq!(server.join().unwrap().len(), 1);
    }

    #[test]
    fn concurrent_wasm_asset_cache_misses_download_once() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let home = MoonHomeLayout::new(sandbox.path().to_path_buf());
        let start = Arc::new(Barrier::new(3));
        let download_count = Arc::new(AtomicUsize::new(0));
        let wasm = b"\0asmtest".to_vec();
        let checksum = sha256_hex(&wasm);

        // Model independent callers. Until the file lock yields, sharing one
        // runtime thread would let a lock waiter block the download holding it.
        let threads = (0..2)
            .map(|_| {
                let registry = RegistryClient::with_home(
                    RegistryConfig {
                        api: "https://mooncakes.io".to_owned(),
                        index: String::new(),
                        download: "https://download.mooncakes.io".to_owned(),
                        symbols: None,
                        legacy_asset_urls: false,
                    },
                    home.clone(),
                    &quiet_user_log(),
                );
                let start = Arc::clone(&start);
                let download_count = Arc::clone(&download_count);
                let wasm = wasm.clone();
                let checksum = checksum.clone();
                std::thread::spawn(move || {
                    start.wait();
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_io()
                        .enable_time()
                        .build()
                        .unwrap();
                    runtime.block_on(
                        registry.acquire_wasm_asset_with(
                            &ModuleSource::from_version(parser_module(), Version::new(0, 3, 3))
                                .unwrap(),
                            "cmd/moonfmt",
                            &quiet_user_log(),
                            async |url| {
                                if url.ends_with(".wasm.sha256") {
                                    download_count.fetch_add(1, Ordering::SeqCst);
                                    tokio::time::sleep(Duration::from_millis(50)).await;
                                    Ok(format!("{checksum}  moonfmt.wasm\n").into_bytes())
                                } else {
                                    Ok(wasm.clone())
                                }
                            },
                        ),
                    )
                })
            })
            .collect::<Vec<_>>();
        start.wait();

        for thread in threads {
            assert_eq!(
                std::fs::read(thread.join().unwrap().unwrap()).unwrap(),
                b"\0asmtest"
            );
        }
        assert_eq!(download_count.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn wasm_asset_checksum_mismatch_is_not_cached() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let registry = asset_test_registry(&sandbox);
        let name = parser_module();
        let version = Version::new(0, 3, 3);
        let expected_checksum = sha256_hex(b"expected wasm");

        let error = registry
            .acquire_wasm_asset_with(
                &ModuleSource::from_version(name.clone(), version.clone()).unwrap(),
                "cmd/moonfmt",
                &quiet_user_log(),
                async |url| {
                    if url.ends_with(".wasm.sha256") {
                        Ok(format!("{expected_checksum}\n").into_bytes())
                    } else {
                        Ok(b"different wasm".to_vec())
                    }
                },
            )
            .await
            .unwrap_err();

        assert!(
            error
                .to_string()
                .contains("prebuilt wasm checksum mismatch")
        );
        assert!(
            !registry
                .home
                .registry_executable_artifact_path(&name, &version, "cmd/moonfmt", "moonfmt.wasm")
                .exists()
        );
    }

    #[tokio::test]
    async fn wasm_asset_rejects_unvalidated_package_paths() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let registry = asset_test_registry(&sandbox);
        let error = registry
            .acquire_wasm_asset_with(
                &ModuleSource::from_version(parser_module(), Version::new(0, 3, 3)).unwrap(),
                "../escape",
                &quiet_user_log(),
                async |_| bail!("invalid paths must fail before downloading"),
            )
            .await
            .unwrap_err();

        assert!(
            error
                .to_string()
                .contains("invalid registry asset package path")
        );
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn registry_download_returns_error_when_system_proxy_service_is_unavailable() {
        const CHILD_PROCESS: &str = "MOON_TEST_SYSTEM_PROXY_UNAVAILABLE_CHILD";

        if std::env::var_os(CHILD_PROCESS).is_some() {
            let sandbox = tempfile::TempDir::new().unwrap();
            let (mut registry, name, version) = test_registry(&sandbox);
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let unavailable_address = listener.local_addr().unwrap();
            drop(listener);
            registry.endpoints.download = format!("http://{unavailable_address}");

            registry
                .acquire_source_to(
                    &ModuleSource::from_version(name.clone(), version.clone()).unwrap(),
                    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                    &sandbox.path().join("source"),
                    &quiet_user_log(),
                )
                .await
                .unwrap_err();
            return;
        }

        // Apply the macOS profile to a child process, then run only this test there.
        let mut child = std::process::Command::new("/usr/bin/sandbox-exec");
        child
            .args([
                "-p",
                r#"(version 1)
(allow default)
(deny mach-lookup (global-name "com.apple.SystemConfiguration.configd"))"#,
            ])
            .arg(std::env::current_exe().unwrap())
            .args([
                "registry_download_returns_error_when_system_proxy_service_is_unavailable",
                "--nocapture",
            ])
            .env(CHILD_PROCESS, "1");
        for name in [
            "ALL_PROXY",
            "all_proxy",
            "HTTP_PROXY",
            "http_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "NO_PROXY",
            "no_proxy",
        ] {
            child.env_remove(name);
        }

        let output = child.output().unwrap();
        assert!(
            output.status.success(),
            "sandboxed registry download failed with {}\nstdout:\n{}\nstderr:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }

    #[cfg(unix)]
    #[test]
    fn verified_archive_handle_survives_cache_path_replacement() {
        let cache = tempfile::TempDir::new().unwrap();
        let archive_path = cache.path().join("archive.zip");
        std::fs::write(&archive_path, "verified archive").unwrap();

        let mut archive = open_verified_archive(
            &archive_path,
            "040a1170825ade3ff37b189dd280153ecfafb99ee929d1cbebb40fe135afdf26",
        )
        .unwrap()
        .unwrap();

        let mut replacement = tempfile::NamedTempFile::new_in(cache.path()).unwrap();
        replacement.write_all(b"replacement archive").unwrap();
        replacement.persist(&archive_path).unwrap();

        let mut contents = String::new();
        archive.read_to_string(&mut contents).unwrap();
        assert_eq!(contents, "verified archive");
    }

    #[test]
    fn cached_archive_checksum_mismatch_is_rejected() {
        let cache = tempfile::TempDir::new().unwrap();
        let archive_path = cache.path().join("archive.zip");
        std::fs::write(&archive_path, "cached archive").unwrap();

        let archive = open_verified_archive(
            &archive_path,
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        )
        .unwrap();

        assert!(archive.is_none());
        assert_eq!(
            std::fs::read_to_string(archive_path).unwrap(),
            "cached archive"
        );
    }

    fn test_registry(sandbox: &tempfile::TempDir) -> (RegistryClient, ModuleName, Version) {
        let name: ModuleName = "test/module".into();
        let version = Version::new(1, 2, 3);
        let home = MoonHomeLayout::new(sandbox.path().to_path_buf());
        let index_file = home.registry_index_file(&name);
        std::fs::create_dir_all(index_file.parent().unwrap()).unwrap();
        std::fs::write(&index_file, "registry entry exists").unwrap();
        (
            RegistryClient::with_home(
                RegistryConfig {
                    api: String::new(),
                    index: String::new(),
                    download: String::new(),
                    symbols: None,
                    legacy_asset_urls: false,
                },
                home,
                &quiet_user_log(),
            ),
            name,
            version,
        )
    }

    fn test_archive() -> Vec<u8> {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        archive
            .start_file("moon.mod", zip::write::FileOptions::default())
            .unwrap();
        archive
            .write_all(b"name = \"test/module\"\nversion = \"1.2.3\"\n")
            .unwrap();
        archive.finish().unwrap().into_inner()
    }

    #[tokio::test]
    async fn acquire_source_to_reuses_and_extracts_a_verified_cached_zip() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let (registry, name, version) = test_registry(&sandbox);
        let archive = test_archive();
        let checksum = calc_sha2(&mut Cursor::new(&archive)).unwrap();
        let archive_path = registry.home.registry_source_archive_path(&name, &version);
        std::fs::create_dir_all(archive_path.parent().unwrap()).unwrap();
        std::fs::write(archive_path, archive).unwrap();
        let destination = sandbox.path().join("source");

        registry
            .acquire_source_to(
                &ModuleSource::from_version(name.clone(), version.clone()).unwrap(),
                &checksum,
                &destination,
                &quiet_user_log(),
            )
            .await
            .unwrap();

        assert_eq!(
            std::fs::read_to_string(destination.join("moon.mod")).unwrap(),
            "name = \"test/module\"\nversion = \"1.2.3\"\n"
        );
    }

    #[tokio::test]
    async fn verified_cached_archive_does_not_wait_for_download_lock() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let (registry, name, version) = test_registry(&sandbox);
        let archive = test_archive();
        let checksum = calc_sha2(&mut Cursor::new(&archive)).unwrap();
        let archive_path = registry.home.registry_source_archive_path(&name, &version);
        std::fs::create_dir_all(archive_path.parent().unwrap()).unwrap();
        std::fs::write(&archive_path, archive).unwrap();

        let module_lock =
            lock_directory(archive_path.parent().unwrap(), &quiet_user_log()).unwrap();
        let version_lock = lock_file(&archive_path, &quiet_user_log()).unwrap();

        let destination = sandbox.path().join("source");
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            registry.acquire_source_to(
                &ModuleSource::from_version(name, version).unwrap(),
                &checksum,
                &destination,
                &quiet_user_log(),
            ),
        )
        .await;
        drop(version_lock);
        drop(module_lock);
        result
            .expect("verified cache hits should not wait for the download lock")
            .unwrap();
    }

    #[test]
    fn concurrent_archive_acquisitions_are_coalesced() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let (registry, name, version) = test_registry(&sandbox);
        let archive = test_archive();
        let checksum = calc_sha2(&mut Cursor::new(&archive)).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url_base = format!("http://{}", listener.local_addr().unwrap());
        let request_count = Arc::new(AtomicUsize::new(0));
        let stop_server = Arc::new(AtomicBool::new(false));
        let server = {
            let request_count = Arc::clone(&request_count);
            let stop_server = Arc::clone(&stop_server);
            std::thread::spawn(move || {
                loop {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            // Accepted sockets inherit the listener's non-blocking mode on
                            // Windows, but request handling below is intentionally blocking.
                            stream.set_nonblocking(false).unwrap();
                            let mut request = [0; 2048];
                            assert_ne!(stream.read(&mut request).unwrap(), 0);
                            if request_count.fetch_add(1, Ordering::Relaxed) == 0 {
                                // Keep the first request in flight long enough for both
                                // callers to observe the initially empty cache.
                                std::thread::sleep(Duration::from_millis(200));
                            }
                            let response = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                archive.len()
                            );
                            stream.write_all(response.as_bytes()).unwrap();
                            stream.write_all(&archive).unwrap();
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            if stop_server.load(Ordering::Relaxed) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(error) => panic!("registry test server failed: {error}"),
                    }
                }
            })
        };

        let barrier = Arc::new(Barrier::new(2));
        let clients = (0..2)
            .map(|client| {
                let home = registry.home.clone();
                let url_base = url_base.clone();
                let name = name.clone();
                let version = version.clone();
                let checksum = checksum.clone();
                let destination = sandbox.path().join(format!("source-{client}"));
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    let registry = RegistryClient::with_home(
                        RegistryConfig {
                            api: url_base.clone(),
                            index: String::new(),
                            download: url_base,
                            symbols: None,
                            legacy_asset_urls: false,
                        },
                        home,
                        &quiet_user_log(),
                    );
                    barrier.wait();
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?
                        .block_on(registry.acquire_source_to(
                            &ModuleSource::from_version(name.clone(), version.clone()).unwrap(),
                            &checksum,
                            &destination,
                            &quiet_user_log(),
                        ))?;
                    anyhow::ensure!(
                        std::fs::read_to_string(destination.join("moon.mod"))?
                            == "name = \"test/module\"\nversion = \"1.2.3\"\n"
                    );
                    Ok::<_, anyhow::Error>(())
                })
            })
            .collect::<Vec<_>>();

        let client_results = clients
            .into_iter()
            .map(|client| client.join().unwrap())
            .collect::<Vec<_>>();
        stop_server.store(true, Ordering::Relaxed);
        server.join().unwrap();
        for result in client_results {
            result.unwrap();
        }
        assert_eq!(request_count.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn checksum_mismatch_does_not_publish_archive_cache_file() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let cache_file = sandbox.path().join("archive.zip");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = api_test_server(listener, vec![(200, String::new(), test_archive())]);
        let response = download::client_with_retry()
            .unwrap()
            .get(url)
            .send()
            .await
            .unwrap();
        let error = persist_verified_archive(
            response,
            &cache_file,
            &"test/module".into(),
            &Version::new(1, 2, 3),
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        )
        .await
        .unwrap_err();
        server.join().unwrap();
        assert!(format!("{error:#}").contains("Checksum mismatch for test/module@1.2.3"));
        assert!(!cache_file.exists());
        assert_eq!(std::fs::read_dir(sandbox.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn source_downloads_overlap_and_duplicate_requests_share_the_archive() {
        use std::io::BufRead;

        let sandbox = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let registry = api_test_registry(
            sandbox.path(),
            &format!("http://{}", listener.local_addr().unwrap()),
        );
        let modules = ["test/first", "test/second"].map(|name| {
            let name = ModuleName::from(name);
            let path = registry.home.registry_index_file(&name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
            ModuleSource::from_version(name, Version::new(1, 2, 3)).unwrap()
        });
        let bytes = test_archive();
        let checksum = sha256_hex(&bytes);
        let server = std::thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut connections = Vec::new();
            // No response until both independent requests arrive. A serial
            // downloader cannot pass this barrier. The duplicate must wait for
            // its cache lock without blocking the other requests' progress.
            while connections.len() < 2 {
                match listener.accept() {
                    Ok((stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        stream
                            .set_read_timeout(Some(Duration::from_secs(5)))
                            .unwrap();
                        for line in std::io::BufReader::new(&stream).lines() {
                            if line.unwrap().is_empty() {
                                break;
                            }
                        }
                        connections.push(stream);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            std::time::Instant::now() < deadline,
                            "source downloads did not overlap"
                        );
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            }
            for mut stream in connections {
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bytes.len()
                )
                .unwrap();
                stream.write_all(&bytes).unwrap();
            }
        });
        let sources = [0, 0, 1]
            .into_iter()
            .map(|module| SourceRequest {
                module: modules[module].clone(),
                checksum: checksum.clone(),
            })
            .collect::<Vec<_>>();
        let archives = registry
            .download_archives(&sources, &quiet_user_log())
            .await
            .unwrap();
        server.join().unwrap();
        assert_eq!(archives.len(), sources.len());
        for (index, archive) in archives.into_iter().enumerate() {
            let destination = sandbox.path().join(format!("source-{index}"));
            extract_zip_to_dir(&destination, archive).unwrap();
            assert_eq!(
                std::fs::read_to_string(destination.join("moon.mod")).unwrap(),
                "name = \"test/module\"\nversion = \"1.2.3\"\n"
            );
        }
    }

    #[tokio::test]
    async fn acquire_source_to_reports_cached_archive_io_errors() {
        let sandbox = tempfile::TempDir::new().unwrap();
        let (registry, name, version) = test_registry(&sandbox);
        let archive_path = registry.home.registry_source_archive_path(&name, &version);
        std::fs::create_dir_all(&archive_path).unwrap();
        let destination = sandbox.path().join("source");

        let error = registry
            .acquire_source_to(
                &ModuleSource::from_version(name.clone(), version.clone()).unwrap(),
                "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                &destination,
                &quiet_user_log(),
            )
            .await
            .unwrap_err();

        assert!(
            format!("{error:#}").contains("Unable to read cached registry archive"),
            "{error:#}"
        );
        assert!(!destination.join("moon.mod").exists());
    }

    fn temp_index_dir() -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "mooncake-registry-index-test-{}-{nanos}",
            std::process::id()
        ))
    }

    #[tokio::test]
    async fn registry_path_resolution_preserves_index_io_errors() {
        let dir = tempfile::tempdir().unwrap();
        let registry = api_test_registry(dir.path(), "https://registry.example.test");
        let module: ModuleName = "test/module".into();
        std::fs::create_dir_all(registry.home.registry_index_file(&module)).unwrap();

        let error = registry
            .resolve_cached_unversioned_path("test/module/pkg")
            .unwrap_err();
        assert!(error.is::<std::io::Error>(), "{error:#}");
        let path = crate::registry::path::parse_install_style_path("test/module").unwrap();
        let error = path.resolve_cached(&registry).unwrap_err();
        assert!(error.is::<std::io::Error>(), "{error:#}");
        let error = registry
            .resolve_executable_package("test/module", &quiet_user_log())
            .await
            .unwrap_err();
        assert!(error.is::<std::io::Error>(), "{error:#}");
    }

    #[tokio::test]
    async fn registry_queries_distinguish_missing_modules_from_invalid_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let registry = api_test_registry(dir.path(), "https://registry.example.test");
        let module: ModuleName = "test/module".into();
        assert_eq!(registry.cached_latest_version(&module).unwrap(), None);
        let error = registry
            .version_reader()
            .read_version(&module, &Version::new(1, 0, 0))
            .await
            .unwrap_err();
        assert!(error.is::<crate::registry::RegistryModuleNotFound>());

        let index_file = registry.home.registry_index_file(&module);
        std::fs::create_dir_all(index_file.parent().unwrap()).unwrap();
        std::fs::write(
            index_file,
            serde_json::json!({"version": "invalid", "checksum": "b".repeat(64)}).to_string(),
        )
        .unwrap();
        let error = registry.cached_latest_version(&module).unwrap_err();
        assert!(!error.is::<crate::registry::RegistryModuleNotFound>());
        assert!(error.is::<semver::Error>());
    }

    #[tokio::test]
    async fn git_latest_queries_distinguish_cached_answers_from_current_answers() {
        let run_git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "git failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        let base = tempfile::tempdir().unwrap();
        let source = base.path().join("source");
        run_git(&["init", "--quiet", source.to_str().unwrap()]);
        run_git(&[
            "-C",
            source.to_str().unwrap(),
            "checkout",
            "--quiet",
            "-b",
            "main",
        ]);
        run_git(&[
            "-C",
            source.to_str().unwrap(),
            "config",
            "user.name",
            "Moon Test",
        ]);
        run_git(&[
            "-C",
            source.to_str().unwrap(),
            "config",
            "user.email",
            "moon-test@example.invalid",
        ]);
        let index_file = source.join("user/alice/tool.index");
        std::fs::create_dir_all(index_file.parent().unwrap()).unwrap();
        std::fs::write(
            &index_file,
            serde_json::json!({"version": "1.2.3", "deps": {}, "checksum": "b".repeat(64)})
                .to_string(),
        )
        .unwrap();
        run_git(&["-C", source.to_str().unwrap(), "add", "."]);
        run_git(&[
            "-C",
            source.to_str().unwrap(),
            "commit",
            "--quiet",
            "-m",
            "add module",
        ]);

        let bare = base.path().join("index.git");
        run_git(&[
            "clone",
            "--bare",
            "--quiet",
            source.to_str().unwrap(),
            bare.to_str().unwrap(),
        ]);
        let bare = dunce::canonicalize(bare)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let index = if cfg!(windows) {
            format!("file:///{bare}")
        } else {
            format!("file://{bare}")
        };
        let module: ModuleName = "alice/tool".into();
        let registries = [false, true].map(|has_local_index| {
            let home = MoonHomeLayout::new(base.path().join(format!("home-{has_local_index}")));
            if has_local_index {
                std::fs::create_dir_all(home.registry_index_dir()).unwrap();
            }
            let mut registry = RegistryClient::with_home(
                RegistryConfig {
                    api: index.clone(),
                    index: index.clone(),
                    download: String::new(),
                    symbols: None,
                    legacy_asset_urls: false,
                },
                home,
                &quiet_user_log(),
            );
            registry.metadata =
                MetadataBackend::Git(Arc::new(GitIndex::new(registry.home.clone())));
            registry
        });

        for registry in &registries {
            assert_eq!(registry.cached_latest_version(&module).unwrap(), None);
            assert!(!registry.home.registry_index_file(&module).exists());
            let (user_log, capture) = UserLog::captured(log::LevelFilter::Warn);
            // Both a missing index and an index missing this module trigger a
            // current query for an unpinned executable coordinate.
            let package = registry
                .resolve_executable_package("alice/tool", &user_log)
                .await
                .unwrap();
            assert_eq!(package.module.name().to_string(), "alice/tool");
            assert_eq!(package.module.version().to_string(), "1.2.3");
            assert!(
                registry
                    .refresh_version_info(&module, &Version::new(1, 2, 3), &user_log)
                    .await
                    .unwrap()
                    .is_some()
            );
            // Neither latest nor exact metadata refresh should attempt the
            // deliberately unavailable symbols endpoint.
            assert!(
                capture.take().iter().all(|entry| matches!(
                    entry.level,
                    moonutil::user_log::UserLogEntryLevel::Info
                ))
            );
        }

        std::fs::write(
            &index_file,
            ["1.2.3", "1.2.4"]
                .map(|version| {
                    serde_json::json!({"version": version, "checksum": "b".repeat(64)}).to_string()
                })
                .join("\n"),
        )
        .unwrap();
        run_git(&["-C", source.to_str().unwrap(), "add", "."]);
        run_git(&[
            "-C",
            source.to_str().unwrap(),
            "commit",
            "--quiet",
            "-m",
            "publish another version",
        ]);
        run_git(&[
            "-C",
            source.to_str().unwrap(),
            "push",
            "--quiet",
            &bare,
            "main",
        ]);

        for registry in &registries {
            assert_eq!(
                registry.cached_latest_version(&module).unwrap(),
                Some(Version::new(1, 2, 3))
            );
            assert_eq!(
                registry
                    .query_latest_version(&module, &quiet_user_log())
                    .await
                    .unwrap(),
                Version::new(1, 2, 4)
            );
            assert_eq!(
                registry.cached_latest_version(&module).unwrap(),
                Some(Version::new(1, 2, 4))
            );
            let source = ModuleSource::from_version(module.clone(), Version::new(1, 2, 4)).unwrap();
            assert_eq!(
                registry.source_archive_checksum(&source).await.unwrap(),
                "b".repeat(64)
            );
            let error = registry
                .query_latest_version(&"alice/missing".into(), &quiet_user_log())
                .await
                .unwrap_err();
            assert!(error.is::<crate::registry::RegistryModuleNotFound>());
        }

        std::fs::rename(&bare, base.path().join("unavailable.git")).unwrap();
        for registry in &registries {
            let error = registry
                .query_latest_version(&module, &quiet_user_log())
                .await
                .unwrap_err();
            assert_eq!(error.to_string(), "Failed to update registry index");
            assert_eq!(
                registry.cached_latest_version(&module).unwrap(),
                Some(Version::new(1, 2, 4))
            );
        }
    }

    #[test]
    fn cached_latest_version_preserves_index_io_errors() {
        let dir = tempfile::tempdir().unwrap();
        let registry = api_test_registry(dir.path(), "https://registry.example.test");
        let module: ModuleName = "test/module".into();
        std::fs::create_dir_all(registry.home.registry_index_file(&module)).unwrap();

        let error = registry.cached_latest_version(&module).unwrap_err();
        assert!(error.is::<std::io::Error>());
    }

    #[tokio::test]
    async fn registry_queries_accept_single_rule_object_from_index_jsonl() {
        let home = MoonHomeLayout::new(temp_index_dir());
        let module: ModuleName = "bobzhang/openseek".into();
        let index_file = home.registry_index_file(&module);
        std::fs::create_dir_all(index_file.parent().unwrap()).unwrap();
        std::fs::write(
            &index_file,
            r#"{"name":"bobzhang/openseek","version":"0.2.1","deps":{"bobzhang/jsonl":"0.2.0"},"preferred_target":"native","checksum":"abc123","rule":{"name":"md_to_mbt_string","command":"moon run --quiet --target native scripts/md_to_mbt_string -- \"$input\" \"$output\""}}
"#,
        )
        .unwrap();

        let registry = RegistryClient::with_home(
            RegistryConfig {
                api: String::new(),
                index: String::new(),
                download: String::new(),
                symbols: None,
                legacy_asset_urls: false,
            },
            home.clone(),
            &quiet_user_log(),
        );
        let version = Version::parse("0.2.1").unwrap();
        assert!(
            registry
                .version_reader()
                .read_version(&module, &version)
                .await
                .is_ok()
        );
        let source = ModuleSource::from_version(module, version).unwrap();
        assert_eq!(
            registry.source_archive_checksum(&source).await.unwrap(),
            "abc123"
        );

        let _ = std::fs::remove_dir_all(home.root());
    }

    #[test]
    fn deprecated_dependencies_warn_after_mvs_selection() {
        use crate::registry::mock::create_mock_module;
        use crate::resolver::{ModuleResolutionConfig, prepare_roots, resolve_modules};
        use moonutil::resolution::{ModuleSource, ResolvedModule, ResolvedRootModules};
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let home = MoonHomeLayout::new(dir.path().to_owned());
        for (name, releases) in [
            (
                "dep/direct",
                vec![json!({"version": "1.0.0", "yanked": true,
                    "yanked_reason": "Use\n  \u{1b}[31mdep/replacement\u{1b}[0m.  See its migration guide.\u{1b}]52;c;aWdub3JlZA==\u{7}"})],
            ),
            (
                "dep/left",
                vec![json!({"version": "1.0.0", "deps": {"dep/transitive": "1.0.0"}})],
            ),
            (
                "dep/right",
                vec![json!({"version": "1.0.0", "deps": {
                    "dep/transitive": "1.0.0", "dep/upgraded": "1.1.0"
                }})],
            ),
            (
                "dep/transitive",
                vec![
                    json!({"version": "1.0.0", "yanked": true}),
                    json!({"version": "1.1.0", "yanked": false}),
                ],
            ),
            (
                "dep/upgraded",
                vec![
                    json!({"version": "1.0.0", "yanked": true,
                        "deps": {"dep/unused": "1.0.0"}}),
                    json!({"version": "1.1.0", "yanked": false,
                        "yanked_reason": "A stale reason is not a deprecation."}),
                ],
            ),
            (
                "dep/unused",
                vec![json!({"version": "1.0.0", "yanked": true})],
            ),
            (
                "dep/local",
                vec![json!({"version": "1.0.0", "yanked": true})],
            ),
        ] {
            let index = home.registry_index_file(&name.into());
            std::fs::create_dir_all(index.parent().unwrap()).unwrap();
            std::fs::write(
                index,
                releases
                    .into_iter()
                    .map(|mut entry| {
                        entry["checksum"] = json!("b".repeat(64));
                        entry.to_string()
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
            .unwrap();
        }
        let registry = RegistryClient::with_home(
            RegistryConfig {
                api: String::new(),
                index: String::new(),
                download: String::new(),
                symbols: None,
                legacy_asset_urls: false,
            },
            home,
            &quiet_user_log(),
        );
        let mut roots = ResolvedRootModules::with_key();
        for (name, deps) in [
            (
                "app/a",
                vec![
                    ("dep/direct", "1.0.0"),
                    ("dep/left", "1.0.0"),
                    ("dep/upgraded", "1.0.0"),
                    ("dep/local", "1.0.0"),
                ],
            ),
            ("app/b", vec![("dep/right", "1.0.0")]),
            ("dep/local", vec![]),
        ] {
            let module = Arc::new(create_mock_module(name, "1.0.0", deps));
            let source = ModuleSource::from_local_module(&module, &dir.path().join(name)).unwrap();
            roots.insert(ResolvedModule::new(source, module));
        }
        let config = ModuleResolutionConfig {
            registry: &registry,
            warn_deprecated: true,
        };
        for level in [log::LevelFilter::Warn, log::LevelFilter::Error] {
            let (user_log, capture) = UserLog::captured(level);
            let resolved =
                resolve_modules(&config, prepare_roots(roots.clone()).unwrap(), &user_log).unwrap();
            let selected = resolved
                .all_modules()
                .map(|source| (source.name().to_string(), source.version().to_string()))
                .collect::<HashMap<_, _>>();
            assert_eq!(selected["dep/transitive"], "1.0.0");
            assert_eq!(selected["dep/upgraded"], "1.1.0");
            assert!(!selected.contains_key("dep/unused"));
            let warnings = capture
                .take()
                .into_iter()
                .map(|entry| format!("{}\n", entry.message))
                .collect::<String>();
            if level == log::LevelFilter::Warn {
                expect_test::expect![[r#"
                    Dependency `dep/direct@1.0.0` is deprecated: Use
                      dep/replacement.  See its migration guide.
                    Dependency `dep/transitive@1.0.0` is deprecated.
                      required through app/a@1.0.0 -> dep/left@1.0.0 -> dep/transitive@1.0.0
                "#]]
                .assert_eq(&warnings);
            } else {
                assert_eq!(warnings, "");
            }
        }
    }
}
