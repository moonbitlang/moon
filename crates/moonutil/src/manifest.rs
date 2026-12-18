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
    moon_pkg,
    source::SourceText,
    target::TargetBackend,
};

mod package;

pub use package::{PackageManifestWarning, parse_package, parse_package_json};

pub use crate::module::{MoonMod, MoonModJSON, MoonModRule, convert_module_to_mod_json};
pub use crate::package::{MoonPkg, MoonPkgJSON, SupportedTargetsDeclKind};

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
}

impl ManifestFieldLabel {
    pub fn name(&self) -> &str {
        match self {
            Self::Syntax => "syntax",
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
            Self::ImportPath(_) => f.write_str("package imported here"),
            Self::ImportAlias(name) => write!(f, "declares alias `@{name}`"),
            Self::DefaultImportAlias(name) => write!(f, "defaults to `@{name}`"),
        }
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
    read_module_dsl_file(path, path)
}

pub(crate) fn decode_warnings(value: Value, source: &str) -> anyhow::Result<Option<String>> {
    let warnings = String::deserialize(value)
        .with_context(|| format!("`warnings` in {source} must be a string"))?;
    Ok((!warnings.is_empty()).then_some(warnings))
}

fn read_module_dsl_file(path: &Path, display_path: &Path) -> anyhow::Result<MoonMod> {
    let context = || format!("failed to load `{}`", display_path.display());
    let contents = std::fs::read_to_string(path).with_context(context)?;
    let dsl = moon_pkg::parse(&contents).with_context(context)?;
    // Top-level DSL keys accepted in `moon.mod`; the boolean says whether
    // repeated entries should be collected as a JSON array instead of rejected.
    let toplevel_keys = std::collections::HashMap::from([
        ("import", false),
        ("options", false),
        ("warnings", false),
        ("name", false),
        ("version", false),
        ("private", false),
        ("rule", true),
        // metadata for mooncakes.io
        ("readme", false),
        ("repository", false),
        ("license", false),
        ("keywords", false),
        ("description", false),
        ("source", false),
        ("supported_targets", false),
        ("preferred_target", false),
        ("features", false),
    ]);
    let mut map = serde_json_lenient::Map::new();
    for (key, value) in dsl.iter() {
        let Some(&allow_duplicate) = toplevel_keys.get(key) else {
            bail!("Unexpected key '{}' found in moon.mod.", key);
        };
        if allow_duplicate {
            match map
                .entry(key.to_string())
                .or_insert_with(|| serde_json_lenient::Value::Array(Vec::new()))
            {
                serde_json_lenient::Value::Array(values) => values.push(value.clone()),
                _ => unreachable!("duplicate key should be initialized as array"),
            }
            continue;
        }
        if map.insert(key.to_string(), value.clone()).is_some() {
            bail!("Duplicate key '{}' found in moon.mod.", key);
        }
    }

    if let Some(options) = map.remove("options") {
        let options =
            serde_json_lenient::Map::<String, serde_json_lenient::Value>::deserialize(options)
                .context("`options` in moon.mod must be an object")?;
        for (key, value) in options {
            if map.contains_key(&key) {
                bail!("Duplicate key '{}' found in moon.mod.", key);
            }
            map.insert(key, value);
        }
    }

    if let Some(warnings) = map.remove("warnings") {
        if map.contains_key("warn-list") {
            bail!("Duplicate key 'warnings' found in moon.mod.");
        }
        if let Some(warnings) = decode_warnings(warnings, "moon.mod")? {
            map.insert("warnings".into(), Value::String(warnings));
        }
    } else if let Some(legacy) = map.remove("warn-list") {
        map.insert("warnings".into(), legacy);
    }
    for (canonical, legacy) in [
        ("preferred_target", "preferred-target"),
        ("supported_targets", "supported-targets"),
    ] {
        if let Some(value) = map.remove(legacy)
            && map.insert(canonical.to_owned(), value).is_some()
        {
            bail!("Duplicate key '{canonical}' found in moon.mod.");
        }
    }

    // Legacy options(deps: ...) and import blocks may contribute distinct
    // dependencies, but neither can silently replace an existing declaration.
    let mut deps = map
        .remove("deps")
        .map(IndexMap::<String, SourceDependencyInfo>::deserialize)
        .transpose()?
        .unwrap_or_default();
    if let Some(imports) = map.remove("import") {
        for item in
            Vec::<Value>::deserialize(imports).context("`import` in moon.mod must be an array")?
        {
            let (spec, optional) = match item {
                Value::String(spec) => (spec, false),
                Value::Object(mut fields) => {
                    let path = fields
                        .remove("path")
                        .and_then(|value| value.as_str().map(str::to_owned))
                        .context("`optional` imports in moon.mod must have a string `path`")?;
                    let optional = fields
                        .remove("optional")
                        .map(|value| {
                            bool::deserialize(value).context("`optional` must be a boolean")
                        })
                        .transpose()?
                        .unwrap_or(false);
                    if !fields.is_empty() {
                        bail!("\"xxx\"@pkg is not supported in moon.mod");
                    }
                    (path, optional)
                }
                _ => bail!("module imports must be versioned dependency strings"),
            };
            let (name, version) = spec.rsplit_once('@')
                .filter(|(name, version)| !name.is_empty() && !version.is_empty())
                .with_context(|| format!(
                    "moon.mod only supports versioned registry dependencies in `import`, found `{spec}`"
                ))?;
            let version = version.parse().map_err(ModuleValidationError::Version)?;
            let dependency = if optional {
                SourceDependencyInfo::Registry(crate::dependency::SourceRegistryDependencyInfo {
                    version: Some(version),
                    optional: true,
                })
            } else {
                SourceDependencyInfo::Simple(version)
            };
            if deps.insert(name.to_owned(), dependency).is_some() {
                bail!("Duplicate dependency `{name}` found in moon.mod.");
            }
        }
    }
    validate_module_dsl_deps(Some(&deps))?;
    let features: Option<IndexMap<String, Vec<String>>> = map
        .remove("features")
        .map(IndexMap::<String, Vec<String>>::deserialize)
        .transpose()
        .context("`features` in moon.mod must map feature names to string arrays")?;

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
            .map_err(ModuleValidationError::Version)?,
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
        keywords: options.read("keywords", None)?,
        description: options.read("description", None)?,
        compile_flags: options.read("compile-flags", None)?,
        link_flags: options.read("link-flags", None)?,
        source: options.read("source", Some("root-dir"))?,
        rule: options.read("rule", None)?,
        warn_list: options.read("warnings", None)?,
        scripts: options.read("scripts", None)?,
        preferred_target: preferred_target
            .as_deref()
            .map(TargetBackend::str_to_backend)
            .transpose()
            .map_err(ModuleValidationError::PreferredTarget)?,
        supported_targets: options.read("supported_targets", None)?,
        __moonbit_unstable_prebuild: options.read("--moonbit-unstable-prebuild", None)?,
        ext: Value::Object(options.fields),
        features: features.unwrap_or_default(),
    };
    module.validated().map_err(anyhow::Error::new)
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
    UnknownField { path: PathBuf, key: String },
    DeprecatedPrebuildStdin { module: String, script: String },
    ShadowedLegacyManifest { root: PathBuf },
}

