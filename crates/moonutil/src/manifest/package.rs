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

//! Package manifest decoding, compatibility rules, and domain warnings.
//! The package module owns the data; this module owns how declarations become it.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::Context;
use serde::Deserialize;
use serde_json_lenient::{Map, Value};

use super::{ManifestFieldError, ManifestOptions, unknown_field_paths};
use crate::{
    diagnostic::ManifestFix,
    module::MoonModRule,
    moon_pkg,
    package::{
        BoolOrLink, Import, ImportPath, ImportSource, Link, MoonPkg, MoonPkgFormatterJSON,
        MoonPkgGenerate, MoonPkgJSON, PackageKind, PkgJSONImport, PkgJSONImportItem, PkgType,
        SupportedTargetsDeclKind, pkg_json_imports_to_imports,
    },
    source::{SourceLocation, SourceText, Span},
    supported_targets::resolve_supported_targets,
    target::TargetBackend,
};

mod checks;
mod deprecated_link;
mod is_main;
mod migration;
#[cfg(test)]
mod tests;

/// A warning found while decoding a package declaration.
/// Callers decide which manifests' warnings to display and how to report them.
#[derive(Debug)]
pub enum PackageManifestWarning {
    ShadowedLegacyManifest {
        root: PathBuf,
    },
    UnknownField {
        path: PathBuf,
        key: String,
    },
    DuplicateImport {
        package: String,
        kind: &'static str,
    },
    DeprecatedSyntax {
        message: String,
        /// Legacy JSON declarations have no source location or automatic fix.
        span: Option<Span>,
        source_text: Option<Arc<SourceText>>,
        warn_list: String,
        fix: Option<ManifestFix>,
    },
}

impl std::fmt::Display for PackageManifestWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ShadowedLegacyManifest { root } => write!(
                f,
                "Both moon.pkg.json and moon.pkg exist at package root '{}', using the new format moon.pkg. Please remove the deprecated moon.pkg.json.",
                root.display()
            ),
            Self::UnknownField { path, key } => write!(
                f,
                "Unknown configuration key `{key}` in `{}`.",
                path.display()
            ),
            Self::DuplicateImport { package, kind } => {
                write!(f, "Duplicate import of package `{package}` in `{kind}`.",)
            }
            Self::DeprecatedSyntax { message, .. } => f.write_str(message),
        }
    }
}

impl PackageManifestWarning {
    fn deprecated(message: String, span: Option<Span>, warn_list: Option<&str>) -> Self {
        Self::DeprecatedSyntax {
            message,
            span,
            source_text: None,
            warn_list: warn_list.unwrap_or_default().to_owned(),
            fix: None,
        }
    }
}

/// Parse a `moon.pkg` declaration without accessing the filesystem.
///
/// `path` identifies the source; it need not exist. Warnings are appended in
/// declaration-processing order, including those found before a later error.
pub fn parse_package(
    source: &str,
    path: &Path,
    warnings: &mut Vec<PackageManifestWarning>,
) -> anyhow::Result<MoonPkg> {
    Ok(parse_package_dsl(SourceText::shared(source), path, warnings)?.0)
}

/// Decode a legacy `moon.pkg.json`, retaining warnings even if decoding fails.
pub fn parse_package_json(
    source: &str,
    path: &Path,
    warnings: &mut Vec<PackageManifestWarning>,
) -> anyhow::Result<MoonPkg> {
    Ok(parse_package_json_with_supported_targets_decl(source, path, warnings)?.0)
}

pub(super) fn parse_package_json_with_supported_targets_decl(
    source: &str,
    path: &Path,
    warnings: &mut Vec<PackageManifestWarning>,
) -> anyhow::Result<(MoonPkg, SupportedTargetsDeclKind)> {
    let mut j: MoonPkgJSON = serde_json_lenient::from_str(source)
        .with_context(|| format!("Failed to parse {path:?}"))?;
    collect_removed_alert_list(&mut j.extra, None, j.warn_list.as_deref(), warnings);
    let mut unknown = j.consumed_unknown_fields();
    let mut package = convert_pkg_json_to_package_with_supported_targets_decl(j, path, warnings)?;
    for import in package
        .0
        .imports
        .iter_mut()
        .chain(&mut package.0.wbtest_imports)
        .chain(&mut package.0.test_imports)
    {
        let (Import::Simple(import_path)
        | Import::Alias {
            path: import_path, ..
        }) = import;
        import_path.source = Some(Arc::new(crate::package::ImportSource {
            location: crate::source::SourceLocation {
                file: path.to_owned(),
                span: None,
                source_text: None,
            },
            alias: None,
            import_all: None,
        }));
    }
    unknown.extend(package.0.unknown_fields());
    collect_unknown_fields(unknown, path, warnings);
    Ok(package)
}

