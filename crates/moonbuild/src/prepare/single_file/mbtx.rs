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

use super::FrontMatterConfig;
use std::path::Path;
use std::str::FromStr;

use anyhow::Context;
use indexmap::IndexMap;
use mooncake::registry::{Registry, RegistryClient, path as registry_path};
use moonutil::{
    constants::MOONBITLANG_CORE,
    dependency::SourceDependencyInfo,
    diagnostic::INVALID_MOON_PKG_CONFIG,
    front_matter::MbtxFrontMatter,
    manifest::{ManifestFieldError, ManifestFieldLabel},
    package::Import,
    source::SourceLocation,
    user_log::UserLog,
};

fn import_error(location: &SourceLocation, name: &str, message: String) -> ManifestFieldError {
    ManifestFieldError {
        error_code: INVALID_MOON_PKG_CONFIG,
        message,
        path: location.file.clone(),
        source_text: location.source_text.clone(),
        declarations: vec![(
            ManifestFieldLabel::ImportPath(name.into()),
            location
                .span
                .clone()
                .expect("script imports have a path span"),
        )],
    }
}

pub(super) fn read_mbtx_config(
    file: &Path,
    user_log: &UserLog,
) -> anyhow::Result<FrontMatterConfig> {
    let header = MbtxFrontMatter::from_file(file)?;
    let registry = RegistryClient::configured(user_log);
    resolve_mbtx_config(header, &registry)
}

pub(super) fn resolve_mbtx_config(
    header: MbtxFrontMatter,
    registry: &impl Registry,
) -> anyhow::Result<FrontMatterConfig> {
    let mut deps = IndexMap::new();
    let mut module_versions: IndexMap<String, (String, &SourceLocation)> = IndexMap::new();
    let mut imports = header.imports;

    for import in &mut imports {
        let (Import::Simple(path) | Import::Alias { path, .. }) = import;
        let location = &path
            .source
            .as_ref()
            .expect("script imports have a source")
            .location;
        let (module, version, package) =
            split_mbtx_import_path(&path.text, registry).map_err(|err| {
                // Unversioned paths can fail because the local registry is unavailable.
                if path.text.contains('@') {
                    import_error(location, &path.text, format!("{err:#}")).into()
                } else {
                    err
                }
            })?;

        match module_versions.entry(module.clone()) {
            indexmap::map::Entry::Occupied(existing) if existing.get().0 != version => {
                let (first_version, first) = existing.get();
                let mut error = import_error(
                    location,
                    &path.text,
                    format!(
                        "multiple versions specified for module '{module}': '{first_version}' and '{version}'"
                    ),
                );
                error.declarations.push((
                    ManifestFieldLabel::Key(module),
                    first.span.clone().expect("script imports have a path span"),
                ));
                return Err(error.into());
            }
            indexmap::map::Entry::Vacant(entry) => {
                entry.insert((version, location));
            }
            _ => {}
        }

        path.text = package;
    }

    for (module, (version, location)) in module_versions {
        if module == MOONBITLANG_CORE {
            continue;
        }
        let version = SourceDependencyInfo::from_str(&version).map_err(|err| {
            import_error(
                location,
                &module,
                format!("invalid version '{version}' for module '{module}': {err}"),
            )
        })?;
        deps.insert(module, version);
    }

    Ok(FrontMatterConfig {
        deps,
        imports,
        warn_list: header.warn_list,
    })
}

