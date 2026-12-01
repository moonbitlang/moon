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

//! Package-kind diagnostics and fixes for legacy uses of `link`.

use std::path::Path;

use anyhow::{Context, bail};

use crate::{
    diagnostic::{DEPRECATED_SYNTAX, ManifestEdit, ManifestFix, ManifestWarning},
    moon_pkg,
    package::{BoolOrLink, PackageKind},
};

/// Resolve the force-link flag and classify legacy declarations for diagnostics.
pub(super) fn resolve(
    kind: Option<PackageKind>,
    is_main: bool,
    link: Option<&BoolOrLink>,
) -> anyhow::Result<(bool, Option<Migration>)> {
    let force_link = match kind {
        Some(PackageKind::ForeignLibrary) => true,
        Some(PackageKind::Library | PackageKind::Executable) => false,
        None => matches!(link, Some(BoolOrLink::Bool(true))),
    };
    let migration = match (kind, link) {
        (Some(kind), Some(BoolOrLink::Bool(flag))) => {
            // An explicitly declared executable links regardless of the legacy boolean.
            if kind != PackageKind::Executable && *flag != force_link {
                bail!(
                    "`pkgtype(kind: \"{}\")` conflicts with `link: {flag}` in moon.pkg.",
                    kind.as_str()
                );
            }
            Some(Migration::Redundant { flag: *flag, kind })
        }
        (None, Some(BoolOrLink::Bool(false))) => Some(Migration::RemoveFalse),
        (None, Some(BoolOrLink::Bool(true))) if is_main => Some(Migration::RemoveExecutable),
        (None, Some(BoolOrLink::Bool(true))) => Some(Migration::ForeignLibrary),
        (None, Some(BoolOrLink::Link(_))) => Some(Migration::ChooseKind),
        _ => None,
    };
    Ok((force_link, migration))
}

pub(super) enum Migration {
    Redundant { flag: bool, kind: PackageKind },
    RemoveFalse,
    RemoveExecutable,
    ForeignLibrary,
    ChooseKind,
}

impl Migration {
    pub(super) fn message(&self, path: &Path) -> String {
        match self {
            Self::Redundant { flag, kind } => format!(
                "Remove the deprecated `link: {flag}` setting. The package kind is already declared as `{}`.",
                kind.as_str()
            ),
            Self::RemoveFalse => "`link: false` is deprecated; remove it.".into(),
            Self::RemoveExecutable => {
                "`link: true` is deprecated; remove it from executable packages.".into()
            }
            Self::ForeignLibrary => {
                "`link: true` is deprecated; use `pkgtype(kind: \"foreign_library\")` instead."
                    .into()
            }
            Self::ChooseKind => format!(
                "Package manifest `{}` configures `link` without declaring `pkgtype`. Declare the intended package kind explicitly.",
                path.display()
            ),
        }
    }

    pub(super) fn diagnostic(
        &self,
        dsl: &moon_pkg::Dsl,
        source: &str,
        path: &Path,
        warn_list: Option<&str>,
    ) -> anyhow::Result<ManifestWarning> {
        let field = dsl
            .field_keys
            .iter()
            .find(|field| field.name == "link")
            .context("missing manifest field for link warning")?;
        Ok(ManifestWarning {
            code: DEPRECATED_SYNTAX,
            path: path.to_owned(),
            span: field.span.clone(),
            message: self.message(path),
            warn_list: warn_list.unwrap_or_default().to_owned(),
            fix: self.fix(source, field),
        })
    }

    fn fix(&self, source: &str, field: &moon_pkg::FieldKey) -> Option<ManifestFix> {
        let removal = field.removal.as_ref()?;
        if removal.loc.start.line != removal.loc.end.line {
            return None;
        }
        let expect = &source[removal.bytes.clone()];
        let mut edits = vec![ManifestEdit {
            loc: removal.loc.clone(),
            expect: expect.to_owned(),
            new_text: String::new(),
        }];
        let title = match self {
            Self::Redundant { .. } | Self::RemoveFalse | Self::RemoveExecutable => {
                "Remove redundant boolean `link`"
            }
            Self::ForeignLibrary => {
                let declaration = "pkgtype(kind: \"foreign_library\")";
                if removal.bytes.start < field.span.bytes.start {
                    edits[0].new_text = if expect.ends_with(';') {
                        format!("{declaration};")
                    } else {
                        declaration.into()
                    };
                } else {
                    let start = crate::moon_pkg::Pos { line: 1, column: 1 };
                    let newline = if source.contains("\r\n") {
                        "\r\n"
                    } else {
                        "\n"
                    };
                    edits.push(ManifestEdit {
                        loc: start..start,
                        expect: String::new(),
                        new_text: format!("{declaration}{newline}"),
                    });
                }
                "Declare a foreign library and remove boolean `link`"
            }
            Self::ChooseKind => return None,
        };
        Some(ManifestFix {
            title: title.into(),
            edits,
        })
    }
}
