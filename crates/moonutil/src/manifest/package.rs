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

//! Package manifest decoding, compatibility rules, and author diagnostics.
//! The package module owns the data; this module owns how declarations become it.

use std::{collections::HashSet, path::Path};

use anyhow::{Context, bail};
use serde::Deserialize;
use serde_json_lenient::{Map, Value};

use super::{ManifestFieldError, ManifestOptions, unknown_field_paths, warn_unknown_fields};
use crate::{
    diagnostic::DiagnosticReporter,
    module::MoonModRule,
    moon_pkg,
    package::{
        BoolOrLink, Import, ImportLocation, Link, MoonPkg, MoonPkgFormatterJSON, MoonPkgGenerate,
        MoonPkgJSON, PackageKind, PkgJSONImport, PkgJSONImportItem, PkgType,
        SupportedTargetsDeclKind, pkg_json_imports_to_imports,
    },
    supported_targets::resolve_supported_targets,
    target::TargetBackend,
    user_log::UserLog,
};

mod checks;
mod deprecated_link;
mod is_main;
mod migration;
#[cfg(test)]
mod tests;

/// Parse a `moon.pkg` declaration without accessing the filesystem.
///
/// `path` identifies the source in diagnostics; it need not exist.
/// Located warnings from project-owned manifests go to `reporter`. Other
/// author-facing messages use `user_log`, as for file loading.
pub fn parse_package(
    source: &str,
    path: &Path,
    is_project_owned: bool,
    user_log: &UserLog,
    reporter: &dyn DiagnosticReporter,
) -> anyhow::Result<MoonPkg> {
    Ok(parse_package_dsl(source, path, is_project_owned, user_log, reporter)?.0)
}

pub(super) fn read_package_from_json_with_supported_targets_decl(
    path: &Path,
    is_project_owned: bool,
    user_log: &UserLog,
) -> anyhow::Result<(MoonPkg, SupportedTargetsDeclKind)> {
    let contents = std::fs::read_to_string(path)?;
    let mut j: MoonPkgJSON = serde_json_lenient::from_str(&contents)
        .with_context(|| format!("Failed to parse {path:?}"))?;
    let mut unknown = if is_project_owned {
        warn_removed_alert_list(&mut j.extra, path, user_log);
        j.consumed_unknown_fields()
    } else {
        Vec::new()
    };
    let package = convert_pkg_json_to_package_with_supported_targets_decl(
        j,
        path,
        is_project_owned,
        user_log,
    )?;
    if is_project_owned {
        unknown.extend(package.0.unknown_fields());
        warn_unknown_fields(&unknown, path, user_log);
    }
    Ok(package)
}

/// Reads a moon.pkg from the given path.
pub(super) fn read_package_from_dsl_with_supported_targets_decl(
    path: &Path,
    is_project_owned: bool,
    user_log: &UserLog,
    reporter: &dyn DiagnosticReporter,
) -> anyhow::Result<(MoonPkg, SupportedTargetsDeclKind)> {
    let source = std::fs::read_to_string(path)?;
    parse_package_dsl(&source, path, is_project_owned, user_log, reporter)
}

