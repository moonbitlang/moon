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

//! Check which package settings are declared, while their original keys still have spans.

use std::{
    collections::{HashMap, hash_map::Entry},
    path::Path,
};

use crate::{
    diagnostic::INVALID_MOON_PKG_CONFIG,
    manifest::{ManifestFieldError, ManifestFieldLabel::Key},
    moon_pkg::{Declaration, Expr, Located},
    source::Span,
};

// Only explicit aliases share a setting. Unknown option keys retain their spelling.
pub(super) const ALIASES: &[(&str, &str)] = &[
    ("warnings", "warn_list"),
    ("warn-list", "warn_list"),
    ("supported-targets", "supported_targets"),
    ("dev_build", "pre_build"),
    ("pre-build", "pre_build"),
    ("wbtest_import", "wbtest-import"),
    ("test_import", "test-import"),
    ("allow-experimental-packages", "allow_experimental_packages"),
    ("is-main", "is_main"),
    ("proof-enabled", "proof_enabled"),
    ("native-stub", "native_stub"),
    ("virtual", "virtual_pkg"),
    ("max-concurrent-tests", "max_concurrent_tests"),
    ("regex-backend", "regex_backend"),
];

pub(super) fn setting_name(spelling: &str) -> &str {
    ALIASES
        .iter()
        .find(|(alias, _)| *alias == spelling)
        .map_or(spelling, |(_, name)| *name)
}

#[derive(Hash, PartialEq, Eq)]
enum Name<'a> {
    // A virtual(implement: ...) call also declares the virtual group.
    Group(&'a str),
    Setting(&'a str),
}

pub(super) fn is_repeatable_setting(name: &str) -> bool {
    matches!(name, "dev_build" | "rule")
}

pub(super) fn check_declarations<'a>(
    declarations: &'a [Located<Declaration>],
    path: &Path,
) -> Result<(), ManifestFieldError> {
    let mut seen = HashMap::new();
    let mut record = |name: Name<'a>, spelling: &'a str, span: &'a Span, repeatable: bool| {
        let name = match name {
            Name::Setting(key) => Name::Setting(setting_name(key)),
            group => group,
        };
        let label = match name {
            Name::Group(key) | Name::Setting(key) => key,
        };
        let (first, first_span, first_repeatable) = match seen.entry(name) {
            Entry::Vacant(entry) => {
                entry.insert((spelling, span, repeatable));
                return Ok(());
            }
            Entry::Occupied(entry) => *entry.get(),
        };
        if repeatable && first_repeatable {
            return Ok(());
        }
        let label = if spelling == first { spelling } else { label };
        Err(ManifestFieldError {
            error_code: INVALID_MOON_PKG_CONFIG,
            message: format!("Duplicate key '{label}'"),
            path: path.into(),
            source_text: None,
            declarations: vec![
                (Key(spelling.into()), span.clone()),
                (Key(first.into()), first_span.clone()),
            ],
        })
    };
    for declaration in declarations {
        let (key, fields) = match &declaration.inner {
            Declaration::Import { kind, keyword, .. } => {
                let name = match kind.as_ref().map(|kind| kind.inner.as_str()) {
                    Some("test") => "test-import",
                    Some("wbtest") => "wbtest-import",
                    _ => "import",
                };
                record(Name::Setting(name), "import", keyword, true)?;
                continue;
            }
            Declaration::Call { key, args } => (key, args.as_slice()),
            Declaration::Assign { key, value } if key.inner == "options" => {
                return Err(ManifestFieldError {
                    error_code: INVALID_MOON_PKG_CONFIG,
                    message: "use `options(...)` instead of assigning to `options`".into(),
                    path: path.into(),
                    source_text: None,
                    declarations: vec![(
                        crate::manifest::ManifestFieldLabel::Value(key.inner.clone()),
                        value.span.clone(),
                    )],
                });
            }
            Declaration::Assign { key, value } => (
                key,
                match &value.inner {
                    Expr::Object(fields) => fields.as_slice(),
                    _ => &[],
                },
            ),
        };
        let name = key.inner.as_str();
        match name {
            "options" => {
                record(Name::Setting(name), name, &key.span, false)?;
                for field in fields {
                    let key = &field.key;
                    record(Name::Setting(&key.inner), &key.inner, &key.span, false)?;
                }
            }
            "virtual" => {
                record(Name::Group(name), name, &key.span, false)?;
                let key =
                    if let Some(implement) = fields.iter().find(|f| f.key.inner == "implement") {
                        if let Some(extra) = fields.iter().find(|f| f.key.inner != "implement") {
                            return Err(ManifestFieldError {
                                error_code: INVALID_MOON_PKG_CONFIG,
                                message: format!(
                                    "`virtual(implement: ...)` cannot also set `{}`",
                                    extra.key.inner
                                ),
                                path: path.into(),
                                source_text: None,
                                declarations: vec![
                                    (Key(extra.key.inner.clone()), extra.key.span.clone()),
                                    (Key(implement.key.inner.clone()), implement.key.span.clone()),
                                ],
                            });
                        }
                        &implement.key
                    } else {
                        key
                    };
                record(Name::Setting(&key.inner), &key.inner, &key.span, false)?;
            }
            name if is_repeatable_setting(name) => {
                record(Name::Setting(name), name, &key.span, true)?
            }
            "warnings"
            | "formatter"
            | "supported_targets"
            | "pkgtype"
            | "experimental"
            | "proof_enabled"
            | "max_concurrent_tests"
            | "regex_backend" => {
                record(Name::Setting(name), name, &key.span, false)?;
            }
            _ => {
                return Err(ManifestFieldError {
                    error_code: INVALID_MOON_PKG_CONFIG,
                    message: format!("Unexpected key '{name}'"),
                    path: path.into(),
                    source_text: None,
                    declarations: vec![(Key(name.into()), key.span.clone())],
                });
            }
        }
    }
    Ok(())
}
