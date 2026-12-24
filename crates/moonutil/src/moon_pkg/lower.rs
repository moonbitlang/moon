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

use super::{
    cfg,
    syntax::{Declaration, Dsl, Expr, Field, FieldLocation, ImportSpans, Located},
};
use crate::source::Span;
use anyhow::Context;
use serde::Deserialize;
use serde_json_lenient::{Map, Number, Value, json};

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("unexpected token {spelling}")]
    UnexpectedToken { spelling: String, span: Span },
    #[error("integer literal `{literal}` is out of range")]
    IntegerOutOfRange { literal: String, span: Span },
    #[error("duplicate key `{key}`")]
    DuplicateKey { key: String, span: Span },
    #[error("{message}")]
    InvalidCfg { message: String, span: Span },
}

impl ParseError {
    pub(crate) fn span(&self) -> &Span {
        match self {
            Self::UnexpectedToken { span, .. }
            | Self::IntegerOutOfRange { span, .. }
            | Self::DuplicateKey { span, .. }
            | Self::InvalidCfg { span, .. } => span,
        }
    }
}

fn value(expr: Located<Expr>) -> Result<Value, ParseError> {
    Ok(match expr.inner {
        Expr::String(s) => Value::String(s),
        Expr::Bool(b) => Value::Bool(b),
        Expr::Integer(literal) => Value::Number(
            literal
                .parse::<i64>()
                .map(Number::from)
                .or_else(|_| literal.parse::<u64>().map(Number::from))
                .map_err(|_| ParseError::IntegerOutOfRange {
                    literal,
                    span: expr.span,
                })?,
        ),
        Expr::Array(items) => Value::Array(items.into_iter().map(value).collect::<Result<_, _>>()?),
        Expr::Object(fields) => object(fields)?,
    })
}

fn object(fields: Vec<Field>) -> Result<Value, ParseError> {
    let mut result = Map::new();
    for Field {
        key, value: expr, ..
    } in fields
    {
        let val = value(expr)?;
        if result.insert(key.inner.clone(), val).is_some() {
            return Err(ParseError::DuplicateKey {
                key: key.inner,
                span: key.span,
            });
        }
    }
    Ok(Value::Object(result))
}