fn parse_package_dsl(
    source: &str,
    path: &Path,
    is_project_owned: bool,
    user_log: &UserLog,
    reporter: &dyn DiagnosticReporter,
) -> anyhow::Result<(MoonPkg, SupportedTargetsDeclKind)> {
    let declarations = moon_pkg::parse_syntax(source)?;
    checks::check_declarations(&declarations, source, path)?;
    let dsl = moon_pkg::Dsl::from_syntax(source, declarations)?;
    convert_pkg_dsl_to_package_with_supported_targets_decl(
        dsl,
        source,
        path,
        is_project_owned,
        user_log,
        reporter,
    )
    .map_err(|mut error| {
        if let Some(field) = error.downcast_mut::<ManifestFieldError>() {
            field.source_text = Some(source.into());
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

/// Consume the removed key so its migration notice replaces the generic unknown-key warning.
fn warn_removed_alert_list(fields: &mut Map<String, Value>, path: &Path, user_log: &UserLog) {
    if fields.remove("alert-list").is_some() {
        user_log.warn(format!(
            "`alert-list` in `{}` is no longer supported by Moon. Use `warnings` in `moon.pkg`, for example `warnings = \"-alert_foo\"` for `-foo`.",
            path.display()
        ));
    }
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
    fn warn_deprecated_exports(&self, user_log: &UserLog) {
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
                user_log.warn(format!(
                    "`link.{backend}.exports` is deprecated; use `#export_name` attributes in MoonBit source instead."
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
    pub fn warn_deprecated_import_all(&self, user_log: &UserLog) {
        if let Self::Alias {
            path,
            alias,
            import_all,
            ..
        } = self
            && (*import_all || alias.as_deref() == Some("*"))
        {
            user_log.warn(format!(
                "Importing all symbols from `{}` with `*` is deprecated. Use qualified names or explicit `using` declarations.", path.text
            ));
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
    fn warn(&self, user_log: &UserLog) {
        warn_about_imports(&self.regular, "import", user_log);
        warn_about_imports(&self.whitebox, "wbtest-import", user_log);
        warn_about_imports(&self.blackbox, "test-import", user_log);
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

fn warn_about_imports(imports: &[Import], kind: &str, user_log: &UserLog) {
    let mut seen = HashSet::new();
    let mut warned = HashSet::new();
    for import in imports {
        import.warn_deprecated_import_all(user_log);
        let path = import.get_path();
        for &backend in TargetBackend::all() {
            if import.supports_backend(backend)
                && !seen.insert((path, backend))
                && warned.insert(path)
            {
                user_log.warn(format!("Duplicate import of package `{path}` in `{kind}`."));
            }
        }
    }
}

/// Project the checked declarations into the fields consumed by the package decoder.
fn normalize_pkg_dsl(
    dsl: &moon_pkg::Dsl,
    source: &str,
    path: &Path,
    is_project_owned: bool,
    user_log: &UserLog,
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
        map.insert(key.to_owned(), value.clone());
    }
    // `virtual(implement: ...)` names the virtual package this package
    // implements; any other `virtual(...)` declares this package as virtual.
    if let Some(Value::Object(args)) = map.get_mut("virtual")
        && let Some(target) = args.remove("implement")
    {
        if !args.is_empty() {
            bail!("`virtual(implement: ...)` cannot take other arguments in moon.pkg.");
        }
        map.remove("virtual");
        map.insert(String::from("implement"), target);
    }
    if let Some(options) = map.remove("options") {
        let options = Map::<String, Value>::deserialize(options)
            .context("`options` in moon.pkg must be an object")?;
        for (k, v) in options {
            if let Some(imports) = imports.get_mut(checks::setting_name(&k)) {
                let value = Option::<PkgJSONImport>::deserialize(v)?;
                if is_project_owned && let Some(value) = &value {
                    warn_unknown_fields(&value.unknown_fields(&k), path, user_log);
                }
                *imports = pkg_json_imports_to_imports(value);
            } else {
                map.insert(k, v);
            }
        }
    }
    if is_project_owned && map.contains_key("supported-targets") {
        user_log.warn("`options(\"supported-targets\": ...)` in `moon.pkg` is deprecated. Please use `supported_targets = ...` instead.");
    }
    if let Some(value) = map.remove("dev_build") {
        map.insert(String::from("pre_build"), value);
    }
    // Both import decoders preserve item order. Pair occurrences before backend selection
    // so identical paths in separate #cfg blocks keep distinct locations.
    let mut import_source = None;
    for (name, group) in [
        ("import", &mut imports.regular),
        ("wbtest-import", &mut imports.whitebox),
        ("test-import", &mut imports.blackbox),
    ] {
        if group.is_empty() {
            continue;
        }
        let source = import_source.get_or_insert_with(|| std::sync::Arc::<str>::from(source));
        let mut spans = dsl
            .field_locations
            .iter()
            .filter(|field| checks::setting_name(&field.name) == name)
            .flat_map(|field| &field.import_paths);
        for import in group {
            let (Import::Simple(path) | Import::Alias { path, .. }) = import;
            path.location = Some(Box::new(ImportLocation {
                span: spans
                    .next()
                    .expect("each DSL import has a path token")
                    .clone(),
                source: std::sync::Arc::clone(source),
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

    fn read_package_field<T: serde::de::DeserializeOwned>(
        &mut self,
        name: &str,
    ) -> anyhow::Result<Option<T>> {
        let spelling = self.package_field_spelling(name);
        self.read(spelling, None)
    }
}

impl ManifestFieldError {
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
            declarations: fields
                .iter()
                .filter(|field| {
                    field.name == "pkgtype" || checks::setting_name(&field.name) == setting
                })
                .map(|field| (Key(field.name.clone()), field.key.clone()))
                .collect(),
            source_text: None,
        }
    }

    /// Look up the written spelling after declaration checks have established uniqueness.
    fn invalid_type(path: &Path, dsl: &moon_pkg::Dsl, spelling: &str, expected: &str) -> Self {
        use super::ManifestFieldLabel::{Key, Value};

        let declarations = dsl
            .field_locations
            .iter()
            .find(|field| field.name == spelling)
            .map(|field| match &field.value {
                Some(span) => (Value(field.name.clone()), span.clone()),
                None => (Key(field.name.clone()), field.key.clone()),
            })
            .into_iter()
            .collect();
        Self {
            error_code: crate::diagnostic::INVALID_MOON_PKG_CONFIG,
            message: format!("`{spelling}` must be {expected}"),
            path: path.into(),
            declarations,
            source_text: None,
        }
    }
}

fn convert_pkg_dsl_to_package_with_supported_targets_decl(
    dsl: moon_pkg::Dsl,
    source: &str,
    path: &Path,
    is_project_owned: bool,
    user_log: &UserLog,
    reporter: &dyn DiagnosticReporter,
) -> anyhow::Result<(MoonPkg, SupportedTargetsDeclKind)> {
    let (map, imports) = normalize_pkg_dsl(&dsl, source, path, is_project_owned, user_log)?;
    let mut options = ManifestOptions {
        fields: map,
        manifest: "moon.pkg",
    };
    // Keep explicit declarations until their conflicts have been checked.
    let experimental: Option<bool> = options.read("experimental", None)?;
    let allow_experimental_packages = options.read_package_field("allow_experimental_packages")?;
    let is_main = options.read_package_field("is_main")?;
    let pkgtype: Option<PkgType> = options.read("pkgtype", None)?;
    let link = options.read("link", None)?;
    let formatter: Option<MoonPkgFormatterJSON> = options.read("formatter", None)?;
    let spelling = options.package_field_spelling("warn_list");
    let warn_list = options
        .read::<String>(spelling, None)
        .map_err(|_| ManifestFieldError::invalid_type(path, &dsl, spelling, "a string"))?
        .filter(|list| spelling != "warnings" || !list.is_empty());
    // TODO: Remove recognition when moonc stops reading this deprecated option.
    // This does not restore Moon's removed test-import-all behavior.
    let legacy_test_import_all: Option<bool> = options.read("test-import-all", None)?;
    let proof_enabled: Option<bool> = options.read_package_field("proof_enabled")?;
    let targets = options.read("targets", None)?;
    let pre_build = options.read_package_field("pre_build")?;
    let local_rules: Option<Vec<MoonModRule>> = options.read("rule", None)?;
    let supported_targets = options.read_package_field("supported_targets")?;
    let native_stub = options.read_package_field("native_stub")?;
    let virtual_pkg = options.read_package_field("virtual_pkg")?;
    let implement = options.read("implement", None)?;
    let overrides = options.read("overrides", None)?;
    let max_concurrent_tests = options.read_package_field("max_concurrent_tests")?;
    let regex_backend = options.read_package_field("regex_backend")?;
    if is_project_owned {
        warn_removed_alert_list(&mut options.fields, path, user_log);
        let mut unknown: Vec<_> = unknown_field_paths(&options.fields, "").collect();
        if let Some(formatter) = &formatter {
            unknown.extend(unknown_field_paths(&formatter.extra, "formatter"));
        }
        if let Some(pkgtype) = &pkgtype {
            unknown.extend(unknown_field_paths(&pkgtype.extra, "pkgtype"));
        }
        warn_unknown_fields(&unknown, path, user_log);
        if legacy_test_import_all.is_some() {
            user_log
                .warn("`test-import-all` in moon.pkg is deprecated; use explicit imports instead.");
        }
        imports.warn(user_log);
    }
    let (is_main, force_link) = resolve_package_kind(
        pkgtype.as_ref(),
        is_main,
        link.as_ref(),
        &dsl.field_locations,
        path,
        is_project_owned,
        |migration| {
            reporter.report(
                migration.diagnostic(&dsl, source, path, warn_list.as_deref())?,
                source,
            )
        },
    )?;
    let (supported_targets, supported_targets_decl_kind) =
        resolve_supported_targets(supported_targets.as_ref())?;
    validate_local_rules(local_rules.as_deref().unwrap_or_default())?;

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
    if is_project_owned {
        warn_unknown_fields(&package.unknown_fields(), path, user_log);
        if let Some(link) = &package.link {
            link.warn_deprecated_exports(user_log);
        }
    }
    Ok((package, supported_targets_decl_kind))
}

fn convert_pkg_json_to_package_with_supported_targets_decl(
    j: MoonPkgJSON,
    path: &Path,
    is_project_owned: bool,
    user_log: &UserLog,
) -> anyhow::Result<(MoonPkg, SupportedTargetsDeclKind)> {
    let imports = PackageImports {
        regular: pkg_json_imports_to_imports(j.import),
        whitebox: pkg_json_imports_to_imports(j.wbtest_import),
        blackbox: pkg_json_imports_to_imports(j.test_import),
    };
    if is_project_owned {
        if j.legacy_test_import_all.is_some() {
            user_log.warn(
                "`test-import-all` in moon.pkg.json is deprecated; use explicit imports instead.",
            );
        }
        imports.warn(user_log);
    }

    let (is_main, force_link) = resolve_package_kind(
        j.pkgtype.as_ref(),
        j.is_main,
        j.link.as_ref(),
        &[],
        path,
        is_project_owned,
        |migration| {
            user_log.warn(migration.message);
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
        implement: j.implement,
        overrides: j.overrides,
        max_concurrent_tests: j.max_concurrent_tests,
        regex_backend: j.regex_backend,
        local_rules: j.rule,
    };
    if is_project_owned && let Some(link) = &result.link {
        link.warn_deprecated_exports(user_log);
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
    is_project_owned: bool,
    report: impl Fn(migration::Migration) -> anyhow::Result<()>,
) -> anyhow::Result<(bool, bool)> {
    let kind = pkgtype.map(|pkgtype| pkgtype.kind);
    let (is_main, main_migration) = is_main::resolve(kind, is_main, fields, path)?;
    let (force_link, link_migration) = deprecated_link::resolve(kind, is_main, link, fields, path)?;
    if is_project_owned {
        for migration in [main_migration, link_migration].into_iter().flatten() {
            report(migration)?;
        }
    }
    Ok((is_main, force_link))
}

fn validate_local_rules(rules: &[MoonModRule]) -> anyhow::Result<()> {
    let mut names = HashSet::new();
    for rule in rules {
        if !names.insert(rule.name.as_str()) {
            bail!("Duplicate rule name `{}` found in moon.pkg.", rule.name);
        }
    }
    Ok(())
}
