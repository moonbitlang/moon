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
    collections::HashMap,
    ffi::OsStr,
    fmt,
    fs::File,
    io::BufWriter,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use anyhow::{Context, bail};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json_lenient::{Map, Value};

use crate::{
    constants::{MOON_MOD, MOON_MOD_JSON, MOON_PKG, MOON_PKG_JSON},
    dependency::SourceDependencyInfo,
    module::ModuleValidationError,
    source::{SourceLocation, SourceText},
    target::TargetBackend,
};

mod module;
mod package;

pub use package::{PackageManifestWarning, parse_package, parse_package_json};

pub use crate::module::{MoonMod, MoonModJSON, MoonModRule, convert_module_to_mod_json};
pub use crate::package::{MoonPkg, MoonPkgJSON, SupportedTargetsDeclKind};

/// A string whose validity depends on information available only after parsing.
/// Preserve the written value's location without changing the serialized manifest.
#[derive(Clone, Deserialize, Serialize)]
#[serde(transparent)]
pub struct ManifestString {
    pub text: String,
    #[serde(skip)]
    pub location: Option<Arc<SourceLocation>>,
}

// A manifest dump should not repeat the full source file for each value.
impl fmt::Debug for ManifestString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.text, f)
    }
}

impl<T: Into<String>> From<T> for ManifestString {
    fn from(text: T) -> Self {
        Self {
            text: text.into(),
            location: None,
        }
    }
}

impl std::ops::Deref for ManifestString {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

/// Read cache for one discovery attempt. Parsed declarations, warnings and errors
/// retain their own shared text; dropping this cache does not invalidate them.
#[derive(Debug, Default)]
pub struct ManifestSources(Mutex<HashMap<PathBuf, Arc<SourceText>>>);

impl ManifestSources {
    /// Aliased module roots in a parallel scan must parse the same buffer.
    pub fn read(&self, path: &Path) -> std::io::Result<Arc<SourceText>> {
        if let Some(text) = self.0.lock().unwrap().get(path).cloned() {
            return Ok(text);
        }
        let text = SourceText::shared(std::fs::read_to_string(path)?);
        let mut files = self.0.lock().unwrap();
        Ok(Arc::clone(files.entry(path.into()).or_insert(text)))
    }
}

/// A manifest field validation error with the declarations involved in the check.
#[derive(Debug, Clone, thiserror::Error)]
pub struct ManifestFieldError {
    pub error_code: u32,
    pub message: String,
    pub path: PathBuf,
    pub source_text: Option<Arc<SourceText>>,
    /// The primary key or value followed by related source locations, when available.
    pub declarations: Vec<(ManifestFieldLabel, crate::source::Span)>,
}

#[derive(Debug, Clone)]
pub enum ManifestFieldLabel {
    Syntax,
    Key(String),
    Value(String),
    ImportPath(String),
    ImportAlias(String),
    DefaultImportAlias(String),
    FirstOverride,
    ConflictingOverride,
}

impl ManifestFieldLabel {
    pub fn name(&self) -> &str {
        match self {
            Self::Syntax => "syntax",
            Self::FirstOverride | Self::ConflictingOverride => "overrides",
            Self::Key(name)
            | Self::Value(name)
            | Self::ImportPath(name)
            | Self::ImportAlias(name)
            | Self::DefaultImportAlias(name) => name,
        }
    }
}

impl fmt::Display for ManifestFieldLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax => f.write_str("here"),
            Self::Key(name) => write!(f, "`{name}` declared here"),
            Self::Value(name) => write!(f, "value of `{name}`"),
            Self::ImportPath(_) => f.write_str("package referenced here"),
            Self::ImportAlias(name) => write!(f, "declares alias `@{name}`"),
            Self::DefaultImportAlias(name) => write!(f, "defaults to `@{name}`"),
            Self::FirstOverride => f.write_str("first override here"),
            Self::ConflictingOverride => f.write_str("conflicting override here"),
        }
    }
}