fn split_mbtx_import_path(
    path: &str,
    registry: &impl Registry,
) -> anyhow::Result<(String, String, String)> {
    if path.starts_with(&format!("{MOONBITLANG_CORE}@")) {
        anyhow::bail!("moonbitlang/core imports must not specify a version");
    }

    if path.contains('@') {
        let parsed = registry_path::parse_module_at_version_path(path).with_context(|| {
            format!(
                "import path '{path}' must be in the form \
'username/module@version[/package/path]'"
            )
        })?;
        let full_path_without_version = parsed.full_path_without_version();
        return Ok((
            parsed.module.to_string(),
            parsed.version.expect("versioned path has a version"),
            full_path_without_version,
        ));
    }

    let (module, version, full_path_without_version) = registry
        .resolve_cached_unversioned_path(path)
        .with_context(|| {
            format!(
                "import path '{path}' must be in the form 'username/module[/package/path]'; \
if version is omitted, the module path must be resolvable from local registry index (run `moon update` if needed)"
            )
        })?;
    Ok((module.to_string(), version, full_path_without_version))
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, path::Path};

    use super::{FrontMatterConfig, read_mbtx_config, resolve_mbtx_config, split_mbtx_import_path};
    use mooncake::registry::{Registry, RegistryVersionInfo, VersionReader};
    use moonutil::{
        front_matter::MbtxFrontMatter, manifest::ManifestFieldError, module_name::ModuleName,
        package::Import, resolution::DEFAULT_VERSION, user_log::UserLog,
    };
    use semver::Version;

    struct FixtureRegistry {
        latest: BTreeMap<String, Version>,
    }

    impl FixtureRegistry {
        fn new(entries: impl IntoIterator<Item = (&'static str, &'static str)>) -> Self {
            Self {
                latest: entries
                    .into_iter()
                    .map(|(name, ver)| (name.to_owned(), Version::parse(ver).unwrap()))
                    .collect(),
            }
        }
    }

    struct UnusedReader;

    impl VersionReader for UnusedReader {
        async fn read_version(
            &self,
            _: &ModuleName,
            _: &Version,
        ) -> anyhow::Result<RegistryVersionInfo> {
            unreachable!("script import resolution does not fetch version metadata")
        }
    }

    impl Registry for FixtureRegistry {
        fn version_reader(&self) -> impl VersionReader + 'static {
            UnusedReader
        }

        fn version_info(&self, _: &ModuleName, _: &Version) -> anyhow::Result<RegistryVersionInfo> {
            unreachable!("script import resolution does not fetch version metadata")
        }

        fn cached_latest_version(&self, name: &ModuleName) -> anyhow::Result<Option<Version>> {
            Ok(self.latest.get(&name.to_string()).cloned())
        }

        fn query_latest_version(&self, _: &ModuleName, _: &UserLog) -> anyhow::Result<Version> {
            unreachable!("script import resolution must not refresh registry metadata")
        }
    }

    fn parse_imports_from_header(header: &str) -> anyhow::Result<FrontMatterConfig> {
        let registry = FixtureRegistry::new([]);
        let parsed = MbtxFrontMatter::parse(
            &format!("---\n{header}\n---\nfn main {{}}\n"),
            Path::new("script.mbtx"),
        )?;
        resolve_mbtx_config(parsed, &registry)
    }

    #[test]
    fn parse_mbtx_imports_from_delimited_front_matter() {
        let parsed = parse_imports_from_header(
            r#"import { "example/lib@1.2.3/first" @first }
permission(env: { "set": { "MODE": "embedded" } })
import { "example/lib@1.2.3/second" @second }"#,
        )
        .expect("front matter imports should resolve");
        assert_eq!(parsed.imports.len(), 2);
        assert_eq!(parsed.imports[0].get_path(), "example/lib/first");
        assert!(
            matches!(&parsed.imports[0], Import::Alias { alias: Some(alias), .. } if alias == "first")
        );
        assert_eq!(parsed.imports[1].get_path(), "example/lib/second");
        assert!(
            matches!(&parsed.imports[1], Import::Alias { alias: Some(alias), .. } if alias == "second")
        );
        assert_eq!(parsed.deps.len(), 1);
        assert!(parsed.deps.contains_key("example/lib"));
    }

    #[test]
    fn normalization_keeps_import_sources_and_the_parsed_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("script.mbtx");
        let source = "#!/usr/bin/env moonx\n---\nimport { \"example/lib@1.2.3/hidden\" @name }\n---\nfn main {}\n";
        std::fs::write(&path, source).unwrap();
        let (user_log, _) = UserLog::captured(log::LevelFilter::Error);
        let config = read_mbtx_config(&path, &user_log).unwrap();
        let import = &config.imports[0];
        assert_eq!(import.get_path(), "example/lib/hidden");
        let origin = import.path().source.as_ref().unwrap();
        assert_eq!(origin.location.file, path);
        assert_eq!(
            origin.location.source_text.as_deref().unwrap().as_str(),
            source
        );
        assert_eq!(
            &source[origin.location.span.as_ref().unwrap().bytes.clone()],
            r#""example/lib@1.2.3/hidden""#
        );
        assert_eq!(
            &source[origin.alias.as_ref().unwrap().bytes.clone()],
            "@name"
        );

        // The declaration retains the text that supplied its positions.
        std::fs::write(&path, "fn main {}\n").unwrap();
        std::fs::remove_file(&path).unwrap();
        let error =
            super::import_error(&origin.location, import.get_path(), "invalid import".into());
        let mut rendered = Vec::new();
        crate::execution::render_manifest_field_error(&error, false, &mut rendered).unwrap();
        let rendered = String::from_utf8(rendered).unwrap();
        assert!(rendered.contains("example/lib@1.2.3/hidden"), "{rendered}");
        assert!(rendered.contains("script.mbtx:3:10"), "{rendered}");
    }

    #[test]
    fn parse_mbtx_rejects_conditional_imports() {
        let error = parse_imports_from_header(
            r#"import { "example/first@1.0.0" } #cfg(target = "native") import { "example/second@1.0.0" @second }"#,
        )
        .err()
        .expect("conditional script imports must be rejected");
        let diagnostic = moonutil::manifest::ManifestFieldError::in_chain(&error).unwrap();
        assert_eq!(
            diagnostic.message,
            "Conditional imports are only supported in moon.pkg."
        );
    }

    #[test]
    fn split_mbtx_import_path_supports_module_package() {
        let registry = FixtureRegistry::new([]);
        let (module, version, package) =
            split_mbtx_import_path("path/module@0.4.38/package/path", &registry)
                .expect("module package import should parse");
        assert_eq!(module, "path/module");
        assert_eq!(version, "0.4.38");
        assert_eq!(package, "path/module/package/path");
    }

    #[test]
    fn split_mbtx_import_path_normalizes_relative_package_with_module_prefix() {
        let registry = FixtureRegistry::new([]);
        let (module, version, package) = split_mbtx_import_path("a/b@version/c/d/e", &registry)
            .expect("module package import should parse");
        assert_eq!(module, "a/b");
        assert_eq!(version, "version");
        assert_eq!(package, "a/b/c/d/e");
    }

    #[test]
    fn split_mbtx_import_path_supports_module_root() {
        let registry = FixtureRegistry::new([]);
        let (module, version, package) = split_mbtx_import_path("path/module@0.4.38", &registry)
            .expect("module root import should parse");
        assert_eq!(module, "path/module");
        assert_eq!(version, "0.4.38");
        assert_eq!(package, "path/module");
    }

    #[test]
    fn split_mbtx_import_path_rejects_three_segment_module_with_version() {
        let registry = FixtureRegistry::new([]);
        assert!(split_mbtx_import_path("moonbitlang/x/fs@0.4.39/path", &registry).is_err());
    }

    #[test]
    fn split_mbtx_import_path_supports_core_without_version() {
        let registry = FixtureRegistry::new([]);
        let (module, version, package) = split_mbtx_import_path("moonbitlang/core/env", &registry)
            .expect("core import without version should parse");
        assert_eq!(module, "moonbitlang/core");
        assert_eq!(version, DEFAULT_VERSION.to_string());
        assert_eq!(package, "moonbitlang/core/env");
    }

    #[test]
    fn resolves_unversioned_imports_from_fixture_registry() {
        let registry = FixtureRegistry::new([("moonbitlang/x", "0.4.39")]);
        let header = MbtxFrontMatter::parse(
            "---\nimport { \"moonbitlang/x/fs\" @xfs }\n---\nfn main {}\n",
            Path::new("script.mbtx"),
        )
        .unwrap();
        let config = resolve_mbtx_config(header, &registry).unwrap();
        assert_eq!(config.imports.len(), 1);
        assert_eq!(config.imports[0].get_path(), "moonbitlang/x/fs");
        assert!(matches!(
            &config.imports[0],
            Import::Alias { alias: Some(alias), .. } if alias == "xfs"
        ));
        assert_eq!(
            config
                .deps
                .get("moonbitlang/x")
                .unwrap()
                .version()
                .unwrap()
                .to_string(),
            "0.4.39"
        );
    }

    #[test]
    fn conflicting_versions_preserve_both_source_locations() {
        let registry = FixtureRegistry::new([]);
        let source = "---\nimport {\n  \"example/lib@1.0.0/a\",\n  \"example/lib@2.0.0/b\",\n}\n---\nfn main {}\n";
        let header = MbtxFrontMatter::parse(source, Path::new("script.mbtx")).unwrap();
        let error = match resolve_mbtx_config(header, &registry) {
            Ok(_) => panic!("conflicting versions should fail"),
            Err(error) => error,
        };
        let diagnostic = ManifestFieldError::in_chain(&error).unwrap();
        assert!(
            diagnostic
                .message
                .contains("multiple versions specified for module 'example/lib'"),
            "{}",
            diagnostic.message
        );
        let locations: Vec<_> = diagnostic.locations().collect();
        assert_eq!(locations.len(), 2);
        assert_eq!(locations[0].1.start.line, 4);
        assert_eq!(locations[1].1.start.line, 3);
    }

    #[test]
    fn parse_mbtx_imports_supports_block_syntax_and_alias() {
        let input = r#"import {
  "moonbitlang/x@0.4.38/stack" @xstack,
  "moonbitlang/x@0.4.38/queue",
}"#;
        let imports = parse_imports_from_header(input).expect("import should decode");
        assert_eq!(imports.imports.len(), 2);
        assert_eq!(imports.imports[0].get_path(), "moonbitlang/x/stack");
        assert_eq!(imports.imports[1].get_path(), "moonbitlang/x/queue");
        assert!(imports.deps.contains_key("moonbitlang/x"));
        assert!(matches!(
            &imports.imports[0],
            Import::Alias {
                alias: Some(alias),
                ..
            } if alias == "xstack"
        ));
    }

    #[test]
    fn parse_mbtx_imports_supports_top_level_package_path() {
        let parsed = parse_imports_from_header("import { \"path/module@0.4.38/path/to/pkg\" }")
            .expect("value should parse");
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].get_path(), "path/module/path/to/pkg");
        assert!(parsed.deps.contains_key("path/module"));
    }

    #[test]
    fn parse_mbtx_imports_allow_core_without_version() {
        let parsed = parse_imports_from_header("import { \"moonbitlang/core/env\" }")
            .expect("core import should parse");
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].get_path(), "moonbitlang/core/env");
        assert!(parsed.deps.is_empty());
    }

    #[test]
    fn parse_mbtx_imports_reject_core_with_version() {
        let err = match parse_imports_from_header("import { \"moonbitlang/core@0.1.0/env\" }") {
            Ok(_) => panic!("core import with version should fail"),
            Err(err) => err,
        };
        assert!(
            err.to_string()
                .contains("moonbitlang/core imports must not specify a version")
        );
    }

    #[test]
    fn parse_mbtx_imports_allow_corexx_with_version() {
        let parsed = parse_imports_from_header("import { \"moonbitlang/corexx@0.1.0/env\" }")
            .expect("corexx import with version should parse");
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].get_path(), "moonbitlang/corexx/env");
        assert!(parsed.deps.contains_key("moonbitlang/corexx"));
    }
}