pub(super) fn parse_package_dsl(
    source: Arc<SourceText>,
    path: &Path,
    warnings: &mut Vec<PackageManifestWarning>,
) -> anyhow::Result<(MoonPkg, SupportedTargetsDeclKind)> {
    let first_warning = warnings.len();
    let result = (|| {
        let text = source.as_str();
        let tokens = moon_pkg::tokenize(text, 0).map_err(|error| {
            ManifestFieldError::syntax(path, error.span, error.kind.to_string())
        })?;
        let syntax_error = |error: moon_pkg::ParseError| {
            ManifestFieldError::syntax(path, error.span().clone(), error.to_string())
        };
        let declarations = moon_pkg::parse_tokens(text, tokens).map_err(syntax_error)?;
        checks::check_declarations(&declarations, path)?;
        let dsl = moon_pkg::lower_declarations(text, declarations).map_err(syntax_error)?;
        convert_pkg_dsl_to_package_with_supported_targets_decl(&dsl, &source, path, warnings)
    })();
    // Attach the input even on failure: declarations and notices may outlive
    // this parse attempt, and a later read may see different file contents.
    for warning in &mut warnings[first_warning..] {
        if let PackageManifestWarning::DeprecatedSyntax { source_text, .. } = warning {
            *source_text = Some(Arc::clone(&source));
        }
    }
    result.map_err(|mut error: anyhow::Error| {
        if let Some(field) = error.downcast_mut::<ManifestFieldError>() {
            field.source_text = Some(source);
        }
        error
    })
}

impl BoolOrLink {
    fn into_link(self) -> Option<Link> {
        match self {
            Self::Bool(_) => None,
            Self::Link(link) => Some(*link),
        }
    }
}

fn option_key(dsl: &moon_pkg::Dsl, name: &str) -> Span {
    dsl.field_keys()
        .find_map(|(key, span)| (key == name).then(|| span.clone()))
        .expect("a decoded option has a written key")
}

/// Consume the removed key so its migration notice replaces the generic unknown-key warning.
fn collect_removed_alert_list(
    fields: &mut Map<String, Value>,
    dsl: Option<&moon_pkg::Dsl>,
    warn_list: Option<&str>,
    warnings: &mut Vec<PackageManifestWarning>,
) {
    if fields.remove("alert-list").is_some() {
        warnings.push(PackageManifestWarning::deprecated(
            r#"`alert-list` is no longer supported by Moon. Use `warnings` in `moon.pkg`, for example `warnings = "-alert_foo"` for `-foo`."#.into(),
            dsl.map(|dsl| option_key(dsl, "alert-list")),
            warn_list,
        ));
    }
}

fn collect_unknown_fields(
    fields: Vec<String>,
    path: &Path,
    warnings: &mut Vec<PackageManifestWarning>,
) {
    warnings.extend(
        fields
            .into_iter()
            .map(|key| PackageManifestWarning::UnknownField {
                path: path.to_owned(),
                key,
            }),
    );
}

impl MoonPkgJSON {
    /// Diagnostics for fields that the JSON-to-package conversion consumes.
    fn consumed_unknown_fields(&self) -> Vec<String> {
        let mut unknown: Vec<_> = unknown_field_paths(&self.extra, "").collect();
        if let Some(formatter) = &self.formatter {
            unknown.extend(unknown_field_paths(&formatter.extra, "formatter"));
        }
        if let Some(pkgtype) = &self.pkgtype {
            unknown.extend(unknown_field_paths(&pkgtype.extra, "pkgtype"));
        }
        for (name, imports) in [
            ("import", &self.import),
            ("wbtest-import", &self.wbtest_import),
            ("test-import", &self.test_import),
        ] {
            if let Some(imports) = imports {
                unknown.extend(imports.unknown_fields(name));
            }
        }
        unknown
    }
}

impl PkgJSONImport {
    fn unknown_fields(&self, prefix: &str) -> Vec<String> {
        let mut unknown = Vec::new();
        if let Self::List(imports) = self {
            for (index, import) in imports.iter().enumerate() {
                if let PkgJSONImportItem::Object { extra, .. } = import {
                    unknown.extend(unknown_field_paths(extra, &format!("{prefix}[{index}]")));
                }
            }
        }
        unknown
    }
}