// Repeated declarations have a span per item. An option array has one for the whole value.
fn declaration_at<'a>(
    fields: impl Iterator<Item = &'a crate::moon_pkg::FieldLocation>,
    index: usize,
) -> Option<(ManifestFieldLabel, crate::source::Span)> {
    let field = fields.take(index + 1).last()?;
    Some(match &field.value {
        Some(span) => (ManifestFieldLabel::Value(field.name.clone()), span.clone()),
        None => (
            ManifestFieldLabel::Key(field.name.clone()),
            field.key.clone(),
        ),
    })
}

impl crate::module::DuplicateRule {
    fn declarations(
        &self,
        dsl: &crate::moon_pkg::Dsl,
    ) -> Vec<(ManifestFieldLabel, crate::source::Span)> {
        // A decoded rule always has a written name, in declaration order.
        [self.duplicate, self.first]
            .map(|index| {
                (
                    ManifestFieldLabel::Value("name".into()),
                    dsl.rule_names[index].clone(),
                )
            })
            .into()
    }
}

impl ManifestFieldError {
    /// Discovery and planning add context before a command receives the error.
    pub fn in_chain(error: &anyhow::Error) -> Option<&Self> {
        error.chain().find_map(|cause| cause.downcast_ref())
    }

    /// Resolve labels only when their original input is available.
    pub fn locations(&self) -> impl Iterator<Item = (&ManifestFieldLabel, crate::source::Loc)> {
        self.declarations
            .iter()
            .filter_map(|(label, span)| Some((label, self.source_text.as_ref()?.loc(span))))
    }
}

impl fmt::Display for ManifestFieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "[E{:04}] {} in {}.",
            self.error_code,
            self.message,
            self.path.display(),
        )?;
        for (key, loc) in self.locations() {
            write!(
                f,
                "\n  `{}` at {}:{}:{}",
                key.name(),
                self.path.display(),
                loc.start.line,
                loc.start.column,
            )?;
        }
        Ok(())
    }
}

/// Unknown fields are captured by Serde's `flatten` on each configuration object.
/// Format only their keys: the value of an unknown option is opaque to Moon.
fn unknown_field_paths<'a>(
    fields: &'a serde_json_lenient::Map<String, serde_json_lenient::Value>,
    prefix: &'a str,
) -> impl Iterator<Item = String> + 'a {
    fields.keys().map(move |key| {
        if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        }
    })
}

/// Consumes recognized options; the remaining entries are unknown fields.
struct ManifestOptions {
    fields: Map<String, Value>,
    manifest: &'static str,
}

