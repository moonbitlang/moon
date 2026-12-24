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

//! Validate module declarations before lowering loses import modifiers and option keys.

use serde_json_lenient::{Map, Value};
use std::{collections::HashMap, path::Path, sync::Arc};

use super::{
    ManifestFieldError,
    ManifestFieldLabel::{self, Key, Syntax},
    ModuleManifestWarning,
};
use crate::{
    diagnostic::INVALID_MOON_MOD_CONFIG,
    moon_pkg::{self, Declaration},
    source::{SourceText, Span},
};

pub(super) fn setting_name(key: &str) -> &str {
    match key {
        "warn-list" => "warnings",
        "preferred-target" => "preferred_target",
        "supported-targets" => "supported_targets",
        "root-dir" => "source",
        _ => key,
    }
}

pub(super) fn parse(
    path: &Path,
    source: &Arc<SourceText>,
    warnings: &mut Vec<ModuleManifestWarning>,
) -> Result<(Map<String, Value>, moon_pkg::Dsl), ManifestFieldError> {
    let error =
        |message: String, declarations: Vec<(ManifestFieldLabel, Span)>| ManifestFieldError {
            error_code: INVALID_MOON_MOD_CONFIG,
            message,
            path: path.to_owned(),
            source_text: Some(Arc::clone(source)),
            declarations,
        };
    let syntax = |message, span| error(message, vec![(Syntax, span)]);
    let parse_error = |err: moon_pkg::ParseError| syntax(err.to_string(), err.span().clone());
    let input = source.as_str();
    let tokens =
        moon_pkg::tokenize(input, 0).map_err(|err| syntax(err.kind.to_string(), err.span))?;
    let declarations = moon_pkg::parse_tokens(input, tokens).map_err(parse_error)?;

    let mut seen = HashMap::new();
    let mut record = |key: &str, span: &Span, repeatable: bool| {
        let name = setting_name(key);
        if let Some((first, can_repeat)) = seen.insert(
            name.to_owned(),
            ((Key(key.into()), span.clone()), repeatable),
        ) && !(repeatable && can_repeat)
        {
            return Err(error(
                format!("Duplicate key '{name}'"),
                vec![(Key(key.into()), span.clone()), first],
            ));
        }
        Ok(())
    };
    let invalid_value = |name: &str, span: &Span, message: String| {
        error(
            message,
            vec![(ManifestFieldLabel::Value(name.into()), span.clone())],
        )
    };
    let mut deprecated = Vec::new();
    for decl in &declarations {
        let key = match &decl.inner {
            Declaration::Import {
                conditions,
                keyword,
                kind,
                ..
            } => {
                if let Some(attr) = conditions.first() {
                    return Err(syntax(
                        "`#cfg` is not supported in moon.mod".into(),
                        attr.span.clone(),
                    ));
                }
                if let Some(kind) = kind {
                    return Err(syntax(
                        "test imports are not supported in moon.mod".into(),
                        kind.span.clone(),
                    ));
                }
                record("import", keyword, false)?;
                continue;
            }
            Declaration::Assign { key, value } if key.inner == "options" => {
                return Err(invalid_value(
                    "options",
                    &value.span,
                    "use `options(...)` instead of assigning to `options`".into(),
                ));
            }
            Declaration::Call { key, args } if key.inner == "options" => {
                record("options", &key.span, false)?;
                for field in args {
                    let key = field.key.inner.as_str();
                    record(key, &field.key.span, false)?;
                    match key {
                        "private" | "readme" | "repository" | "license" | "keywords"
                        | "description" | "source" | "supported-targets" | "preferred-target"
                        | "warn-list" | "import" | "deps" | "root-dir" => {
                            deprecated.push((key.to_owned(), field.key.span.clone()))
                        }
                        _ => {}
                    }
                }
                continue;
            }
            Declaration::Assign { key, .. } | Declaration::Call { key, .. } => key,
        };
        match key.inner.as_str() {
            "rule" => record("rule", &key.span, true)?,
            "warnings" | "private" | "supported_targets" | "preferred_target" | "name"
            | "version" | "readme" | "repository" | "license" | "keywords" | "description"
            | "source" => {
                record(&key.inner, &key.span, false)?;
            }
            name => {
                return Err(error(
                    format!("Unexpected key '{name}'"),
                    vec![(Key(name.into()), key.span.clone())],
                ));
            }
        }
    }
    if !seen.contains_key("name") {
        let end = input.len();
        return Err(syntax(
            "missing field `name` in moon.mod".into(),
            Span { bytes: end..end },
        ));
    }

    // Check duplicates before values so a malformed alias cannot hide a conflict.
    let dsl = moon_pkg::lower_declarations(input, declarations).map_err(parse_error)?;
    let check_value = |name: &str, value: &Value, top_level: bool| {
        let expected = match setting_name(name) {
            "private" if !value.is_boolean() => "a boolean",
            "name"
            | "version"
            | "warnings"
            | "preferred_target"
            | "source"
            | "readme"
            | "repository"
            | "license"
            | "description"
            | "--moonbit-unstable-prebuild"
                if !value.is_string() =>
            {
                "a string"
            }
            "supported_targets" if top_level && !value.is_string() => "a string",
            _ => return Ok(()),
        };
        let field = dsl
            .field_locations
            .iter()
            .find(|field| field.name == name)
            .unwrap();
        Err(invalid_value(
            name,
            field.value.as_ref().unwrap_or(&field.key),
            format!("`{name}` must be {expected}"),
        ))
    };
    let mut fields = Map::new();
    let mut rules = Vec::new();
    for (name, value) in dsl.iter() {
        match (name, value) {
            ("rule", _) => rules.push(value.clone()),
            ("options", Value::Object(options)) => {
                for (name, value) in options {
                    check_value(name, value, false)?;
                    fields.insert(setting_name(name).into(), value.clone());
                }
            }
            _ => {
                check_value(name, value, true)?;
                fields.insert(name.into(), value.clone());
            }
        }
    }
    if !rules.is_empty() {
        fields.insert("rule".into(), Value::Array(rules));
    }
    for (key, span) in deprecated {
        let replacement = match key.as_str() {
            "import" | "deps" => "import { ... }".to_owned(),
            _ => format!("{} = ...", setting_name(&key)),
        };
        warnings.push(ModuleManifestWarning::DeprecatedSyntax {
            path: path.to_owned(),
            message: format!("`{key}` in `options(...)` is deprecated. Use `{replacement}` at the top level instead."),
            source_text: Arc::clone(source),
            span,
            warn_list: fields.get("warnings").and_then(Value::as_str).unwrap_or_default().to_owned(),
        });
    }
    Ok((fields, dsl))
}