impl Link {
    // TODO(1.0): Remove backend exports fields and their lowering after the
    // deprecation window; exports then belong to source-level #export_name.
    fn collect_deprecated_exports(
        &self,
        dsl: Option<&moon_pkg::Dsl>,
        warn_list: Option<&str>,
        warnings: &mut Vec<PackageManifestWarning>,
    ) {
        for (backend, exports) in [
            (
                "wasm",
                self.wasm.as_ref().and_then(|cfg| cfg.exports.as_ref()),
            ),
            (
                "wasm-gc",
                self.wasm_gc.as_ref().and_then(|cfg| cfg.exports.as_ref()),
            ),
            ("js", self.js.as_ref().and_then(|cfg| cfg.exports.as_ref())),
            (
                "native",
                self.native.as_ref().and_then(|cfg| cfg.exports.as_ref()),
            ),
        ] {
            if exports.is_some() {
                warnings.push(PackageManifestWarning::deprecated(
                    format!("`link.{backend}.exports` is deprecated; use `#export_name` attributes in MoonBit source instead."),
                    dsl.and_then(|dsl| dsl.link_exports.get(backend)).cloned(),
                    warn_list,
                ));
            }
        }
    }
}

impl MoonPkg {
    /// Nested configuration is shared by the JSON and DSL package decoders.
    fn unknown_fields(&self) -> Vec<String> {
        let mut unknown = Vec::new();
        if let Some(link) = &self.link {
            unknown.extend(unknown_field_paths(&link.extra, "link"));
            if let Some(native) = &link.native {
                unknown.extend(unknown_field_paths(&native.extra, "link.native"));
            }
            if let Some(js) = &link.js {
                unknown.extend(unknown_field_paths(&js.extra, "link.js"));
            }
            if let Some(wasm) = &link.wasm {
                unknown.extend(unknown_field_paths(&wasm.extra, "link.wasm"));
                if let Some(memory) = &wasm.import_memory {
                    unknown.extend(unknown_field_paths(
                        &memory.extra,
                        "link.wasm.import-memory",
                    ));
                }
                if let Some(limits) = &wasm.memory_limits {
                    unknown.extend(unknown_field_paths(
                        &limits.extra,
                        "link.wasm.memory-limits",
                    ));
                }
            }
            if let Some(wasm_gc) = &link.wasm_gc {
                unknown.extend(unknown_field_paths(&wasm_gc.extra, "link.wasm-gc"));
                if let Some(memory) = &wasm_gc.import_memory {
                    unknown.extend(unknown_field_paths(
                        &memory.extra,
                        "link.wasm-gc.import-memory",
                    ));
                }
                if let Some(limits) = &wasm_gc.memory_limits {
                    unknown.extend(unknown_field_paths(
                        &limits.extra,
                        "link.wasm-gc.memory-limits",
                    ));
                }
            }
        }
        if let Some(virtual_pkg) = &self.virtual_pkg {
            unknown.extend(unknown_field_paths(&virtual_pkg.extra, "virtual"));
        }
        for (index, rule) in self.local_rules.iter().flatten().enumerate() {
            unknown.extend(unknown_field_paths(&rule.extra, &format!("rule[{index}]")));
        }
        for (index, generate) in self.pre_build.iter().flatten().enumerate() {
            let (MoonPkgGenerate::Direct { extra, .. } | MoonPkgGenerate::Rule { extra, .. }) =
                generate;
            unknown.extend(unknown_field_paths(extra, &format!("pre-build[{index}]")));
        }
        unknown
    }
}

impl Import {
    // TODO: Remove import-all support after the deprecation window.
    pub fn deprecated_import_all_warning(&self) -> Option<(String, Option<Span>)> {
        if let Self::Alias {
            path,
            alias,
            import_all,
            ..
        } = self
            && (*import_all || alias.as_deref() == Some("*"))
        {
            // Compatibility options can spell import-all as the alias "*".
            let span = path.source.as_ref().and_then(|source| {
                source
                    .import_all
                    .as_ref()
                    .or(source.alias.as_ref())
                    .cloned()
            });
            Some((
                format!(
                    "Importing all symbols from `{}` with `*` is deprecated. Use qualified names or explicit `using` declarations.",
                    path.text
                ),
                span,
            ))
        } else {
            None
        }
    }
}

/// Imports collected in source order before duplicate-item warnings are emitted.
#[derive(Default)]
struct PackageImports {
    regular: Vec<Import>,
    whitebox: Vec<Import>,
    blackbox: Vec<Import>,
}