fn option_import_spans(field: &Field) -> Vec<ImportSpans> {
    // In moon.mod the keys of options(deps: ...) can collide with an import block.
    if let ("deps", Expr::Object(entries)) = (field.key.inner.as_str(), &field.value.inner) {
        return entries
            .iter()
            .map(|entry| ImportSpans {
                path: entry.key.span.clone(),
                alias: None,
            })
            .collect();
    }
    // Package import options accept a path-to-alias map or a list of strings and objects.
    if !matches!(
        field.key.inner.as_str(),
        "import" | "test-import" | "test_import" | "wbtest-import" | "wbtest_import" | "overrides"
    ) {
        return Vec::new();
    }
    let alias_span = |value: &Located<Expr>| match &value.inner {
        Expr::String(name) if !name.is_empty() => Some(value.span.clone()),
        _ => None,
    };
    match &field.value.inner {
        Expr::Object(entries) => entries
            .iter()
            .map(|entry| ImportSpans {
                path: entry.key.span.clone(),
                alias: alias_span(&entry.value),
            })
            .collect(),
        Expr::Array(entries) => entries
            .iter()
            .filter_map(|entry| match &entry.inner {
                Expr::String(_) => Some(ImportSpans {
                    path: entry.span.clone(),
                    alias: None,
                }),
                Expr::Object(fields) => Some(ImportSpans {
                    path: fields
                        .iter()
                        .find(|field| field.key.inner == "path")?
                        .value
                        .span
                        .clone(),
                    alias: fields
                        .iter()
                        .find(|field| field.key.inner == "alias")
                        .and_then(|field| alias_span(&field.value)),
                }),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn field_value_span(fields: &[Field], name: &str) -> Option<Span> {
    fields
        .iter()
        .find(|field| field.key.inner == name)
        .map(|field| field.value.span.clone())
}

fn option_locations(source: &str, declaration: &Span, fields: &[Field]) -> Vec<FieldLocation> {
    fields
        .iter()
        .map(|field| {
            let key = &field.key;
            let removal = if fields.len() == 1 && !source[declaration.bytes.clone()].contains('\n')
            {
                declaration.clone()
            } else {
                // A trailing comma is optional. Remove a following comma and horizontal whitespace,
                // preserving comments and the indentation of the next line.
                let end = if let Some(comma) = &field.comma {
                    let blanks = source[comma.bytes.end..]
                        .bytes()
                        .take_while(|b| matches!(b, b' ' | b'\t'))
                        .count();
                    comma.bytes.end + blanks
                } else {
                    field.value.span.bytes.end
                };
                Span {
                    bytes: key.span.bytes.start..end,
                }
            };
            FieldLocation {
                name: key.inner.clone(),
                key: key.span.clone(),
                value: Some(field.value.span.clone()),
                removal: Some(removal),
                imports: option_import_spans(field),
            }
        })
        .collect()
}

pub(crate) fn lower_declarations(
    source: &str,
    declarations: Vec<Located<Declaration>>,
) -> Result<Dsl, ParseError> {
    let mut dsl = Dsl::default();
    for declaration in declarations {
        let mut members = Vec::new();
        let mut imports = Vec::new();
        let value_span = match &declaration.inner {
            Declaration::Assign { value, .. } => Some(value.span.clone()),
            Declaration::Call { .. } | Declaration::Import { .. } => None,
        };
        let (key, val) = match declaration.inner {
            Declaration::Call { key, args: fields }
            | Declaration::Assign {
                key,
                value:
                    Located {
                        inner: Expr::Object(fields),
                        ..
                    },
            } => {
                if key.inner == "options" {
                    members = option_locations(source, &declaration.span, &fields);
                    let option = |name: &str| {
                        fields
                            .iter()
                            .find(|field| field.key.inner == name)
                            .map(|field| &field.value.inner)
                    };
                    if let Some(Expr::Array(stubs)) =
                        option("native-stub").or_else(|| option("native_stub"))
                    {
                        dsl.native_stubs
                            .extend(stubs.iter().map(|stub| stub.span.clone()));
                    }
                    if let Some(Expr::Object(backends)) = option("link") {
                        for backend in backends {
                            if let Expr::Object(settings) = &backend.value.inner
                                && let Some(exports) =
                                    settings.iter().find(|f| f.key.inner == "exports")
                            {
                                dsl.link_exports
                                    .insert(backend.key.inner.clone(), exports.key.span.clone());
                            }
                        }
                    }
                    let tasks = option("pre-build")
                        .or_else(|| option("pre_build"))
                        .or_else(|| option("dev_build"));
                    for (entries, member, spans) in [
                        (option("rule"), "name", &mut dsl.rule_names),
                        (tasks, "rule", &mut dsl.dev_build_rules),
                    ] {
                        if let Some(Expr::Array(items)) = entries {
                            spans.extend(items.iter().filter_map(|item| match &item.inner {
                                Expr::Object(fields) => field_value_span(fields, member),
                                _ => None,
                            }));
                        }
                    }
                } else if key.inner == "rule" {
                    dsl.rule_names.extend(field_value_span(&fields, "name"));
                } else if key.inner == "dev_build" {
                    dsl.dev_build_rules
                        .extend(field_value_span(&fields, "rule"));
                } else if key.inner == "virtual"
                    && let Some(field) = fields.iter().find(|field| field.key.inner == "implement")
                {
                    // Package decoding consumes this argument as the `implement` setting.
                    members.push(FieldLocation {
                        name: field.key.inner.clone(),
                        key: field.key.span.clone(),
                        value: Some(field.value.span.clone()),
                        removal: None,
                        imports: Vec::new(),
                    });
                }
                (key, object(fields)?)
            }
            Declaration::Assign { key, value: expr } => (key, value(expr)?),
            Declaration::Import {
                conditions,
                keyword,
                kind,
                items,
            } => {
                let allowed = cfg::import_targets(conditions)?;
                let items = items
                    .into_iter()
                    .map(|item| {
                        let item = item.inner;
                        imports.push(ImportSpans {
                            path: item.path.span,
                            alias: item.alias.as_ref().map(|alias| alias.span.clone()),
                        });
                        if item.alias.is_none() && allowed.is_none() {
                            return Value::String(item.path.inner);
                        }
                        let mut object = Map::new();
                        object.insert("path".into(), Value::String(item.path.inner));
                        if let Some(alias) = item.alias {
                            object.insert("alias".into(), Value::String(alias.inner));
                        }
                        if let Some(targets) = &allowed {
                            object.insert("targets".into(), json!(targets));
                        }
                        Value::Object(object)
                    })
                    .collect();
                let name = kind.map_or_else(|| "import".into(), |s| format!("{}-import", s.inner));
                (Located::new(name, keyword), Value::Array(items))
            }
        };
        dsl.field_locations.push(FieldLocation {
            name: key.inner.clone(),
            key: key.span,
            value: value_span,
            removal: None,
            imports,
        });
        dsl.field_locations.extend(members);
        dsl.entries.push((key.inner, val));
    }
    Ok(dsl)
}

pub(crate) fn decode_warnings(value: Value, source: &str) -> anyhow::Result<Option<String>> {
    let warnings = String::deserialize(value)
        .with_context(|| format!("`warnings` in {source} must be a string"))?;
    Ok((!warnings.is_empty()).then_some(warnings))
}