impl ManifestOptions {
    fn read_list<T: DeserializeOwned>(
        &mut self,
        name: &str,
        expected: &str,
    ) -> Result<Option<Vec<T>>, (usize, String)> {
        let values = match self.fields.remove(name) {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::Array(values)) => values,
            Some(_) => return Err((0, format!("`{name}` must be {expected}"))),
        };
        values
            .into_iter()
            .enumerate()
            .map(|(index, value)| {
                T::deserialize(value).map_err(|error| (index, format!("invalid `{name}`: {error}")))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }

    fn read<T: DeserializeOwned>(
        &mut self,
        name: &str,
        alias: Option<&str>,
    ) -> anyhow::Result<Option<T>> {
        let value = self.fields.remove(name);
        let alias_value = alias.and_then(|alias| self.fields.remove(alias));
        if value.is_some() && alias_value.is_some() {
            bail!("duplicate field `{name}`");
        }
        let key = if value.is_some() {
            name
        } else {
            alias.unwrap_or(name)
        };
        match value.or(alias_value) {
            Some(value) => Option::<T>::deserialize(value)
                .with_context(|| format!("invalid `{key}` in {}", self.manifest)),
            None => Ok(None),
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("failed to load `{}`", path.display())]
pub struct MoonModJSONFormatError {
    path: Box<Path>,
    #[source]
    kind: MoonModJSONFormatErrorKind,
}

// User-authored JSON and existing tools use the historical field names.
// Keep this conversion at output boundaries; MoonModJSON serialization is internal.
fn legacy_module_json(m: &MoonModJSON) -> serde_json_lenient::Result<Map<String, Value>> {
    let Value::Object(fields) = serde_json_lenient::to_value(m)? else {
        unreachable!("MoonModJSON should serialize to an object");
    };
    let mut fields: Map<String, Value> = fields
        .into_iter()
        .map(|(key, value)| {
            let key = match key.as_str() {
                "import" => "deps".into(),
                "warnings" => "warn-list".into(),
                "preferred_target" => "preferred-target".into(),
                "supported_targets" => "supported-targets".into(),
                _ => key,
            };
            (key, value)
        })
        .collect();
    if let Some(Value::Array(mut rules)) = fields.remove("rule") {
        match rules.len() {
            0 => {}
            1 => {
                fields.insert("rule".into(), rules.pop().unwrap());
            }
            _ => {
                fields.insert("rule".into(), Value::Array(rules));
            }
        }
    }
    Ok(fields)
}

// moonfmt's mod_json protocol represents multiple rules as repeated keys.
// TODO: Remove this wrapper if the supported moonfmt versions accept rule arrays.
struct MoonfmtModJsonInput<'a>(&'a MoonModJSON);

impl Serialize for MoonfmtModJsonInput<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::{Error, SerializeMap};

        let mut map = legacy_module_json(self.0).map_err(Error::custom)?;
        // moonfmt lifts this field to the DSL top level, which requires an expression.
        if let Some(crate::package::SupportedTargetsConfig::LegacyArray(targets)) =
            &self.0.supported_targets
        {
            let expression = if targets.is_empty() {
                "all-all".to_owned()
            } else {
                targets.join("+")
            };
            map.insert("supported-targets".into(), Value::String(expression));
        }
        let rules = map.remove("rule");
        let mut output = serializer.serialize_map(None)?;
        for (key, value) in map.iter() {
            output.serialize_entry(key, value)?;
        }
        match rules {
            Some(Value::Array(rules)) => {
                for rule in rules {
                    output.serialize_entry("rule", &rule)?;
                }
            }
            Some(rule) => output.serialize_entry("rule", &rule)?,
            None => {}
        }
        output.end()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MoonModJSONFormatErrorKind {
    #[error("I/O error")]
    IO(#[from] std::io::Error),
    #[error("Parse error")]
    Parse(#[from] serde_json_lenient::Error),
    #[error(transparent)]
    Validation(#[from] ModuleValidationError),
}

pub fn validate_module_dsl_deps(
    deps: Option<&IndexMap<String, crate::dependency::SourceDependencyInfo>>,
) -> anyhow::Result<()> {
    use crate::dependency::SourceDependencyInfo;

    for (name, dep) in deps.into_iter().flatten() {
        match dep {
            SourceDependencyInfo::Simple(_) => {}
            SourceDependencyInfo::Registry(info) if info.version.is_some() => {}
            SourceDependencyInfo::Registry(_) => {
                bail!(
                    "moon.mod only supports versioned registry dependencies in `import`, found `{}`",
                    name
                );
            }
            SourceDependencyInfo::Local(_) => {
                bail!(
                    "moon.mod does not support local dependency `{}` in `import`; use workspace configuration in `moon.work` instead. See https://docs.moonbitlang.com/en/latest/toolchain/moon/module.html#dependency-management",
                    name
                );
            }
        }
    }

    Ok(())
}

pub fn read_module_from_dsl(path: &Path) -> anyhow::Result<MoonMod> {
    read_module_dsl_file(path, path, &mut Vec::new())
}

pub(crate) fn decode_warnings(value: Value, source: &str) -> anyhow::Result<Option<String>> {
    let warnings = String::deserialize(value)
        .with_context(|| format!("`warnings` in {source} must be a string"))?;
    Ok((!warnings.is_empty()).then_some(warnings))
}

fn read_module_dsl_file(
    path: &Path,
    display_path: &Path,
    warnings: &mut Vec<ModuleManifestWarning>,
) -> anyhow::Result<MoonMod> {
    let context = || format!("failed to load `{}`", display_path.display());
    let contents = std::fs::read_to_string(path).with_context(context)?;
    let source = SourceText::shared(contents);
    decode_module_dsl(path, &source, warnings).map_err(|error| {
        // Dependency paths may be temporary. Keep the resolver's module/version
        // context instead of presenting a bare moon.mod as the user's file.
        if path != display_path
            && let Some(error) = ManifestFieldError::in_chain(&error)
        {
            let location = error.locations().next().unwrap().1.start;
            anyhow::anyhow!(
                "Parsing error: {} at line {}, column {}",
                error.message,
                location.line,
                location.column
            )
            .context(context())
        } else {
            error
        }
    })
}

fn decode_module_dsl(
    path: &Path,
    source: &Arc<SourceText>,
    warnings: &mut Vec<ModuleManifestWarning>,
) -> anyhow::Result<MoonMod> {
    use crate::module_name::ModuleVersionError;

    let (mut map, dsl) = module::parse(path, source, warnings)?;
    let located = |message, declarations| ManifestFieldError {
        error_code: crate::diagnostic::INVALID_MOON_MOD_CONFIG,
        message,
        path: path.into(),
        source_text: Some(Arc::clone(source)),
        declarations,
    };
    let declaration = |name: &str, index: usize| {
        let fields = dsl
            .field_locations
            .iter()
            .filter(|field| module::setting_name(&field.name) == name);
        declaration_at(fields, index).expect("validated module setting has a declaration")
    };
    let invalid = |name: &str, message: String| located(message, vec![declaration(name, 0)]);
    let expected_strings =
        |name: &str| invalid(name, format!("`{name}` must be an array of strings"));
    if let Some(value) = map.remove("warnings")
        && let Some(warnings) = decode_warnings(value, "moon.mod")?
    {
        map.insert("warnings".into(), Value::String(warnings));
    }

    // Legacy options(deps: ...) and import blocks may contribute distinct
    // dependencies, but neither can silently replace an existing declaration.
    let mut deps = map
        .remove("deps")
        .map(IndexMap::<String, SourceDependencyInfo>::deserialize)
        .transpose()?
        .unwrap_or_default();
    let import_spans = dsl
        .field_locations
        .iter()
        .find(|field| field.name == "import" && field.value.is_none())
        .map_or(&[][..], |field| field.imports.as_slice());
    // The dependency map contains options(deps: ...) first, regardless of source order.
    let dependency_span = |index| {
        dsl.field_locations
            .iter()
            .filter(|field| field.name == "deps")
            .flat_map(|field| &field.imports)
            .chain(import_spans)
            .nth(index)
            .map(|spans| &spans.path)
    };
    if let Some(imports) = map.remove("import") {
        let items =
            Vec::<Value>::deserialize(imports).context("`import` in moon.mod must be an array")?;
        for (index, item) in items.into_iter().enumerate() {
            let invalid_import = |message: String| -> anyhow::Error {
                let Some(spans) = import_spans.get(index) else {
                    // Legacy options("import": ...) has no corresponding import block.
                    return anyhow::anyhow!(message);
                };
                let span = spans.alias.as_ref().unwrap_or(&spans.path);
                located(message, vec![(ManifestFieldLabel::Syntax, span.clone())]).into()
            };
            let spec = match item {
                Value::String(spec) => spec,
                Value::Object(_) => {
                    return Err(invalid_import(
                        "import aliases are not supported in moon.mod".into(),
                    ));
                }
                _ => bail!("module imports must be versioned dependency strings"),
            };
            let (name, version) = spec.rsplit_once('@')
                .filter(|(name, version)| !name.is_empty() && !version.is_empty())
                .ok_or_else(|| invalid_import(format!(
                    "moon.mod only supports versioned registry dependencies in `import`, found `{spec}`"
                )))?;
            let version = version.parse().map_err(|_| invalid_import(format!(
                "invalid version `{version}` for dependency `{name}`, expected a semantic version such as `1.2.3`"
            )))?;
            let (first, previous) =
                deps.insert_full(name.to_owned(), SourceDependencyInfo::Simple(version));
            if previous.is_some() {
                let message = format!("Duplicate dependency `{name}` found in moon.mod.");
                let (Some(current), Some(previous)) =
                    (import_spans.get(index), dependency_span(first))
                else {
                    bail!(message);
                };
                let mut spans = [&current.path, previous];
                spans.sort_by_key(|span| std::cmp::Reverse(span.bytes.start));
                let declarations =
                    spans.map(|span| (ManifestFieldLabel::Key(name.into()), span.clone()));
                return Err(located(message, declarations.into()).into());
            }
        }
    }
    validate_module_dsl_deps(Some(&deps))?;

    let mut options = ManifestOptions {
        fields: map,
        manifest: "moon.mod",
    };
    let version: Option<String> = options.read("version", None)?;
    let preferred_target: Option<String> = options.read("preferred_target", None)?;
    let module = MoonMod {
        name: options
            .read("name", None)?
            .context("missing field `name` in moon.mod")?,
        version: version
            .as_deref()
            .map(semver::Version::parse)
            .transpose()
            .map_err(|err| invalid("version", ModuleValidationError::Version(err).to_string()))?,
        // Absence is allowed, but an explicit null is not a visibility choice.
        private: options
            .fields
            .remove("private")
            .map(bool::deserialize)
            .transpose()?,
        deps,
        readme: options.read("readme", None)?,
        repository: options.read("repository", None)?,
        license: options.read("license", None)?,
        keywords: options
            .read("keywords", None)
            .map_err(|_| expected_strings("keywords"))?,
        description: options.read("description", None)?,
        compile_flags: options
            .read("compile-flags", None)
            .map_err(|_| expected_strings("compile-flags"))?,
        link_flags: options
            .read("link-flags", None)
            .map_err(|_| expected_strings("link-flags"))?,
        source: options.read("source", None)?.map(|text| ManifestString {
            text,
            location: Some(Arc::new(SourceLocation {
                file: path.into(),
                span: Some(declaration("source", 0).1),
                source_text: Some(Arc::clone(source)),
            })),
        }),
        rule: options
            .read_list("rule", "an array in `options(...)`")
            .map_err(|(index, message)| located(message, vec![declaration("rule", index)]))?,
        warn_list: options.read("warnings", None)?,
        scripts: options.read("scripts", None).map_err(|_| {
            invalid(
                "scripts",
                "`scripts` must be an object mapping script names to strings".into(),
            )
        })?,
        preferred_target: preferred_target
            .as_deref()
            .map(TargetBackend::str_to_backend)
            .transpose()
            .map_err(|error| invalid("preferred_target", error.to_string()))?,
        supported_targets: options.read("supported_targets", None).map_err(|_| {
            invalid(
                "supported_targets",
                "expected a target expression or an array of target names".into(),
            )
        })?,
        __moonbit_unstable_prebuild: options.read("--moonbit-unstable-prebuild", None)?,
        ext: Value::Object(options.fields),
    };
    module.validated().map_err(|error| {
        let name = match &error {
            ModuleValidationError::EmptyName
            | ModuleValidationError::ModuleVersion(
                ModuleVersionError::InvalidSuffix { .. } | ModuleVersionError::MissingSuffix { .. },
            ) => "name",
            ModuleValidationError::ModuleVersion(ModuleVersionError::Mismatch { .. }) => "version",
            ModuleValidationError::DependencyVersion { index, .. } => {
                let Some(span) = dependency_span(*index) else {
                    return error.into();
                };
                return located(
                    error.to_string(),
                    vec![(ManifestFieldLabel::Syntax, span.clone())],
                )
                .into();
            }
            ModuleValidationError::InvalidSourceChars(_)
            | ModuleValidationError::SourceNotSubdirectory => "source",
            ModuleValidationError::SupportedTargets(cause) => {
                return invalid("supported_targets", cause.to_string()).into();
            }
            ModuleValidationError::DuplicateRule(rule) => {
                return located(error.to_string(), rule.declarations(&dsl)).into();
            }
            _ => return error.into(),
        };
        invalid(name, error.to_string()).into()
    })
}

pub fn read_module_from_json(path: &Path) -> Result<MoonMod, MoonModJSONFormatError> {
    let contents = std::fs::read_to_string(path).map_err(|e| MoonModJSONFormatError {
        path: path.into(),
        kind: MoonModJSONFormatErrorKind::IO(e),
    })?;
    let j: MoonModJSON =
        serde_json_lenient::from_str(&contents).map_err(|e| MoonModJSONFormatError {
            path: path.into(),
            kind: MoonModJSONFormatErrorKind::Parse(e),
        })?;

    j.try_into().map_err(|e| MoonModJSONFormatError {
        path: path.into(),
        kind: MoonModJSONFormatErrorKind::Validation(e),
    })
}

#[derive(Debug, Clone, Copy)]
pub enum ManifestFormat {
    New,
    Legacy,
}

pub fn preferred_manifest_in_dir(
    dir: &Path,
    new_manifest: &'static str,
    legacy_manifest: &'static str,
) -> Option<(PathBuf, ManifestFormat)> {
    let new_path = dir.join(new_manifest);
    let legacy_path = dir.join(legacy_manifest);
    match (new_path.exists(), legacy_path.exists()) {
        (true, _) => Some((new_path, ManifestFormat::New)),
        (false, true) => Some((legacy_path, ManifestFormat::Legacy)),
        (false, false) => None,
    }
}

/// Nonfatal problems observed while reading a module manifest.
#[derive(Debug)]
pub enum ModuleManifestWarning {
    DeprecatedSyntax {
        path: PathBuf,
        message: String,
        span: crate::source::Span,
        source_text: Arc<SourceText>,
        warn_list: String,
    },
    UnknownField {
        path: PathBuf,
        key: String,
    },
    ShadowedLegacyManifest {
        root: PathBuf,
    },
}

impl fmt::Display for ModuleManifestWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownField { path, key } => write!(
                f,
                "Unknown configuration key `{key}` in `{}`.",
                path.display()
            ),
            Self::DeprecatedSyntax { message, .. } => f.write_str(message),
            Self::ShadowedLegacyManifest { root } => write!(
                f,
                "Both moon.mod.json and moon.mod exist at module root '{}', using the new format moon.mod. Please remove the deprecated moon.mod.json.",
                root.display()
            ),
        }
    }
}

/// Inspect the selected module manifest without parsing it again.
pub fn module_manifest_warnings(
    dir: &Path,
    format: ManifestFormat,
    module: &MoonMod,
) -> Vec<ModuleManifestWarning> {
    let manifest = match format {
        ManifestFormat::New => MOON_MOD,
        ManifestFormat::Legacy => MOON_MOD_JSON,
    };
    let mut unknown: Vec<_> = module
        .ext
        .as_object()
        .into_iter()
        .flat_map(|fields| fields.keys())
        .cloned()
        .collect();
    unknown.extend(
        module
            .scripts
            .iter()
            .flat_map(|scripts| scripts.keys())
            .filter(|name| name.as_str() != "postadd")
            .map(|name| format!("scripts.{name}")),
    );
    for (index, rule) in module.rule.iter().flatten().enumerate() {
        unknown.extend(unknown_field_paths(&rule.extra, &format!("rule[{index}]")));
    }
    let mut warnings: Vec<_> = unknown
        .into_iter()
        .map(|key| ModuleManifestWarning::UnknownField {
            path: dir.join(manifest),
            key,
        })
        .collect();
    if matches!(format, ManifestFormat::New) && dir.join(MOON_MOD_JSON).exists() {
        warnings.push(ModuleManifestWarning::ShadowedLegacyManifest {
            root: dir.to_owned(),
        });
    }
    warnings
}

/// Write a module manifest in the user-facing legacy JSON format.
pub fn write_module_json_to_file(m: &MoonModJSON, source_dir: &Path) -> anyhow::Result<()> {
    let json = legacy_module_json(m)?;
    let p = source_dir.join(MOON_MOD_JSON);
    let file = File::create(p)?;
    let mut writer = BufWriter::new(file);
    serde_json_lenient::to_writer_pretty(&mut writer, &json)?;
    Ok(())
}

pub fn write_module_dsl_to_file(m: &MoonModJSON, path: &Path) -> anyhow::Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    validate_module_dsl_deps(m.import.as_ref())?;

    let input = serde_json_lenient::to_string_pretty(&MoonfmtModJsonInput(m))?;
    let mut child = Command::new(&*crate::binaries::BINARIES.moonfmt)
        .arg("-file-type")
        .arg("mod_json")
        .arg("-")
        .arg("-o")
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("failed to run moonfmt for moon.mod generation")?;

    let mut stdin = child
        .stdin
        .take()
        .context("failed to open moonfmt stdin for moon.mod generation")?;
    let write_result = stdin.write_all(input.as_bytes());
    drop(stdin);
    if let Err(err) = write_result {
        let _ = child.wait();
        return Err(err).context("failed to write moon.mod.json to moonfmt stdin");
    }

    let output = child
        .wait_with_output()
        .context("failed to run moonfmt for moon.mod generation")?;
    if !output.status.success() {
        bail!(
            "failed to write moon.mod: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

pub fn write_package_json_to_file(pkg: &MoonPkgJSON, path: &Path) -> anyhow::Result<()> {
    let file = File::create(path)?;
    let mut writer = BufWriter::new(file);
    serde_json_lenient::to_writer_pretty(&mut writer, &pkg)?;
    Ok(())
}

pub fn read_module_desc_file_in_dir(dir: &Path) -> anyhow::Result<MoonMod> {
    read_module_desc_file_in_dir_with_legacy(dir, false)
}

pub fn read_module_desc_file_in_dir_with_legacy(
    dir: &Path,
    allow_legacy: bool,
) -> anyhow::Result<MoonMod> {
    Ok(read_module_manifest(dir, allow_legacy)?.1)
}

#[derive(Debug, thiserror::Error)]
#[error("Failed to find `{MOON_MOD}` or `{MOON_MOD_JSON}` for module at path `{}`", .0.display())]
pub struct MissingModuleManifest(PathBuf);

/// Read the current project's manifest. Formatting can read legacy JSON for
/// migration. Other commands report how the project author can migrate it.
pub fn read_module_manifest(
    dir: &Path,
    allow_legacy: bool,
) -> anyhow::Result<(ManifestFormat, MoonMod)> {
    load_module_manifest(dir, allow_legacy, &mut Vec::new())
}

/// Read the project and retain warnings tied to the original DSL declarations.
pub fn read_module_manifest_with_warnings(
    dir: &Path,
    allow_legacy: bool,
    warnings: &mut Vec<ModuleManifestWarning>,
) -> anyhow::Result<(ManifestFormat, MoonMod)> {
    let (format, module) = load_module_manifest(dir, allow_legacy, warnings)?;
    warnings.extend(module_manifest_warnings(dir, format, &module));
    Ok((format, module))
}

fn load_module_manifest(
    dir: &Path,
    allow_legacy: bool,
    warnings: &mut Vec<ModuleManifestWarning>,
) -> anyhow::Result<(ManifestFormat, MoonMod)> {
    let (path, format) = preferred_manifest_in_dir(dir, MOON_MOD, MOON_MOD_JSON)
        .ok_or_else(|| MissingModuleManifest(dir.to_owned()))?;
    let module = match format {
        ManifestFormat::New => read_module_dsl_file(&path, &path, warnings)?,
        ManifestFormat::Legacy if allow_legacy => read_module_from_json(&path)?,
        ManifestFormat::Legacy => bail!(
            "`{MOON_MOD_JSON}` at '{}' is no longer supported. Run `moon fmt` to migrate to `{MOON_MOD}`.",
            dir.display()
        ),
    };
    Ok((format, module))
}

/// Read `moon.mod` for a module consumed as a dependency, including local
/// dependencies and the standard library.
pub fn read_dependency_module_manifest(dir: &Path) -> anyhow::Result<MoonMod> {
    load_dependency_module_manifest(dir, &mut Vec::new())
}

pub fn read_dependency_module_manifest_with_warnings(
    dir: &Path,
    warnings: &mut Vec<ModuleManifestWarning>,
) -> anyhow::Result<MoonMod> {
    let module = load_dependency_module_manifest(dir, warnings)?;
    warnings.extend(module_manifest_warnings(dir, ManifestFormat::New, &module));
    Ok(module)
}

fn load_dependency_module_manifest(
    dir: &Path,
    warnings: &mut Vec<ModuleManifestWarning>,
) -> anyhow::Result<MoonMod> {
    // The caller identifies the dependency. Its source may still be in a temporary directory.
    match preferred_manifest_in_dir(dir, MOON_MOD, MOON_MOD_JSON) {
        Some((path, ManifestFormat::New)) => {
            read_module_dsl_file(&path, Path::new(MOON_MOD), warnings)
        }
        Some((_, ManifestFormat::Legacy)) => bail!(
            "Dependency uses the legacy `{MOON_MOD_JSON}` format. A `{MOON_MOD}` manifest is required."
        ),
        None => bail!("Missing dependency manifest `{MOON_MOD}`."),
    }
}

/// Read a package declaration and retain warnings independently of its result.
pub fn read_package_desc_file_in_dir(
    dir: &Path,
    sources: Option<&ManifestSources>,
    warnings: &mut Vec<PackageManifestWarning>,
) -> anyhow::Result<MoonPkg> {
    Ok(read_package_desc_file_in_dir_with_supported_targets_decl(dir, sources, warnings)?.0)
}

pub fn read_package_desc_file_in_dir_with_supported_targets_decl(
    dir: &Path,
    sources: Option<&ManifestSources>,
    warnings: &mut Vec<PackageManifestWarning>,
) -> anyhow::Result<(MoonPkg, SupportedTargetsDeclKind)> {
    match preferred_manifest_in_dir(dir, MOON_PKG, MOON_PKG_JSON) {
        Some((path, _)) => read_package_desc_file_from_path_with_supported_targets_decl(
            &path, false, sources, warnings,
        ),
        None => bail!(
            "Failed to find `{}` or `{}` for package at path `{}`",
            MOON_PKG,
            MOON_PKG_JSON,
            dir.display()
        ),
    }
}

/// Read the selected manifest without choosing warning visibility or output.
/// Warnings found before a later error remain in the caller's collection.
pub fn read_package_desc_file_from_path_with_supported_targets_decl(
    path: &Path,
    allow_legacy: bool,
    sources: Option<&ManifestSources>,
    warnings: &mut Vec<PackageManifestWarning>,
) -> anyhow::Result<(MoonPkg, SupportedTargetsDeclKind)> {
    match path.file_name() {
        Some(filename) if filename == OsStr::new(MOON_PKG) => {
            let source = match sources {
                Some(sources) => sources.read(path)?,
                None => SourceText::shared(std::fs::read_to_string(path)?),
            };
            package::parse_package_dsl(source, path, warnings)
        }
        Some(filename) if filename == OsStr::new(MOON_PKG_JSON) => {
            if !allow_legacy {
                bail!(
                    "`{MOON_PKG_JSON}` at '{}' is no longer supported. Run `moon fmt` to migrate to `{MOON_PKG}`.",
                    path.parent().unwrap_or(path).display()
                );
            }
            std::fs::read_to_string(path)
                .map_err(anyhow::Error::from)
                .and_then(|source| {
                    package::parse_package_json_with_supported_targets_decl(&source, path, warnings)
                })
                .context(format!("Failed to load {:?}", path))
        }
        _ => bail!(
            "Unsupported package manifest path `{}`; expected `{}` or `{}`",
            path.display(),
            MOON_PKG,
            MOON_PKG_JSON
        ),
    }
}