impl PackageImports {
    fn collect_warnings(
        &self,
        warn_list: Option<&str>,
        warnings: &mut Vec<PackageManifestWarning>,
    ) {
        collect_import_warnings(&self.regular, "import", warn_list, warnings);
        collect_import_warnings(&self.whitebox, "wbtest-import", warn_list, warnings);
        collect_import_warnings(&self.blackbox, "test-import", warn_list, warnings);
    }

    fn get_mut(&mut self, key: &str) -> Option<&mut Vec<Import>> {
        match key {
            "import" => Some(&mut self.regular),
            "wbtest-import" => Some(&mut self.whitebox),
            "test-import" => Some(&mut self.blackbox),
            _ => None,
        }
    }
}

fn collect_import_warnings(
    imports: &[Import],
    kind: &'static str,
    warn_list: Option<&str>,
    warnings: &mut Vec<PackageManifestWarning>,
) {
    let mut seen = HashSet::new();
    let mut warned = HashSet::new();
    for import in imports {
        if let Some((message, span)) = import.deprecated_import_all_warning() {
            warnings.push(PackageManifestWarning::deprecated(message, span, warn_list));
        }
        let path = import.get_path();
        for &backend in TargetBackend::all() {
            if import.supports_backend(backend)
                && !seen.insert((path, backend))
                && warned.insert(path)
            {
                warnings.push(PackageManifestWarning::DuplicateImport {
                    package: path.to_owned(),
                    kind,
                });
            }
        }
    }
}

/// Project the checked declarations into the fields consumed by the package decoder.
fn normalize_pkg_dsl(
    dsl: &moon_pkg::Dsl,
    source: &Arc<SourceText>,
    path: &Path,
    warnings: &mut Vec<PackageManifestWarning>,
) -> anyhow::Result<(Map<String, Value>, PackageImports)> {
    let mut map = serde_json_lenient::Map::new();
    let mut imports = PackageImports::default();
    for (key, value) in dsl.iter() {
        if let Some(imports) = imports.get_mut(key) {
            imports.extend(serde_json_lenient::from_value::<Vec<Import>>(
                value.clone(),
            )?);
            continue;
        }
        if checks::is_repeatable_setting(key) {
            match map
                .entry(key.to_string())
                .or_insert_with(|| Value::Array(Vec::new()))
            {
                Value::Array(values) => values.push(value.clone()),
                _ => unreachable!("duplicate key should be initialized as array"),
            }
            continue;
        }
        if key == "supported_targets" && !value.is_string() {
            return Err(ManifestFieldError::invalid_type(path, dsl, key, "a string").into());
        }
        map.insert(key.to_owned(), value.clone());
    }
    // `virtual(implement: ...)` names the virtual package this package
    // implements; any other `virtual(...)` declares this package as virtual.
    if let Some(Value::Object(args)) = map.get_mut("virtual")
        && let Some(target) = args.remove("implement")
    {
        debug_assert!(
            args.is_empty(),
            "declaration checks exclude other arguments"
        );
        map.remove("virtual");
        map.insert(String::from("implement"), target);
    }
    if let Some(options) = map.remove("options") {
        let options = Map::<String, Value>::deserialize(options)
            .map_err(|_| ManifestFieldError::invalid_type(path, dsl, "options", "an object"))?;
        for (k, v) in options {
            if let Some(imports) = imports.get_mut(checks::setting_name(&k)) {
                let expected = match &v {
                    Value::Array(_) => {
                        r#"expected package path strings or import objects such as `{"path": "example/lib", "alias": "lib"}`"#
                    }
                    Value::Object(_) => "expected a string alias for each package path",
                    _ => {
                        "expected an array of imports or an object mapping package paths to aliases"
                    }
                };
                let value = Option::<PkgJSONImport>::deserialize(v).map_err(|_| {
                    ManifestFieldError::at_package_field(
                        path,
                        dsl,
                        &k,
                        format!("invalid `{k}` in `options`: {expected}"),
                    )
                })?;
                if let Some(value) = &value {
                    collect_unknown_fields(value.unknown_fields(&k), path, warnings);
                }
                *imports = pkg_json_imports_to_imports(value);
            } else {
                map.insert(k, v);
            }
        }
    }
    // Both import decoders preserve item order. Pair occurrences before backend selection
    // so identical paths in separate #cfg blocks keep distinct locations.
    for (name, group) in [
        ("import", &mut imports.regular),
        ("wbtest-import", &mut imports.whitebox),
        ("test-import", &mut imports.blackbox),
    ] {
        if group.is_empty() {
            continue;
        }
        let mut spans = dsl
            .field_locations
            .iter()
            .filter(|field| checks::setting_name(&field.name) == name)
            .flat_map(|field| &field.imports);
        for import in group {
            let (Import::Simple(import_path)
            | Import::Alias {
                path: import_path, ..
            }) = import;
            let spans = spans.next().expect("each DSL import has a path token");
            import_path.source = Some(Arc::new(crate::package::ImportSource {
                location: crate::source::SourceLocation {
                    file: path.to_owned(),
                    span: Some(spans.path.clone()),
                    source_text: Some(Arc::clone(source)),
                },
                alias: spans.alias.clone(),
                import_all: spans.import_all.clone(),
            }));
        }
        debug_assert!(spans.next().is_none());
    }
    Ok((map, imports))
}