impl fmt::Display for ModuleManifestWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownField { path, key } => write!(
                f,
                "Unknown configuration key `{key}` in `{}`.",
                path.display()
            ),
            Self::DeprecatedPrebuildStdin { module, script } => write!(
                f,
                "Legacy stdin JSON for prebuild script `{script}` in module `{module}` is deprecated and will be removed; read `MOON_MOD`, `MOON_BUILD_DIR`, and the other `MOON_*` environment variables instead."
            ),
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
        // The resolver still diagnoses removed binary dependencies.
        .filter(|key| key.as_str() != "bin-deps")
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
    // TODO(1.0): Drop this migration notice when prebuild stdin JSON is removed.
    // Warn about the protocol, without guessing whether a script reads stdin.
    if let Some(script) = &module.__moonbit_unstable_prebuild {
        warnings.push(ModuleManifestWarning::DeprecatedPrebuildStdin {
            module: module.name.clone(),
            script: script.clone(),
        });
    }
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

/// Read the current project's manifest. Formatting can read legacy JSON for
/// migration. Other commands report how the project author can migrate it.
pub fn read_module_manifest(
    dir: &Path,
    allow_legacy: bool,
) -> anyhow::Result<(ManifestFormat, MoonMod)> {
    let (path, format) =
        preferred_manifest_in_dir(dir, MOON_MOD, MOON_MOD_JSON).with_context(|| {
            format!(
                "Failed to find `{MOON_MOD}` or `{MOON_MOD_JSON}` for module at path `{}`",
                dir.display()
            )
        })?;
    let module = match format {
        ManifestFormat::New => read_module_from_dsl(&path)?,
        ManifestFormat::Legacy if allow_legacy => read_module_from_json(&path)?,
        ManifestFormat::Legacy => bail!(
            "`{MOON_MOD_JSON}` at '{}' is no longer supported. Run `moon fmt` to migrate to `{MOON_MOD}`.",
            dir.display()
        ),
    };
    // Only authors can migrate packaging rules. Dependency filters do not affect
    // this project's archive; rejecting them would break existing consumers.
    for field in ["include", "exclude"] {
        if module.ext.get(field).is_some() {
            return Err(ModuleValidationError::RemovedPackagingField(field))
                .with_context(|| format!("failed to load `{}`", path.display()));
        }
    }
    Ok((format, module))
}

/// Read `moon.mod` for a module consumed as a dependency, including local
/// dependencies and the standard library. Obsolete `include` and `exclude`
/// fields do not prevent consumers from loading the module.
pub fn read_dependency_module_manifest(dir: &Path) -> anyhow::Result<MoonMod> {
    // The caller identifies the dependency. Its source may still be in a temporary directory.
    match preferred_manifest_in_dir(dir, MOON_MOD, MOON_MOD_JSON) {
        Some((path, ManifestFormat::New)) => read_module_dsl_file(&path, Path::new(MOON_MOD)),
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