impl ManifestOptions {
    /// Declaration checking already established which spelling supplied this setting.
    fn package_field_spelling<'a>(&self, name: &'a str) -> &'a str {
        checks::ALIASES
            .iter()
            .find_map(|&(alias, setting)| {
                (setting == name && self.fields.contains_key(alias)).then_some(alias)
            })
            .unwrap_or(name)
    }

    fn read_package_list<T: serde::de::DeserializeOwned>(
        &mut self,
        name: &str,
        expected: &str,
        path: &Path,
        dsl: &moon_pkg::Dsl,
    ) -> Result<Option<Vec<T>>, ManifestFieldError> {
        let spelling = self.package_field_spelling(name);
        let values = match self.fields.remove(spelling) {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::Array(values)) => values,
            Some(_) => {
                return Err(ManifestFieldError::invalid_type(
                    path, dsl, spelling, expected,
                ));
            }
        };
        values
            .into_iter()
            .enumerate()
            .map(|(index, value)| {
                T::deserialize(value).map_err(|error| {
                    ManifestFieldError::at_package_declaration(
                        path,
                        dsl,
                        spelling,
                        index,
                        format!("invalid `{spelling}`: {error}"),
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }

    fn read_located_package_field<T: serde::de::DeserializeOwned>(
        &mut self,
        name: &str,
        expected: &str,
        path: &Path,
        dsl: &moon_pkg::Dsl,
    ) -> Result<Option<T>, ManifestFieldError> {
        let spelling = self.package_field_spelling(name);
        self.read(spelling, None)
            .map_err(|_| ManifestFieldError::invalid_type(path, dsl, spelling, expected))
    }

    fn read_package_object<T: serde::de::DeserializeOwned>(
        &mut self,
        name: &str,
        path: &Path,
        dsl: &moon_pkg::Dsl,
    ) -> Result<Option<T>, ManifestFieldError> {
        let spelling = self.package_field_spelling(name);
        match self.fields.remove(spelling) {
            None | Some(Value::Null) => Ok(None),
            Some(value @ Value::Object(_)) => T::deserialize(value).map(Some).map_err(|error| {
                ManifestFieldError::at_package_field(
                    path,
                    dsl,
                    spelling,
                    format!("invalid `{spelling}`: {error}"),
                )
            }),
            Some(_) => Err(ManifestFieldError::invalid_type(
                path,
                dsl,
                spelling,
                "an object",
            )),
        }
    }
}

impl ManifestFieldError {
    fn syntax(path: &Path, span: crate::source::Span, message: String) -> Self {
        Self {
            error_code: crate::diagnostic::INVALID_MOON_PKG_CONFIG,
            message,
            path: path.into(),
            source_text: None,
            declarations: vec![(super::ManifestFieldLabel::Syntax, span)],
        }
    }

    fn pkgtype_conflict(
        kind: PackageKind,
        flag: &str,
        value: bool,
        fields: &[moon_pkg::FieldLocation],
        path: &Path,
    ) -> Self {
        use super::ManifestFieldLabel::Key;

        let setting = checks::setting_name(flag);
        Self {
            error_code: crate::diagnostic::INVALID_MOON_PKG_CONFIG,
            message: format!(
                "`pkgtype(kind: \"{}\")` conflicts with `{flag}: {value}`",
                kind.as_str()
            ),
            path: path.to_owned(),
            source_text: None,
            declarations: fields
                .iter()
                .filter(|field| {
                    field.name == "pkgtype" || checks::setting_name(&field.name) == setting
                })
                .map(|field| (Key(field.name.clone()), field.key.clone()))
                .collect(),
        }
    }

    fn invalid_type(path: &Path, dsl: &moon_pkg::Dsl, spelling: &str, expected: &str) -> Self {
        Self::at_package_field(
            path,
            dsl,
            spelling,
            format!("`{spelling}` must be {expected}"),
        )
    }

    /// Look up the written spelling after declaration checks have established uniqueness.
    fn at_package_field(path: &Path, dsl: &moon_pkg::Dsl, spelling: &str, message: String) -> Self {
        Self::at_package_declaration(path, dsl, spelling, 0, message)
    }

    fn at_package_declaration(
        path: &Path,
        dsl: &moon_pkg::Dsl,
        spelling: &str,
        index: usize,
        message: String,
    ) -> Self {
        use super::ManifestFieldLabel::{Key, Value};

        // Repeated declarations have one location per item. An option array has one for the whole value.
        let declarations = dsl
            .field_locations
            .iter()
            .filter(|field| field.name == spelling)
            .take(index + 1)
            .last()
            .map(|field| match &field.value {
                Some(span) => (Value(field.name.clone()), span.clone()),
                None => (Key(field.name.clone()), field.key.clone()),
            })
            .into_iter()
            .collect();
        Self {
            error_code: crate::diagnostic::INVALID_MOON_PKG_CONFIG,
            message,
            path: path.into(),
            source_text: None,
            declarations,
        }
    }
}

fn convert_pkg_dsl_to_package_with_supported_targets_decl(
    dsl: &moon_pkg::Dsl,
    source: &Arc<SourceText>,
    path: &Path,
    warnings: &mut Vec<PackageManifestWarning>,
) -> anyhow::Result<(MoonPkg, SupportedTargetsDeclKind)> {
    let (map, imports) = normalize_pkg_dsl(dsl, source, path, warnings)?;
    let mut options = ManifestOptions {
        fields: map,
        manifest: "moon.pkg",
    };
    // Keep explicit declarations until their conflicts have been checked.
    let experimental =
        options.read_located_package_field("experimental", "a boolean", path, dsl)?;
    let allow_experimental_packages = options.read_located_package_field(
        "allow_experimental_packages",
        "a boolean or an array of package names",
        path,
        dsl,
    )?;
    let is_main = options.read_located_package_field("is_main", "a boolean", path, dsl)?;
    let pkgtype: Option<PkgType> = options.read_package_object("pkgtype", path, dsl)?;
    let link = if matches!(options.fields.get("link"), Some(Value::Object(_))) {
        options
            .read_package_object("link", path, dsl)?
            .map(BoolOrLink::Link)
    } else {
        options
            .read_located_package_field("link", "a boolean or an object", path, dsl)?
            .map(BoolOrLink::Bool)
    };
    let formatter: Option<MoonPkgFormatterJSON> =
        options.read_package_object("formatter", path, dsl)?;
    let spelling = options.package_field_spelling("warn_list");
    let warn_list = options
        .read::<String>(spelling, None)
        .map_err(|_| ManifestFieldError::invalid_type(path, dsl, spelling, "a string"))?
        .filter(|list| spelling != "warnings" || !list.is_empty());
    for field in &dsl.field_locations {
        if field.removal.is_none() {
            continue;
        }
        let replacement = match field.name.as_str() {
            "warn-list" => "warnings = \"...\"",
            "supported-targets" => "supported_targets = \"...\"",
            "formatter" => "formatter(...)",
            "import" => "import { ... }",
            "test-import" => "import { ... } for \"test\"",
            "wbtest-import" => "import { ... } for \"wbtest\"",
            _ => continue,
        };
        warnings.push(PackageManifestWarning::deprecated(
            format!("`{}` in `options(...)` is deprecated. Use `{replacement}` at the top level instead.", field.name),
            Some(field.key.clone()),
            warn_list.as_deref(),
        ));
    }
    let proof_enabled =
        options.read_located_package_field("proof_enabled", "a boolean", path, dsl)?;
    let targets = options.read_package_object("targets", path, dsl)?;
    let pre_build = options.read_package_list("pre_build", "an array", path, dsl)?;
    let local_rules: Option<Vec<MoonModRule>> = options.read_package_list(
        "rule",
        r#"an array in `options`, e.g. `[{"name": "gen", "command": "generate"}]`"#,
        path,
        dsl,
    )?;
    let supported_targets_spelling = options.package_field_spelling("supported_targets");
    let supported_targets = options
        .read(supported_targets_spelling, None)
        .map_err(|_| {
            ManifestFieldError::invalid_type(
                path,
                dsl,
                supported_targets_spelling,
                "a backend expression string or an array of backend names",
            )
        })?;
    let native_stub =
        options.read_located_package_field("native_stub", "an array of file paths", path, dsl)?;
    let virtual_pkg = options.read_package_object("virtual_pkg", path, dsl)?;
    let mut implement: Option<ImportPath> =
        options.read_located_package_field("implement", "a string", path, dsl)?;
    let mut overrides: Option<Vec<ImportPath>> =
        options.read_located_package_field("overrides", "an array of package names", path, dsl)?;
    let reference = |span: &Span| {
        Arc::new(ImportSource {
            location: SourceLocation {
                file: path.to_owned(),
                span: Some(span.clone()),
                source_text: Some(Arc::clone(source)),
            },
            alias: None,
            import_all: None,
        })
    };
    for field in &dsl.field_locations {
        match field.name.as_str() {
            "implement" => {
                if let (Some(target), Some(span)) = (&mut implement, &field.value) {
                    target.source = Some(reference(span));
                }
            }
            "overrides" => {
                // Match by occurrence. The same path can be overridden twice.
                for (target, spans) in overrides.iter_mut().flatten().zip(&field.imports) {
                    target.source = Some(reference(&spans.path));
                }
            }
            _ => {}
        }
    }
    let max_concurrent_tests = options.read_located_package_field(
        "max_concurrent_tests",
        "an unsigned 32-bit integer",
        path,
        dsl,
    )?;
    let spelling = options.package_field_spelling("regex_backend");
    let regex_backend = options.read(spelling, None).map_err(|error| {
        ManifestFieldError::at_package_field(
            path,
            dsl,
            spelling,
            format!("invalid `{spelling}`: {}", error.root_cause()),
        )
    })?;
    collect_removed_alert_list(
        &mut options.fields,
        Some(dsl),
        warn_list.as_deref(),
        warnings,
    );
    let mut unknown: Vec<_> = unknown_field_paths(&options.fields, "").collect();
    if let Some(formatter) = &formatter {
        unknown.extend(unknown_field_paths(&formatter.extra, "formatter"));
    }
    if let Some(pkgtype) = &pkgtype {
        unknown.extend(unknown_field_paths(&pkgtype.extra, "pkgtype"));
    }
    collect_unknown_fields(unknown, path, warnings);
    imports.collect_warnings(warn_list.as_deref(), warnings);
    let (is_main, force_link) = resolve_package_kind(
        pkgtype.as_ref(),
        is_main,
        link.as_ref(),
        &dsl.field_locations,
        path,
        |migration| {
            warnings.push(migration.warning(dsl, source.as_str(), warn_list.as_deref())?);
            Ok(())
        },
    )?;
    let (supported_targets, supported_targets_decl_kind) =
        resolve_supported_targets(supported_targets.as_ref()).map_err(|error| {
            ManifestFieldError::at_package_field(
                path,
                dsl,
                supported_targets_spelling,
                error.to_string(),
            )
        })?;
    validate_local_rules(local_rules.as_deref().unwrap_or_default()).map_err(|error| {
        // Successfully decoded rules each have a written name, in declaration order.
        ManifestFieldError {
            error_code: crate::diagnostic::INVALID_MOON_PKG_CONFIG,
            message: format!("Duplicate rule name `{}`", error.name),
            path: path.into(),
            source_text: None,
            declarations: [error.duplicate, error.first]
                .map(|index| {
                    (
                        super::ManifestFieldLabel::Value("name".into()),
                        dsl.rule_names[index].clone(),
                    )
                })
                .into(),
        }
    })?;

    let package = MoonPkg {
        experimental: experimental.unwrap_or(false),
        allow_experimental_packages,
        is_main,
        force_link,
        sub_package: None,
        imports: imports.regular,
        wbtest_imports: imports.whitebox,
        test_imports: imports.blackbox,
        formatter: formatter.unwrap_or_default().into(),
        link: link.and_then(BoolOrLink::into_link),
        warn_list,
        proof_enabled: proof_enabled.unwrap_or(false),
        targets,
        pre_build,
        supported_targets,
        native_stub,
        virtual_pkg,
        implement,
        overrides,
        max_concurrent_tests,
        regex_backend,
        local_rules,
    };
    collect_unknown_fields(package.unknown_fields(), path, warnings);
    if let Some(link) = &package.link {
        link.collect_deprecated_exports(Some(dsl), package.warn_list.as_deref(), warnings);
    }
    Ok((package, supported_targets_decl_kind))
}

fn convert_pkg_json_to_package_with_supported_targets_decl(
    j: MoonPkgJSON,
    path: &Path,
    warnings: &mut Vec<PackageManifestWarning>,
) -> anyhow::Result<(MoonPkg, SupportedTargetsDeclKind)> {
    let imports = PackageImports {
        regular: pkg_json_imports_to_imports(j.import),
        whitebox: pkg_json_imports_to_imports(j.wbtest_import),
        blackbox: pkg_json_imports_to_imports(j.test_import),
    };
    imports.collect_warnings(j.warn_list.as_deref(), warnings);

    let (is_main, force_link) = resolve_package_kind(
        j.pkgtype.as_ref(),
        j.is_main,
        j.link.as_ref(),
        &[],
        path,
        |migration| {
            warnings.push(PackageManifestWarning::deprecated(
                migration.message,
                None,
                j.warn_list.as_deref(),
            ));
            Ok(())
        },
    )?;
    let (supported_backends, supported_targets_decl_kind) =
        resolve_supported_targets(j.supported_targets.as_ref())?;
    validate_local_rules(j.rule.as_deref().unwrap_or_default())?;

    let result = MoonPkg {
        experimental: j.experimental.unwrap_or(false),
        allow_experimental_packages: j.allow_experimental_packages,
        is_main,
        force_link,
        sub_package: None,
        imports: imports.regular,
        wbtest_imports: imports.whitebox,
        test_imports: imports.blackbox,
        formatter: j.formatter.unwrap_or_default().into(),
        link: j.link.and_then(BoolOrLink::into_link),
        warn_list: j.warn_list,
        proof_enabled: j.proof_enabled.unwrap_or(false),
        targets: j.targets,
        pre_build: j.pre_build,
        supported_targets: supported_backends,
        native_stub: j.native_stub,
        virtual_pkg: j.virtual_pkg,
        implement: j.implement.map(Into::into),
        overrides: j
            .overrides
            .map(|paths| paths.into_iter().map(Into::into).collect()),
        max_concurrent_tests: j.max_concurrent_tests,
        regex_backend: j.regex_backend,
        local_rules: j.rule,
    };
    if let Some(link) = &result.link {
        link.collect_deprecated_exports(None, result.warn_list.as_deref(), warnings);
    }
    Ok((result, supported_targets_decl_kind))
}

// TODO(1.0): Remove the is-main and boolean link compatibility paths after the
// deprecation window. Keep structured link configuration and pkgtype resolution.
fn resolve_package_kind(
    pkgtype: Option<&PkgType>,
    is_main: Option<bool>,
    link: Option<&BoolOrLink>,
    fields: &[moon_pkg::FieldLocation],
    path: &Path,
    mut collect_migration: impl FnMut(migration::Migration) -> anyhow::Result<()>,
) -> anyhow::Result<(bool, bool)> {
    let kind = pkgtype.map(|pkgtype| pkgtype.kind);
    let declares_main = is_main == Some(true);
    let (is_main, main_migration) = is_main::resolve(kind, is_main, fields, path)?;
    let (force_link, link_migration) = deprecated_link::resolve(kind, is_main, link, fields, path)?;
    // A true legacy flag declares a package kind, even if the two kinds agree.
    // Keep the more specific conflicts above and leave legacy JSON migration alone.
    let declares_link = matches!(link, Some(BoolOrLink::Bool(true)));
    let mut kind_fields = fields
        .iter()
        .filter(|field| match checks::setting_name(&field.name) {
            "pkgtype" => true,
            "is_main" => declares_main,
            "link" => declares_link,
            _ => false,
        });
    if let (Some(first), Some(repeated)) = (kind_fields.next(), kind_fields.next()) {
        let declarations = [repeated, first]
            .map(|field| {
                (
                    super::ManifestFieldLabel::Key(field.name.clone()),
                    field.key.clone(),
                )
            })
            .into();
        return Err(ManifestFieldError {
            error_code: crate::diagnostic::INVALID_MOON_PKG_CONFIG,
            message: "Duplicate key 'pkgtype'".into(),
            path: path.to_owned(),
            source_text: None,
            declarations,
        }
        .into());
    }
    for migration in [main_migration, link_migration].into_iter().flatten() {
        collect_migration(migration)?;
    }
    Ok((is_main, force_link))
}

#[derive(Debug, thiserror::Error)]
#[error("Duplicate rule name `{name}` found in moon.pkg.")]
struct DuplicateLocalRule {
    name: String,
    first: usize,
    duplicate: usize,
}

fn validate_local_rules(rules: &[MoonModRule]) -> Result<(), DuplicateLocalRule> {
    let mut names = HashMap::new();
    for (index, rule) in rules.iter().enumerate() {
        if let Some(first) = names.insert(rule.name.as_str(), index) {
            return Err(DuplicateLocalRule {
                name: rule.name.clone(),
                first,
                duplicate: index,
            });
        }
    }
    Ok(())
}
